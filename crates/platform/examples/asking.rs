//! Try the dialogs in which programs ask for files: `asking` opens each kind in a second process and answers it.
use sheen_platform::{asking, util};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Controls::Dialogs::*;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn ask(kind: &str) -> Result<Vec<String>> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        if kind == "old" {
            let mut b = [0u16; 4096];
            let mut o = OPENFILENAMEW {
                lStructSize: size_of::<OPENFILENAMEW>() as u32,
                lpstrFile: PWSTR(b.as_mut_ptr()),
                nMaxFile: 4096,
                lpstrFilter: w!("Text\0*.txt\0All\0*.*\0"),
                Flags: OFN_EXPLORER | OFN_FILEMUSTEXIST,
                ..Default::default()
            };
            let ok = GetOpenFileNameW(&mut o).as_bool();
            return Ok(if ok { vec![util::text(&b)] } else { vec!["cancelled".into()] });
        }
        if kind == "save" {
            let d: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_ALL)?;
            d.Show(None)?;
            return Ok(vec![]);
        }
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL)?;
        let f = [COMDLG_FILTERSPEC { pszName: w!("Custom Files"), pszSpec: w!("*.txt;*.png") }, COMDLG_FILTERSPEC { pszName: w!("All Files"), pszSpec: w!("*.*") }];
        d.SetFileTypes(&f)?;
        let o = d.GetOptions()?;
        d.SetOptions(
            o | match kind {
                "many" => FOS_ALLOWMULTISELECT,
                "folder" => FOS_PICKFOLDERS,
                _ => Default::default(),
            },
        )?;
        if kind == "extra" {
            let c: IFileDialogCustomize = d.cast()?;
            c.AddCheckButton(77, w!("Read only"), true)?;
            c.AddComboBox(78)?;
            c.AddControlItem(78, 1, w!("UTF-8"))?;
        }
        d.Show(None)?;
        let v = d.GetResults()?;
        (0..v.GetCount()?).map(|i| Ok(v.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?.to_string().unwrap_or_default())).collect()
    }
}
unsafe extern "system" fn each(h: HWND, _: LPARAM) -> BOOL {
    unsafe {
        let (mut c, mut t) = ([0u16; 64], [0u16; 80]);
        GetClassNameW(h, &mut c);
        GetWindowTextW(h, &mut t);
        println!("    {} #{:x} in {:?} shown {} “{}”", util::text(&c), GetDlgCtrlID(h), GetDlgCtrlID(GetParent(h).unwrap_or_default()), IsWindowVisible(h).as_bool(), util::text(&t));
    }
    true.into()
}
static FOUND: std::sync::Mutex<Option<(isize, bool, bool)>> = std::sync::Mutex::new(None);
unsafe extern "system" fn hook(_: HWINEVENTHOOK, _: u32, h: HWND, obj: i32, child: i32, _: u32, _: u32) {
    if obj == 0 && child == 0 {
        let mut c = [0u16; 64];
        unsafe { GetClassNameW(h, &mut c) };
        if util::text(&c) == "#32770" {
            let one = asking::is_one(h.0 as isize);
            let held = one && asking::hold(h.0 as isize);
            FOUND.lock().unwrap().get_or_insert((h.0 as isize, one, held));
        }
    }
}
/// Something that fills the screen like a game, or a window to belong to.
fn own_window(full: bool) {
    unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        unsafe { DefWindowProcW(h, m, w, l) }
    }
    unsafe {
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let c = WNDCLASSW {
            lpfnWndProc: Some(proc),
            lpszClassName: w!("FakeGame"),
            hbrBackground: windows::Win32::Graphics::Gdi::GetSysColorBrush(windows::Win32::Graphics::Gdi::COLOR_HOTLIGHT),
            ..Default::default()
        };
        RegisterClassW(&c);
        let (cx, cy) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        let h = CreateWindowExW(Default::default(), w!("FakeGame"), w!("Fake game"), if full { WS_POPUP } else { WS_OVERLAPPEDWINDOW } | WS_VISIBLE, 0, 0, cx, cy, None, None, None, None).unwrap();
        util::earn_foreground();
        let _ = SetForegroundWindow(h);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
    }
}
fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|k| k == "window") {
        return own_window(args.get(2).is_some_and(|k| k == "full"));
    }
    if let Some(k) = args.get(1) {
        println!("{:?}", ask(k));
        return;
    }
    util::thread("events", || unsafe {
        SetWinEventHook(EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW, None, Some(hook), 0, 0, WINEVENT_OUTOFCONTEXT);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {}
    });
    std::thread::sleep(Duration::from_millis(500));
    let dir = std::env::temp_dir();
    let make = |n: &str| {
        let p = dir.join(n);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "x").unwrap();
        p.to_string_lossy().into_owned()
    };
    let (a, b, c) = (make("ask ż\\one two.txt"), make("ask ż\\b.png"), make("other\\c.pdf"));
    let many: Vec<String> = (0..60).map(|n| make(&format!("a folder with quite a long name so that the line gets long\\file number {n}.txt"))).collect();
    let runs: Vec<(&str, Vec<String>)> = vec![
        ("one", vec![a.clone()]),
        ("one", vec![c.clone()]),
        ("one", vec![a.clone(), b.clone()]),
        ("many", vec![a.clone(), b.clone()]),
        ("many", vec![a.clone(), c.clone()]),
        ("many", many),
        ("one", vec![]),
        ("one", vec!["C:\\not there.txt".into()]),
        ("old", vec![a.clone()]),
        ("extra", vec![a.clone()]),
        ("folder", vec![]),
        ("save", vec![]),
    ];
    let mut seen = vec![];
    for (kind, files) in runs {
        FOUND.lock().unwrap().take();
        let at = Instant::now();
        let mut p = std::process::Command::new(std::env::current_exe().unwrap()).arg(kind).stdout(std::process::Stdio::piped()).spawn().unwrap();
        let found = loop {
            if let Some(f) = *FOUND.lock().unwrap() {
                break Some(f);
            }
            if at.elapsed() > Duration::from_secs(20) {
                break None;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        println!("{kind}: {found:?} after {} ms", at.elapsed().as_millis());
        let Some((h, one, _)) = found else {
            let _ = p.kill();
            continue;
        };
        let t = Instant::now();
        println!("  {:?}, read in {} ms", asking::read(h), t.elapsed().as_millis());
        if !seen.contains(&kind) {
            seen.push(kind);
            unsafe {
                let _ = EnumChildWindows(Some(HWND(h as *mut _)), Some(each), LPARAM(0));
            }
        }
        if !one {
            asking::cancel(h);
            let _ = p.kill();
            continue;
        }
        let t = Instant::now();
        let ok = if files.is_empty() { asking::cancel(h) } else { asking::answer(h, &files) };
        println!("  {} asked, taken {ok} in {} ms", files.len(), t.elapsed().as_millis());
        if !ok {
            asking::give_back(h);
            let _ = p.kill();
        }
        let out = p.wait_with_output().unwrap();
        let out = String::from_utf8_lossy(&out.stdout).trim().to_string();
        println!("  the program got {} characters: {}", out.len(), out.chars().take(300).collect::<String>());
    }
}
