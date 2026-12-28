//! Always-on-top pinning, drag-to-snap window hook, and batch window placement.
use crate::util::{hwnd, id, WatchGuard, WinEventGuard};
use crate::Post;
use sheen_core::{rect, Rect};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::HWINEVENTHOOK;
use windows::Win32::UI::WindowsAndMessaging::*;

fn rect_from_win32(r: RECT) -> Rect {
    rect(r.left as f32, r.top as f32, (r.right - r.left).max(0) as f32, (r.bottom - r.top).max(0) as f32)
}

fn is_cloaked(h: HWND) -> bool {
    let mut cloaked = 0u32;
    unsafe {
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as _, size_of::<u32>() as u32);
    }
    cloaked != 0
}

fn valid_target(r: Rect) -> bool {
    r.x.is_finite() && r.y.is_finite() && r.w.is_finite() && r.h.is_finite() && r.w > 0.0 && r.h > 0.0
}

/// Pins or unpins a window as Always-on-Top (`HWND_TOPMOST` / `HWND_NOTOPMOST`).
pub fn set_topmost(h_raw: isize, on: bool) -> bool {
    if h_raw == 0 {
        return false;
    }
    let h = hwnd(h_raw);
    unsafe {
        if !IsWindow(Some(h)).as_bool() || IsHungAppWindow(h).as_bool() {
            return false;
        }
        let after = if on { HWND_TOPMOST } else { HWND_NOTOPMOST };
        SetWindowPos(h, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE).is_ok()
    }
}

/// Returns whether a window currently carries `WS_EX_TOPMOST`.
pub fn is_topmost(h_raw: isize) -> bool {
    if h_raw == 0 {
        return false;
    }
    let h = hwnd(h_raw);
    unsafe {
        if !IsWindow(Some(h)).as_bool() {
            return false;
        }
        WINDOW_EX_STYLE(GetWindowLongW(h, GWL_EXSTYLE) as u32).contains(WS_EX_TOPMOST)
    }
}

/// Returns the visible frame rectangle of `hwnd` (preferring `DWMWA_EXTENDED_FRAME_BOUNDS`
/// when available and falling back to `GetWindowRect`).
pub fn window_rect(h_raw: isize) -> Option<Rect> {
    if h_raw == 0 {
        return None;
    }
    let h = hwnd(h_raw);
    unsafe {
        if !IsWindow(Some(h)).as_bool() {
            return None;
        }
        let mut ext = RECT::default();
        if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut ext as *mut _ as _, size_of::<RECT>() as u32).is_ok() && ext.right > ext.left && ext.bottom > ext.top {
            return Some(rect_from_win32(ext));
        }
        let mut raw = RECT::default();
        GetWindowRect(h, &mut raw).ok()?;
        Some(rect_from_win32(raw))
    }
}

/// Computes invisible DWM resize-border margins `[left, top, right, bottom]` between a raw
/// `GetWindowRect` and the visible `DWMWA_EXTENDED_FRAME_BOUNDS`.
pub fn dwm_frame_margins(win_rect: Rect, ext_bounds: Rect) -> [f32; 4] {
    [(ext_bounds.x - win_rect.x).max(0.0), (ext_bounds.y - win_rect.y).max(0.0), (win_rect.right() - ext_bounds.right()).max(0.0), (win_rect.bottom() - ext_bounds.bottom()).max(0.0)]
}

/// Expands a desired visible target rectangle by invisible DWM margins so the visible window
/// frame aligns pixel-perfectly with `visible`.
pub fn compensate_dwm_rect(visible: Rect, margins: [f32; 4]) -> Rect {
    let [l, t, r, b] = margins;
    rect((visible.x - l).round(), (visible.y - t).round(), (visible.w.max(0.0) + l + r).round(), (visible.h.max(0.0) + t + b).round())
}

fn query_margins(h: HWND) -> [f32; 4] {
    unsafe {
        if IsIconic(h).as_bool() || IsZoomed(h).as_bool() {
            return [0.0; 4];
        }
        let (mut raw, mut ext) = (RECT::default(), RECT::default());
        if GetWindowRect(h, &mut raw).is_ok()
            && DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut ext as *mut _ as _, size_of::<RECT>() as u32).is_ok()
            && ext.right > ext.left
            && ext.bottom > ext.top
        {
            return dwm_frame_margins(rect_from_win32(raw), rect_from_win32(ext));
        }
    }
    [0.0; 4]
}

