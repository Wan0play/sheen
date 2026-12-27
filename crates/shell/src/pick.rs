//! Picking a file, and picking a colour from the screen.
use crate::jobs::{Link, Msg};
use sheen_core::color::Color;
use sheen_core::i18n::tr;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU8, Ordering::SeqCst};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Blocks, so call it on its own thread.
pub fn file() -> Option<String> {
    unsafe {
        CoUninitialize();
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
        let name = HSTRING::from(tr("Picture"));
        d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: PCWSTR(name.as_ptr()), pszSpec: w!("*.png;*.ico;*.jpg;*.jpeg;*.webp;*.bmp") }]).ok()?;
        d.Show(None).ok()?;
        d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok().map(sheen_platform::util::take)
    }
}

/// Where the pointer is while a colour is being picked: x above, y below.
static AT: AtomicI64 = AtomicI64::new(0);
static STATE: AtomicU8 = AtomicU8::new(IDLE);
static HOOK_TID: AtomicU32 = AtomicU32::new(0);
static SAW_DOWN: AtomicBool = AtomicBool::new(false);
const IDLE: u8 = 0;
const LOOKING: u8 = 1;
const TAKEN: u8 = 2;
const DROPPED: u8 = 3;

fn under(x: i32, y: i32) -> Color {
    unsafe {
        let dc = GetDC(None);
        let c = GetPixel(dc, x, y).0;
        ReleaseDC(None, dc);
        sheen_core::color::rgb((c & 0xff) << 16 | (c & 0xff00) | (c >> 16 & 0xff))
    }
}
fn finish(state: u8) -> LRESULT {
    STATE.store(state, SeqCst);
    unsafe { PostQuitMessage(0) };
    LRESULT(1)
}
// Reading a pixel can take a whole frame, and every movement of the mouse waits for this
// function. So it only writes down where the pointer is.
unsafe extern "system" fn mouse(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32 && l.0 != 0 && STATE.load(SeqCst) == LOOKING {
            let p = (*(l.0 as *const MSLLHOOKSTRUCT)).pt;
            AT.store((p.x as i64) << 32 | p.y as u32 as i64, SeqCst);
            match w.0 as u32 {
                // Both the press and the release are ours, so nothing under the pointer is clicked.
                WM_LBUTTONDOWN => {
                    SAW_DOWN.store(true, SeqCst);
                    return LRESULT(1);
                }
                WM_RBUTTONDOWN => return LRESULT(1),
                WM_LBUTTONUP => return finish(TAKEN),
                WM_RBUTTONUP => return finish(DROPPED),
                _ => {}
            }
        }
        CallNextHookEx(None, code, w, l)
    }
}
unsafe extern "system" fn keys(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32 && l.0 != 0 && (*(l.0 as *const KBDLLHOOKSTRUCT)).vkCode == VK_ESCAPE.0 as u32 {
            return finish(DROPPED);
        }
        CallNextHookEx(None, code, w, l)
    }
}

/// Follow the pointer until a click, Esc or the right button.
pub fn colour(link: &Link) {
    if STATE.compare_exchange(IDLE, LOOKING, SeqCst, SeqCst).is_err() {
        return;
    }
    SAW_DOWN.store(false, SeqCst);
    let (x, y) = sheen_platform::util::cursor();
    AT.store((x as i64) << 32 | y as u32 as i64, SeqCst);
    let Ok(hook_thread) = std::thread::Builder::new().name("colour hook".into()).stack_size(512 * 1024).spawn(|| unsafe {
        let mut m = MSG::default();
        let _ = PeekMessageW(&mut m, None, WM_USER, WM_USER, PM_NOREMOVE);
        HOOK_TID.store(GetCurrentThreadId(), SeqCst);
        let hooks = [SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), None, 0), SetWindowsHookExW(WH_KEYBOARD_LL, Some(keys), None, 0)];
        if hooks.iter().all(|h| h.is_ok()) {
            while GetMessageW(&mut m, None, 0, 0).0 > 0 {}
        } else {
            STATE.store(DROPPED, SeqCst);
        }
        for h in hooks.into_iter().flatten() {
            let _ = UnhookWindowsHookEx(h);
        }
        HOOK_TID.store(0, SeqCst);
    }) else {
        STATE.store(IDLE, SeqCst);
        return;
    };
    let link = link.clone();
    sheen_platform::util::thread("colour", move || {
        let mut last = None;
        let mut released_ticks = 0u8;
        loop {
            let mut state = STATE.load(SeqCst);
            if state == LOOKING && SAW_DOWN.load(SeqCst) {
                if unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) >= 0 } {
                    released_ticks = released_ticks.saturating_add(1);
                    if released_ticks >= 2 && STATE.compare_exchange(LOOKING, TAKEN, SeqCst, SeqCst).is_ok() {
                        let tid = HOOK_TID.load(SeqCst);
                        if tid != 0 {
                            unsafe {
                                let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
                            }
                        }
                        state = TAKEN;
                    }
                } else {
                    released_ticks = 0;
                }
            }
            let at = AT.load(SeqCst);
            let (x, y) = ((at >> 32) as i32, at as i32);
            if state == DROPPED {
                link.send(Msg::Picked(None));
                break;
            }
            // What is under a resting pointer may change as well.
            let now = (under(x, y), x, y, state == TAKEN);
            if last != Some(now) {
                last = Some(now);
                link.send(Msg::Picked(last));
            }
            if state == TAKEN {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(12));
        }
        let _ = hook_thread.join();
        STATE.store(IDLE, SeqCst);
    });
}
