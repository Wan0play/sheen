//! Open windows: which there are, whose they are, and what can be done with them.
use crate::util::{file_stem, hwnd, id, process_path, reg_bytes, reg_keys, reg_text, text};
use crate::Post;
use sheen_core::layout::{land, snap_rect, SnapZone};
use sheen_core::{rect, Rect};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::EnhancedStorage::*;
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::PropertiesSystem::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Win {
    pub hwnd: isize,
    pub title: String,
    /// The app's own id if it has one.
    pub aumid: String,
    pub exe: String,
    pub pid: u32,
    pub minimized: bool,
    pub monitor: isize,
}

#[derive(Clone)]
struct Owner {
    aumid: String,
    exe: String,
    pid: u32,
    frame_pid: u32,
}

/// Remembers who owns which window, so listing them is cheap.
#[derive(Default)]
pub struct Lister {
    owners: RefCell<HashMap<isize, Owner>>,
}

fn class(h: HWND) -> String {
    let mut b = [0u16; 128];
    let n = unsafe { GetClassNameW(h, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}
fn cloaked(h: HWND) -> bool {
    let mut v = 0u32;
    unsafe {
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut v as *mut _ as _, 4);
    }
    v != 0
}
pub fn title(h: isize) -> String {
    let mut b = [0u16; 512];
    let n = unsafe { GetWindowTextW(hwnd(h), &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}

/// A transparent window that lets clicks through.
fn click_through(ex: WINDOW_EX_STYLE) -> bool {
    ex.contains(WS_EX_TRANSPARENT | WS_EX_LAYERED)
}
/// Overlays that never take focus or clicks do not count as full-screen apps.
fn overlay_style(ex: WINDOW_EX_STYLE) -> bool {
    click_through(ex) || ex.contains(WS_EX_NOACTIVATE)
}

/// Would the taskbar show it?
fn on_taskbar(h: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(h).as_bool() {
            return false;
        }
        let ex = WINDOW_EX_STYLE(GetWindowLongW(h, GWL_EXSTYLE) as u32);
        if click_through(ex) {
            return false;
        }
        let forced = ex.contains(WS_EX_APPWINDOW);
        if !forced && (ex.contains(WS_EX_TOOLWINDOW) || ex.contains(WS_EX_NOACTIVATE) || GetWindow(h, GW_OWNER).is_ok_and(|o| !o.is_invalid())) {
            return false;
        }
        // Apps may ask the taskbar to leave a window out.
        if !GetPropW(h, w!("ITaskList_Deleted")).is_invalid() || cloaked(h) {
            return false;
        }
        !matches!(class(h).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd")
    }
}

fn window_aumid(h: HWND) -> Option<String> {
    unsafe {
        let s: IPropertyStore = SHGetPropertyStoreForWindow(h).ok()?;
        let v = s.GetValue(&PKEY_AppUserModel_ID).ok()?;
        let t = v.to_string();
        (!t.is_empty()).then_some(t)
    }
}
fn process_aumid(pid: u32) -> Option<String> {
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut b, mut n) = ([0u16; 256], 256u32);
        let r = GetApplicationUserModelId(p, &mut n, Some(PWSTR(b.as_mut_ptr())));
        let _ = CloseHandle(p);
        r.is_ok().then(|| text(&b))
    }
}
fn is_frame_host(exe: &str) -> bool {
    file_stem(exe).eq_ignore_ascii_case("applicationframehost")
}
fn owner_of(h: HWND) -> Owner {
    unsafe {
        let mut frame_pid = 0;
        GetWindowThreadProcessId(h, Some(&mut frame_pid));
        let mut pid = frame_pid;
        // Store apps live inside a frame that belongs to someone else.
        if class(h) == "ApplicationFrameWindow" {
            if let Ok(c) = FindWindowExW(Some(h), None, w!("Windows.UI.Core.CoreWindow"), None) {
                GetWindowThreadProcessId(c, Some(&mut pid));
            }
        }
        Owner { aumid: window_aumid(h).or_else(|| process_aumid(pid)).unwrap_or_default(), exe: process_path(pid).unwrap_or_default(), pid, frame_pid }
    }
}

unsafe extern "system" fn add(h: HWND, l: LPARAM) -> BOOL {
    unsafe { (*(l.0 as *mut Vec<HWND>)).push(h) };
    true.into()
}
/// Every window there is, front to back.
fn all() -> Vec<HWND> {
    let mut all: Vec<HWND> = Vec::with_capacity(256);
    unsafe {
        let _ = EnumWindows(Some(add), LPARAM(&mut all as *mut _ as isize));
    }
    all
}
/// Does another program paint this window of the desktop? Moving wallpapers do.
fn painted_over(desktop: HWND) -> bool {
    let mut inside: Vec<HWND> = vec![];
    unsafe {
        let _ = EnumChildWindows(Some(desktop), Some(add), LPARAM(&mut inside as *mut _ as isize));
        inside.into_iter().any(|h| IsWindowVisible(h).as_bool() && pid(h) != pid(desktop))
    }
}

impl Lister {
    /// Front to back.
    pub fn list(&self) -> Vec<Win> {
        sync_follow_hint();
        let mut owners = self.owners.borrow_mut();
        let out: Vec<Win> = all()
            .into_iter()
            .filter(|h| on_taskbar(*h))
            .filter_map(|h| {
                let t = title(id(h));
                if t.is_empty() {
                    return None;
                }
                let win_pid = pid(h);
                let cached = owners.get(&id(h)).filter(|o| o.frame_pid == win_pid && !is_frame_host(&o.exe)).cloned();
                let o = match cached {
                    Some(o) => o,
                    None => {
                        let o = owner_of(h);
                        owners.insert(id(h), o.clone());
                        o
                    }
                };
                let monitor = unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST).0 as isize };
                Some(Win { hwnd: id(h), title: t, aumid: o.aumid, exe: o.exe, pid: o.pid, minimized: unsafe { IsIconic(h).as_bool() }, monitor })
            })
            .collect();
        prune_owners(&mut owners, |h, o| unsafe { IsWindow(Some(hwnd(h))).as_bool() } && pid(hwnd(h)) == o.frame_pid);
        out
    }
}

