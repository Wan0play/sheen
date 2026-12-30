//! A window behind another one is looked at in full, and the screen has to show it, and then the other one again.
use sheen_platform::peek::{self, Peek};
use sheen_platform::util::{self, id};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::UI::WindowsAndMessaging::*;

const RED: COLORREF = COLORREF(0x0000ff);
const BLUE: COLORREF = COLORREF(0xff0000);

unsafe extern "system" fn plain(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, w, l) }
}
unsafe fn window(class: PCWSTR, color: COLORREF, ex: WINDOW_EX_STYLE, at: (i32, i32, i32, i32)) -> Result<HWND> {
    unsafe {
        let hi: HINSTANCE = GetModuleHandleW(None)?.into();
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(plain), hInstance: hi, lpszClassName: class, hbrBackground: CreateSolidBrush(color), ..Default::default() });
        let h = CreateWindowExW(ex, class, class, WS_OVERLAPPEDWINDOW, at.0, at.1, at.2, at.3, None, None, Some(hi), None)?;
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        let _ = UpdateWindow(h);
        Ok(h)
    }
}
fn pump(ms: u64) {
    let until = Instant::now() + Duration::from_millis(ms);
    let mut m = MSG::default();
    while Instant::now() < until {
        unsafe {
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}
/// What the screen shows at a point, once it is this colour or time is up.
fn seen(x: i32, y: i32, wanted: COLORREF) -> COLORREF {
    let began = Instant::now();
    loop {
        pump(50);
        let c = unsafe {
            let dc = GetDC(None);
            let c = GetPixel(dc, x, y);
            ReleaseDC(None, dc);
            c
        };
        if c == wanted || began.elapsed() > Duration::from_secs(3) {
            return c;
        }
    }
}

/// The switch of Windows, on for as long as the test runs. Servers have it off.
struct Switch(Option<u32>);
impl Switch {
    fn on() -> Switch {
        let was = util::reg_u32(HKEY_CURRENT_USER, peek::KEY, peek::SWITCH);
        util::reg_set_u32(HKEY_CURRENT_USER, peek::KEY, peek::SWITCH, 1).expect("the switch of Windows");
        Switch(was)
    }
}
impl Drop for Switch {
    fn drop(&mut self) {
        match self.0 {
            Some(v) => drop(util::reg_set_u32(HKEY_CURRENT_USER, peek::KEY, peek::SWITCH, v)),
            None => util::reg_delete(HKEY_CURRENT_USER, peek::KEY, peek::SWITCH),
        }
    }
}

/// The program that dies in the middle of it. Does nothing unless the test below started it.
#[test]
fn child() -> Result<()> {
    let Some(below) = std::env::var("SHEEN_PEEK_CHILD").ok().and_then(|h| h.parse::<isize>().ok()) else { return Ok(()) };
    let bar = unsafe { window(w!("PeekChild"), BLUE, WS_EX_TOPMOST | WS_EX_TOOLWINDOW, (600, 500, 200, 100))? };
    let mut p = Peek::default();
    assert!(p.show(below, id(bar)));
    assert_eq!(seen(300, 280, RED), RED, "shown by the other program");
    std::process::abort();
}

#[test]
fn a_covered_window_is_shown_and_covered_again() -> Result<()> {
    unsafe {
        let below = window(w!("PeekBelow"), RED, WS_EX_TOOLWINDOW, (100, 100, 400, 300))?;
        let over = window(w!("PeekOver"), BLUE, WS_EX_TOOLWINDOW, (100, 100, 400, 300))?;
        let bar = window(w!("PeekBar"), BLUE, WS_EX_TOPMOST | WS_EX_TOOLWINDOW, (600, 500, 200, 100))?;
        let _ = SetWindowPos(over, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        let on = BOOL(1);
        DwmSetWindowAttribute(bar, DWMWA_EXCLUDED_FROM_PEEK, &on as *const _ as _, 4)?;
        assert_eq!(seen(300, 280, BLUE), BLUE, "the window in front, before");

        let mut p = Peek::default();
        assert!(p.end(), "nothing to end");
        if !peek::allowed() {
            assert!(!p.show(id(below), id(bar)), "Windows has it switched off");
            assert_eq!(p.window(), None);
        }
        let _on = Switch::on();
        assert!(peek::allowed());
        assert!(p.show(id(below), id(bar)), "Windows refused");
        assert_eq!(p.window(), Some(id(below)));
        assert_eq!(seen(300, 280, RED), RED, "the window behind it, in full");
        assert_eq!(seen(700, 570, BLUE), BLUE, "the bar stays");
        assert!(p.end());
        assert_eq!(p.window(), None);
        assert_eq!(seen(300, 280, BLUE), BLUE, "the window in front, afterwards");

        // Whoever is left behind by a crash can bring the others back, as the guard does.
        let me = std::env::current_exe().expect("this program");
        let mut other = std::process::Command::new(me).args(["child", "--exact"]).env("SHEEN_PEEK_CHILD", id(below).to_string()).spawn().expect("the other program");
        while matches!(other.try_wait(), Ok(None)) {
            pump(20);
        }
        assert_eq!(seen(300, 280, RED), RED, "it got that far, and Windows leaves it that way");
        peek::clear();
        assert_eq!(seen(300, 280, BLUE), BLUE, "brought back from here");

        // One that is minimised has no place on the screen, and is shown in the one it will have.
        let _ = ShowWindow(below, SW_SHOWMINNOACTIVE);
        pump(600);
        assert!(p.show(id(below), id(bar)), "Windows refused a minimised one");
        assert_eq!(seen(300, 280, RED), RED, "a minimised window, in full");
        drop(p);
        assert_eq!(seen(300, 280, BLUE), BLUE, "it ends with whoever asked for it");

        let mut p = Peek::default();
        for h in [below, over, bar] {
            let _ = DestroyWindow(h);
        }
        assert!(!p.show(id(below), 0), "a window that is gone");
        assert_eq!(p.window(), None);
    }
    Ok(())
}
