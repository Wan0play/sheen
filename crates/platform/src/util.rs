//! Small helpers shared by the other modules.
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, SendError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{SystemTime, UNIX_EPOCH};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Security::WinTrust::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::Time::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::Ime::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub fn hwnd(h: isize) -> HWND {
    HWND(h as _)
}
pub fn id(h: HWND) -> isize {
    h.0 as isize
}
/// Text of a fixed-size, zero-terminated buffer.
pub fn text(buf: &[u16]) -> String {
    String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0).unwrap_or(buf.len())])
}
/// Take over a string allocated by COM.
pub fn take(p: PWSTR) -> String {
    unsafe {
        if p.is_null() {
            return String::new();
        }
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}

/// `%LOCALAPPDATA%\Sheen`, a folder `data` next to the program if there is one, or `SHEEN_HOME` for tests.
/// The name of the package this runs in, as a copy from the Microsoft Store does.
pub fn package() -> Option<&'static str> {
    static NAME: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    NAME.get_or_init(|| unsafe {
        let mut b = [0u16; 256];
        let mut n = b.len() as u32;
        let ok = windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFamilyName(&mut n, Some(PWSTR(b.as_mut_ptr()))).is_ok();
        ok.then(|| String::from_utf16_lossy(&b[..(n as usize).saturating_sub(1)]))
    })
    .as_deref()
}
fn local() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
}
/// Where the data is unless something else was chosen.
pub fn usual_dir() -> PathBuf {
    local().join(sheen_core::APP)
}
pub fn data_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("SHEEN_HOME") {
        return p.into();
    }
    // Windows would move it there anyway, but then no other program finds it under the name that Sheen knows.
    if let Some(name) = package() {
        return local().join("Packages").join(name).join(r"LocalCache\Local").join(sheen_core::APP);
    }
    // A folder `data` next to the program keeps everything together, on whatever drive that is.
    static BESIDE: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    if let Some(p) = BESIDE.get_or_init(|| Some(std::env::current_exe().ok()?.parent()?.join("data")).filter(|d| d.is_dir())) {
        return p.clone();
    }
    usual_dir()
}
/// Copies with this in common are the same Sheen, and only one of them runs. The one from the Store and the other are, too.
pub fn instance_dir() -> PathBuf {
    if package().is_some() && std::env::var_os("SHEEN_HOME").is_none() {
        return usual_dir();
    }
    data_dir()
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}
const EPOCH: i64 = 11_644_473_600;
/// Seconds of local time for a moment in UTC, daylight saving included.
pub fn to_local(utc: i64) -> i64 {
    unsafe {
        let t = ((utc + EPOCH) * 10_000_000) as u64;
        let ft = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
        let (mut s, mut l, mut out) = (SYSTEMTIME::default(), SYSTEMTIME::default(), FILETIME::default());
        if FileTimeToSystemTime(&ft, &mut s).is_err() || SystemTimeToTzSpecificLocalTime(None, &s, &mut l).is_err() || SystemTimeToFileTime(&l, &mut out).is_err() {
            return utc;
        }
        ((out.dwHighDateTime as u64) << 32 | out.dwLowDateTime as u64) as i64 / 10_000_000 - EPOCH
    }
}
pub fn local_now() -> i64 {
    to_local(now())
}

pub fn reg_u32(root: HKEY, path: &str, name: &str) -> Option<u32> {
    let (mut v, mut n) = (0u32, 4u32);
    unsafe { RegGetValueW(root, &HSTRING::from(path), &HSTRING::from(name), RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as _), Some(&mut n)) }.is_ok().then_some(v)
}
pub fn reg_bytes(root: HKEY, path: &str, name: &str) -> Option<Vec<u8>> {
    let (path, name) = (HSTRING::from(path), HSTRING::from(name));
    unsafe {
        let mut n = 0u32;
        RegGetValueW(root, &path, &name, RRF_RT_ANY, None, None, Some(&mut n)).ok().ok()?;
        let mut v = vec![0u8; n as usize];
        RegGetValueW(root, &path, &name, RRF_RT_ANY, None, Some(v.as_mut_ptr() as _), Some(&mut n)).ok().ok()?;
        v.truncate(n as usize);
        Some(v)
    }
}
/// The names of the keys under a key.
pub fn reg_keys(root: HKEY, path: &str) -> Vec<String> {
    let mut out = vec![];
    unsafe {
        let mut k = HKEY::default();
        if RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ, &mut k).is_ok() {
            // No key has a longer name.
            let (mut b, mut n) = ([0u16; 256], 256);
            while RegEnumKeyExW(k, out.len() as u32, Some(PWSTR(b.as_mut_ptr())), &mut n, None, None, None, None).is_ok() {
                out.push(String::from_utf16_lossy(&b[..n as usize]));
                n = 256;
            }
            let _ = RegCloseKey(k);
        }
    }
    out
}
pub fn reg_text(root: HKEY, path: &str, name: &str) -> Option<String> {
    let b = reg_bytes(root, path, name)?;
    Some(text(&b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect::<Vec<_>>()))
}
/// Live host backdrop blur requires Windows 11 (build 22000+).
pub fn win11() -> bool {
    reg_text(HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "CurrentBuildNumber").and_then(|s| s.parse::<u32>().ok()).is_some_and(|b| b >= 22000)
}
pub fn reg_set_text(root: HKEY, path: &str, name: &str, value: &str) -> Result<()> {
    let v: Vec<u16> = value.encode_utf16().chain([0]).collect();
    unsafe { RegSetKeyValueW(root, &HSTRING::from(path), &HSTRING::from(name), REG_SZ.0, Some(v.as_ptr() as _), v.len() as u32 * 2).ok() }
}
pub fn reg_set_u32(root: HKEY, path: &str, name: &str, value: u32) -> Result<()> {
    unsafe { RegSetKeyValueW(root, &HSTRING::from(path), &HSTRING::from(name), REG_DWORD.0, Some(&value as *const _ as _), 4).ok() }
}
pub fn reg_delete(root: HKEY, path: &str, name: &str) {
    unsafe {
        let _ = RegDeleteKeyValueW(root, &HSTRING::from(path), &HSTRING::from(name));
    }
}

