//! Windows keeps the last picture of a minimised window, and ours have to show it.
use sheen_compose::Thumbs;
use sheen_shapes::rect;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

const RED: COLORREF = COLORREF(0x0000ff);
const GREY: COLORREF = COLORREF(0x202020);

unsafe extern "system" fn plain(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, w, l) }
}
unsafe fn window(class: PCWSTR, color: COLORREF, ex: WINDOW_EX_STYLE, style: WINDOW_STYLE, at: (i32, i32, i32, i32)) -> Result<HWND> {
    unsafe {
        let hi: HINSTANCE = GetModuleHandleW(None)?.into();
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(plain), hInstance: hi, lpszClassName: class, hbrBackground: CreateSolidBrush(color), ..Default::default() });
        let h = CreateWindowExW(ex, class, class, style, at.0, at.1, at.2, at.3, None, None, Some(hi), None)?;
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

#[test]
fn a_minimised_window_shows_its_last_picture() -> Result<()> {
    unsafe {
        let app = window(w!("PictureOf"), RED, Default::default(), WS_OVERLAPPEDWINDOW, (100, 100, 400, 300))?;
        pump(500);
        let _ = ShowWindow(app, SW_MINIMIZE);
        pump(700);
        assert!(IsIconic(app).as_bool());
        let host = window(w!("PictureHost"), GREY, WS_EX_TOPMOST | WS_EX_TOOLWINDOW, WS_POPUP, (500, 300, 300, 240))?;
        assert_eq!(seen(650, 420, GREY), GREY);
        let mut t = Thumbs::new(host.0 as isize);
        t.show(&[(app.0 as isize, rect(20.0, 20.0, 260.0, 200.0))], 9.0);
        assert_eq!(t.len(), 1);
        assert_eq!(seen(650, 430, RED), RED, "the picture it had");
        t.clear();
        assert_eq!(seen(650, 430, GREY), GREY);
        let _ = DestroyWindow(app);
        let _ = DestroyWindow(host);
    }
    Ok(())
}
