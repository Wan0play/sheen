//! Notification-area icons. Programs send them to whatever window is called `Shell_TrayWnd`;
//! this one stands in front of Explorer's, keeps a copy, and passes every message on asynchronously.
use crate::image::{self, Pixels};
use crate::util::{hwnd, id, text, Event as WinEvent, WatchGuard};
use crate::Post;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, Mutex};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{VirtualAllocEx, VirtualFreeEx, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_VM_OPERATION, PROCESS_VM_READ};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Controls::{TBBUTTON, TB_BUTTONCOUNT, TB_GETBUTTON};
use windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Icon {
    pub hwnd: isize,
    pub uid: u32,
    guid: u128,
    /// Window handles, list positions and tooltips can all change during a session.
    pub pin_key: String,
    pub tip: String,
    pub image: Option<std::sync::Arc<Pixels>>,
    pub hidden: bool,
    callback: u32,
    version: u32,
}

impl Icon {
    pub fn available(&self) -> bool {
        !self.hidden && !self.of_windows() && self.image.is_some()
    }

    /// Volume, network, battery and notifications, which Windows itself puts there.
    pub fn of_windows(&self) -> bool {
        (0x7820_AE73..=0x7820_AE76).contains(&(self.guid as u32))
    }

    fn matches(&self, guid: u128, hwnd: isize, uid: u32) -> bool {
        if guid != 0 {
            self.guid == guid
        } else {
            self.hwnd == hwnd && self.uid == uid
        }
    }
}

fn pin_key_for(hwnd_val: isize, uid: u32, guid: u128, by_guid: bool) -> String {
    if by_guid {
        return format!("guid:{guid:032x}");
    }
    if hwnd_val == 0 {
        return format!("uia:{uid}");
    }
    let h = hwnd(hwnd_val);
    if let Some(path) = crate::util::process_path(crate::wins::pid(h)) {
        return format!("app:{}:{}", crate::util::file_stem(&path).to_lowercase(), uid);
    }
    // A higher-integrity process may not allow a query for its executable.
    let mut name = [0u16; 256];
    let len = unsafe { GetClassNameW(h, &mut name) };
    format!("class:{}:{}", String::from_utf16_lossy(&name[..len.max(0) as usize]), uid)
}

fn pin_key(r: &Request, by_guid: bool) -> String {
    pin_key_for(r.hwnd, r.uid, r.guid, by_guid)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Icons(Vec<Icon>),
    /// An old-style balloon: icon owner, title, text.
    Balloon {
        hwnd: isize,
        title: String,
        body: String,
    },
}

/// One request to add, change or remove an icon, as it travels between processes.
#[derive(Debug, PartialEq)]
struct Request {
    what: u32,
    hwnd: isize,
    uid: u32,
    flags: u32,
    callback: u32,
    hicon: isize,
    tip: String,
    state: u32,
    mask: u32,
    info: String,
    version: u32,
    title: String,
    guid: u128,
}
fn parse(b: &[u8]) -> Option<Request> {
    let u = |at: usize| b.get(at..at + 4).map(|x| u32::from_le_bytes(x.try_into().unwrap()));
    let s = |at: usize, n: usize| b.get(at..at + n * 2).map(|x| text(&x.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect::<Vec<_>>())).unwrap_or_default();
    if u(0)? != 0x3475_3423 {
        return None;
    }
    const N: usize = 8;
    Some(Request {
        what: u(4)?,
        // Handles travel as 32 bits and are sign-extended.
        hwnd: u(N + 4)? as i32 as isize,
        uid: u(N + 8)?,
        flags: u(N + 12)?,
        callback: u(N + 16)?,
        hicon: u(N + 20)? as i32 as isize,
        tip: s(N + 24, 128),
        state: u(N + 280).unwrap_or(0),
        mask: u(N + 284).unwrap_or(0),
        info: s(N + 288, 256),
        version: u(N + 800).unwrap_or(0),
        title: s(N + 804, 64),
        guid: b.get(N + 936..N + 952).map_or(0, |x| u128::from_le_bytes(x.try_into().unwrap())),
    })
}

const ADD: u32 = 0;
const MODIFY: u32 = 1;
const DELETE: u32 = 2;
const SETVERSION: u32 = 4;

/// Apply a request. Returns whether the list changed, or `None` if there was no such icon.
fn apply(list: &mut Vec<Icon>, r: &Request, image: impl Fn(isize) -> Option<Pixels>, removed: impl FnOnce(Icon)) -> Option<bool> {
    let by_guid = r.flags & NIF_GUID.0 != 0 && r.guid != 0;
    let guid = if by_guid { r.guid } else { 0 };
    let at = list.iter().position(|i| i.matches(guid, r.hwnd, r.uid));
    match r.what {
        DELETE => at.map(|i| {
            removed(list.remove(i));
            true
        }),
        SETVERSION => at.map(|i| {
            list[i].version = r.version;
            false
        }),
        ADD | MODIFY => {
            if r.what == MODIFY && at.is_none() {
                return None;
            }
            let i = at.unwrap_or_else(|| {
                list.push(Icon { hwnd: r.hwnd, uid: r.uid, guid, pin_key: pin_key(r, by_guid), ..Default::default() });
                list.len() - 1
            });
            let before = list[i].clone();
            let o = &mut list[i];
            // A program that names its icon by GUID may leave its window out of later requests.
            // Keep the one we know, or the icon is taken for dead and removed.
            if r.hwnd != 0 {
                (o.hwnd, o.uid) = (r.hwnd, r.uid);
            }
            if r.flags & NIF_MESSAGE.0 != 0 {
                o.callback = r.callback;
            }
            if r.flags & NIF_TIP.0 != 0 {
                o.tip = r.tip.clone();
            }
            if r.flags & NIF_ICON.0 != 0 {
                if let Some(p) = image(r.hicon) {
                    if o.image.as_deref() != Some(&p) {
                        o.image = Some(p.into());
                    }
                }
            }
            if r.flags & NIF_STATE.0 != 0 && r.mask & NIS_HIDDEN.0 != 0 {
                o.hidden = r.state & NIS_HIDDEN.0 != 0;
            }
            Some(before != list[i] || at.is_none())
        }
        _ => Some(false),
    }
}