/// Removes a key and everything in it.
pub fn reg_delete_tree(root: HKEY, path: &str) {
    unsafe {
        let _ = RegDeleteTreeW(root, &HSTRING::from(path));
    }
}
/// The old eight-letter form of a path, which has no spaces; the path itself where there is none.
pub fn short_path(p: &std::path::Path) -> String {
    let mut b = [0u16; 1024];
    let n = unsafe { windows::Win32::Storage::FileSystem::GetShortPathNameW(&HSTRING::from(p.as_os_str()), Some(&mut b)) } as usize;
    let long = p.to_string_lossy();
    if n == 0 || n >= b.len() || !long.contains(' ') {
        long.into_owned()
    } else {
        text(&b[..n])
    }
}

/// Choices the user made in Windows that the shell follows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SystemLook {
    pub dark: bool,
    pub transparency: bool,
    pub animations: bool,
    pub h24: bool,
    pub polish: bool,
    /// The accent colour of Windows as `0xrrggbb`. Programs with moving wallpapers can keep it in step with the picture.
    pub accent: Option<u32>,
    /// How large text shall be, from the accessibility settings: 1.0 to 2.25.
    pub text: f32,
    /// The colours of a contrast theme as `0xrrggbb`: background, text, what is chosen, and text on that.
    pub contrast: Option<[u32; 4]>,
}
fn contrast() -> Option<[u32; 4]> {
    unsafe {
        let mut c = HIGHCONTRASTW { cbSize: size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
        SystemParametersInfoW(SPI_GETHIGHCONTRAST, c.cbSize, Some(&mut c as *mut _ as _), Default::default()).ok()?;
        // Kept as 0x00bbggrr.
        c.dwFlags.contains(HCF_HIGHCONTRASTON).then(|| [COLOR_WINDOW, COLOR_WINDOWTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT].map(|i| GetSysColor(i).swap_bytes() >> 8))
    }
}
/// Percent, as the accessibility settings keep it.
fn text_size(percent: Option<u32>) -> f32 {
    percent.unwrap_or(100).clamp(100, 225) as f32 / 100.0
}
pub fn system_look() -> SystemLook {
    const P: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    unsafe {
        let mut anim = BOOL(1);
        let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut anim as *mut _ as _), Default::default());
        let mut lang = [0u16; 85];
        windows::Win32::Globalization::GetUserDefaultLocaleName(&mut lang);
        let h24 = reg_text(HKEY_CURRENT_USER, r"Control Panel\International", "sShortTime").is_none_or(|f| f.contains('H'));
        SystemLook {
            dark: reg_u32(HKEY_CURRENT_USER, P, "SystemUsesLightTheme") != Some(1),
            transparency: reg_u32(HKEY_CURRENT_USER, P, "EnableTransparency") != Some(0),
            animations: anim.as_bool(),
            h24,
            polish: windows::Win32::Globalization::GetUserDefaultUILanguage() & 0x3ff == 0x15 || text(&lang).starts_with("pl"),
            // Kept as 0xaabbggrr.
            accent: reg_u32(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\DWM", "AccentColor").map(|c| c.swap_bytes() >> 8),
            text: text_size(reg_u32(HKEY_CURRENT_USER, r"Software\Microsoft\Accessibility", "TextScaleFactor")),
            contrast: contrast(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Monitor {
    pub id: isize,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub scale: f32,
    pub primary: bool,
}
pub fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn add(m: HMONITOR, _: HDC, _: *mut RECT, l: LPARAM) -> BOOL {
        unsafe {
            let out = &mut *(l.0 as *mut Vec<Monitor>);
            let mut i = MONITORINFOEXW::default();
            i.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            if GetMonitorInfoW(m, &mut i as *mut _ as _).as_bool() {
                let (mut dx, mut dy) = (96, 96);
                let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
                let r = i.monitorInfo.rcMonitor;
                out.push(Monitor {
                    id: m.0 as isize,
                    name: text(&i.szDevice),
                    x: r.left,
                    y: r.top,
                    w: r.right - r.left,
                    h: r.bottom - r.top,
                    scale: dx as f32 / 96.0,
                    primary: i.monitorInfo.dwFlags & 1 != 0,
                });
            }
            true.into()
        }
    }
    let mut v: Vec<Monitor> = vec![];
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(add), LPARAM(&mut v as *mut _ as isize));
    }
    v.sort_by_key(|m| (!m.primary, m.x, m.y));
    v
}
pub fn cursor() -> (i32, i32) {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    (p.x, p.y)
}
/// Whether a key was pressed since this was last asked, whoever has the keyboard.
pub fn pressed(k: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(k.0 as i32) != 0 }
}
pub fn monitor_at(x: i32, y: i32) -> isize {
    unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST).0 as isize }
}

