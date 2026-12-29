//! Another program reports its progress the usual way, and it has to arrive both here and at Explorer's window.
use sheen_platform::band::{self, Said};
use std::sync::atomic::{AtomicIsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

static REAL: AtomicIsize = AtomicIsize::new(0);
static GOT: Mutex<Vec<(u32, isize, Vec<u8>)>> = Mutex::new(vec![]);

unsafe extern "system" fn plain(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, w, l) }
}
/// Stands in for the window of Explorer.
unsafe extern "system" fn real(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if m < WM_USER {
            return DefWindowProcW(h, m, w, l);
        }
        let mut data = vec![];
        if matches!(m - WM_USER, 76 | 77 | 80 | 81 | 85) && l.0 != 0 {
            let p = SHLockShared(HANDLE(l.0 as _), std::process::id());
            assert!(!p.is_null(), "+{}: not ours to read", m - WM_USER);
            data = std::slice::from_raw_parts(p as *const u8, 16).to_vec();
            let _ = SHUnlockShared(p);
        }
        GOT.lock().unwrap().push((m - WM_USER, l.0, data));
        LRESULT(0)
    }
}
unsafe fn window(class: PCWSTR, f: WNDPROC, message: bool, ex: WINDOW_EX_STYLE) -> Result<HWND> {
    unsafe {
        let hi: HINSTANCE = GetModuleHandleW(None)?.into();
        RegisterClassW(&WNDCLASSW { lpfnWndProc: f, hInstance: hi, lpszClassName: class, ..Default::default() });
        CreateWindowExW(ex, class, None, WS_POPUP, 0, 0, 0, 0, message.then_some(HWND_MESSAGE), None, Some(hi), None)
    }
}
fn pump(ms: u64) {
    let until = std::time::Instant::now() + std::time::Duration::from_millis(ms);
    let mut m = MSG::default();
    while std::time::Instant::now() < until {
        unsafe {
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

/// The other program. Does nothing unless the test below started it.
#[test]
fn child() -> Result<()> {
    if std::env::var_os("SHEEN_BAND_CHILD").is_none() {
        return Ok(());
    }
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let app = window(w!("BandApp"), Some(plain), false, Default::default())?;
        let t: ITaskbarList4 = CoCreateInstance(&TaskbarList, None, CLSCTX_ALL)?;
        t.HrInit()?;
        t.SetProgressValue(app, 1, 4)?;
        t.SetProgressState(app, TBPF_PAUSED)?;
        let icon = LoadIconW(None, IDI_WARNING)?;
        t.SetOverlayIcon(app, icon, w!("3 new"))?;
        t.SetThumbnailTooltip(app, w!("tip"))?;
        for _ in 0..200 {
            t.SetOverlayIcon(app, icon, w!("again and again"))?;
        }
        t.SetOverlayIcon(app, HICON::default(), None)?;
        t.SetProgressState(app, TBPF_NOPROGRESS)?;
        pump(100);
    }
    Ok(())
}

#[test]
#[ignore = "stands in front of the real taskbar; run on its own"]
fn arrives_here_and_at_explorers() -> Result<()> {
    unsafe {
        let r = window(w!("BandReal"), Some(real), true, Default::default())?;
        REAL.store(r.0 as isize, SeqCst);
        let heard: Arc<Mutex<Vec<Said>>> = Default::default();
        let to = heard.clone();
        let b = band::start(Arc::new(move |(_, s)| to.lock().unwrap().push(s)), || Some(HWND(REAL.load(SeqCst) as _))).expect("a window");
        let tray = window(w!("Shell_TrayWnd"), Some(plain), false, WS_EX_TOPMOST | WS_EX_TOOLWINDOW)?;
        SetPropW(tray, w!("TaskbandHWND"), Some(HANDLE(b.window as _)))?;
        SetWindowPos(tray, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE)?;
        assert_eq!(FindWindowW(w!("Shell_TrayWnd"), None)?, tray);
        let count = || {
            let mut n = 0;
            GetProcessHandleCount(GetCurrentProcess(), &mut n).unwrap();
            n
        };
        let before = count();
        let mut c = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", "child", "--nocapture"]).env("SHEEN_BAND_CHILD", "1").spawn().unwrap();
        while c.try_wait().unwrap().is_none() {
            pump(20);
        }
        assert!(c.wait().unwrap().success());
        pump(100);
        println!("handles: {before} before, {} after", count());
        let heard = heard.lock().unwrap();
        for s in heard.iter().take(12) {
            match s {
                Said::Badge(b) => println!("badge {:?}", b.as_ref().map(|p| (p.w, p.h))),
                s => println!("{s:?}"),
            }
        }
        let got = GOT.lock().unwrap();
        for g in got.iter().take(12) {
            println!("explorer: +{} {:x} {:02x?}", g.0, g.1, g.2);
        }
        assert_eq!(heard[0], Said::Value(0.25));
        assert_eq!(heard[1], Said::Stage(Some(sheen_core::marks::Stage::Paused)));
        assert!(matches!(&heard[2], Said::Badge(Some(p)) if p.w >= 16));
        assert_eq!(heard[3], Said::Label("3 new".into()));
        assert_eq!(heard.last(), Some(&Said::Stage(None)));
        assert!(heard.contains(&Said::Badge(None)));
        let say = |n: u32| got.iter().filter(|g| g.0 == n).count();
        assert_eq!((say(64), say(65), say(79), say(80)), (1, 2, 202, 1));
        assert!(got.iter().any(|g| g.0 == 85 && g.2.starts_with(b"3\0 \0n\0e\0w\0")));
        assert!(count() < before + 40, "what was shared is given back");
    }
    Ok(())
}