fn prune_owners(owners: &mut HashMap<isize, Owner>, still_valid: impl Fn(isize, &Owner) -> bool) {
    owners.retain(|h, o| still_valid(*h, o));
}

pub fn foreground() -> isize {
    unsafe { id(GetForegroundWindow()) }
}
/// The Start menu of Windows, or the search it turns into.
pub fn is_start(h: isize) -> bool {
    if h == 0 {
        return false;
    }
    let w = hwnd(h);
    crate::util::process_path(pid(w)).is_some_and(|p| start_menu(&p))
}
fn start_menu(exe: &str) -> bool {
    matches!(file_stem(exe).to_lowercase().as_str(), "startmenuexperiencehost" | "searchhost" | "searchapp")
}
/// Whether `h` is Windows' built-in Alt+Tab / Task Switching host window owned by `explorer.exe`.
/// Callers combine this with `keys::alt_held()` so `Win+Tab` Task View is never confused with Alt+Tab.
pub fn is_task_switcher(h: isize) -> bool {
    if h == 0 {
        return false;
    }
    let w = hwnd(h);
    let mut cls = [0u16; 64];
    let n = unsafe { GetClassNameW(w, &mut cls) } as usize;
    if n == 0 {
        return false;
    }
    let class = text(&cls[..n]);
    if !matches!(class.as_str(), "XamlExplorerHostIslandWindow" | "MultitaskingViewFrame" | "TaskSwitcherWnd") {
        return false;
    }
    crate::util::process_path(pid(w)).is_some_and(|p| file_stem(&p).eq_ignore_ascii_case("explorer"))
}
/// The window itself, or the main one if it is a dialog of it.
pub fn root_owner(h: isize) -> isize {
    unsafe { id(GetAncestor(hwnd(h), GA_ROOTOWNER)) }
}
pub fn pid(h: HWND) -> u32 {
    let mut p = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut p)) };
    p
}
pub fn exists(h: isize) -> bool {
    unsafe { IsWindow(Some(hwnd(h))).as_bool() }
}
/// Release any global `ClipCursor` confinement rectangle left behind by a fullscreen game or app.
pub fn release_cursor_clip() {
    unsafe {
        let _ = ClipCursor(None);
    }
}
pub fn activate(h: isize) {
    unsafe {
        let w = hwnd(h);
        if !IsWindow(Some(w)).as_bool() {
            return;
        }
        // Release any cursor confinement held by a fullscreen game before switching windows.
        let _ = ClipCursor(None);
        let target = GetLastActivePopup(w);
        let target = if target.is_invalid() || !IsWindow(Some(target)).as_bool() { w } else { target };
        crate::util::earn_foreground();
        if IsIconic(w).as_bool() {
            // This brings it back as well, also when it runs as administrator. Restoring it here too would be one time
            // too many: the second takes it out of being maximised or snapped.
            SwitchToThisWindow(w, true);
        }
        let _ = SetForegroundWindow(target);
        let fg = GetForegroundWindow();
        if fg != target && fg != w && !IsIconic(w).as_bool() {
            // Windows' native Alt+Tab activation path cleanly deactivates fullscreen/DirectX
            // games (releasing raw mouse lock / ClipCursor) and handles elevated targets.
            SwitchToThisWindow(target, true);
            let _ = SetForegroundWindow(target);
        }
        let _ = ClipCursor(None);
    }
}
/// Give it the keyboard, whatever state it is in.
pub fn front(h: isize) {
    crate::util::earn_foreground();
    unsafe {
        let w = hwnd(h);
        let target = GetLastActivePopup(w);
        let target = if target.is_invalid() || !IsWindow(Some(target)).as_bool() { w } else { target };
        let _ = SetForegroundWindow(target);
    }
}

/// Let whoever wants to come to the front, as far as this is ours to give.
pub fn let_forward() {
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
}