/// Open anything the shell can open: a path, a link, `ms-settings:` pages.
pub fn open(target: &str) -> bool {
    run(target, "", false)
}
/// Launch a program or shell target through Explorer's desktop shell (`IShellDispatch2`) so that
/// when Sheen runs elevated (administrator), child apps still launch at normal Medium-IL user
/// privileges instead of inheriting administrator access.
pub fn run_unelevated(target: &str, args: &str) -> bool {
    let dir = std::path::Path::new(target).parent().filter(|p| p.is_dir()).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let _com = CoInitGuard::sta();
    let try_shell = || -> Result<()> {
        unsafe {
            let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)?;
            let empty = VARIANT::default();
            let mut hwnd = 0i32;
            let disp: IDispatch = windows.FindWindowSW(&empty, &empty, SWC_DESKTOP, &mut hwnd, SWFO_NEEDDISPATCH)?;
            let sp: IServiceProvider = disp.cast()?;
            let browser: IShellBrowser = sp.QueryService(&SID_STopLevelBrowser)?;
            let view: IShellView = browser.QueryActiveShellView()?;
            let bg: IDispatch = view.GetItemObject(SVGIO_BACKGROUND)?;
            let folder_view: IShellFolderViewDual = bg.cast()?;
            let app: IDispatch = folder_view.Application()?;
            let shell: IShellDispatch2 = app.cast()?;
            shell.ShellExecute(&BSTR::from(target), &VARIANT::from(args), &VARIANT::from(dir.as_str()), &VARIANT::from("open"), &VARIANT::from(SW_SHOWNORMAL.0))?;
            Ok(())
        }
    };
    try_shell().is_ok()
}
pub fn run(target: &str, args: &str, admin: bool) -> bool {
    if !admin && crate::wins::self_elevated() && run_unelevated(target, args) {
        return true;
    }
    let dir = std::path::Path::new(target).parent().filter(|p| p.is_dir()).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let target_h = HSTRING::from(target);
    let args_h = (!args.is_empty()).then(|| HSTRING::from(args));
    let dir_h = (!dir.is_empty()).then(|| HSTRING::from(dir));
    let args_p = args_h.as_ref().map_or(PCWSTR::null(), |s| PCWSTR(s.as_ptr()));
    let dir_p = dir_h.as_ref().map_or(PCWSTR::null(), |s| PCWSTR(s.as_ptr()));
    unsafe {
        let r = ShellExecuteW(None, if admin { w!("runas") } else { w!("open") }, &target_h, args_p, dir_p, SW_SHOWNORMAL);
        r.0 as isize > 32
    }
}
/// Open a file with the program that changes such files.
pub fn edit(path: &str) -> bool {
    unsafe { ShellExecuteW(None, w!("edit"), &HSTRING::from(path), None, None, SW_SHOWNORMAL).0 as isize > 32 }
}
/// Show a file selected in its folder.
pub fn reveal(path: &str) {
    run("explorer.exe", &format!("/select,\"{path}\""), false);
}

