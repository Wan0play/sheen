//! One window at its full size and in its place, while the others step back: what the taskbar of Windows shows when the
//! pointer rests on a preview. The window manager does all of it, and nothing of ours is drawn or runs meanwhile.
use crate::util::{hwnd, reg_u32};
use std::sync::OnceLock;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::UI::WindowsAndMessaging::IsWindow;

type Live = unsafe extern "system" fn(BOOL, HWND, HWND, u32, *const RECT) -> HRESULT;

/// What it was asked for by: a preview of the taskbar.
const PREVIEW: u32 = 3;
/// The switch of Windows for it, for the current user.
pub const KEY: &str = r"Software\Microsoft\Windows\DWM";
pub const SWITCH: &str = "EnableAeroPeek";
/// How often to try to end it before giving up.
const TRIES: u8 = 10;

/// Not in the documentation, but it is what the taskbar itself calls. Without it there is no full size, and the small
/// previews work as before.
fn live() -> Option<Live> {
    static LIVE: OnceLock<Option<Live>> = OnceLock::new();
    *LIVE.get_or_init(|| unsafe {
        let f = GetProcAddress(LoadLibraryExW(w!("dwmapi.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?, PCSTR(113 as _))?;
        Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, Live>(f))
    })
}
fn off() -> bool {
    live().is_none_or(|f| unsafe { f(false.into(), HWND::default(), HWND::default(), PREVIEW, std::ptr::null()) }.is_ok())
}
/// Whether Windows lets anyone do this: *Enable Peek* in its performance options. It refuses while that is off.
pub fn allowed() -> bool {
    reg_u32(HKEY_CURRENT_USER, KEY, SWITCH) != Some(0)
}
/// Bring everything back, whoever left it that way. Windows does not when the program that asked for it dies.
pub fn clear() {
    off();
}

#[derive(Default)]
pub struct Peek {
    at: Option<isize>,
    tries: u8,
}

impl Peek {
    /// The window that is shown now.
    pub fn window(&self) -> Option<isize> {
        self.at
    }
    /// Show this window, below `above`. From one to the next it changes directly.
    pub fn show(&mut self, window: isize, above: isize) -> bool {
        if self.at == Some(window) {
            return true;
        }
        let ok = unsafe { IsWindow(Some(hwnd(window))).as_bool() } && live().is_some_and(|f| unsafe { f(true.into(), hwnd(window), hwnd(above), PREVIEW, std::ptr::null()) }.is_ok());
        if ok {
            (self.at, self.tries) = (Some(window), 0);
        }
        ok
    }
    /// Bring the others back. `false`: Windows did not do it, so ask again in a moment.
    pub fn end(&mut self) -> bool {
        if self.at.is_none() {
            return true;
        }
        self.tries += 1;
        let ok = off();
        if ok || self.tries >= TRIES {
            (self.at, self.tries) = (None, 0);
        }
        self.at.is_none()
    }
}

impl Drop for Peek {
    fn drop(&mut self) {
        self.end();
    }
}