/// Where a window ends up when it is dropped somewhere.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Landing {
    pub monitor: isize,
    /// What will be seen of it, on the desktop.
    pub seen: Rect,
    /// Its real place, which includes the invisible edges that are there to be grabbed.
    place: Rect,
    maximized: bool,
}
fn from(r: RECT) -> Rect {
    rect(r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32)
}
/// Where window `h` goes when it is dropped at that point of the desktop. A maximised one stays
/// maximised and a full-screen one full-screen, so on the screen they are on they go nowhere.
/// Others keep their size.
pub fn landing(h: isize, x: i32, y: i32) -> Option<Landing> {
    unsafe {
        let w = hwnd(h);
        let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        GetWindowPlacement(w, &mut p).ok()?;
        let info = |m: HMONITOR| {
            let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            GetMonitorInfoW(m, &mut i).as_bool().then_some(i)
        };
        let dpi = |m: HMONITOR| {
            let (mut x, mut y) = (96, 96);
            let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
            x as f32
        };
        let (was, to) = (MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST), MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST));
        let (old, new) = (info(was)?, info(to)?);
        let hidden = IsIconic(w).as_bool();
        let maximized = IsZoomed(w).as_bool() || hidden && p.flags.contains(WPF_RESTORETOMAXIMIZED);
        if maximized && !hidden && was == to {
            return None;
        }
        let mut place = from(p.rcNormalPosition);
        let mut edges = [0.0; 4];
        if !hidden && !maximized {
            let mut r = RECT::default();
            GetWindowRect(w, &mut r).ok()?;
            place = from(r);
            if r == old.rcMonitor {
                let all = from(new.rcMonitor);
                return (was != to).then_some(Landing { monitor: id_of(to), seen: all, place: all, maximized });
            }
            let mut q = RECT::default();
            if DwmGetWindowAttribute(w, DWMWA_EXTENDED_FRAME_BOUNDS, &mut q as *mut _ as _, size_of::<RECT>() as u32).is_ok() {
                edges = [q.left - r.left, q.top - r.top, r.right - q.right, r.bottom - q.bottom].map(|e| e.max(0) as f32);
            }
        }
        let k = dpi(to) / dpi(was);
        let [l, t, r, b] = edges;
        let seen = land(((place.w - l - r) * k, (place.h - t - b) * k), (x as f32, y as f32), from(new.rcWork));
        let place = rect(seen.x - l * k, seen.y - t * k, seen.w + (l + r) * k, seen.h + (t + b) * k);
        Some(Landing { monitor: id_of(to), seen: if maximized { from(new.rcWork) } else { seen }, place, maximized })
    }
}
fn to_workspace(r: Rect, monitor: RECT, work: RECT) -> RECT {
    let dx = work.left - monitor.left;
    let dy = work.top - monitor.top;
    RECT { left: r.x as i32 - dx, top: r.y as i32 - dy, right: r.right() as i32 - dx, bottom: r.bottom() as i32 - dy }
}
/// Move it there. `false` when Windows does not allow it, because the program
/// runs as administrator. A program that hangs moves when it is back.
pub fn move_to(h: isize, l: &Landing) -> bool {
    unsafe {
        let (w, r) = (hwnd(h), l.place);
        if IsIconic(w).as_bool() || IsZoomed(w).as_bool() {
            let m = if l.monitor != 0 { HMONITOR(l.monitor as _) } else { MonitorFromPoint(POINT { x: r.x as i32, y: r.y as i32 }, MONITOR_DEFAULTTONEAREST) };
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let rc_normal = if GetMonitorInfoW(m, &mut info).as_bool() {
                to_workspace(r, info.rcMonitor, info.rcWork)
            } else {
                RECT { left: r.x as i32, top: r.y as i32, right: r.right() as i32, bottom: r.bottom() as i32 }
            };
            let p = WINDOWPLACEMENT {
                length: size_of::<WINDOWPLACEMENT>() as u32,
                flags: WPF_ASYNCWINDOWPLACEMENT,
                showCmd: SW_SHOWNOACTIVATE.0 as u32,
                rcNormalPosition: rc_normal,
                ..Default::default()
            };
            if SetWindowPlacement(w, &p).is_err() {
                return false;
            }
        }
        // On a screen with another scale it changes its size by itself, so it is told twice.
        for _ in 0..2 {
            if SetWindowPos(w, None, r.x as i32, r.y as i32, r.w as i32, r.h as i32, SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS).is_err() {
                return false;
            }
        }
        if l.maximized {
            let _ = ShowWindowAsync(w, SW_MAXIMIZE);
        }
        true
    }
}

/// The same as [`move_to`], but the window is carried there within a fifth of a second. It gets its new size first and once,
/// because a program has to paint itself again for each size, while carrying it is work for the compositor alone.
/// Where that is not possible it is just there: from another screen, out of a maximised window, with a program that hangs.
pub fn glide_to(h: isize, l: &Landing) -> bool {
    static TURNS: Mutex<Vec<(isize, u64)>> = Mutex::new(vec![]);
    static NEXT: AtomicU64 = AtomicU64::new(1);
    use sheen_core::glide;
    unsafe {
        let w = hwnd(h);
        let m = MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let mut was = RECT::default();
        let alone = l.maximized || IsIconic(w).as_bool() || IsZoomed(w).as_bool() || IsHungAppWindow(w).as_bool() || id_of(m) != l.monitor;
        if alone || !GetMonitorInfoW(m, &mut info).as_bool() || GetWindowRect(w, &mut was).is_err() {
            return move_to(h, l);
        }
        let (work, to) = (from(info.rcWork), (l.place.x, l.place.y));
        let (x, y) = glide::start(from(was), l.seen, work);
        let start = (x + l.place.x - l.seen.x, y + l.place.y - l.seen.y);
        if (start.0 - to.0).hypot(start.1 - to.1) < 8.0 {
            return move_to(h, l);
        }
        let carry = SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
        if SetWindowPos(w, None, start.0 as i32, start.1 as i32, l.place.w as i32, l.place.h as i32, carry).is_err() {
            return false;
        }
        let turn = NEXT.fetch_add(1, Relaxed);
        let mine = move |last: bool| {
            let mut v = TURNS.lock().unwrap_or_else(|e| e.into_inner());
            let i = v.iter().position(|t| *t == (h, turn));
            if let (true, Some(i)) = (last, i) {
                v.remove(i);
            }
            i.is_some()
        };
        {
            let mut v = TURNS.lock().unwrap_or_else(|e| e.into_inner());
            v.retain(|t| t.0 != h);
            v.push((h, turn));
        }
        let (l, secs) = (*l, glide::secs(start, to, work));
        crate::util::thread("glide", move || {
            let (w, began) = (hwnd(h), std::time::Instant::now());
            for step in 0u32.. {
                if DwmFlush().is_err() {
                    break;
                }
                // Somebody wants it elsewhere by now.
                if !mine(false) {
                    return;
                }
                let t = began.elapsed().as_secs_f32() / secs;
                if t >= 1.0 {
                    break;
                }
                let mut r = RECT::default();
                let still = step == 6 && GetWindowRect(w, &mut r).is_ok() && (r.left, r.top) == (was.left, was.top);
                let p = glide::at(start, to, t);
                // A program that does not keep up gets no more to do.
                if still || SetWindowPos(w, None, p.0 as i32, p.1 as i32, 0, 0, carry | SWP_NOSIZE).is_err() {
                    break;
                }
            }
            if mine(true) {
                move_to(h, &l);
            }
        });
        true
    }
}

