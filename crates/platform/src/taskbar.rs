//! Hiding the Windows taskbar, and always being able to bring it back.
//!
//! Before anything is hidden the original state is written to a file. As long as that file
//! exists the taskbar is ours to restore: on exit, by the guard process, or on the next start.
use crate::util::data_dir;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Threading::{GetCurrentProcessId, CREATE_NO_WINDOW};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn note() -> PathBuf {
    data_dir().join("taskbar.txt")
}

#[derive(Default)]
struct BarCache {
    valid: bool,
    bars: Vec<isize>,
}

static BAR_CACHE: Mutex<BarCache> = Mutex::new(BarCache { valid: false, bars: Vec::new() });

/// Invalidate the cached Explorer taskbar window list (e.g. on shell restart or display/settings change).
pub fn invalidate_bars() {
    let mut cache = BAR_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    cache.valid = false;
    cache.bars.clear();
}

fn scan_explorer_bars() -> Vec<isize> {
    let mut out = vec![];
    unsafe {
        for class in [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")] {
            let mut after = None;
            while let Ok(h) = FindWindowExW(None, after, class, None) {
                let mut pid = 0;
                GetWindowThreadProcessId(h, Some(&mut pid));
                if pid != GetCurrentProcessId() && crate::util::process_path(pid).is_some_and(|p| p.to_lowercase().ends_with("\\explorer.exe")) {
                    out.push(h.0 as isize);
                }
                after = Some(h);
            }
        }
    }
    out
}

fn cached_bars_with(cache: &mut BarCache, is_alive: impl Fn(isize) -> bool, scan: impl FnOnce() -> Vec<isize>) -> Vec<isize> {
    if cache.valid && !cache.bars.is_empty() && cache.bars.iter().all(|&h| is_alive(h)) {
        return cache.bars.clone();
    }
    let bars = scan();
    cache.bars = bars.clone();
    cache.valid = !bars.is_empty();
    bars
}

/// Explorer's taskbars. The tray host of this app has the same class name and must not be touched.
pub fn explorer_bars() -> Vec<HWND> {
    let mut cache = BAR_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    cached_bars_with(&mut cache, |h| unsafe { IsWindow(Some(crate::util::hwnd(h))).as_bool() }, scan_explorer_bars).into_iter().map(crate::util::hwnd).collect()
}

fn data(h: HWND) -> APPBARDATA {
    APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: h, ..Default::default() }
}
fn set_state(state: u32) -> bool {
    if let Some(h) = explorer_bars().first() {
        let mut d = data(*h);
        d.lParam = LPARAM(state as isize);
        unsafe { SHAppBarMessage(ABM_SETSTATE, &mut d) };
        true
    } else {
        false
    }
}

#[derive(Default)]
struct StateMachine {
    returned: bool,
}

impl StateMachine {
    fn cover(&self) {
        if self.returned || !hidden() {
            return;
        }
        for h in explorer_bars() {
            unsafe {
                if IsWindowVisible(h).as_bool() {
                    // Not waiting: if Explorer hangs, the bar must not hang with it.
                    let _ = ShowWindowAsync(h, SW_HIDE);
                }
            }
        }
    }

    fn hide(&mut self) {
        let state = (!hidden()).then(|| unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data(HWND::default())) } as u32);
        if state.is_some_and(|s| sheen_core::store::write_atomic(&note(), s.to_string().as_bytes()).is_err()) {
            return;
        }
        self.returned = false;
        RETURNED.store(false, SeqCst);
        // Out of sight first: that needs no answer.
        self.cover();
        if state.is_some() {
            set_state(ABS_AUTOHIDE);
            self.cover();
        }
    }

    fn cover_again(&mut self) {
        invalidate_bars();
        if !self.returned && hidden() {
            set_state(ABS_AUTOHIDE);
            self.cover();
        }
    }

    fn restore(&mut self) {
        let Ok(t) = std::fs::read_to_string(note()) else { return };
        invalidate_bars();
        let bars = explorer_bars();
        if bars.is_empty() {
            // Explorer is not running; it will start with a visible taskbar and the note stays for later.
            return;
        }
        self.returned = true;
        RETURNED.store(true, SeqCst);
        let show = || {
            for h in &bars {
                unsafe {
                    let _ = ShowWindowAsync(*h, SW_SHOWNA);
                }
            }
        };
        show();
        // Only delete note() if Explorer was still present when ABM_SETSTATE ran.
        if set_state(t.trim().parse().unwrap_or(ABS_ALWAYSONTOP)) {
            let _ = std::fs::remove_file(note());
        }
        // Another copy that is still running may have hidden it in the meantime.
        show();
    }
}

/// Serialized state machine worker so Explorer calls and taskbar transitions never race or block the UI.
fn ask(what: impl FnOnce(&mut StateMachine) + Send + 'static) {
    type Job = Box<dyn FnOnce(&mut StateMachine) + Send>;
    static ASKER: OnceLock<Sender<Job>> = OnceLock::new();
    let asker = ASKER.get_or_init(|| {
        let (tx, rx) = channel::<Job>();
        crate::util::thread("taskbar", move || {
            let mut sm = StateMachine::default();
            for job in rx {
                let _g = STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                job(&mut sm);
            }
        });
        tx
    });
    let _ = asker.send(Box::new(what));
}

