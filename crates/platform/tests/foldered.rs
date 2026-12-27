use sheen_platform::foldered::{give_back, hold, shown};
use windows::core::w;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

#[test]
fn shown_returns_none_for_invalid_handle() {
    assert_eq!(shown(0), None);
}

#[test]
fn hold_deduplicates_and_restores_layered_style_accurately() {
    unsafe {
        let hi = GetModuleHandleW(None).unwrap();
        // Plain popup window without WS_EX_LAYERED.
        let w1 = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("Static"), w!("sheen-foldered-test-1"), WS_POPUP, 0, 0, 10, 10, None, None, Some(hi.into()), None).unwrap();
        let h1 = w1.0 as isize;
        assert!(hold(h1));
        assert!(!hold(h1), "second hold on same HWND must return false");
        assert_ne!(GetWindowLongPtrW(w1, GWL_EXSTYLE) & WS_EX_LAYERED.0 as isize, 0);
        give_back(h1);
        assert_eq!(GetWindowLongPtrW(w1, GWL_EXSTYLE) & WS_EX_LAYERED.0 as isize, 0, "give_back removes WS_EX_LAYERED we added");
        let _ = DestroyWindow(w1);

        // Pre-existing WS_EX_LAYERED window must retain WS_EX_LAYERED after give_back.
        let w2 = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED, w!("Static"), w!("sheen-foldered-test-2"), WS_POPUP, 0, 0, 10, 10, None, None, Some(hi.into()), None).unwrap();
        let h2 = w2.0 as isize;
        assert!(hold(h2));
        give_back(h2);
        assert_ne!(GetWindowLongPtrW(HWND(h2 as _), GWL_EXSTYLE) & WS_EX_LAYERED.0 as isize, 0, "pre-existing WS_EX_LAYERED must be preserved");
        let _ = DestroyWindow(w2);
    }
}