/// Snap window `h` cleanly into `zone` on its current monitor's work area (`rcWork`),
/// restoring minimized/maximized state first if needed.
pub fn snap_window(h: isize, zone: SnapZone, glide: bool) -> bool {
    if h == 0 || !exists(h) {
        return false;
    }
    unsafe {
        let w = hwnd(h);
        let m = MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(m, &mut info).as_bool() {
            return false;
        }
        let work = from(info.rcWork);
        let seen = snap_rect(work, zone, 0.0);
        let mut edges = [0.0f32; 4];
        if !IsIconic(w).as_bool() && !IsZoomed(w).as_bool() {
            let (mut r, mut q) = (RECT::default(), RECT::default());
            if GetWindowRect(w, &mut r).is_ok() && DwmGetWindowAttribute(w, DWMWA_EXTENDED_FRAME_BOUNDS, &mut q as *mut _ as _, size_of::<RECT>() as u32).is_ok() {
                edges = [q.left - r.left, q.top - r.top, r.right - q.right, r.bottom - q.bottom].map(|e| e.max(0) as f32);
            }
        }
        let [l, t, r, b] = edges;
        let place = rect(seen.x - l, seen.y - t, seen.w + l + r, seen.h + t + b);
        let to = Landing { monitor: id_of(m), seen, place, maximized: false };
        if glide {
            glide_to(h, &to)
        } else {
            move_to(h, &to)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VirtualDesktop {
    pub id: String,
    pub name: String,
    pub active: bool,
    pub index: usize,
}

/// Parse a 16-byte Windows binary `GUID` (`REG_BINARY`).
pub fn parse_guid_bytes(bytes: &[u8]) -> Option<GUID> {
    if bytes.len() < 16 {
        return None;
    }
    let data1 = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    let data2 = u16::from_le_bytes([bytes[4], bytes[5]]);
    let data3 = u16::from_le_bytes([bytes[6], bytes[7]]);
    let data4 = [bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15]];
    Some(GUID::from_values(data1, data2, data3, data4))
}

/// Format a `GUID` as `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}`.
pub fn format_guid(g: &GUID) -> String {
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        g.data1, g.data2, g.data3, g.data4[0], g.data4[1], g.data4[2], g.data4[3], g.data4[4], g.data4[5], g.data4[6], g.data4[7]
    )
}

/// Parse a GUID string (`{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}` or without braces/hyphens).
pub fn parse_guid_str(s: &str) -> Option<GUID> {
    let hex: String = s.trim().trim_start_matches('{').trim_end_matches('}').chars().filter(|c| *c != '-').collect();
    if hex.len() != 32 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let d1 = u32::from_str_radix(&hex[0..8], 16).ok()?;
    let d2 = u16::from_str_radix(&hex[8..12], 16).ok()?;
    let d3 = u16::from_str_radix(&hex[12..16], 16).ok()?;
    let mut d4 = [0u8; 8];
    for (i, slot) in d4.iter_mut().enumerate() {
        *slot = u8::from_str_radix(&hex[16 + i * 2..18 + i * 2], 16).ok()?;
    }
    Some(GUID::from_values(d1, d2, d3, d4))
}

/// Parse Windows `VirtualDesktopIDs` `REG_BINARY` blob into ordered `GUID`s.
pub fn parse_virtual_desktop_ids(bytes: &[u8]) -> Vec<GUID> {
    bytes.as_chunks::<16>().0.iter().filter_map(|chunk| parse_guid_bytes(chunk)).collect()
}

/// Enumerate Windows virtual desktops and identify the currently active desktop.
pub fn virtual_desktops() -> Vec<VirtualDesktop> {
    const ROOT: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops";
    let mut ids = reg_bytes(HKEY_CURRENT_USER, ROOT, "VirtualDesktopIDs").map(|b| parse_virtual_desktop_ids(&b)).unwrap_or_default();
    let current = reg_bytes(HKEY_CURRENT_USER, ROOT, "CurrentVirtualDesktop").and_then(|b| parse_guid_bytes(&b));
    if ids.is_empty() {
        if let Some(g) = current {
            ids.push(g);
        }
    }
    ids.into_iter()
        .enumerate()
        .map(|(index, g)| {
            let id = format_guid(&g);
            let custom = reg_text(HKEY_CURRENT_USER, &format!(r"{ROOT}\Desktops\{id}"), "Name").unwrap_or_default();
            let name = if custom.trim().is_empty() { format!("Desktop {}", index + 1) } else { custom.trim().to_string() };
            VirtualDesktop { id, name, active: current == Some(g), index }
        })
        .collect()
}

/// Whether `hwnd` is on the currently active virtual desktop (`IVirtualDesktopManager`).
pub fn is_on_current_desktop(h: isize) -> bool {
    if h == 0 || !exists(h) {
        return false;
    }
    unsafe {
        let Ok(mgr): Result<IVirtualDesktopManager> = CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_ALL) else {
            return true;
        };
        mgr.IsWindowOnCurrentVirtualDesktop(hwnd(h)).map(|b| b.as_bool()).unwrap_or(true)
    }
}

/// Move `hwnd` to the virtual desktop identified by `desktop_id` (`IVirtualDesktopManager`).
pub fn move_to_desktop(h: isize, desktop_id: &str) -> bool {
    if h == 0 || !exists(h) {
        return false;
    }
    let Some(guid) = parse_guid_str(desktop_id) else {
        return false;
    };
    unsafe {
        let Ok(mgr): Result<IVirtualDesktopManager> = CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_ALL) else {
            return false;
        };
        mgr.MoveWindowToDesktop(hwnd(h), &guid).is_ok()
    }
}

fn send_ctrl_win(vk: VIRTUAL_KEY) -> bool {
    const OURS: usize = 0x534d_4f4f;
    let mk = |k: VIRTUAL_KEY, up: bool| {
        let scan = unsafe { MapVirtualKeyW(k.0 as u32, MAPVK_VK_TO_VSC) } as u16;
        let mut flags = KEYBD_EVENT_FLAGS(0);
        if up {
            flags |= KEYEVENTF_KEYUP;
        }
        if matches!(k, VK_LWIN | VK_LEFT | VK_RIGHT) {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: k, wScan: scan, dwFlags: flags, dwExtraInfo: OURS, ..Default::default() } } }
    };
    let batch = [mk(VK_LCONTROL, false), mk(VK_LWIN, false), mk(vk, false), mk(vk, true), mk(VK_LWIN, true), mk(VK_LCONTROL, true)];
    unsafe { SendInput(&batch, size_of::<INPUT>() as i32) as usize == batch.len() }
}