/// Wait until all that was asked so far is done, but not for longer than that.
pub fn finish(time: Duration) -> bool {
    let (tx, rx) = channel();
    ask(move |_| {
        let _ = tx.send(());
    });
    let since = Instant::now();
    loop {
        match rx.recv_timeout(Duration::from_millis(5)) {
            Ok(()) => return true,
            Err(RecvTimeoutError::Timeout) if since.elapsed() < time => unsafe {
                // Explorer may be waiting for one of our windows itself. This lets them answer, and nothing else.
                let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE | PM_QS_SENDMESSAGE);
            },
            Err(_) => return false,
        }
    }
}

/// It is being given back, so nobody may hide it again.
static RETURNED: AtomicBool = AtomicBool::new(false);
static STATE_LOCK: Mutex<()> = Mutex::new(());

fn cover_unlocked() {
    if RETURNED.load(SeqCst) || !hidden() {
        return;
    }
    for h in explorer_bars() {
        unsafe {
            if IsWindowVisible(h).as_bool() {
                // Not waiting: if Explorer hangs, the bar must not hang with it.
                let _ = ShowWindowAsync(h, SW_HIDE);
            }
        }
    }
}

pub fn hidden() -> bool {
    note().exists()
}
pub fn hide() {
    ask(|sm| sm.hide());
}
/// Hide what Explorer has shown again.
pub fn cover() {
    let Ok(_g) = STATE_LOCK.try_lock() else { return };
    cover_unlocked();
}
/// After Explorer restarted: its new taskbar knows nothing of the old one.
pub fn cover_again() {
    invalidate_bars();
    cover();
    ask(|sm| sm.cover_again());
}
/// Put everything back, without waiting for Explorer longer than that. The guard does what is not done by then.
pub fn give_back(time: Duration) {
    ask(|sm| sm.restore());
    if !time.is_zero() {
        finish(time);
    }
}
/// Put everything back. Safe to call at any time, from any process, but it waits for Explorer.
pub fn restore() {
    let _g = STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut sm = StateMachine { returned: RETURNED.load(SeqCst) };
    sm.restore();
}

/// A taskbar that hides itself can come back stuck in view, until the pointer passes over it.
/// Called once things have calmed down after `restore`.
pub fn settle() {
    let stuck = || unsafe {
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        explorer_bars().into_iter().any(|h| {
            let mut r = RECT::default();
            let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let ok = IsWindowVisible(h).as_bool() && GetWindowRect(h, &mut r).is_ok() && GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m).as_bool();
            let s = m.rcMonitor;
            let inside = (r.right.min(s.right) - r.left.max(s.left)).max(0) * (r.bottom.min(s.bottom) - r.top.max(s.top)).max(0);
            // In use, or meant to be there: not stuck.
            ok && inside * 2 > (r.right - r.left) * (r.bottom - r.top) && !PtInRect(&r, p).as_bool()
        })
    };
    let state = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data(HWND::default())) } as u32;
    if state & ABS_AUTOHIDE != 0 && !hidden() && stuck() {
        set_state(ABS_ALWAYSONTOP);
        set_state(state);
    }
}

/// Whether Windows goes on keeping room for its taskbar although nobody sees it, and where: the room of a screen and the
/// place of its taskbar. That is so when the taskbar lies along another edge than the lower one. Windows cannot hide it
/// there by itself (2026), so it always keeps the room, and takes it back at once from whoever changes that.
/// `ours` tells what this bar keeps free on a monitor itself.
pub fn kept_free(ours: impl Fn(isize) -> Option<(bool, i32)>) -> Option<(sheen_core::room::Sides, sheen_core::room::Sides)> {
    if RETURNED.load(SeqCst) || !hidden() {
        return None;
    }
    let sides = |r: RECT| [r.left, r.top, r.right, r.bottom];
    explorer_bars().into_iter().find_map(|h| unsafe {
        let mut r = RECT::default();
        let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let on = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
        GetWindowRect(h, &mut r).ok()?;
        GetMonitorInfoW(on, &mut m).as_bool().then_some(())?;
        let (room, bar) = (sides(m.rcWork), sides(r));
        sheen_core::room::keeps(sides(m.rcMonitor), room, bar, ours(on.0 as isize)).then_some((room, bar))
    })
}

fn strip_rect(m: &crate::util::Monitor, top: bool, height: i32) -> (u32, RECT) {
    let (from, to) = if top { (m.y, m.y + height) } else { (m.y + m.h - height, m.y + m.h) };
    let edge = if top { ABE_TOP } else { ABE_BOTTOM };
    (edge, RECT { left: m.x, top: from, right: m.x + m.w, bottom: to })
}