/// Batch-applies DWM-border-compensated window rectangles using `BeginDeferWindowPos` /
/// `DeferWindowPos` / `EndDeferWindowPos`, safely skipping minimized, hung, hidden, or cloaked
/// windows. Falls back per-window if a privileged window aborts the batch.
pub fn apply_layout(placements: &[(isize, Rect)]) {
    if placements.is_empty() {
        return;
    }
    let mut ready: Vec<(HWND, Rect)> = Vec::with_capacity(placements.len());
    for &(h_raw, target) in placements {
        if h_raw == 0 || !valid_target(target) {
            continue;
        }
        let h = hwnd(h_raw);
        unsafe {
            if !IsWindow(Some(h)).as_bool() || !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() || IsHungAppWindow(h).as_bool() || is_cloaked(h) {
                continue;
            }
            if IsZoomed(h).as_bool() {
                let _ = ShowWindowAsync(h, SW_RESTORE);
            }
            let compensated = compensate_dwm_rect(target, query_margins(h));
            ready.push((h, compensated));
        }
    }
    if ready.is_empty() {
        return;
    }

    const FLAGS: SET_WINDOW_POS_FLAGS = SET_WINDOW_POS_FLAGS(SWP_NOZORDER.0 | SWP_NOACTIVATE.0 | SWP_NOOWNERZORDER.0);
    unsafe {
        if let Ok(mut cur) = BeginDeferWindowPos(ready.len() as i32) {
            let mut ok = true;
            for &(h, r) in &ready {
                match DeferWindowPos(cur, h, None, r.x as i32, r.y as i32, r.w as i32, r.h as i32, FLAGS) {
                    Ok(next) => cur = next,
                    Err(_) => {
                        // On DeferWindowPos failure Windows invalidates `cur`; do not call EndDeferWindowPos.
                        ok = false;
                        break;
                    }
                }
            }
            if ok && EndDeferWindowPos(cur).is_ok() {
                return;
            }
        }
        // Per-window fallback if a batch entry failed (e.g. an elevated window).
        for &(h, r) in &ready {
            let _ = SetWindowPos(h, None, r.x as i32, r.y as i32, r.w as i32, r.h as i32, FLAGS | SWP_ASYNCWINDOWPOS);
        }
    }
}

/// Event emitted when a real top-level window begins or finishes a move/size loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveEvent {
    Start { hwnd: isize },
    End { hwnd: isize },
}

fn map_move_event(ev: u32, h_raw: isize) -> Option<MoveEvent> {
    if h_raw == 0 {
        return None;
    }
    match ev {
        EVENT_SYSTEM_MOVESIZESTART => Some(MoveEvent::Start { hwnd: h_raw }),
        EVENT_SYSTEM_MOVESIZEEND => Some(MoveEvent::End { hwnd: h_raw }),
        _ => None,
    }
}

thread_local! {
    static MOVE_POST: RefCell<Option<Post<MoveEvent>>> = const { RefCell::new(None) };
}

unsafe extern "system" fn move_hook(_: HWINEVENTHOOK, ev: u32, h: HWND, obj: i32, child: i32, _: u32, _: u32) {
    if obj != OBJID_WINDOW.0 || child != 0 || h.is_invalid() {
        return;
    }
    if unsafe { !IsWindow(Some(h)).as_bool() || GetAncestor(h, GA_ROOT) != h } {
        return;
    }
    let Some(event) = map_move_event(ev, id(h)) else {
        return;
    };
    MOVE_POST.with_borrow(|slot| {
        if let Some(cb) = slot {
            cb(event);
        }
    });
}

/// Zero-polling WinEvent watcher for `EVENT_SYSTEM_MOVESIZESTART..=EVENT_SYSTEM_MOVESIZEEND`.
///
/// Runs a dedicated Win32 message thread blocked in `GetMessageW` and cleanly unhooks and joins
/// on `Drop`.
pub struct MoveWatcher {
    guard: WatchGuard,
    active: bool,
}