/// Switch virtual desktop by `delta` steps (`< 0`: left, `> 0`: right).
pub fn switch_desktop_delta(delta: isize) -> bool {
    if delta == 0 {
        return true;
    }
    let vk = if delta < 0 { VK_LEFT } else { VK_RIGHT };
    let steps = delta.unsigned_abs().min(32);
    let mut ok = true;
    for _ in 0..steps {
        ok &= send_ctrl_win(vk);
    }
    ok
}

/// Switch to virtual desktop at `target_index`.
pub fn switch_desktop(target_index: usize) -> bool {
    let list = virtual_desktops();
    if target_index >= list.len() {
        return false;
    }
    let cur = list.iter().position(|d| d.active).unwrap_or(0);
    switch_desktop_delta(target_index as isize - cur as isize)
}

/// Create a new virtual desktop (`Ctrl+Win+D`).
pub fn create_desktop() -> bool {
    send_ctrl_win(VK_D)
}

/// Close the current virtual desktop (`Ctrl+Win+F4`).
pub fn close_current_desktop() -> bool {
    send_ctrl_win(VK_F4)
}
fn id_of(m: HMONITOR) -> isize {
    m.0 as isize
}
pub fn minimize(h: isize) {
    unsafe {
        // A program that runs as administrator does not take this from us, but it does take the command of its own menu.
        if !ShowWindowAsync(hwnd(h), SW_MINIMIZE).as_bool() {
            let _ = PostMessageW(Some(hwnd(h)), WM_SYSCOMMAND, WPARAM(SC_MINIMIZE as usize), LPARAM(0));
        }
    }
}
pub fn close(h: isize) {
    unsafe {
        let _ = PostMessageW(Some(hwnd(h)), WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0));
    }
}
pub fn hung(h: isize) -> bool {
    unsafe { IsHungAppWindow(hwnd(h)).as_bool() }
}
/// The process that draws the desktop.
pub fn is_shell(pid: u32) -> bool {
    let mut p = 0;
    unsafe { GetWindowThreadProcessId(GetShellWindow(), Some(&mut p)) };
    pid == 0 || pid == p
}
/// End a program, but never the desktop.
pub fn end_task(pid: u32) -> bool {
    !is_shell(pid) && end(pid)
}
pub fn end(pid: u32) -> bool {
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_TERMINATE, false, pid) else { return false };
        let r = TerminateProcess(p, 1).is_ok();
        let _ = CloseHandle(p);
        r
    }
}
pub fn elevated(pid: u32) -> bool {
    use windows::Win32::Security::*;
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return true };
        let mut t = HANDLE::default();
        let mut e = TOKEN_ELEVATION::default();
        let mut n = 0;
        let ok = OpenProcessToken(p, TOKEN_QUERY, &mut t).is_ok() && GetTokenInformation(t, TokenElevation, Some(&mut e as *mut _ as _), size_of::<TOKEN_ELEVATION>() as u32, &mut n).is_ok();
        let _ = CloseHandle(t);
        let _ = CloseHandle(p);
        !ok || e.TokenIsElevated != 0
    }
}
/// Whether this process itself is running elevated (administrator). Cached once per process.
pub fn self_elevated() -> bool {
    static OWN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OWN.get_or_init(|| elevated(std::process::id()))
}

fn is_fullscreen_window(class: &str, style: WINDOW_STYLE, zoomed: bool, r: RECT, q: RECT) -> bool {
    if matches!(class, "Progman" | "WorkerW" | "Shell_TrayWnd" | "XamlExplorerHostIslandWindow" | "IslandWindow" | "Windows.UI.Core.CoreWindow" | "ForegroundStaging" | "MultitaskingViewFrame") {
        return false;
    }
    // Programs that draw their own title bar clear `WS_CAPTION`, or resize to `rcWork` without
    // `WS_MAXIMIZE`, and while the taskbar is hidden `rcWork` is the whole screen.
    // Being maximised alone says nothing: a browser that was maximised still is while it plays a video in full
    // screen, but it has taken its frame off.
    let resizable = style.contains(WS_THICKFRAME);
    let maximised = zoomed || style.contains(WS_MAXIMIZE);
    if maximised && (resizable || style.contains(WS_CAPTION)) || resizable && !style.contains(WS_POPUP) {
        return false;
    }
    r.left <= q.left && r.top <= q.top && r.right >= q.right && r.bottom >= q.bottom
}