/// Ask Windows for the right to bring a window forward. It is granted to whoever sent the last input.
pub fn earn_foreground() {
    unsafe {
        SendInput(&[INPUT { r#type: INPUT_MOUSE, ..Default::default() }], size_of::<INPUT>() as i32);
    }
}

pub struct CoInitGuard(bool);
impl CoInitGuard {
    pub fn mta() -> Self {
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
    pub fn sta() -> Self {
        Self(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
    }
}
impl Drop for CoInitGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

/// RAII Win32 Event wrapper.
pub struct Event(pub HANDLE);
unsafe impl Send for Event {}
unsafe impl Sync for Event {}
impl Event {
    pub fn new_manual(named: Option<&str>) -> Result<Self> {
        let name = named.map(HSTRING::from);
        let name_p = name.as_ref().map_or(PCWSTR::null(), |s| PCWSTR(s.as_ptr()));
        let h = unsafe { CreateEventW(None, true, false, name_p)? };
        Ok(Self(h))
    }
    pub fn new_auto(named: Option<&str>) -> Result<Self> {
        let name = named.map(HSTRING::from);
        let name_p = name.as_ref().map_or(PCWSTR::null(), |s| PCWSTR(s.as_ptr()));
        let h = unsafe { CreateEventW(None, false, false, name_p)? };
        Ok(Self(h))
    }
    pub fn open(name: &str) -> Result<Self> {
        let h = unsafe { OpenEventW(EVENT_MODIFY_STATE | SYNCHRONIZATION_ACCESS_RIGHTS(0x0010_0000), false, &HSTRING::from(name))? };
        Ok(Self(h))
    }
    pub fn set(&self) -> Result<()> {
        unsafe { SetEvent(self.0) }
    }
    pub fn reset(&self) -> Result<()> {
        unsafe { ResetEvent(self.0) }
    }
    pub fn wait(&self, ms: u32) -> bool {
        unsafe { WaitForSingleObject(self.0, ms) == WAIT_OBJECT_0 }
    }
    pub fn handle(&self) -> HANDLE {
        self.0
    }
}
impl Drop for Event {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// Joins a background thread on drop after running its stop signal.
pub struct JoinGuard {
    handle: Option<JoinHandle<()>>,
    stop: Option<Box<dyn FnOnce() + Send>>,
}
impl JoinGuard {
    pub fn new(handle: JoinHandle<()>, stop: impl FnOnce() + Send + 'static) -> Self {
        Self { handle: Some(handle), stop: Some(Box::new(stop)) }
    }
    pub fn stop(&mut self) {
        if let Some(f) = self.stop.take() {
            f();
        }
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}
impl Drop for JoinGuard {
    fn drop(&mut self) {
        self.stop();
    }
}

/// RAII handle for a `SetWinEventHook` subscription.
pub struct WinEventGuard(HWINEVENTHOOK);
unsafe impl Send for WinEventGuard {}
unsafe impl Sync for WinEventGuard {}
impl WinEventGuard {
    pub fn install(min: u32, max: u32, proc: WINEVENTPROC, pid: u32, tid: u32, flags: u32) -> Option<Self> {
        let hk = unsafe { SetWinEventHook(min, max, None, proc, pid, tid, flags) };
        (!hk.is_invalid()).then_some(Self(hk))
    }
    pub fn raw(&self) -> HWINEVENTHOOK {
        self.0
    }
}
impl Drop for WinEventGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = UnhookWinEvent(self.0);
            }
            self.0 = HWINEVENTHOOK(std::ptr::null_mut());
        }
    }
}

/// RAII registry key change watcher backed by an auto-reset Win32 `Event`.
pub struct RegWatchGuard {
    key: HKEY,
    event: Event,
    subtree: bool,
    filter: REG_NOTIFY_FILTER,
}
unsafe impl Send for RegWatchGuard {}
unsafe impl Sync for RegWatchGuard {}
impl RegWatchGuard {
    pub fn open(root: HKEY, path: &str, subtree: bool, filter: REG_NOTIFY_FILTER) -> Result<Self> {
        unsafe {
            let mut key = HKEY::default();
            RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_NOTIFY | KEY_READ, &mut key).ok()?;
            let event = match Event::new_auto(None) {
                Ok(e) => e,
                Err(e) => {
                    let _ = RegCloseKey(key);
                    return Err(e);
                }
            };
            let guard = Self { key, event, subtree, filter };
            guard.arm()?;
            Ok(guard)
        }
    }
    pub fn arm(&self) -> Result<()> {
        unsafe { RegNotifyChangeKeyValue(self.key, self.subtree, self.filter, Some(self.event.handle()), true).ok() }
    }
    pub fn handle(&self) -> HANDLE {
        self.event.handle()
    }
}
impl Drop for RegWatchGuard {
    fn drop(&mut self) {
        unsafe {
            if !self.key.is_invalid() {
                let _ = RegCloseKey(self.key);
                self.key = HKEY::default();
            }
        }
    }
}

/// Explicit RAII handle for background watchers; stops and joins the watcher on `stop()` or `Drop`.
pub struct WatchGuard {
    guard: Option<JoinGuard>,
}
impl WatchGuard {
    pub fn new(handle: JoinHandle<()>, stop: impl FnOnce() + Send + 'static) -> Self {
        Self { guard: Some(JoinGuard::new(handle, stop)) }
    }
    pub fn empty() -> Self {
        Self { guard: None }
    }
    pub fn stop(mut self) {
        self.stop_mut();
    }
    pub fn stop_mut(&mut self) {
        if let Some(mut g) = self.guard.take() {
            g.stop();
        }
    }
}
impl Drop for WatchGuard {
    fn drop(&mut self) {
        self.stop_mut();
    }
}

pub enum InboxItem<T> {
    Item(T),
    Timeout,
    Closed,
    Stopped,
}

struct InboxShared<T> {
    queue: Mutex<VecDeque<Option<T>>>,
    wake: Event,
    closed: AtomicBool,
}

/// Non-owning internal sender for actor callbacks; dropping it does not close the actor,
/// while dropping the external `Sender` sends `None` (`InboxItem::Closed`).
pub struct InboxSender<T: Send + 'static> {
    shared: Arc<InboxShared<T>>,
}
impl<T: Send + 'static> Clone for InboxSender<T> {
    fn clone(&self) -> Self {
        Self { shared: self.shared.clone() }
    }
}
impl<T: Send + 'static> InboxSender<T> {
    pub fn send(&self, item: Option<T>) -> std::result::Result<(), SendError<Option<T>>> {
        if self.shared.closed.load(Relaxed) {
            return Err(SendError(item));
        }
        self.shared.queue.lock().unwrap_or_else(|e| e.into_inner()).push_back(item);
        let _ = self.shared.wake.set();
        Ok(())
    }
}

/// Wakeable mailbox waited via `WaitForMultipleObjects` on `[stop_event, wake_event]`.
pub struct ActorInbox<T: Send + 'static> {
    shared: Arc<InboxShared<T>>,
}
impl<T: Send + 'static> ActorInbox<T> {
    pub fn try_recv(&self) -> Option<Option<T>> {
        self.shared.queue.lock().unwrap_or_else(|e| e.into_inner()).pop_front()
    }

    pub fn recv(&self, stop: &Event, timeout_ms: u32) -> InboxItem<T> {
        loop {
            if let Some(item) = self.try_recv() {
                return match item {
                    Some(v) => InboxItem::Item(v),
                    None => InboxItem::Closed,
                };
            }
            if stop.wait(0) {
                return InboxItem::Stopped;
            }
            let handles = [stop.handle(), self.shared.wake.handle()];
            let r = unsafe { WaitForMultipleObjects(&handles, false, timeout_ms) };
            if r == WAIT_OBJECT_0 {
                return InboxItem::Stopped;
            }
            if r == WAIT_TIMEOUT {
                if let Some(item) = self.try_recv() {
                    return match item {
                        Some(v) => InboxItem::Item(v),
                        None => InboxItem::Closed,
                    };
                }
                return InboxItem::Timeout;
            }
            if r.0 != WAIT_OBJECT_0.0 + 1 {
                return InboxItem::Stopped;
            }
        }
    }
}