fn merge_hydrated(list: &mut Vec<Icon>, discovered: Vec<Icon>) -> bool {
    let mut changed = false;
    for icon in discovered {
        let already = list.iter().any(|existing| (icon.hwnd != 0 && existing.hwnd == icon.hwnd && existing.uid == icon.uid) || (!icon.tip.is_empty() && existing.tip.eq_ignore_ascii_case(&icon.tip)));
        if !already {
            list.push(icon);
            changed = true;
        }
    }
    changed
}

/// On TaskbarCreated some programs (e.g. Proton VPN) delete their icon before adding it
/// again. The delete can come to us and the add go to Explorer's new window.
#[derive(Default)]
struct Restart {
    bar: isize,
    wait: u8,
    removed: Vec<Removed>,
}
struct Removed {
    guid: u128,
    hwnd: isize,
    uid: u32,
    pid: u32,
}
impl Restart {
    fn remember(&mut self, i: &Icon, owner: impl Fn(isize) -> u32) {
        // A delete can precede the first tick of a restart. Ignore ordinary deletes
        // while the taskbar from the last tick is still alive.
        if !i.available() || (self.wait == 0 && owner(self.bar) != 0) {
            return;
        }
        let pid = owner(i.hwnd);
        if pid != 0 && pid != std::process::id() {
            self.removed.push(Removed { guid: i.guid, hwnd: i.hwnd, uid: i.uid, pid });
        }
    }

    /// Once the new taskbar has settled, ask only owners whose icons never came back.
    fn tick(&mut self, bar: isize, in_front: bool, icons: &[Icon], pid: impl Fn(isize) -> u32) -> Vec<isize> {
        if bar != self.bar {
            self.bar = bar;
            self.wait = 2;
            return vec![];
        }
        if self.wait == 0 {
            self.removed.clear();
            return vec![];
        }
        self.wait -= 1;
        if self.wait > 0 {
            return vec![];
        }
        let mut ask = vec![];
        for r in self.removed.drain(..) {
            if bar == 0 || !in_front || icons.iter().any(|i| i.matches(r.guid, r.hwnd, r.uid)) {
                continue;
            }
            if !ask.contains(&r.hwnd) && pid(r.hwnd) == r.pid {
                ask.push(r.hwnd);
            }
        }
        ask
    }
}

enum ForwardMsg {
    CopyData { wparam: usize, dw_data: usize, bytes: Vec<u8> },
    User { msg: u32, wparam: usize, lparam: isize },
}

struct Host {
    icons: Vec<Icon>,
    post: Post<Event>,
    restart: Restart,
    forward: Option<SyncSender<ForwardMsg>>,
    hydrated: Arc<Mutex<Vec<Icon>>>,
}
thread_local!(static HOST: RefCell<Option<Host>> = const { RefCell::new(None) });
static WINDOW: AtomicIsize = AtomicIsize::new(0);
static TRAY_GUARD: Mutex<Option<WatchGuard>> = Mutex::new(None);

fn explorer() -> Option<HWND> {
    crate::taskbar::explorer_bars().into_iter().next()
}

fn forward_sync_result(m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let Some(h) = explorer() else { return LRESULT(0) };
    let mut out = 0usize;
    unsafe {
        if SendMessageTimeoutW(h, m, w, l, SMTO_ABORTIFHUNG | SMTO_NOTIMEOUTIFNOTHUNG, 1500, Some(&mut out)).0 != 0 {
            LRESULT(out as isize)
        } else {
            LRESULT(0)
        }
    }
}

fn forward_sync(m: u32, w: WPARAM, l: LPARAM) {
    let _ = forward_sync_result(m, w, l);
}

/// Non-tray `WM_COPYDATA` messages (`dwData == 0` for `SHAppBarMessage`, `dwData == 3` for
/// `Shell_NotifyIconGetRect`, etc.) carry caller-owned `SHAllocShared` handles that are freed as
/// soon as `WM_COPYDATA` returns and require Explorer's synchronous `LRESULT`.
fn needs_sync_copydata(dw_data: usize) -> bool {
    dw_data != 1
}

fn can_forward_user(m: u32, w: usize, l: isize, is_win: impl Fn(isize) -> bool) -> bool {
    (WM_USER..WM_APP).contains(&m) && (w < 0x10000 || is_win(w as isize)) && (l.unsigned_abs() < 0x10000 || is_win(l))
}