fn place_rect(hwnd: isize, edge: u32, rc: RECT) {
    let mut d = data(crate::util::hwnd(hwnd));
    d.uEdge = edge;
    d.rc = rc;
    // No ABM_QUERYPOS: the bar's place is fixed, only the reservation matters.
    unsafe { SHAppBarMessage(ABM_SETPOS, &mut d) };
}

/// Windows gives the rectangle of a strip (`ABM_SETPOS`) to the process that owns `Shell_TrayWnd`
/// via `SHAllocShared`. When our tray host is in front (or starting up), calling `SHAppBarMessage`
/// from our own process makes `SHAllocShared` pass a raw in-process heap address that Explorer
/// cannot read when forwarded. Spawning `--strip` from a separate PID always forces a real
/// cross-process section handle with zero race against `tray::start`.
fn send_out(strip: [i64; 6]) {
    let Ok(exe) = std::env::current_exe() else { return };
    let Ok(mut child) = Command::new(exe).arg(PLACE).args(strip.map(|n| n.to_string())).creation_flags(CREATE_NO_WINDOW.0).spawn() else { return };
    // If Explorer hangs, so does whoever asks it, and the next request must not wait for that.
    let since = Instant::now();
    while matches!(child.try_wait(), Ok(None)) {
        if since.elapsed() > Duration::from_secs(3) {
            let _ = child.kill();
            let _ = child.wait();
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Reserves a strip along the screen edge, so maximised windows do not go under the bar.
pub struct Strip {
    hwnd: isize,
}
impl Strip {
    pub fn new(hwnd: isize, message: u32) -> Strip {
        ask(move |_| {
            let mut d = data(crate::util::hwnd(hwnd));
            d.uCallbackMessage = message;
            unsafe { SHAppBarMessage(ABM_NEW, &mut d) };
        });
        Strip { hwnd }
    }
    pub fn set(&self, m: &crate::util::Monitor, top: bool, height: i32) {
        let hwnd = self.hwnd;
        let (edge, rc) = strip_rect(m, top, height);
        ask(move |_| send_out([hwnd as i64, edge as i64, rc.left as i64, rc.top as i64, rc.right as i64, rc.bottom as i64]));
    }
}
impl Drop for Strip {
    fn drop(&mut self) {
        let h = self.hwnd;
        ask(move |_| {
            unsafe { SHAppBarMessage(ABM_REMOVE, &mut data(crate::util::hwnd(h))) };
        });
    }
}

/// How a second copy of the program is told to place a strip, see `place`.
pub const PLACE: &str = "--strip";

/// Helper entrypoint invoked by `send_out` when Sheen's own tray host owns the frontmost `Shell_TrayWnd`.
pub fn place(args: &[String]) {
    let n: Vec<i64> = args.iter().filter_map(|a| a.parse().ok()).collect();
    let [h, edge, left, top, right, bottom] = n[..] else { return };
    place_rect(h as isize, edge as u32, RECT { left: left as i32, top: top as i32, right: right as i32, bottom: bottom as i32 });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nobody_waits_for_an_explorer_that_does_not_answer() {
        let (tx, rx) = channel::<()>();
        let (done, order) = channel();
        let first = done.clone();
        ask(move |_| {
            let _ = rx.recv();
            let _ = first.send(1);
        });
        ask(move |_| {
            let _ = done.send(2);
        });
        assert!(!finish(Duration::from_millis(30)), "it is still busy, and we go on");
        drop(tx);
        assert!(finish(Duration::from_secs(5)));
        assert_eq!(order.iter().collect::<Vec<_>>(), [1, 2]);
    }

    #[test]
    fn explorer_bar_cache_hits_and_invalidates_when_hwnd_dies() {
        let mut cache = BarCache::default();
        let mut scans = 0usize;
        let b1 = cached_bars_with(
            &mut cache,
            |h| h == 10 || h == 20,
            || {
                scans += 1;
                vec![10, 20]
            },
        );
        assert_eq!(b1, vec![10, 20]);
        let b2 = cached_bars_with(
            &mut cache,
            |h| h == 10 || h == 20,
            || {
                scans += 1;
                vec![99]
            },
        );
        assert_eq!(b2, vec![10, 20]);
        assert_eq!(scans, 1);

        // When one cached bar dies, cache re-scans.
        let b3 = cached_bars_with(
            &mut cache,
            |h| h == 10,
            || {
                scans += 1;
                vec![30]
            },
        );
        assert_eq!(b3, vec![30]);
        assert_eq!(scans, 2);
    }

    #[test]
    fn strip_rect_computes_top_and_bottom_edges() {
        let m = crate::util::Monitor { id: 1, name: "M".into(), x: 100, y: 200, w: 1920, h: 1080, scale: 1.0, primary: true };
        let (e_top, r_top) = strip_rect(&m, true, 44);
        assert_eq!((e_top, r_top.left, r_top.top, r_top.right, r_top.bottom), (ABE_TOP, 100, 200, 2020, 244));
        let (e_bot, r_bot) = strip_rect(&m, false, 44);
        assert_eq!((e_bot, r_bot.left, r_bot.top, r_bot.right, r_bot.bottom), (ABE_BOTTOM, 100, 1236, 2020, 1280));
    }
}
