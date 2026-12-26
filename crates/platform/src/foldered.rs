//! Which folder a window of Explorer shows. Some programs have Explorer show a folder without asking which program is to
//! open folders ("Show in folder" in browsers), and this is how such a window is recognised.
use crate::util::hwnd;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// A folder on a disk or in the network, and the first thing that is selected there.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    pub folder: String,
    pub selected: Option<String>,
}

fn find(h: isize) -> Result<Option<Shown>> {
    unsafe {
        let list: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?;
        for i in 0..list.Count()? {
            // The list has gaps where a window has just gone.
            let Ok(browser) = list.Item(&VARIANT::from(i)).and_then(|d| d.cast::<IWebBrowser2>()) else { continue };
            if browser.HWND().map_or(0, |w| w.0) != h {
                continue;
            }
            let url = browser.LocationURL()?;
            if !url.to_string().to_lowercase().starts_with("file:") {
                return Ok(None);
            }
            let mut b = [0u16; 2084];
            let mut n = b.len() as u32;
            PathCreateFromUrlW(PCWSTR(url.as_ptr()), PWSTR(b.as_mut_ptr()), &mut n, 0)?;
            let folder = String::from_utf16_lossy(&b[..n as usize]);
            let selected = || -> Result<String> {
                let items = browser.Document()?.cast::<IShellFolderViewDual>()?.SelectedItems()?;
                Ok(items.Item(&VARIANT::from(0))?.Path()?.to_string())
            };
            return Ok(Some(Shown { folder, selected: selected().ok().filter(|s| !s.is_empty()) }));
        }
        Ok(None)
    }
}

/// What this window shows. A new window needs a moment until that is known, so this waits: not for the interface.
pub fn shown(h: isize) -> Option<Shown> {
    let since = Instant::now();
    let mut found = None;
    while since.elapsed() < Duration::from_millis(1500) && unsafe { IsWindow(Some(hwnd(h))).as_bool() } {
        if let Ok(Some(s)) = find(h) {
            // What is to be selected comes a little after the folder.
            let late = found.get_or_insert_with(Instant::now).elapsed() > Duration::from_millis(350);
            if s.selected.is_some() || late {
                return Some(s);
            }
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    None
}
pub fn close(h: isize) {
    unsafe {
        let _ = PostMessageW(Some(hwnd(h)), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}
