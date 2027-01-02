//! Which folder a window of Explorer shows. Some programs have Explorer show a folder without asking which program is to
//! open folders ("Show in folder" in browsers), and this is how such a window is recognised.
use crate::util::{hwnd, id, CoInitGuard, Event, WinEventGuard};
use std::cell::Cell;
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::READYSTATE_COMPLETE;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// A folder on a disk or in the network, or *This PC*, and the first thing that is selected there.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    pub folder: String,
    pub selected: Option<String>,
}

/// Windows of Explorer that were looked at once. They are left alone from then on, however often they are shown again.
static MET: Mutex<Vec<isize>> = Mutex::new(vec![]);

/// Make a new window of Explorer invisible until it is known what it shows. `false` if it is not a new one.
pub fn hold(h: isize) -> bool {
    let mut met = MET.lock().unwrap_or_else(|e| e.into_inner());
    if met.contains(&h) {
        return false;
    }
    // Windows uses the numbers of closed windows again.
    met.retain(|h| unsafe { IsWindow(Some(hwnd(*h))).as_bool() });
    met.push(h);
    see_through(h, true)
}
static LAYERED: OnceLock<Mutex<HashSet<isize>>> = OnceLock::new();

/// It stays where it is and does all its work, it only cannot be seen. Explorer remembers where its windows were and
/// how big, so moving or hiding one would show the next time.
pub(crate) fn see_through(h: isize, on: bool) -> bool {
    let layered = || LAYERED.get_or_init(|| Mutex::new(HashSet::new()));
    unsafe {
        let w = hwnd(h);
        if !IsWindow(Some(w)).as_bool() {
            return false;
        }
        let ex = GetWindowLongPtrW(w, GWL_EXSTYLE);
        let layer = WS_EX_LAYERED.0 as isize;
        if on {
            let had = (ex & layer) != 0;
            if !had {
                SetWindowLongPtrW(w, GWL_EXSTYLE, ex | layer);
            }
            if SetLayeredWindowAttributes(w, COLORREF(0), 0, LWA_ALPHA).is_ok() {
                if !had {
                    let mut set = layered().lock().unwrap_or_else(|e| e.into_inner());
                    set.retain(|&x| IsWindow(Some(hwnd(x))).as_bool());
                    set.insert(h);
                }
                true
            } else {
                if !had {
                    SetWindowLongPtrW(w, GWL_EXSTYLE, ex);
                }
                false
            }
        } else {
            let _ = SetLayeredWindowAttributes(w, COLORREF(0), 255, LWA_ALPHA);
            if layered().lock().unwrap_or_else(|e| e.into_inner()).remove(&h) {
                SetWindowLongPtrW(w, GWL_EXSTYLE, ex & !layer);
            }
            true
        }
    }
}
/// It is for Explorer after all.
pub fn give_back(h: isize) {
    see_through(h, false);
}

fn find(list: &IShellWindows, h: isize) -> Result<Option<Shown>> {
    unsafe {
        for i in 0..list.Count()? {
            // The list has gaps where a window has just gone.
            let Ok(browser) = list.Item(&VARIANT::from(i)).and_then(|d| d.cast::<IWebBrowser2>()) else { continue };
            if browser.HWND().map_or(0, |w| w.0) != h {
                continue;
            }
            let url = browser.LocationURL()?;
            if !url.to_string().to_lowercase().starts_with("file:") {
                // No address yet, or something that is not a folder on a disk and never gets one.
                let done = !browser.Busy()?.as_bool() && browser.ReadyState()? == READYSTATE_COMPLETE;
                let name = || -> Result<String> { Ok(browser.Document()?.cast::<IShellFolderViewDual>()?.Folder()?.cast::<Folder2>()?.Self_()?.Path()?.to_string()) };
                // All the disks together are not on any of them, but Files has a page for that.
                return if done { Ok(Some(Shown { folder: name().ok().filter(|n| sheen_core::tasks::is_pc(n)).unwrap_or_default(), selected: None })) } else { Ok(None) };
            }
            let mut b = [0u16; 2084];
            let mut n = b.len() as u32;
            PathCreateFromUrlW(PCWSTR(url.as_ptr()), PWSTR(b.as_mut_ptr()), &mut n, 0)?;
            let folder = crate::util::text(&b[..(n as usize).min(b.len())]);
            let selected = || -> Result<String> {
                let items = browser.Document()?.cast::<IShellFolderViewDual>()?.SelectedItems()?;
                Ok(items.Item(&VARIANT::from(0))?.Path()?.to_string())
            };
            return Ok(Some(Shown { folder, selected: selected().ok().filter(|s| !s.is_empty()) }));
        }
        Ok(None)
    }
}