/// The monitor a window covers completely, taskbar area included.
pub fn fullscreen(h: isize) -> Option<isize> {
    sync_follow_hint();
    unsafe {
        let w = hwnd(h);
        if h == 0 || !IsWindowVisible(w).as_bool() || cloaked(w) {
            return None;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(w, Some(&mut pid));
        if pid == GetCurrentProcessId() {
            return None;
        }
        let ex = WINDOW_EX_STYLE(GetWindowLongW(w, GWL_EXSTYLE) as u32);
        if overlay_style(ex) {
            return None;
        }
        let mut r = RECT::default();
        GetWindowRect(w, &mut r).ok()?;
        let m = MonitorFromWindow(w, MONITOR_DEFAULTTONULL);
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(m, &mut i).as_bool() {
            return None;
        }
        let style = WINDOW_STYLE(GetWindowLongW(w, GWL_STYLE) as u32);
        is_fullscreen_window(&class(w), style, IsZoomed(w).as_bool(), r, i.rcMonitor).then_some(m.0 as isize)
    }
}
/// Is anything but the desktop in this part of a monitor, or is the desktop not only a picture? Our own windows do not count.
pub fn behind(monitor: isize, area: (i32, i32, i32, i32)) -> bool {
    sync_follow_hint();
    let ours = std::process::id();
    all().into_iter().any(|h| unsafe {
        IsWindowVisible(h).as_bool()
            && !IsIconic(h).as_bool()
            && !overlay_style(WINDOW_EX_STYLE(GetWindowLongW(h, GWL_EXSTYLE) as u32))
            && reaches(id(h), monitor, area)
            && !cloaked(h)
            && pid(h) != ours
            && (!matches!(class(h).as_str(), "Progman" | "WorkerW") || painted_over(h))
    })
}
/// Does what is visible of a window reach into this part of a monitor (`left, top, right, bottom`)?
pub fn reaches(h: isize, monitor: isize, (l, t, r, b): (i32, i32, i32, i32)) -> bool {
    unsafe {
        let w = hwnd(h);
        // A maximised window hangs a little over the edges, into the next monitor.
        if IsZoomed(w).as_bool() && MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST).0 as isize != monitor {
            return false;
        }
        let mut q = RECT::default();
        // Without the invisible edges that are there to be grabbed.
        if DwmGetWindowAttribute(w, DWMWA_EXTENDED_FRAME_BOUNDS, &mut q as *mut _ as _, size_of::<RECT>() as u32).is_err() && GetWindowRect(w, &mut q).is_err() {
            return false;
        }
        q.left < r && q.right > l && q.top < b && q.bottom > t
    }
}
/// Windows itself says a full-screen game is running.
pub fn game_running() -> bool {
    unsafe { SHQueryUserNotificationState().is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN) }
}
/// Windows keeps a list of the games it has seen, for its Game Bar and Game Mode. It knows those that come from no shop
/// and those that fill the screen with an ordinary window. `exe` is a full path in small letters.
pub fn listed_game(exe: &str) -> bool {
    const LIST: &str = r"System\GameConfigStore\Children";
    /// A game started for the first time may join the list a moment later, so a no is asked about again.
    const AGAIN: Duration = Duration::from_secs(5);
    thread_local!(static LAST: RefCell<(String, bool, Option<Instant>)> = const { RefCell::new((String::new(), false, None)) });
    if exe.is_empty() {
        return false;
    }
    LAST.with_borrow_mut(|last| {
        if last.0 != exe || !last.1 && last.2.is_none_or(|t| t.elapsed() > AGAIN) {
            let yes = reg_keys(HKEY_CURRENT_USER, LIST).iter().any(|k| reg_text(HKEY_CURRENT_USER, &format!("{LIST}\\{k}"), "MatchedExeFullPath").is_some_and(|p| p.to_lowercase() == exe));
            *last = (exe.into(), yes, Some(Instant::now()));
        }
        last.1
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    /// Something appeared, disappeared, moved between desktops, was dropped somewhere or minimised.
    List,
    /// Another process took the foreground.
    Foreground,
    /// The window in front moved or changed size; only with `FOLLOW`.
    Moved,
    /// A taskbar window of Explorer was shown.
    Taskbar,
    /// Explorer shows a window with a folder, which nobody can see yet; only with `CATCH`.
    Folder(isize),
    /// A program asks for a file, and nobody can see the dialog yet; only with `ASKED`.
    Asked(isize),
}

/// Report `Change::Moved` as well.
pub static FOLLOW: AtomicBool = AtomicBool::new(false);
/// Keep new windows of Explorer out of sight and report `Change::Folder`.
pub static CATCH: AtomicBool = AtomicBool::new(false);
/// Keep dialogs that ask for files out of sight and report `Change::Asked`.
pub static ASKED: AtomicBool = AtomicBool::new(false);
/// While a window is dragged it moves with every step of the mouse; this often is enough.
const MOVES: Duration = Duration::from_millis(50);

thread_local! {
    static POST: RefCell<Option<Post<Change>>> = const { RefCell::new(None) };
    static FOLLOWED: RefCell<Option<crate::util::WinEventGuard>> = const { RefCell::new(None) };
    static MOVED: Cell<Option<Instant>> = const { Cell::new(None) };
    static SHOWN: Cell<Option<Instant>> = const { Cell::new(None) };
}

static FOLLOW_ATTACHED: AtomicBool = AtomicBool::new(false);
static WATCH_THREAD: AtomicU32 = AtomicU32::new(0);
static WATCH_GUARD: std::sync::Mutex<Option<crate::util::WatchGuard>> = std::sync::Mutex::new(None);

fn sync_follow_hint() {
    if FOLLOW.load(Relaxed) != FOLLOW_ATTACHED.load(Relaxed) {
        let t = WATCH_THREAD.load(Relaxed);
        if t != 0 {
            unsafe {
                let _ = PostThreadMessageW(t, WM_APP, WPARAM(0), LPARAM(0));
            }
        }
    }
}

/// Watch for what the shell hook does not report and return an RAII guard that stops and joins on drop.
pub fn watch_guarded(post: Post<Change>) -> crate::util::WatchGuard {
    unsafe extern "system" fn hook(_: HWINEVENTHOOK, ev: u32, h: HWND, obj: i32, child: i32, _: u32, _: u32) {
        if obj != OBJID_WINDOW.0 || child != 0 || h.is_invalid() {
            return;
        }
        let what = match ev {
            EVENT_SYSTEM_FOREGROUND => {
                follow(h);
                Change::Foreground
            }
            // Windows 11's Start menu is a pre-launched cloaked XAML window that uncloaks right as it opens.
            EVENT_OBJECT_UNCLOAKED if is_start(id(h)) => Change::Foreground,
            // It may be on another screen now, which changes the list.
            EVENT_SYSTEM_MOVESIZEEND => {
                if FOLLOW.load(Relaxed) != FOLLOW_ATTACHED.load(Relaxed) {
                    follow(unsafe { GetForegroundWindow() });
                }
                Change::List
            }
            EVENT_OBJECT_LOCATIONCHANGE => {
                let now = Instant::now();
                if unsafe { GetAncestor(h, GA_ROOT) } != h || MOVED.get().is_some_and(|t| now - t < MOVES) {
                    return;
                }
                MOVED.set(Some(now));
                Change::Moved
            }
            EVENT_OBJECT_SHOW => {
                if FOLLOW.load(Relaxed) != FOLLOW_ATTACHED.load(Relaxed) {
                    follow(unsafe { GetForegroundWindow() });
                }
                let name = class(h);
                if name == "CabinetWClass" && CATCH.load(Relaxed) && crate::foldered::hold(id(h)) {
                    POST.with_borrow(|p| p.as_ref().inspect(|p| p(Change::Folder(id(h)))).is_some());
                    return;
                }
                if name == "#32770" && ASKED.load(Relaxed) && crate::asking::is_one(id(h)) && crate::asking::hold(id(h)) {
                    POST.with_borrow(|p| p.as_ref().inspect(|p| p(Change::Asked(id(h)))).is_some());
                    return;
                }
                if !matches!(name.as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
                    return;
                }
                // Explorer may show it as often as we hide it. Whoever hears of it looks again a little later.
                let now = Instant::now();
                if SHOWN.get().is_some_and(|t| now - t < MOVES) {
                    return;
                }
                SHOWN.set(Some(now));
                Change::Taskbar
            }
            _ => Change::List,
        };
        POST.with_borrow(|p| {
            if let Some(p) = p {
                p(what)
            }
        });
    }
    /// Places are reported for everything that moves, the pointer included, so listen to one thread only.
    fn follow(h: HWND) {
        unsafe {
            FOLLOWED.set(None);
            let on = FOLLOW.load(Relaxed);
            FOLLOW_ATTACHED.store(on, Relaxed);
            if on {
                let thread = GetWindowThreadProcessId(h, None);
                if thread != 0 {
                    let e = EVENT_OBJECT_LOCATIONCHANGE;
                    FOLLOWED.set(crate::util::WinEventGuard::install(e, e, Some(hook), 0, thread, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS));
                }
            }
        }
    }
    let (tid_tx, tid_rx) = std::sync::mpsc::channel::<u32>();
    let stopped = std::sync::Arc::new(AtomicBool::new(false));
    let stopped_w = stopped.clone();
    let Ok(handle) = std::thread::Builder::new().name("windows".into()).stack_size(512 * 1024).spawn(move || unsafe {
        let _com = crate::util::CoInitGuard::mta();
        let mut m = MSG::default();
        // Force Win32 message-queue creation before publishing `tid` so rapid `PostThreadMessageW(WM_QUIT)` never fails.
        let _ = PeekMessageW(&mut m, None, 0, 0, PM_NOREMOVE);
        let tid = GetCurrentThreadId();
        let _ = tid_tx.send(tid);
        if stopped_w.load(Relaxed) {
            return;
        }
        POST.set(Some(post));
        WATCH_THREAD.store(tid, Relaxed);
        let mut hooks = Vec::new();
        for (a, b) in [
            (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND),
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW),
        ] {
            if let Some(hk) = crate::util::WinEventGuard::install(a, b, Some(hook), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) {
                hooks.push(hk);
            }
        }
        follow(GetForegroundWindow());
        while !stopped_w.load(Relaxed) && GetMessageW(&mut m, None, 0, 0).0 > 0 {
            if m.message == WM_APP {
                follow(GetForegroundWindow());
            } else {
                DispatchMessageW(&m);
            }
        }
        drop(hooks);
        FOLLOWED.set(None);
        FOLLOW_ATTACHED.store(false, Relaxed);
        WATCH_THREAD.store(0, Relaxed);
        POST.set(None);
    }) else {
        return crate::util::WatchGuard::empty();
    };
    let tid = tid_rx.recv().unwrap_or(0);
    crate::util::WatchGuard::new(handle, move || {
        stopped.store(true, Relaxed);
        if tid != 0 {
            unsafe {
                let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
    })
}

/// Watch for what the shell hook does not report. Runs on its own thread; costs nothing while nothing happens.
pub fn watch(post: Post<Change>) {
    stop();
    let guard = watch_guarded(post);
    *WATCH_GUARD.lock().unwrap_or_else(|e| e.into_inner()) = Some(guard);
}

/// Stop the window watcher installed by `watch` and join its thread.
pub fn stop() {
    if let Some(g) = WATCH_GUARD.lock().unwrap_or_else(|e| e.into_inner()).take() {
        g.stop();
    }
}

/// A readable name for a program without one: its file description, else the file name.
pub fn describe(exe: &str) -> String {
    use windows::Win32::Storage::FileSystem::*;
    let read = || unsafe {
        let p = HSTRING::from(exe);
        let n = GetFileVersionInfoSizeW(&p, None);
        if n == 0 {
            return None;
        }
        let mut b = vec![0u8; n as usize];
        GetFileVersionInfoW(&p, None, n, b.as_mut_ptr() as _).ok()?;
        let (mut q, mut len) = (std::ptr::null_mut(), 0u32);
        if !VerQueryValueW(b.as_ptr() as _, w!(r"\VarFileInfo\Translation"), &mut q, &mut len).as_bool() || len < 4 {
            return None;
        }
        let t = std::slice::from_raw_parts(q as *const u16, 2);
        let key = HSTRING::from(format!(r"\StringFileInfo\{:04x}{:04x}\FileDescription", t[0], t[1]));
        if !VerQueryValueW(b.as_ptr() as _, &key, &mut q, &mut len).as_bool() || len < 2 {
            return None;
        }
        let s = text(std::slice::from_raw_parts(q as *const u16, len as usize));
        (!s.trim().is_empty()).then(|| s.trim().to_string())
    };
    read().unwrap_or_else(|| file_stem(exe))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_windows_never_saw_as_a_game_is_not_listed() {
        assert!(!listed_game(""));
        assert!(!listed_game(r"c:\windows\explorer.exe"));
    }
    #[test]
    #[ignore = "needs a computer that has played something"]
    fn games_windows_has_seen_are_listed() {
        let list = r"System\GameConfigStore\Children";
        let all: Vec<_> = reg_keys(HKEY_CURRENT_USER, list).iter().filter_map(|k| reg_text(HKEY_CURRENT_USER, &format!("{list}\\{k}"), "MatchedExeFullPath")).collect();
        assert!(!all.is_empty());
        for p in all {
            assert!(listed_game(&p.to_lowercase()), "{p}");
        }
    }
    #[test]
    fn the_start_menu_of_windows() {
        assert!(start_menu(r"C:\Windows\SystemApps\Microsoft.Windows.StartMenuExperienceHost_cw5n1h2txyewy\StartMenuExperienceHost.exe"));
        assert!(!start_menu(r"C:\Windows\SystemApps\ShellExperienceHost_cw5n1h2txyewy\ShellExperienceHost.exe"), "that is the calendar and more");
    }
    #[test]
    fn borderless_maximised_windows_are_not_full_screen() {
        let screen = RECT { left: 0, top: 0, right: 2560, bottom: 1600 };
        let over = RECT { left: -7, top: -7, right: 2567, bottom: 1607 };
        assert!(is_fullscreen_window("Chrome_WidgetWin_1", WS_POPUP, false, screen, screen));
        assert!(is_fullscreen_window("UnityWndClass", WINDOW_STYLE(0), false, screen, screen));
        assert!(is_fullscreen_window("Chrome_WidgetWin_1", WS_MAXIMIZE | WS_SYSMENU, true, screen, screen), "a video in a browser that was maximised");
        assert!(!is_fullscreen_window("Chrome_WidgetWin_1", WS_CAPTION | WS_THICKFRAME | WS_MAXIMIZE, true, over, screen));
        assert!(!is_fullscreen_window("Chrome_WidgetWin_1", WS_POPUP | WS_THICKFRAME | WS_MAXIMIZE, true, screen, screen));
        assert!(!is_fullscreen_window("Chrome_WidgetWin_1", WS_THICKFRAME, false, screen, screen));
        assert!(!is_fullscreen_window("IslandWindow", WS_POPUP, false, screen, screen));
        assert!(!is_fullscreen_window("Windows.UI.Core.CoreWindow", WS_POPUP, false, screen, screen));
    }
    #[test]
    fn click_through_and_overlay_styles() {
        assert!(click_through(WS_EX_TRANSPARENT | WS_EX_LAYERED));
        assert!(click_through(WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_TOPMOST));
        assert!(!click_through(WS_EX_TRANSPARENT));
        assert!(!click_through(WS_EX_LAYERED));
        assert!(!click_through(WINDOW_EX_STYLE(0)));
        assert!(overlay_style(WS_EX_TRANSPARENT | WS_EX_LAYERED));
        assert!(overlay_style(WS_EX_NOACTIVATE));
        assert!(!overlay_style(WS_EX_TOOLWINDOW));
        assert!(!overlay_style(WS_EX_TOPMOST));
    }
    #[test]
    fn workspace_conversion_and_frame_host_detection() {
        let mon = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let work = RECT { left: 60, top: 48, right: 1920, bottom: 1080 };
        let ws = to_workspace(rect(160.0, 148.0, 800.0, 600.0), mon, work);
        assert_eq!((ws.left, ws.top, ws.right, ws.bottom), (100, 100, 900, 700));
        assert!(is_frame_host(r"C:\Windows\System32\ApplicationFrameHost.exe"));
        assert!(is_frame_host(r"C:\Windows\System32\applicationframehost.exe"));
        assert!(!is_frame_host(r"C:\Windows\System32\notepad.exe"));
    }
    #[test]
    fn prune_owners_preserves_cloaked_windows_until_destroyed_or_reused() {
        let mut owners = HashMap::new();
        owners.insert(101, Owner { aumid: "app1".into(), exe: "a.exe".into(), pid: 10, frame_pid: 10 });
        owners.insert(102, Owner { aumid: "app2".into(), exe: "b.exe".into(), pid: 20, frame_pid: 20 });
        owners.insert(103, Owner { aumid: "app3".into(), exe: "c.exe".into(), pid: 30, frame_pid: 30 });
        // 101 is cloaked on another desktop (still IsWindow & pid 10); 102 was destroyed; 103 was reused by pid 99.
        prune_owners(&mut owners, |h, o| match h {
            101 => o.frame_pid == 10,
            103 => o.frame_pid == 99,
            _ => false,
        });
        assert!(owners.contains_key(&101));
        assert!(!owners.contains_key(&102));
        assert!(!owners.contains_key(&103));
    }
    #[test]
    fn watch_guarded_stops_and_cleans_up_deterministically() {
        let g = watch_guarded(std::sync::Arc::new(|_| {}));
        g.stop();
        assert_eq!(WATCH_THREAD.load(Relaxed), 0);
    }

    #[test]
    fn virtual_desktop_guid_parser_roundtrips_binary_and_string_forms() {
        // {11223344-5566-7788-99AA-BBCCDDEEFF00} in Windows REG_BINARY little-endian layout
        let raw = [
            0x44, 0x33, 0x22, 0x11, // Data1 LE
            0x66, 0x55, // Data2 LE
            0x88, 0x77, // Data3 LE
            0x99, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF, 0x00, // Data4 BE
        ];
        let g = parse_guid_bytes(&raw).unwrap();
        let s = format_guid(&g);
        assert_eq!(s, "{11223344-5566-7788-99AA-BBCCDDEEFF00}");
        assert_eq!(parse_guid_str(&s), Some(g));
        assert_eq!(parse_guid_str("11223344-5566-7788-99aa-bbccddeeff00"), Some(g));
        assert_eq!(parse_guid_bytes(&raw[..15]), None);
        assert_eq!(parse_guid_str("not-a-guid"), None);

        let mut blob = Vec::new();
        blob.extend_from_slice(&raw);
        blob.extend_from_slice(&[1, 0, 0, 0, 2, 0, 3, 0, 4, 5, 6, 7, 8, 9, 10, 11]);
        blob.extend_from_slice(&[0xAA, 0xBB]); // trailing partial bytes ignored safely
        let list = parse_virtual_desktop_ids(&blob);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0], g);
        assert_eq!(format_guid(&list[1]), "{00000001-0002-0003-0405-060708090A0B}");
    }
}
