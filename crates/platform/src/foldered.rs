//! Which folder a window of Explorer shows. Some programs have Explorer show a folder without asking which program is to
//! open folders ("Show in folder" in browsers), and this is how such a window is recognised.
use crate::util::hwnd;
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::READYSTATE_COMPLETE;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// A folder on a disk or in the network, and the first thing that is selected there.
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
                return if done { Ok(Some(Shown::default())) } else { Ok(None) };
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
    let (mut found, mut empty) = (None, 0);
    let list: IShellWindows = unsafe { CoCreateInstance(&ShellWindows, None, CLSCTX_ALL).ok()? };
    while since.elapsed() < Duration::from_secs(6) && unsafe { IsWindow(Some(hwnd(h))).as_bool() } {
        let now = find(&list, h);
        if let Ok(Some(s)) = &now {
            if s.folder.is_empty() {
                // It is asked a few more times, for a window can be done with nothing before it starts with something.
                empty += 1;
                if empty > 12 {
                    return None;
                }
            } else {
                empty = 0;
            }
        }
        if let Ok(Some(s)) = now.map(|s| s.filter(|s| !s.folder.is_empty())) {
            // What is to be selected comes a little after the folder.
            let late = found.get_or_insert_with(Instant::now).elapsed() > Duration::from_millis(250);
            if s.selected.is_some() || late {
                return Some(s);
            }
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    None
}
pub fn close(h: isize) {
    unsafe {
        let _ = PostMessageW(Some(hwnd(h)), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}