/// Supervised worker actor with wakeable inbox, stop event, and deterministic join on drop/stop
/// even while callers still retain `Sender`.
pub struct Actor<Cmd: Send + 'static> {
    shared: Arc<InboxShared<Cmd>>,
    stop: Arc<Event>,
    join: Option<JoinHandle<()>>,
}
impl<Cmd: Send + 'static> Actor<Cmd> {
    pub fn spawn(name: &str, f: impl FnOnce(InboxSender<Cmd>, ActorInbox<Cmd>, Arc<Event>) + Send + 'static) -> Result<(Self, Sender<Cmd>)> {
        Self::spawn_mapped(name, |c| c, f)
    }

    pub fn spawn_mapped<Pub: Send + 'static>(name: &str, map: fn(Pub) -> Cmd, f: impl FnOnce(InboxSender<Cmd>, ActorInbox<Cmd>, Arc<Event>) + Send + 'static) -> Result<(Self, Sender<Pub>)> {
        let stop = Arc::new(Event::new_manual(None)?);
        let wake = Event::new_auto(None)?;
        let shared = Arc::new(InboxShared { queue: Mutex::new(VecDeque::new()), wake, closed: AtomicBool::new(false) });
        let (user_tx, user_rx) = channel::<Pub>();
        let relay_shared = shared.clone();
        let _ = std::thread::Builder::new().name(format!("{name}-rx")).stack_size(128 * 1024).spawn(move || {
            while let Ok(cmd) = user_rx.recv() {
                if relay_shared.closed.load(Relaxed) {
                    break;
                }
                relay_shared.queue.lock().unwrap_or_else(|e| e.into_inner()).push_back(Some(map(cmd)));
                let _ = relay_shared.wake.set();
            }
            if !relay_shared.closed.load(Relaxed) {
                relay_shared.queue.lock().unwrap_or_else(|e| e.into_inner()).push_back(None);
                let _ = relay_shared.wake.set();
            }
        });

        let own = InboxSender { shared: shared.clone() };
        let inbox = ActorInbox { shared: shared.clone() };
        let stop_worker = stop.clone();
        let handle = std::thread::Builder::new().name(name.into()).stack_size(512 * 1024).spawn(move || {
            let _com = CoInitGuard::mta();
            f(own, inbox, stop_worker);
        })?;
        Ok((Self { shared, stop, join: Some(handle) }, user_tx))
    }

    pub fn stop_handle(&self) -> Arc<Event> {
        self.stop.clone()
    }
    pub fn stop(&mut self) {
        self.shared.closed.store(true, Relaxed);
        let _ = self.stop.set();
        if let Some(h) = self.join.take() {
            let _ = h.join();
        }
    }
}
impl<Cmd: Send + 'static> Drop for Actor<Cmd> {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn thread(name: &str, f: impl FnOnce() + Send + 'static) {
    let r = std::thread::Builder::new().name(name.into()).stack_size(512 * 1024).spawn(move || {
        let _com = CoInitGuard::mta();
        f();
    });
    if let Err(e) = r {
        eprintln!("cannot start a thread: {e}");
    }
}

/// Inspect a PE header in memory and report whether its Certificate Table (`IMAGE_DIRECTORY_ENTRY_SECURITY`)
/// is populated (`Some(true)`), explicitly empty (`Some(false)`), or `None` if `bytes` is not a valid PE header.
pub fn pe_bytes_have_authenticode_signature(bytes: &[u8]) -> Option<bool> {
    if bytes.len() < 0x40 || &bytes[0..2] != b"MZ" {
        return None;
    }
    let lfanew = u32::from_le_bytes(bytes[0x3C..0x40].try_into().ok()?) as usize;
    if lfanew.checked_add(26)? > bytes.len() || &bytes[lfanew..lfanew + 4] != b"PE\0\0" {
        return None;
    }
    let size_of_opt = u16::from_le_bytes(bytes[lfanew + 20..lfanew + 22].try_into().ok()?) as usize;
    let opt = lfanew + 24;
    if opt.checked_add(size_of_opt)? > bytes.len() || size_of_opt < 2 {
        return None;
    }
    let magic = u16::from_le_bytes(bytes[opt..opt + 2].try_into().ok()?);
    let (num_rva_off, sec_dir_off) = match magic {
        0x010B => (92usize, 128usize),  // PE32
        0x020B => (108usize, 144usize), // PE32+
        _ => return None,
    };
    if size_of_opt < sec_dir_off + 8 {
        return Some(false);
    }
    let num_rva = u32::from_le_bytes(bytes[opt + num_rva_off..opt + num_rva_off + 4].try_into().ok()?);
    if num_rva <= 4 {
        return Some(false);
    }
    let sec_va = u32::from_le_bytes(bytes[opt + sec_dir_off..opt + sec_dir_off + 4].try_into().ok()?);
    let sec_size = u32::from_le_bytes(bytes[opt + sec_dir_off + 4..opt + sec_dir_off + 8].try_into().ok()?);
    Some(sec_va != 0 && sec_size != 0)
}