#[implement(IDispatch)]
struct ShellWinSink(HANDLE);
impl IDispatch_Impl for ShellWinSink_Impl {
    fn GetTypeInfoCount(&self) -> Result<u32> {
        Ok(0)
    }
    fn GetTypeInfo(&self, _: u32, _: u32) -> Result<ITypeInfo> {
        Err(E_NOTIMPL.into())
    }
    fn GetIDsOfNames(&self, _: *const GUID, _: *const PCWSTR, _: u32, _: u32, _: *mut i32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Invoke(
        &self,
        _dispidmember: i32,
        _riid: *const GUID,
        _lcid: u32,
        _wflags: DISPATCH_FLAGS,
        _pdispparams: *const DISPPARAMS,
        _pvarresult: *mut VARIANT,
        _pexcepinfo: *mut EXCEPINFO,
        _puargerr: *mut u32,
    ) -> Result<()> {
        if !self.0.is_invalid() {
            let _ = unsafe { windows::Win32::System::Threading::SetEvent(self.0) };
        }
        Ok(())
    }
}

const DIID_DSHELL_WINDOWS_EVENTS: GUID = GUID::from_u128(0xfe4106e0_399a_11d0_a48c_00a0c90a8f39);

struct AdviseGuard {
    cp: IConnectionPoint,
    cookie: u32,
}
impl AdviseGuard {
    fn attach(list: &IShellWindows, wake: HANDLE) -> Option<Self> {
        unsafe {
            let container: IConnectionPointContainer = list.cast().ok()?;
            let cp = container.FindConnectionPoint(&DIID_DSHELL_WINDOWS_EVENTS).ok()?;
            let sink: IUnknown = ShellWinSink(wake).into();
            let cookie = cp.Advise(&sink).ok()?;
            Some(Self { cp, cookie })
        }
    }
}
impl Drop for AdviseGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = self.cp.Unadvise(self.cookie);
        }
    }
}

/// What this window shows. Driven by `DShellWindowsEvents` and `WinEventGuard` without spin-polling.
pub fn shown(h: isize) -> Option<Shown> {
    if h == 0 || !unsafe { IsWindow(Some(hwnd(h))).as_bool() } {
        return None;
    }
    let _com = CoInitGuard::mta();
    let list: IShellWindows = unsafe { CoCreateInstance(&ShellWindows, None, CLSCTX_ALL).ok()? };
    let Ok(wake) = Event::new_auto(None) else { return None };
    let _advise = AdviseGuard::attach(&list, wake.handle());

    thread_local! {
        static FOLDER_WAKE: Cell<(isize, isize)> = const { Cell::new((0, 0)) };
    }
    unsafe extern "system" fn hook(_: HWINEVENTHOOK, _: u32, ev_h: HWND, _: i32, _: i32, _: u32, _: u32) {
        let (target, evt) = FOLDER_WAKE.get();
        if evt != 0 && (id(ev_h) == target || id(ev_h) == 0) {
            let _ = unsafe { windows::Win32::System::Threading::SetEvent(HANDLE(evt as _)) };
        }
    }
    FOLDER_WAKE.set((h, wake.handle().0 as isize));
    let mut p = 0;
    let t = unsafe { GetWindowThreadProcessId(hwnd(h), Some(&mut p)) };
    let _guards = if t != 0 {
        [
            WinEventGuard::install(EVENT_OBJECT_CREATE, EVENT_OBJECT_SHOW, Some(hook), p, t, WINEVENT_OUTOFCONTEXT),
            WinEventGuard::install(EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_NAMECHANGE, Some(hook), p, t, WINEVENT_OUTOFCONTEXT),
            WinEventGuard::install(EVENT_OBJECT_DESTROY, EVENT_OBJECT_DESTROY, Some(hook), p, t, WINEVENT_OUTOFCONTEXT),
        ]
    } else {
        [None, None, None]
    };

    let since = Instant::now();
    let deadline = since + Duration::from_secs(6);
    let (mut found, mut empty) = (None::<Instant>, 0u32);
    let handles = [wake.handle()];
    let mut result = None;

    while Instant::now() < deadline && unsafe { IsWindow(Some(hwnd(h))).as_bool() } {
        let now = find(&list, h);
        if let Ok(Some(s)) = &now {
            if s.folder.is_empty() {
                empty += 1;
                if empty > 12 {
                    break;
                }
            } else {
                empty = 0;
            }
        }
        if let Ok(Some(s)) = now.map(|s| s.filter(|s| !s.folder.is_empty())) {
            let first = *found.get_or_insert_with(Instant::now);
            let late = first.elapsed() > Duration::from_millis(250);
            if s.selected.is_some() || late {
                result = Some(s);
                break;
            }
        }
        let mut wait_until = deadline;
        if let Some(first) = found {
            wait_until = wait_until.min(first + Duration::from_millis(250));
        } else if empty > 0 {
            wait_until = wait_until.min(Instant::now() + Duration::from_millis(80));
        }
        let rem = wait_until.saturating_duration_since(Instant::now());
        if rem.is_zero() {
            continue;
        }
        let ms = rem.as_millis().min(u32::MAX as u128 - 1) as u32;
        let r = unsafe { MsgWaitForMultipleObjectsEx(Some(&handles), ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        if r == WAIT_OBJECT_0.0.checked_add(1).map_or(WAIT_FAILED, WAIT_EVENT) {
            let mut msg = MSG::default();
            unsafe {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
    }

    FOLDER_WAKE.set((0, 0));
    result
}
pub fn close(h: isize) {
    unsafe {
        let _ = PostMessageW(Some(hwnd(h)), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}
