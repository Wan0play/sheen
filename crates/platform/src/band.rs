//! What apps tell the taskbar about themselves: progress, and a small picture on their icon. `ITaskbarList` sends it to
//! a window whose handle is on the first `Shell_TrayWnd`. Ours stands there, listens and hands everything on, so that
//! Explorer knows just as much when its taskbar is back.
use crate::image::{self, Pixels};
use crate::util::{hwnd, id, WatchGuard};
use crate::Post;
use sheen_core::marks::Stage;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{VirtualQuery, MEMORY_BASIC_INFORMATION};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    /// From 0 to 1.
    Value(f32),
    Stage(Option<Stage>),
    Badge(Option<Arc<Pixels>>),
    /// What the badge means.
    Label(String),
}

const VALUE: u32 = WM_USER + 64;
const STAGE: u32 = WM_USER + 65;
const BADGE: u32 = WM_USER + 79;
const LABEL: u32 = WM_USER + 85;
/// These come with memory that was shared with the owner of this window alone: buttons under a preview, the same
/// changed, a tooltip, a cut-out and the words of a badge.
const SHARED: [u32; 5] = [WM_USER + 76, WM_USER + 77, WM_USER + 80, WM_USER + 81, LABEL];
/// Every other one there is: tabs that come, go and move, and windows that cover the screen. Nothing else is handed on.
const PLAIN: [u32; 9] = [WM_USER + 50, WM_USER + 60, VALUE, STAGE, WM_USER + 67, WM_USER + 68, WM_USER + 71, WM_USER + 73, BADGE];
/// Of the full amount, as it travels.
const FULL: f32 = 65534.0;
/// No bar is longer than this many pixels, so more steps could not be seen.
const STEPS: f32 = 64.0;

type Real = fn() -> Option<HWND>;
struct Host {
    post: Post<(isize, Said)>,
    /// Explorer's, wherever it is by now.
    real: Real,
    /// The last step each window was at. Copying reports thousands.
    steps: HashMap<isize, u8>,
}
thread_local!(static HOST: RefCell<Option<Host>> = const { RefCell::new(None) });

/// A copy of what was shared with us. It is as long as the piece of memory it was put in.
unsafe fn shared(l: LPARAM) -> Option<Vec<u8>> {
    unsafe {
        let (data, me) = (HANDLE(l.0 as _), std::process::id());
        let p = SHLockShared(data, me);
        if p.is_null() {
            return None;
        }
        let mut m = MEMORY_BASIC_INFORMATION::default();
        let known = VirtualQuery(Some(p), &mut m, size_of_val(&m)) != 0;
        let len = (m.BaseAddress as usize + m.RegionSize).saturating_sub(p as usize).min(64 * 1024);
        let copy = known.then(|| std::slice::from_raw_parts(p as *const u8, len).to_vec());
        let _ = SHUnlockShared(p);
        copy
    }
}
fn words(b: &[u8]) -> String {
    let v: Vec<u16> = b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).take(260).collect();
    crate::util::text(&v)
}

/// What a message says about a window, as long as it is something new.
fn hear(steps: &mut HashMap<isize, u8>, m: u32, w: isize, l: isize, data: Option<&[u8]>, icon: impl FnOnce(isize) -> Option<Pixels>) -> Option<Said> {
    match m {
        VALUE => {
            let v = (l.clamp(0, FULL as isize) as f32 / FULL * STEPS).round();
            (steps.insert(w, v as u8) != Some(v as u8)).then_some(Said::Value(v / STEPS))
        }
        STAGE => {
            steps.remove(&w);
            Some(Said::Stage(Stage::from_flag(l as u32)))
        }
        BADGE if l == 0 => Some(Said::Badge(None)),
        BADGE => icon(l).map(|p| Said::Badge(Some(p.into()))),
        LABEL => Some(Said::Label(data.map(words).unwrap_or_default())),
        _ => None,
    }
}