fn pe_has_authenticode_signature(path: &Path) -> Option<bool> {
    use std::io::{Read, Seek, SeekFrom};
    for attempt in 0..6 {
        match std::fs::File::open(path) {
            Ok(mut f) => {
                let mut head = [0u8; 4096];
                let n = f.read(&mut head).ok()?;
                if let Some(has) = pe_bytes_have_authenticode_signature(&head[..n]) {
                    return Some(has);
                }
                if n >= 0x40 && &head[0..2] == b"MZ" {
                    let lfanew = u32::from_le_bytes(head[0x3C..0x40].try_into().ok()?) as u64;
                    if (4096..=1024 * 1024).contains(&lfanew) && f.seek(SeekFrom::Start(lfanew)).is_ok() {
                        let mut pe = vec![0u8; 512];
                        let m = f.read(&mut pe).ok()?;
                        // Synthesize a minimal DOS+PE header slice with e_lfanew = 0x40.
                        let mut buf = vec![0u8; 0x40 + m];
                        buf[0..2].copy_from_slice(b"MZ");
                        buf[0x3C..0x40].copy_from_slice(&(0x40u32).to_le_bytes());
                        buf[0x40..].copy_from_slice(&pe[..m]);
                        return pe_bytes_have_authenticode_signature(&buf);
                    }
                }
                return None;
            }
            Err(e) if attempt < 5 && matches!(e.raw_os_error(), Some(5 | 32 | 33)) => {
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            Err(_) => return None,
        }
    }
    None
}

/// Verify the Authenticode signature of an executable or DLL on disk.
/// Distinguishes unsigned files (`TRUST_E_NOSIGNATURE`) from tampering (`TRUST_E_BAD_DIGEST`) or untrusted chains,
/// and retries briefly when Windows Defender or AV holds a transient scan lock on a newly written binary.
pub fn verify_authenticode(path: &Path) -> std::result::Result<(), String> {
    if !path.is_file() {
        return Err(format!("missing: {}", path.display()));
    }
    let wide = HSTRING::from(path.as_os_str());
    let mut status = 0i32;
    let mut last_err = 0i32;
    for attempt in 0..5 {
        let mut file = WINTRUST_FILE_INFO { cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32, pcwszFilePath: PCWSTR(wide.as_ptr()), hFile: HANDLE::default(), pgKnownSubject: std::ptr::null_mut() };
        let mut data = WINTRUST_DATA {
            cbStruct: size_of::<WINTRUST_DATA>() as u32,
            dwUIChoice: WTD_UI_NONE,
            fdwRevocationChecks: WTD_REVOKE_WHOLECHAIN,
            dwUnionChoice: WTD_CHOICE_FILE,
            Anonymous: WINTRUST_DATA_0 { pFile: &mut file },
            dwStateAction: WTD_STATEACTION_VERIFY,
            dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL,
            ..Default::default()
        };
        let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
        status = unsafe { WinVerifyTrust(HWND::default(), &mut action, &mut data as *mut _ as _) };
        last_err = unsafe { GetLastError().0 as i32 };
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        unsafe {
            let _ = WinVerifyTrust(HWND::default(), &mut action, &mut data as *mut _ as _);
        }
        if status == 0 {
            return Ok(());
        }
        // Retry briefly if real-time AV scanning temporarily locks the freshly written executable.
        let transient_lock = status == CRYPT_E_FILE_ERROR.0
            || status == E_ACCESSDENIED.0
            || status as u32 == 0x8007_0020 // ERROR_SHARING_VIOLATION
            || status as u32 == 0x8007_0021; // ERROR_LOCK_VIOLATION
        if transient_lock && attempt < 4 {
            std::thread::sleep(std::time::Duration::from_millis(250));
            continue;
        }
        break;
    }
    let unsigned_code = |c: i32| c == TRUST_E_NOSIGNATURE.0 || c == TRUST_E_SUBJECT_FORM_UNKNOWN.0 || c == TRUST_E_PROVIDER_UNKNOWN.0;
    if unsigned_code(status) || (status == TRUST_E_NOSIGNATURE.0 && unsigned_code(last_err)) {
        return Err("unsigned: TRUST_E_NOSIGNATURE".into());
    }
    if status == TRUST_E_BAD_DIGEST.0 {
        return Err("tampered: TRUST_E_BAD_DIGEST".into());
    }
    if status == TRUST_E_EXPLICIT_DISTRUST.0 {
        return Err("untrusted: TRUST_E_EXPLICIT_DISTRUST".into());
    }
    // If WinVerifyTrust returned a policy/file error (e.g. CRYPT_E_FILE_ERROR or strict unsigned policy)
    // on a PE binary that genuinely has no embedded Authenticode certificate table at all, report unsigned
    // so callers relying on SHA-256 + optional Ed25519 do not reject valid unsigned releases.
    if pe_has_authenticode_signature(path) == Some(false) {
        return Err(format!("unsigned: no PE signature table (WinVerifyTrust 0x{:08X})", status as u32));
    }
    if status == TRUST_E_SUBJECT_NOT_TRUSTED.0 {
        return Err("untrusted: TRUST_E_SUBJECT_NOT_TRUSTED".into());
    }
    if status == CERT_E_UNTRUSTEDROOT.0 {
        return Err("untrusted: CERT_E_UNTRUSTEDROOT".into());
    }
    if status == CERT_E_EXPIRED.0 {
        return Err("untrusted: CERT_E_EXPIRED".into());
    }
    if status == CRYPT_E_SECURITY_SETTINGS.0 {
        return Err("untrusted: CRYPT_E_SECURITY_SETTINGS".into());
    }
    Err(format!("untrusted: WinVerifyTrust failed (0x{:08X})", status as u32))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImeEvent {
    pub preedit: Option<String>,
    pub caret: usize,
    pub commit: Option<String>,
}

struct ImcGuard(HWND, HIMC);
impl Drop for ImcGuard {
    fn drop(&mut self) {
        if !self.1.is_invalid() {
            unsafe {
                let _ = ImmReleaseContext(self.0, self.1);
            }
        }
    }
}

unsafe fn read_ime_str(himc: HIMC, flag: IME_COMPOSITION_STRING) -> Option<Vec<u16>> {
    let bytes = unsafe { ImmGetCompositionStringW(himc, flag, None, 0) };
    if bytes < 0 {
        return None;
    }
    if bytes == 0 {
        return Some(Vec::new());
    }
    let mut buf = vec![0u16; (bytes as usize) / 2];
    let got = unsafe { ImmGetCompositionStringW(himc, flag, Some(buf.as_mut_ptr() as _), bytes as u32) };
    if got < 0 {
        return None;
    }
    buf.truncate((got as usize) / 2);
    Some(buf)
}

/// Extract IME composition preedit, caret character index, and committed text on `WM_IME_COMPOSITION`.
///
/// # Safety
/// `hwnd` must be a valid window handle for the calling thread's message queue.
pub unsafe fn ime_composition(hwnd_raw: isize, lparam: isize) -> ImeEvent {
    let h = hwnd(hwnd_raw);
    let himc = unsafe { ImmGetContext(h) };
    if himc.is_invalid() {
        return ImeEvent::default();
    }
    let _guard = ImcGuard(h, himc);
    let mut out = ImeEvent::default();
    let flags = lparam as u32;
    if flags == 0 {
        out.preedit = Some(String::new());
        return out;
    }
    if flags & GCS_RESULTSTR.0 != 0 {
        if let Some(u16s) = unsafe { read_ime_str(himc, GCS_RESULTSTR) } {
            out.commit = Some(String::from_utf16_lossy(&u16s));
        }
    }
    if flags & GCS_COMPSTR.0 != 0 {
        if let Some(u16s) = unsafe { read_ime_str(himc, GCS_COMPSTR) } {
            let s = String::from_utf16_lossy(&u16s);
            let mut caret = s.chars().count();
            if flags & GCS_CURSORPOS.0 != 0 {
                let pos = unsafe { ImmGetCompositionStringW(himc, GCS_CURSORPOS, None, 0) };
                if pos >= 0 {
                    let utf16_pos = (pos as usize).min(u16s.len());
                    caret = String::from_utf16_lossy(&u16s[..utf16_pos]).chars().count();
                }
            }
            out.caret = caret;
            out.preedit = Some(s);
        }
    }
    out
}

/// Position the system IME composition and candidate windows near the active text caret.
///
/// # Safety
/// `hwnd` must be a valid window handle for the calling thread's message queue.
pub unsafe fn ime_place(hwnd_raw: isize, x: i32, y: i32, h: i32) {
    let hwnd_w = hwnd(hwnd_raw);
    let himc = unsafe { ImmGetContext(hwnd_w) };
    if himc.is_invalid() {
        return;
    }
    let _guard = ImcGuard(hwnd_w, himc);
    let form = COMPOSITIONFORM { dwStyle: CFS_POINT, ptCurrentPos: POINT { x, y }, rcArea: RECT { left: x, top: y, right: x + 1, bottom: y + h.max(1) } };
    let _ = unsafe { ImmSetCompositionWindow(himc, &form) };
    let cand = CANDIDATEFORM { dwIndex: 0, dwStyle: CFS_EXCLUDE, ptCurrentPos: POINT { x, y: y + h.max(1) }, rcArea: RECT { left: x, top: y, right: x + 1, bottom: y + h.max(1) } };
    let _ = unsafe { ImmSetCandidateWindow(himc, &cand) };
}

pub fn process_path(pid: u32) -> Option<String> {
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut b, mut n) = ([0u16; 1024], 1024u32);
        let r = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n);
        let _ = CloseHandle(p);
        r.ok()?;
        Some(String::from_utf16_lossy(&b[..n as usize]))
    }
}
/// SHA-256 in small hexadecimal letters (infallible pure-Rust FIPS 180-4 implementation).
pub fn sha256(b: &[u8]) -> String {
    sheen_core::release::sha256_hex(b)
}
pub fn file_stem(path: &str) -> String {
    std::path::Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Seconds since the last key press or mouse move.
pub fn idle_seconds() -> u32 {
    unsafe {
        let mut i = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        let _ = GetLastInputInfo(&mut i);
        windows::Win32::System::SystemInformation::GetTickCount().wrapping_sub(i.dwTime) / 1000
    }
}

pub fn user_name() -> String {
    use windows::Win32::Security::Authentication::Identity::*;
    unsafe {
        let (mut b, mut n) = ([0u16; 256], 256u32);
        if GetUserNameExW(NameDisplay, Some(PWSTR(b.as_mut_ptr())), &mut n) && n > 0 {
            return text(&b);
        }
    }
    std::env::var("USERNAME").unwrap_or_default()
}

pub mod session {
    //! Lock, sleep, sign out, restart, shut down.
    use windows::core::*;
    use windows::Win32::Foundation::*;
    use windows::Win32::Security::*;
    use windows::Win32::System::Power::*;
    use windows::Win32::System::Shutdown::*;
    use windows::Win32::System::Threading::*;

    pub fn lock() {
        unsafe {
            let _ = LockWorkStation();
        }
    }
    pub fn sign_out() {
        unsafe {
            let _ = ExitWindowsEx(EWX_LOGOFF, SHTDN_REASON_FLAG_PLANNED);
        }
    }
    fn allow() -> Result<()> {
        unsafe {
            let mut t = HANDLE::default();
            OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut t)?;
            let mut p = TOKEN_PRIVILEGES { PrivilegeCount: 1, ..Default::default() };
            LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, &mut p.Privileges[0].Luid)?;
            p.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
            let r = AdjustTokenPrivileges(t, false, Some(&p), 0, None, None);
            let _ = CloseHandle(t);
            r
        }
    }
    pub fn sleep() {
        let _ = allow();
        std::thread::spawn(|| unsafe { SetSuspendState(false, false, false) });
    }
    pub fn restart() {
        let _ = allow();
        unsafe {
            let _ = ExitWindowsEx(EWX_REBOOT | EWX_RESTARTAPPS, SHTDN_REASON_FLAG_PLANNED);
        }
    }
    pub fn shut_down() {
        let _ = allow();
        unsafe {
            let _ = ExitWindowsEx(EWX_POWEROFF | EWX_HYBRID_SHUTDOWN, SHTDN_REASON_FLAG_PLANNED);
        }
    }
}

