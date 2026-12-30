//! A minimised window comes back with the shape it had, not smaller.
use sheen_platform::util::id;
use sheen_platform::wins;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

unsafe extern "system" fn plain(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, w, l) }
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
fn shape(h: HWND) -> (bool, RECT) {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(h, &mut r);
        (IsZoomed(h).as_bool(), r)
    }
}

#[test]
fn a_window_keeps_its_shape() -> Result<()> {
    unsafe {
        let hi: HINSTANCE = GetModuleHandleW(None)?.into();
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(plain), hInstance: hi, lpszClassName: w!("BackAgain"), ..Default::default() });
        let h = CreateWindowExW(Default::default(), w!("BackAgain"), w!("back"), WS_OVERLAPPEDWINDOW, 120, 90, 500, 380, None, None, Some(hi), None)?;
        for how in [SW_SHOWNORMAL, SW_MAXIMIZE] {
            let _ = ShowWindow(h, how);
            pump(300);
            let was = shape(h);
            assert_eq!(was.0, how == SW_MAXIMIZE);
            for time in 1..=2 {
                let _ = ShowWindow(h, SW_MINIMIZE);
                pump(300);
                assert!(IsIconic(h).as_bool());
                wins::activate(id(h));
                pump(700);
                assert!(!IsIconic(h).as_bool(), "it is back");
                assert_eq!(shape(h), was, "time {time}");
            }
        }
        let _ = DestroyWindow(h);
    }
    Ok(())
}