impl MoveWatcher {
    /// Starts watching system window move/size events, invoking `post` on start and end.
    pub fn start(post: Post<MoveEvent>) -> Self {
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<(u32, bool)>();
        let stopped = Arc::new(AtomicBool::new(false));
        let stopped_w = stopped.clone();
        let Ok(handle) = std::thread::Builder::new().name("pip-move-watch".into()).stack_size(256 * 1024).spawn(move || unsafe {
            let mut msg = MSG::default();
            // Create the thread message queue before publishing `tid` so `WM_QUIT` never races.
            let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
            let tid = GetCurrentThreadId();
            if stopped_w.load(Relaxed) {
                let _ = ready_tx.send((tid, false));
                return;
            }
            MOVE_POST.set(Some(post));
            let hook = WinEventGuard::install(EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_MOVESIZEEND, Some(move_hook), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
            let active = hook.is_some();
            let _ = ready_tx.send((tid, active));
            if active {
                while !stopped_w.load(Relaxed) && GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                    DispatchMessageW(&msg);
                }
            }
            drop(hook);
            MOVE_POST.set(None);
        }) else {
            return Self { guard: WatchGuard::empty(), active: false };
        };
        let (tid, active) = ready_rx.recv().unwrap_or((0, false));
        let guard = WatchGuard::new(handle, move || {
            stopped.store(true, Relaxed);
            if tid != 0 {
                unsafe {
                    let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
                }
            }
        });
        Self { guard, active }
    }

    /// Convenience constructor accepting any `Send + Sync + 'static` callback.
    pub fn new(on_event: impl Fn(MoveEvent) + Send + Sync + 'static) -> Self {
        Self::start(Arc::new(on_event))
    }

    /// Returns whether the WinEvent hook installed successfully.
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Explicitly unhooks and joins the background watcher thread.
    pub fn stop(mut self) {
        self.guard.stop_mut();
        self.active = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::w;

    #[test]
    fn dwm_frame_margins_and_compensation_align_visible_edges() {
        let raw = rect(93.0, 100.0, 814.0, 607.0);
        let ext = rect(100.0, 100.0, 800.0, 600.0);
        let margins = dwm_frame_margins(raw, ext);
        assert_eq!(margins, [7.0, 0.0, 7.0, 7.0]);

        let desired = rect(0.0, 0.0, 960.0, 1080.0);
        let compensated = compensate_dwm_rect(desired, margins);
        assert_eq!(compensated, rect(-7.0, 0.0, 974.0, 1087.0));

        // Inverted/negative deltas clamp to zero safely.
        assert_eq!(dwm_frame_margins(ext, raw), [0.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn map_move_event_emits_only_for_movesize_start_and_end() {
        assert_eq!(map_move_event(EVENT_SYSTEM_MOVESIZESTART, 42), Some(MoveEvent::Start { hwnd: 42 }));
        assert_eq!(map_move_event(EVENT_SYSTEM_MOVESIZEEND, 42), Some(MoveEvent::End { hwnd: 42 }));
        assert_eq!(map_move_event(EVENT_SYSTEM_MOVESIZESTART, 0), None);
        assert_eq!(map_move_event(EVENT_SYSTEM_FOREGROUND, 42), None);
    }

    #[test]
    fn invalid_handles_and_empty_layouts_are_safe() {
        assert!(!is_topmost(0));
        assert!(!set_topmost(0, true));
        assert_eq!(window_rect(0), None);
        apply_layout(&[]);
        apply_layout(&[(0, rect(0.0, 0.0, 400.0, 300.0))]);
    }

    #[test]
    fn topmost_and_window_rect_work_on_real_hidden_window() {
        struct TempWin(HWND);
        impl Drop for TempWin {
            fn drop(&mut self) {
                if !self.0.is_invalid() {
                    unsafe {
                        let _ = DestroyWindow(self.0);
                    }
                }
            }
        }
        let h = unsafe { CreateWindowExW(WS_EX_TOOLWINDOW, w!("STATIC"), w!(""), WS_POPUP, 120, 140, 320, 240, None, None, None, None) }.expect("temp window");
        let _guard = TempWin(h);
        let raw = id(h);

        assert!(!is_topmost(raw));
        assert!(set_topmost(raw, true));
        assert!(is_topmost(raw));
        assert!(set_topmost(raw, false));
        assert!(!is_topmost(raw));
        assert_eq!(window_rect(raw), Some(rect(120.0, 140.0, 320.0, 240.0)));
    }

    #[test]
    fn move_watcher_starts_and_drops_cleanly() {
        let watcher = MoveWatcher::new(|_| {});
        assert!(watcher.is_active());
        watcher.stop();
    }
}