/// Hand memory that was freed, but kept at hand by the heaps, back to the system.
pub fn give_back() {
    use windows::Win32::System::Memory::*;
    use windows::Win32::System::SystemServices::*;
    let how = HEAP_OPTIMIZE_RESOURCES_INFORMATION { Version: HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION, Flags: 0 };
    unsafe {
        let _ = HeapSetInformation(None, HeapOptimizeResources, Some(&how as *const _ as _), size_of_val(&how));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sums() {
        assert_eq!(sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn actor_stops_when_external_sender_drops_even_with_internal_inbox_sender() {
        let (done_tx, done_rx) = channel();
        let (own_tx, own_rx) = channel();
        let (mut actor, tx) = Actor::<u32>::spawn("test-drop", move |own, inbox, stop| {
            let _ = own_tx.send(own);
            let mut seen = vec![];
            while let InboxItem::Item(v) = inbox.recv(&stop, INFINITE) {
                seen.push(v);
            }
            let _ = done_tx.send(seen);
        })
        .unwrap();
        let leaked_callback_clone = own_rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
        tx.send(1).unwrap();
        tx.send(2).unwrap();
        drop(tx);
        let got = done_rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
        assert_eq!(got, vec![1, 2]);
        actor.stop();
        assert!(leaked_callback_clone.send(Some(3)).is_err());
    }

    #[test]
    fn named_event_set_open_and_wait() {
        let name = format!("Local\\SheenUtilEventTest-{}", std::process::id());
        let ev = Event::new_manual(Some(&name)).unwrap();
        assert!(!ev.wait(0));
        let opened = Event::open(&name).unwrap();
        opened.set().unwrap();
        assert!(ev.wait(100));
        ev.reset().unwrap();
        assert!(!ev.wait(0));
    }

    #[test]
    fn authenticode_distinguishes_unsigned_and_signed_binaries() {
        let tmp = std::env::temp_dir().join(format!("sheen-unsigned-{}.exe", std::process::id()));
        std::fs::write(&tmp, b"not a signed PE binary").unwrap();
        let err = verify_authenticode(&tmp).unwrap_err();
        let _ = std::fs::remove_file(&tmp);
        assert!(err.contains("TRUST_E_NOSIGNATURE") || err.contains("unsigned"), "unexpected error: {err}");

        // System binary signed by Microsoft should verify cleanly when present.
        let sys = PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into())).join(r"System32\kernel32.dll");
        if sys.is_file() {
            assert!(verify_authenticode(&sys).is_ok());
        }

        // Pure-Rust PE certificate table inspection detects unsigned vs signed PE32+ headers.
        let mut pe = vec![0u8; 0x200];
        pe[0..2].copy_from_slice(b"MZ");
        pe[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        pe[0x80..0x84].copy_from_slice(b"PE\0\0");
        pe[0x80 + 20..0x80 + 22].copy_from_slice(&240u16.to_le_bytes()); // SizeOfOptionalHeader
        let opt = 0x80 + 24;
        pe[opt..opt + 2].copy_from_slice(&0x020Bu16.to_le_bytes()); // PE32+
        pe[opt + 108..opt + 112].copy_from_slice(&16u32.to_le_bytes()); // NumberOfRvaAndSizes
        assert_eq!(pe_bytes_have_authenticode_signature(&pe), Some(false));
        pe[opt + 144..opt + 148].copy_from_slice(&0x1000u32.to_le_bytes()); // Security dir VA
        pe[opt + 148..opt + 152].copy_from_slice(&0x0200u32.to_le_bytes()); // Security dir Size
        assert_eq!(pe_bytes_have_authenticode_signature(&pe), Some(true));
        assert_eq!(pe_bytes_have_authenticode_signature(b"not a PE"), None);
    }

    #[test]
    fn actor_stops_and_joins_deterministically_while_sender_still_held() {
        let (settled_tx, settled_rx) = channel();
        let (done_tx, done_rx) = channel();
        let (mut actor, tx) = Actor::<u32>::spawn("test-actor", move |_own, inbox, stop| {
            let _ = settled_tx.send(());
            loop {
                match inbox.recv(&stop, INFINITE) {
                    InboxItem::Item(99) | InboxItem::Closed | InboxItem::Stopped => break,
                    InboxItem::Item(_) | InboxItem::Timeout => {}
                }
            }
            let _ = done_tx.send(true);
        })
        .unwrap();
        tx.send(1).unwrap();
        settled_rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
        // Give the worker a moment to enter WaitForMultipleObjects(INFINITE).
        std::thread::sleep(std::time::Duration::from_millis(20));
        // Stop BEFORE dropping `tx` — must wake and join immediately without deadlock.
        actor.stop();
        assert_eq!(done_rx.try_recv(), Ok(true));
        drop(tx);
    }
}