/// Programs look on the first taskbar for the window that keeps the list of tasks. Without it `ITaskbarList` refuses to
/// work at all, which some programs do not survive. Explorer still has one, and a new one whenever it starts again.
unsafe fn lend_tasks(h: HWND) -> isize {
    const NAME: PCWSTR = w!("TaskbandHWND");
    unsafe {
        let bar = explorer();
        let real = bar.map(|e| GetPropW(e, NAME)).unwrap_or_default();
        if real != GetPropW(h, NAME) {
            let _ = if real.is_invalid() { RemovePropW(h, NAME).map(|_| ()) } else { SetPropW(h, NAME, Some(real)) };
        }
        bar.map_or(0, id)
    }
}

const RAISE: usize = 1;
const WM_APP_HYDRATE: u32 = WM_APP + 1;

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_COPYDATA => {
                if l.0 == 0 {
                    return LRESULT(0);
                }
                let c = &*(l.0 as *const COPYDATASTRUCT);
                // AppBar (`dwData == 0`) and icon-rect (`dwData == 3`) calls pass `SHAllocShared`
                // handles freed on return and expect Explorer's actual `LRESULT`: forward synchronously.
                if needs_sync_copydata(c.dwData) {
                    return forward_sync_result(m, w, l);
                }
                let len = (c.cbData as usize).min(64 * 1024);
                let bytes = if !c.lpData.is_null() && len > 0 { std::slice::from_raw_parts(c.lpData as *const u8, len).to_vec() } else { Vec::new() };
                HOST.with_borrow(|host| {
                    if let Some(tx) = host.as_ref().and_then(|h| h.forward.as_ref()) {
                        let _ = tx.try_send(ForwardMsg::CopyData { wparam: w.0, dw_data: c.dwData, bytes: bytes.clone() });
                    }
                });
                if c.lpData.is_null() {
                    return LRESULT(1);
                }
                let Some(r) = parse(&bytes) else { return LRESULT(1) };
                let mut ok = LRESULT(1);
                let mut events = vec![];
                HOST.with_borrow_mut(|host| {
                    let Some(host) = host else { return };
                    match apply(&mut host.icons, &r, |i| image::from_hicon(HICON(i as _)), |i| host.restart.remember(&i, window_pid)) {
                        Some(changed) => {
                            if changed {
                                events.push((host.post.clone(), Event::Icons(host.icons.clone())));
                            }
                        }
                        None => ok = LRESULT(0),
                    }
                    if r.what <= MODIFY && r.flags & NIF_INFO.0 != 0 && !r.info.is_empty() {
                        events.push((host.post.clone(), Event::Balloon { hwnd: r.hwnd, title: r.title.clone(), body: r.info.clone() }));
                    }
                });
                for (p, e) in events {
                    p(e);
                }
                ok
            }
            WM_APP_HYDRATE => {
                let event = HOST.with_borrow_mut(|host| {
                    let host = host.as_mut()?;
                    let discovered: Vec<Icon> = std::mem::take(&mut *host.hydrated.lock().unwrap_or_else(|e| e.into_inner()));
                    merge_hydrated(&mut host.icons, discovered).then(|| (host.post.clone(), Event::Icons(host.icons.clone())))
                });
                if let Some((p, e)) = event {
                    p(e);
                }
                LRESULT(0)
            }
            WM_TIMER => {
                let bar = lend_tasks(h);
                // Explorer raises its own window now and then; whoever is in front gets the icons.
                let mut first = FindWindowW(w!("Shell_TrayWnd"), None).ok();
                if first.is_some_and(|f| f != h) {
                    let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                    first = FindWindowW(w!("Shell_TrayWnd"), None).ok();
                }
                let mut ask = vec![];
                let dead = HOST.with_borrow_mut(|host| {
                    let host = host.as_mut()?;
                    let n = host.icons.len();
                    host.icons.retain(|i| i.hwnd == 0 || IsWindow(Some(hwnd(i.hwnd))).as_bool());
                    ask = host.restart.tick(bar, first == Some(h), &host.icons, window_pid);
                    (n != host.icons.len()).then(|| (host.post.clone(), host.icons.clone()))
                });
                if let Some((p, i)) = dead {
                    p(Event::Icons(i));
                }
                for owner in ask {
                    let _ = PostMessageW(Some(hwnd(owner)), RegisterWindowMessageW(w!("TaskbarCreated")), WPARAM(0), LPARAM(0));
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                let _ = DestroyWindow(h);
                LRESULT(0)
            }
            WM_DESTROY => {
                let _ = RemovePropW(h, w!("TaskbandHWND"));
                PostQuitMessage(0);
                LRESULT(0)
            }
            // Forward safe scalar/HWND taskbar messages in WM_USER..WM_APP asynchronously off the tray thread.
            _ if can_forward_user(m, w.0, l.0, |x| IsWindow(Some(hwnd(x))).as_bool()) => {
                HOST.with_borrow(|host| {
                    if let Some(tx) = host.as_ref().and_then(|h| h.forward.as_ref()) {
                        let _ = tx.try_send(ForwardMsg::User { msg: m, wparam: w.0, lparam: l.0 });
                    }
                });
                LRESULT(0)
            }
            _ => DefWindowProcW(h, m, w, l),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct TrayData {
    hwnd: usize,
    uid: u32,
    callback: u32,
    reserved: [u32; 2],
    hicon: usize,
}

fn is_system_tray_name(tip: &str) -> bool {
    let low = tip.trim().to_lowercase();
    low.is_empty()
        || matches!(low.as_str(), "show hidden icons" | "notification center" | "action center" | "system clock" | "network" | "volume" | "speakers" | "battery")
        || low.contains("show hidden icons")
}

fn icon_from_window(h: HWND) -> Option<Pixels> {
    unsafe {
        let mut hicon = SendMessageTimeoutW(h, WM_GETICON, WPARAM(ICON_SMALL as usize), LPARAM(0), SMTO_ABORTIFHUNG, 200, None);
        if hicon.0 == 0 {
            hicon = SendMessageTimeoutW(h, WM_GETICON, WPARAM(ICON_SMALL2 as usize), LPARAM(0), SMTO_ABORTIFHUNG, 200, None);
        }
        let raw = if hicon.0 != 0 { hicon.0 as isize } else { GetClassLongPtrW(h, GCLP_HICONSM) as isize };
        (raw != 0).then(|| image::from_hicon(HICON(raw as _))).flatten()
    }
}

fn read_toolbar_buttons(tb: HWND, out: &mut Vec<Icon>, seen_tips: &mut Vec<String>) {
    unsafe {
        let count = SendMessageTimeoutW(tb, TB_BUTTONCOUNT, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 300, None);
        if count.0 <= 0 {
            return;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(tb, Some(&mut pid));
        if pid == 0 {
            return;
        }
        let Ok(proc_h) = OpenProcess(PROCESS_VM_READ | PROCESS_VM_OPERATION, false, pid) else { return };
        let remote = VirtualAllocEx(proc_h, None, size_of::<TBBUTTON>(), MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
        if !remote.is_null() {
            let n = (count.0 as usize).min(128);
            for i in 0..n {
                let mut res = 0usize;
                let ok = SendMessageTimeoutW(tb, TB_GETBUTTON, WPARAM(i), LPARAM(remote as isize), SMTO_ABORTIFHUNG, 300, Some(&mut res));
                if ok.0 == 0 || res == 0 {
                    continue;
                }
                let mut btn = TBBUTTON::default();
                let mut read_n = 0usize;
                if ReadProcessMemory(proc_h, remote, &mut btn as *mut _ as _, size_of::<TBBUTTON>(), Some(&mut read_n)).is_err() || btn.dwData == 0 {
                    continue;
                }
                let mut td = TrayData { hwnd: 0, uid: 0, callback: 0, reserved: [0; 2], hicon: 0 };
                if ReadProcessMemory(proc_h, btn.dwData as *const _, &mut td as *mut _ as _, size_of::<TrayData>(), Some(&mut read_n)).is_err() {
                    continue;
                }
                let owner_hwnd = td.hwnd as isize;
                if owner_hwnd == 0 || !IsWindow(Some(hwnd(owner_hwnd))).as_bool() {
                    continue;
                }
                let tip = if btn.iString > 0xFFFF {
                    let mut buf = [0u16; 128];
                    let _ = ReadProcessMemory(proc_h, btn.iString as *const _, buf.as_mut_ptr() as _, size_of_val(&buf), Some(&mut read_n));
                    text(&buf)
                } else {
                    String::new()
                };
                if !tip.is_empty() {
                    seen_tips.push(tip.to_lowercase());
                }
                let img = (td.hicon != 0).then(|| image::from_hicon(HICON(td.hicon as _))).flatten().or_else(|| icon_from_window(hwnd(owner_hwnd)));
                if img.is_none() {
                    continue;
                }
                out.push(Icon {
                    hwnd: owner_hwnd,
                    uid: td.uid,
                    guid: 0,
                    pin_key: pin_key_for(owner_hwnd, td.uid, 0, false),
                    tip,
                    image: img.map(Arc::new),
                    hidden: (btn.fsState & windows::Win32::UI::Controls::TBSTATE_HIDDEN as u8) != 0,
                    callback: td.callback,
                    version: 0,
                });
            }
            let _ = VirtualFreeEx(proc_h, remote, 0, MEM_RELEASE);
        }
        let _ = CloseHandle(proc_h);
    }
}

fn hydrate_existing() -> Vec<Icon> {
    let mut out = Vec::new();
    let mut seen_tips = Vec::new();
    unsafe {
        for bar in crate::taskbar::explorer_bars() {
            if let Ok(notify) = FindWindowExW(Some(bar), None, w!("TrayNotifyWnd"), None) {
                if let Ok(pager) = FindWindowExW(Some(notify), None, w!("SysPager"), None) {
                    if let Ok(tb) = FindWindowExW(Some(pager), None, w!("ToolbarWindow32"), None) {
                        read_toolbar_buttons(tb, &mut out, &mut seen_tips);
                    }
                }
                if let Ok(tb) = FindWindowExW(Some(notify), None, w!("ToolbarWindow32"), None) {
                    read_toolbar_buttons(tb, &mut out, &mut seen_tips);
                }
            }
        }
        if let Ok(overflow) = FindWindowW(w!("NotifyIconOverflowWindow"), None) {
            if let Ok(tb) = FindWindowExW(Some(overflow), None, w!("ToolbarWindow32"), None) {
                read_toolbar_buttons(tb, &mut out, &mut seen_tips);
            }
        }

        // UIA + MSAA hydration fallback for Win11 XAML tray or icons without ToolbarWindow32 access.
        let mut roots = crate::taskbar::explorer_bars();
        if let Ok(overflow) = FindWindowW(w!("NotifyIconOverflowWindow"), None) {
            roots.push(overflow);
        }
        let before_uia = out.len();
        if let Ok(uia) = CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER) {
            if let Ok(cond) = uia.CreatePropertyCondition(UIA_ControlTypePropertyId, &windows::Win32::System::Variant::VARIANT::from(UIA_ButtonControlTypeId.0)) {
                for &root in &roots {
                    let Ok(el) = uia.ElementFromHandle(root) else { continue };
                    let Ok(buttons) = el.FindAll(TreeScope_Descendants, &cond) else { continue };
                    let len = buttons.Length().unwrap_or(0).min(128);
                    for i in 0..len {
                        let Ok(btn) = buttons.GetElement(i) else { continue };
                        let tip = btn.CurrentName().map(|s| s.to_string()).unwrap_or_default();
                        if is_system_tray_name(&tip) || seen_tips.iter().any(|t| t == &tip.to_lowercase()) {
                            continue;
                        }
                        if let Ok(native) = btn.CurrentNativeWindowHandle() {
                            let h_raw = native.0 as isize;
                            if h_raw != 0 && !roots.iter().any(|r| id(*r) == h_raw) && IsWindow(Some(hwnd(h_raw))).as_bool() {
                                if let Some(img) = icon_from_window(hwnd(h_raw)) {
                                    seen_tips.push(tip.to_lowercase());
                                    out.push(Icon { hwnd: h_raw, uid: 0, guid: 0, pin_key: pin_key_for(h_raw, 0, 0, false), tip, image: Some(Arc::new(img)), hidden: false, callback: 0, version: 0 });
                                }
                            }
                        }
                    }
                }
            }
        }
        if out.len() == before_uia {
            // MSAA fallback when CUIAutomation is unavailable or returned no third-party buttons.
            for &root in &roots {
                let mut acc: Option<IAccessible> = None;
                if AccessibleObjectFromWindow(root, OBJID_CLIENT.0 as u32, &IAccessible::IID, &mut acc as *mut _ as _).is_ok() {
                    if let Some(acc) = acc {
                        hydrate_msaa_acc(&acc, 0, &roots, &mut seen_tips, &mut out);
                    }
                }
            }
        }
    }
    out
}

unsafe fn hydrate_msaa_acc(acc: &IAccessible, depth: u8, roots: &[HWND], seen_tips: &mut Vec<String>, out: &mut Vec<Icon>) {
    use windows::Win32::System::Com::IDispatch;
    use windows::Win32::System::Variant::VARIANT;
    if depth > 4 {
        return;
    }
    let count = unsafe { acc.accChildCount() }.unwrap_or(0).clamp(0, 64) as usize;
    if count == 0 {
        return;
    }
    let mut children = vec![VARIANT::default(); count];
    let mut got = 0i32;
    if unsafe { AccessibleChildren(acc, 0, &mut children, &mut got) }.is_err() {
        return;
    }
    for child in &children[..(got.max(0) as usize).min(children.len())] {
        if let Ok(disp) = IDispatch::try_from(child) {
            if let Ok(child_acc) = disp.cast::<IAccessible>() {
                let tip = unsafe { child_acc.get_accName(&VARIANT::from(0i32)) }.map(|b| b.to_string()).unwrap_or_default();
                let mut child_hwnd = HWND::default();
                let has_hwnd = unsafe { WindowFromAccessibleObject(&child_acc, Some(&mut child_hwnd)) }.is_ok() && !child_hwnd.is_invalid();
                let h_raw = id(child_hwnd);
                let mut pid = 0u32;
                if has_hwnd {
                    unsafe { GetWindowThreadProcessId(child_hwnd, Some(&mut pid)) };
                }
                if has_hwnd
                    && pid != 0
                    && !roots.iter().any(|r| id(*r) == h_raw)
                    && unsafe { IsWindow(Some(child_hwnd)).as_bool() }
                    && !is_system_tray_name(&tip)
                    && !seen_tips.iter().any(|t| t == &tip.to_lowercase())
                {
                    if let Some(img) = icon_from_window(child_hwnd) {
                        seen_tips.push(tip.to_lowercase());
                        out.push(Icon { hwnd: h_raw, uid: 0, guid: 0, pin_key: pin_key_for(h_raw, 0, 0, false), tip, image: Some(Arc::new(img)), hidden: false, callback: 0, version: 0 });
                        continue;
                    }
                }
                unsafe { hydrate_msaa_acc(&child_acc, depth + 1, roots, seen_tips, out) };
            }
        } else if let Ok(cid) = i32::try_from(child) {
            if cid > 0 {
                let tip = unsafe { acc.get_accName(&VARIANT::from(cid)) }.map(|b| b.to_string()).unwrap_or_default();
                let mut child_hwnd = HWND::default();
                if unsafe { WindowFromAccessibleObject(acc, Some(&mut child_hwnd)) }.is_ok() && !child_hwnd.is_invalid() {
                    let h_raw = id(child_hwnd);
                    if !roots.iter().any(|r| id(*r) == h_raw) && unsafe { IsWindow(Some(child_hwnd)).as_bool() } && !is_system_tray_name(&tip) && !seen_tips.iter().any(|t| t == &tip.to_lowercase()) {
                        if let Some(img) = icon_from_window(child_hwnd) {
                            seen_tips.push(tip.to_lowercase());
                            out.push(Icon {
                                hwnd: h_raw,
                                uid: cid as u32,
                                guid: 0,
                                pin_key: pin_key_for(h_raw, cid as u32, 0, false),
                                tip,
                                image: Some(Arc::new(img)),
                                hidden: false,
                                callback: 0,
                                version: 0,
                            });
                        }
                    }
                }
            }
        }
    }
}

/// Start collecting icons. Programs are asked to send theirs again, and pre-existing icons are hydrated.
pub fn start(post: Post<Event>) {
    stop();
    if WINDOW.load(Relaxed) != 0 {
        return;
    }
    let Ok(stop_evt) = WinEvent::new_manual(None) else { return };
    let stop_evt = Arc::new(stop_evt);
    let stopped = Arc::new(AtomicBool::new(false));
    let (fwd_tx, fwd_rx) = sync_channel::<ForwardMsg>(256);
    let fwd_stop = stop_evt.clone();
    let fwd_stopped = stopped.clone();
    let fwd_handle = std::thread::Builder::new().name("tray-fwd".into()).stack_size(256 * 1024).spawn(move || {
        while !fwd_stopped.load(Relaxed) {
            let Ok(msg) = fwd_rx.recv() else { break };
            if fwd_stopped.load(Relaxed) || fwd_stop.wait(0) {
                break;
            }
            match msg {
                ForwardMsg::CopyData { wparam, dw_data, bytes } => {
                    let mut cds = COPYDATASTRUCT { dwData: dw_data, cbData: bytes.len() as u32, lpData: if bytes.is_empty() { std::ptr::null_mut() } else { bytes.as_ptr() as *mut _ } };
                    forward_sync(WM_COPYDATA, WPARAM(wparam), LPARAM(&mut cds as *mut _ as isize));
                }
                ForwardMsg::User { msg, wparam, lparam } => {
                    forward_sync(msg, WPARAM(wparam), LPARAM(lparam));
                }
            }
        }
    });

    let hydrated_slot: Arc<Mutex<Vec<Icon>>> = Arc::new(Mutex::new(Vec::new()));
    let hydrated_w = hydrated_slot.clone();
    let hyd_stop = stop_evt.clone();

    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<isize>();
    let tray_stopped = stopped.clone();
    let Ok(handle) = std::thread::Builder::new().name("tray".into()).stack_size(512 * 1024).spawn(move || unsafe {
        let _com = crate::util::CoInitGuard::sta();
        let Ok(hi) = GetModuleHandleW(None) else {
            let _ = ready_tx.send(0);
            return;
        };
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: hi.into(), lpszClassName: w!("Shell_TrayWnd"), ..Default::default() };
        RegisterClassW(&wc);
        HOST.set(Some(Host { icons: vec![], post, restart: Restart::default(), forward: Some(fwd_tx), hydrated: hydrated_w }));
        let Ok(h) = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("Shell_TrayWnd"), None, WS_POPUP, 0, 0, 0, 0, None, None, Some(hi.into()), None) else {
            HOST.set(None);
            let _ = ready_tx.send(0);
            return;
        };
        // Programs look for the notification area inside.
        let _ = CreateWindowExW(Default::default(), w!("Static"), None, WS_CHILD, 0, 0, 0, 0, Some(h), None, Some(hi.into()), None);
        // Programs running as administrator are allowed to talk to us, and so are the ones below.
        let _ = ChangeWindowMessageFilterEx(h, WM_COPYDATA, MSGFLT_ALLOW, None);
        let bar = lend_tasks(h);
        HOST.with_borrow_mut(|host| {
            if let Some(host) = host {
                host.restart.bar = bar;
            }
        });
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        let h_raw = id(h);
        WINDOW.store(h_raw, Relaxed);
        let _ = ready_tx.send(h_raw);
        SetTimer(Some(h), RAISE, 2000, None);
        let _ = SendNotifyMessageW(HWND_BROADCAST, RegisterWindowMessageW(w!("TaskbarCreated")), WPARAM(0), LPARAM(0));

        // Hydrate pre-existing icons from apps that ignore `TaskbarCreated` after a short grace period.
        let hyd_slot = hydrated_slot;
        crate::util::thread("tray-hydrate", move || {
            if hyd_stop.wait(350) {
                return;
            }
            let found = hydrate_existing();
            if !found.is_empty() && !hyd_stop.wait(0) {
                *hyd_slot.lock().unwrap_or_else(|e| e.into_inner()) = found;
                let _ = PostMessageW(Some(hwnd(h_raw)), WM_APP_HYDRATE, WPARAM(0), LPARAM(0));
            }
        });

        let mut m = MSG::default();
        while !tray_stopped.load(Relaxed) && GetMessageW(&mut m, None, 0, 0).0 > 0 {
            DispatchMessageW(&m);
        }
        WINDOW.store(0, Relaxed);
        HOST.set(None);
        let _ = UnregisterClassW(w!("Shell_TrayWnd"), Some(hi.into()));
    }) else {
        let _ = stop_evt.set();
        if let Ok(fh) = fwd_handle {
            let _ = fh.join();
        }
        return;
    };

    let h_raw = ready_rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap_or(0);
    let guard = WatchGuard::new(handle, move || {
        stopped.store(true, Relaxed);
        let _ = stop_evt.set();
        let h = if h_raw != 0 { h_raw } else { WINDOW.load(Relaxed) };
        if h != 0 {
            unsafe {
                let _ = PostMessageW(Some(hwnd(h)), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        if let Ok(fh) = fwd_handle {
            let _ = fh.join();
        }
    });
    *TRAY_GUARD.lock().unwrap_or_else(|e| e.into_inner()) = Some(guard);
}

pub fn stop() {
    if let Some(g) = TRAY_GUARD.lock().unwrap_or_else(|e| e.into_inner()).take() {
        g.stop();
    } else {
        let h = WINDOW.load(Relaxed);
        if h != 0 {
            unsafe {
                let _ = PostMessageW(Some(hwnd(h)), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            for _ in 0..100 {
                if WINDOW.load(Relaxed) == 0 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Click {
    Left,
    /// The second click; the first was already sent.
    Double,
    Right,
    Middle,
}

fn pack_callback(i: &Icon, msg: u32, x: i32, y: i32) -> (usize, isize) {
    if i.version >= 4 {
        (((y as u16 as usize) << 16) | x as u16 as usize, (((i.uid as usize) << 16) | (msg as usize & 0xFFFF)) as isize)
    } else {
        (i.uid as usize, msg as isize)
    }
}

/// Tell the icon's owner it was clicked at a point on screen.
pub fn click(i: &Icon, c: Click, x: i32, y: i32) {
    unsafe {
        if i.callback == 0 || !IsWindow(Some(hwnd(i.hwnd))).as_bool() {
            return;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd(i.hwnd), Some(&mut pid));
        let _ = AllowSetForegroundWindow(pid);
        let send = |msg: u32| {
            let (w, l) = pack_callback(i, msg, x, y);
            let _ = SendNotifyMessageW(hwnd(i.hwnd), i.callback, WPARAM(w), LPARAM(l));
        };
        send(WM_MOUSEMOVE);
        match c {
            Click::Left => {
                send(WM_LBUTTONDOWN);
                send(WM_LBUTTONUP);
                if i.version >= 3 {
                    send(NIN_SELECT);
                }
            }
            Click::Double => {
                send(WM_LBUTTONDBLCLK);
                send(WM_LBUTTONUP);
            }
            Click::Right => {
                send(WM_RBUTTONDOWN);
                send(WM_RBUTTONUP);
                if i.version >= 3 {
                    send(WM_CONTEXTMENU);
                }
            }
            Click::Middle => {
                send(WM_MBUTTONDOWN);
                send(WM_MBUTTONUP);
            }
        }
    }
}
fn window_pid(w: isize) -> u32 {
    crate::wins::pid(hwnd(w))
}
pub fn owner_pid(i: &Icon) -> u32 {
    window_pid(i.hwnd)
}
pub fn double_click_time() -> std::time::Duration {
    std::time::Duration::from_millis(unsafe { GetDoubleClickTime() } as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn wire(what: u32, uid: u32, flags: u32, tip: &str) -> Vec<u8> {
        let mut b = vec![0u8; 8 + 956];
        let mut put = |at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        put(0, 0x3475_3423);
        put(4, what);
        put(8 + 4, 0xFFFF_FF00);
        put(8 + 8, uid);
        put(8 + 12, flags);
        put(8 + 16, 1234);
        for (i, u) in tip.encode_utf16().enumerate() {
            b[8 + 24 + i * 2..][..2].copy_from_slice(&u.to_le_bytes());
        }
        b
    }
    #[test]
    fn life_of_an_icon() {
        let mut l = vec![];
        let go = |l: &mut Vec<Icon>, b: Vec<u8>| apply(l, &parse(&b).unwrap(), |_| None, drop);
        assert_eq!(go(&mut l, wire(MODIFY, 7, 5, "x")), None, "changing an unknown icon fails");
        assert_eq!(go(&mut l, wire(ADD, 7, 5, "Zażółć")), Some(true));
        assert_eq!((l[0].tip.as_str(), l[0].hwnd, l[0].callback), ("Zażółć", -256, 1234));
        assert_eq!(go(&mut l, wire(MODIFY, 7, 4, "Zażółć")), Some(false), "same tip, nothing to redraw");
        assert_eq!(go(&mut l, wire(DELETE, 7, 0, "")), Some(true));
        assert!(l.is_empty());
    }
    /// As Proton VPN does it: the window comes with the icon and is left out afterwards.
    #[test]
    fn an_icon_named_by_guid_keeps_its_window() {
        let named = |what: u32, window: u32, state: u32| {
            let mut b = wire(what, 0, NIF_GUID.0 | NIF_STATE.0, "");
            let mut put = |at: usize, v: u32| b[8 + at..][..4].copy_from_slice(&v.to_le_bytes());
            put(4, window);
            put(280, state);
            put(284, NIS_HIDDEN.0);
            put(936, 0x5048_7227);
            b
        };
        let mut l = vec![];
        let go = |l: &mut Vec<Icon>, b: Vec<u8>| apply(l, &parse(&b).unwrap(), |_| None, drop);
        assert_eq!(go(&mut l, named(ADD, 67296, NIS_HIDDEN.0)), Some(true));
        let key = l[0].pin_key.clone();
        assert_eq!(go(&mut l, named(MODIFY, 0, 0)), Some(true), "it comes out of hiding");
        assert_eq!((l.len(), l[0].hwnd, l[0].hidden), (1, 67296, false));
        go(&mut l, named(DELETE, 67296, 0));
        go(&mut l, named(ADD, 72951, 0));
        assert_eq!(l[0].pin_key, key);
    }
    #[test]
    fn ask_once_for_an_icon_that_went_to_explorer() {
        let mut restart = Restart { bar: 10, ..Default::default() };
        let owner = |h| if h == 42 { 7 } else { 0 };
        let icon = Icon { hwnd: 42, guid: 123, image: Some(Pixels { w: 1, h: 1, bgra: vec![0; 4] }.into()), ..Default::default() };
        let mut list = vec![icon.clone()];
        let mut delete = parse(&wire(DELETE, 0, NIF_GUID.0, "")).unwrap();
        delete.hwnd = 0;
        delete.guid = 123;
        // The old bar is gone, but we haven't had a timer tick yet.
        assert_eq!(apply(&mut list, &delete, |_| None, |i| restart.remember(&i, owner)), Some(true));
        assert!(list.is_empty());
        assert_eq!(restart.removed.len(), 1);
        assert!(restart.tick(0, true, &list, owner).is_empty());
        assert!(restart.tick(0, true, &list, owner).is_empty());
        assert!(restart.tick(11, false, &list, owner).is_empty());
        restart.remember(&Icon { guid: 456, ..icon }, owner);
        assert!(restart.tick(12, false, &list, owner).is_empty());
        assert!(restart.tick(12, true, &list, owner).is_empty());
        assert_eq!(restart.tick(12, true, &list, owner), [42], "one message even for two icons");
        assert!(restart.tick(12, true, &list, owner).is_empty());
    }
    #[test]
    fn skip_normal_deletes_returned_icons_and_reused_windows() {
        let mut restart = Restart { bar: 10, ..Default::default() };
        let icon = Icon { hwnd: 42, guid: 123, image: Some(Pixels { w: 1, h: 1, bgra: vec![0; 4] }.into()), ..Default::default() };
        restart.remember(&icon, |_| 7);
        assert!(restart.removed.is_empty(), "old taskbar still alive");
        let owner = |h| if h == 10 { 0 } else { 7 };
        restart.remember(&icon, owner);
        restart.remember(&Icon { hwnd: 43, guid: 0, ..icon.clone() }, owner);
        assert_eq!(restart.removed.len(), 2);
        let list = [Icon { hwnd: 44, ..icon }];
        for _ in 0..3 {
            assert!(restart.tick(11, true, &list, |h| if h == 43 { 8 } else { 7 }).is_empty());
        }
        assert!(restart.removed.is_empty());
    }
    #[test]
    fn rubbish_is_refused() {
        assert_eq!(parse(&[]), None);
        assert_eq!(parse(&[1; 40]), None);
        assert!(parse(&wire(ADD, 1, 0, "a")[..40]).is_some_and(|r| r.tip.is_empty()));
    }

    #[test]
    fn callback_packing_preserves_large_uid_and_user_forward_filters_pointers() {
        let icon = Icon { uid: 0x0001_0007, version: 4, ..Default::default() };
        let (w, l) = pack_callback(&icon, WM_LBUTTONDOWN, 10, 20);
        assert_eq!(w, (20usize << 16) | 10usize);
        assert_eq!(l, ((0x0001_0007usize << 16) | WM_LBUTTONDOWN as usize) as isize);

        assert!(can_forward_user(WM_USER + 12, 1, 2, |_| false));
        assert!(!can_forward_user(WM_APP, 0, 0, |_| false));
        assert!(!can_forward_user(0xC001, 0, 0, |_| false));
        assert!(!can_forward_user(WM_USER + 1, 0, 0x1234_5678, |_| false));
        assert!(can_forward_user(WM_USER + 1, 0, 0x1234_5678, |h| h == 0x1234_5678));
    }

    #[test]
    fn hydration_deduplicates_existing_icons_and_filters_system_controls() {
        assert!(is_system_tray_name("Show Hidden Icons"));
        assert!(is_system_tray_name("Volume"));
        assert!(!is_system_tray_name("Discord"));

        let mut list = vec![Icon { hwnd: 10, uid: 1, tip: "Discord".into(), ..Default::default() }];
        let discovered = vec![Icon { hwnd: 10, uid: 1, tip: "Discord".into(), ..Default::default() }, Icon { hwnd: 20, uid: 2, tip: "Steam".into(), ..Default::default() }];
        assert!(merge_hydrated(&mut list, discovered));
        assert_eq!(list.len(), 2);
        assert!(!merge_hydrated(&mut list, vec![Icon { hwnd: 99, uid: 5, tip: "steam".into(), ..Default::default() }]));
    }

    #[test]
    fn appbar_and_non_tray_copydata_require_synchronous_forwarding() {
        assert!(needs_sync_copydata(0), "SHAppBarMessage (dwData=0) must forward synchronously while SHAllocShared is live");
        assert!(needs_sync_copydata(3), "Shell_NotifyIconGetRect (dwData=3) must forward synchronously for its LRESULT");
        assert!(!needs_sync_copydata(1), "Shell_NotifyIcon icon updates (dwData=1) can forward asynchronously");
    }
}