/// Hand a message on the way it came. Whoever sent one waits until Explorer has answered, as always.
unsafe fn pass(to: HWND, m: u32, w: WPARAM, l: LPARAM, data: Option<&[u8]>) -> LRESULT {
    unsafe {
        let send = |l| {
            let mut out = 0usize;
            let done = SendMessageTimeoutW(to, m, w, l, SMTO_ABORTIFHUNG, 1500, Some(&mut out)).0 != 0;
            LRESULT(if done { out as isize } else { 0 })
        };
        if let Some(d) = data {
            let owner = crate::wins::pid(to);
            let copy = SHAllocShared(Some(d.as_ptr() as _), d.len() as u32, owner);
            if copy.is_invalid() {
                return LRESULT(0);
            }
            let r = send(LPARAM(copy.0 as isize));
            let _ = SHFreeShared(copy, owner);
            return r;
        }
        // A number from somewhere else would mean nothing over there.
        let plain = |v: isize| v.unsigned_abs() < 0x10000 || IsWindow(Some(hwnd(v))).as_bool();
        if !plain(w.0 as isize) || m != BADGE && !plain(l.0) {
            return LRESULT(0);
        }
        if InSendMessage().as_bool() {
            send(l)
        } else {
            let _ = PostMessageW(Some(to), m, w, l);
            LRESULT(0)
        }
    }
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_CLOSE => {
                let _ = DestroyWindow(h);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ if PLAIN.contains(&m) || SHARED.contains(&m) => {
                let data = if SHARED.contains(&m) && l.0 != 0 {
                    match shared(l) {
                        Some(d) => Some(d),
                        None => return LRESULT(0),
                    }
                } else {
                    None
                };
                let window = w.0 as isize;
                let icon = |i: isize| image::from_hicon(HICON(i as _));
                let (said, real) = HOST.with_borrow_mut(|host| {
                    let Some(host) = host else { return (None, None) };
                    if host.steps.len() > 256 {
                        host.steps.retain(|w, _| IsWindow(Some(hwnd(*w))).as_bool());
                    }
                    let said = hear(&mut host.steps, m, window, l.0, data.as_deref(), icon);
                    (said.map(|s| (host.post.clone(), s)), (host.real)())
                });
                if let Some((post, s)) = said {
                    post((window, s));
                }
                real.map_or(LRESULT(0), |to| pass(to, m, w, l, data.as_deref()))
            }
            _ => DefWindowProcW(h, m, w, l),
        }
    }
}

pub struct Band {
    pub window: isize,
    _guard: WatchGuard,
}
/// Open the window. It is up to the caller to let apps know of it.
pub fn start(post: Post<(isize, Said)>, real: Real) -> Option<Band> {
    let (tx, rx) = std::sync::mpsc::channel();
    let handle = std::thread::Builder::new()
        .name("band".into())
        .stack_size(256 * 1024)
        .spawn(move || unsafe {
            let open = || -> Result<HWND> {
                let hi: HINSTANCE = GetModuleHandleW(None)?.into();
                RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: hi, lpszClassName: w!("SheenBand"), ..Default::default() });
                CreateWindowExW(Default::default(), w!("SheenBand"), None, Default::default(), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(hi), None)
            };
            let Ok(h) = open() else { return };
            // Also when Sheen runs as administrator and the apps do not.
            for m in PLAIN.into_iter().chain(SHARED) {
                let _ = ChangeWindowMessageFilterEx(h, m, MSGFLT_ALLOW, None);
            }
            HOST.set(Some(Host { post, real, steps: HashMap::new() }));
            let _ = tx.send(id(h));
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).0 > 0 {
                DispatchMessageW(&m);
            }
            HOST.set(None);
        })
        .ok()?;
    let window = rx.recv().ok()?;
    let guard = WatchGuard::new(handle, move || unsafe {
        let _ = PostMessageW(Some(hwnd(window)), WM_CLOSE, WPARAM(0), LPARAM(0));
    });
    Some(Band { window, _guard: guard })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn none(_: isize) -> Option<Pixels> {
        None
    }
    #[test]
    fn only_steps_that_can_be_seen_are_news() {
        let mut s = HashMap::new();
        assert_eq!(hear(&mut s, VALUE, 7, 0x4000, None, none), Some(Said::Value(0.25)));
        assert_eq!(hear(&mut s, VALUE, 7, 0x4001, None, none), None);
        assert_eq!(hear(&mut s, VALUE, 8, 0x4001, None, none), Some(Said::Value(0.25)), "another window");
        assert_eq!(hear(&mut s, VALUE, 7, 0xfffe, None, none), Some(Said::Value(1.0)));
        assert_eq!(hear(&mut s, VALUE, 7, isize::MAX, None, none), None);
        assert_eq!(hear(&mut s, STAGE, 7, 0, None, none), Some(Said::Stage(None)));
        assert_eq!(hear(&mut s, VALUE, 7, 0xfffe, None, none), Some(Said::Value(1.0)), "it started over");
    }
    #[test]
    fn a_badge_comes_with_words() {
        let mut s = HashMap::new();
        let p = Pixels { w: 1, h: 1, bgra: vec![1, 2, 3, 255] };
        assert_eq!(hear(&mut s, BADGE, 7, 0x123, None, |i| (i == 0x123).then(|| p.clone())), Some(Said::Badge(Some(p.clone().into()))));
        assert_eq!(hear(&mut s, BADGE, 7, 0x123, None, none), None, "an icon that is gone already");
        assert_eq!(hear(&mut s, BADGE, 7, 0, None, none), Some(Said::Badge(None)));
        let text: Vec<u8> = "3 new\0junk".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(hear(&mut s, LABEL, 7, 1, Some(&text), none), Some(Said::Label("3 new".into())));
        assert_eq!(hear(&mut s, LABEL, 7, 0, None, none), Some(Said::Label(String::new())));
        assert_eq!(hear(&mut s, WM_USER + 50, 7, 8, None, none), None);
    }
}
