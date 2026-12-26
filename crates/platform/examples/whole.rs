//! `whole <sheen.exe> <folder for pictures> [game]`: the running program, with real browsers and a window like a game.
use sheen_platform::{image, util, wins};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn wait(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}
fn until<T>(ms: u64, mut f: impl FnMut() -> Option<T>) -> Option<T> {
    let t = Instant::now();
    loop {
        if let Some(x) = f() {
            return Some(x);
        }
        if t.elapsed() > Duration::from_millis(ms) {
            return None;
        }
        wait(10);
    }
}
fn class(h: HWND) -> String {
    let mut c = [0u16; 128];
    unsafe { GetClassNameW(h, &mut c) };
    util::text(&c)
}
fn front() -> String {
    let h = unsafe { GetForegroundWindow() };
    format!("{} “{}” of {}", class(h), wins::title(h.0 as isize), util::process_path(wins::pid(h)).map_or("?".into(), |p| util::file_stem(&p)))
}
fn press(keys: &[VIRTUAL_KEY]) {
    let k = |v: VIRTUAL_KEY, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: v, dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() }, ..Default::default() } },
    };
    for v in keys {
        unsafe { SendInput(&[k(*v, false)], size_of::<INPUT>() as i32) };
        wait(40);
    }
    for v in keys.iter().rev() {
        unsafe { SendInput(&[k(*v, true)], size_of::<INPUT>() as i32) };
        wait(40);
    }
}
fn click(x: i32, y: i32) {
    unsafe {
        let _ = SetCursorPos(x, y);
        wait(80);
        for f in [MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP] {
            SendInput(&[INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: f, ..Default::default() } } }], size_of::<INPUT>() as i32);
            wait(40);
        }
    }
}
fn shot(dir: &str, name: &str) {
    unsafe {
        let (w, h) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let b = CreateCompatibleBitmap(screen, w, h);
        let was = SelectObject(dc, b.into());
        let ok = BitBlt(dc, 0, 0, w, h, Some(screen), 0, 0, SRCCOPY).is_ok();
        SelectObject(dc, was);
        if let Some(mut p) = image::from_hbitmap(b).filter(|_| ok) {
            p.bgra.as_chunks_mut::<4>().0.iter_mut().for_each(|c| c[3] = 255);
            let _ = image::save_png(&std::path::Path::new(dir).join(name), &p);
        }
    }
}
fn find(name: PCWSTR) -> Option<HWND> {
    unsafe { FindWindowW(name, None).ok().filter(|h| !h.is_invalid() && IsWindowVisible(*h).as_bool()) }
}
fn alpha(h: HWND) -> Option<u8> {
    let mut a = 0;
    unsafe { GetLayeredWindowAttributes(h, None, Some(&mut a), None).ok().map(|_| a) }
}
fn dialog() -> Option<HWND> {
    let mut h = HWND::default();
    loop {
        h = unsafe { FindWindowExW(None, Some(h), w!("#32770"), None).ok().filter(|h| !h.is_invalid())? };
        if unsafe { IsWindowVisible(h).as_bool() } {
            return Some(h);
        }
    }
}
fn me(args: &[&str]) -> Child {
    let exe = std::env::current_exe().unwrap().with_file_name("asking.exe");
    wins::let_forward();
    Command::new(exe).args(args).stdout(Stdio::piped()).spawn().unwrap()
}
fn end(p: Child) -> String {
    String::from_utf8_lossy(&p.wait_with_output().unwrap().stdout).trim().chars().take(400).collect()
}
fn asked() -> Option<HWND> {
    until(15000, || find(w!("SheenAsk")))
}

fn main() {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let args: Vec<String> = std::env::args().collect();
    let (exe, pics) = (&args[1], &args[2]);
    let _ = std::fs::create_dir_all(pics);
    let home = std::env::temp_dir().join(format!("sheen home {}", std::process::id()));
    let up = std::env::temp_dir().join("uploads");
    let _ = std::fs::create_dir_all(up.join("sub"));
    for n in ["a first.txt", "b ż.txt", "c.txt"] {
        std::fs::write(up.join(n), "hello").unwrap();
    }
    let _ = std::fs::create_dir_all(&home);
    std::fs::write(home.join("config.toml"), "[general]\nwelcomed = true\nupdates = false\n[games]\nexes = [\"asking.exe\"]\n").unwrap();
    std::fs::write(home.join("files.json"), format!("{{\"asked\":{:?}}}", up.to_string_lossy())).unwrap();
    let mut sheen = Command::new(exe).env("SHEEN_HOME", &home).spawn().unwrap();
    wait(9000);
    println!("screen {:?}, sheen {:?}, in front {}", unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) }, sheen.try_wait(), front());
    shot(pics, "0-start.png");
    if args.get(3).is_none() {
        browsers(pics, &home);
        programs(pics);
    }
    game(pics);
    println!("crash: {:?}", std::fs::read_to_string(home.join("crash.txt")).ok().map(|s| s.chars().take(1500).collect::<String>()));
    let _ = Command::new(exe).arg("--quit").env("SHEEN_HOME", &home).status();
    let _ = sheen.wait();
}

fn browsers(pics: &str, home: &std::path::Path) {
    let page = std::env::temp_dir().join("page.html");
    std::fs::write(&page, "<title>empty</title><style>label{position:fixed;inset:0;background:#246}</style><label><input type=file multiple accept='.txt,.png' onchange=\"document.title='GOT '+[...this.files].map(f=>f.name+f.size).join('|')\" oncancel=\"document.title='CANCELLED'\"></label>").unwrap();
    for (name, exe) in [("edge", r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"), ("chrome", r"C:\Program Files\Google\Chrome\Application\chrome.exe")] {
        let data = home.join(name);
        let Ok(mut b) = Command::new(exe)
            .args(["--no-first-run", "--no-default-browser-check", "--disable-sync", "--window-position=40,40", "--window-size=900,650"])
            .arg(format!("--user-data-dir={}", data.display()))
            .arg(format!("--app=file:///{}", page.display().to_string().replace('\\', "/")))
            .spawn()
        else {
            println!("{name}: not here");
            continue;
        };
        let title = || {
            let mut h = HWND::default();
            loop {
                h = unsafe { FindWindowExW(None, Some(h), w!("Chrome_WidgetWin_1"), None).ok().filter(|h| !h.is_invalid())? };
                let t = wins::title(h.0 as isize);
                if unsafe { IsWindowVisible(h).as_bool() } && ["empty", "GOT", "CANCELLED"].iter().any(|s| t.contains(s)) {
                    return Some((h, t));
                }
            }
        };
        let w = until(30000, title);
        println!("{name}: window {w:?}");
        let Some((w, _)) = w else { continue };
        wait(2500);
        for how in ["one", "several", "cancel", "windows", "killed"] {
            wins::activate(w.0 as isize);
            wait(600);
            let mut r = RECT::default();
            unsafe { GetWindowRect(w, &mut r).unwrap() };
            click((r.left + r.right) / 2, (r.top + r.bottom) / 2 + 60);
            let t = Instant::now();
            let Some(a) = asked() else {
                println!("  {how}: no window of ours; in front {}", front());
                shot(pics, &format!("{name}-{how}-nothing.png"));
                press(&[VK_ESCAPE]);
                continue;
            };
            let ms = t.elapsed().as_millis();
            wait(1200);
            let d = dialog();
            println!("  {how}: ours after {ms} ms, titled “{}”, in front {}, the dialog's alpha {:?}", wins::title(a.0 as isize), front(), d.and_then(alpha));
            shot(pics, &format!("{name}-{how}.png"));
            match how {
                "one" => {
                    press(&[VK_DOWN]);
                    press(&[VK_DOWN]);
                    press(&[VK_RETURN]);
                }
                "several" => {
                    // The page is clicked meanwhile.
                    click(r.left + 30, r.bottom - 30);
                    wait(700);
                    println!("    after a click on the page, in front {}", front());
                    press(&[VK_CONTROL, VK_A]);
                    shot(pics, &format!("{name}-{how}-chosen.png"));
                    press(&[VK_RETURN]);
                }
                "cancel" => press(&[VK_ESCAPE]),
                "windows" => {
                    let mut c = RECT::default();
                    unsafe { GetWindowRect(a, &mut c).unwrap() };
                    click(c.right - 249 - 8, c.bottom - 29 - 8);
                    wait(1500);
                    println!("    the button for the dialog of Windows: in front {}, alpha {:?}, ours there {}", front(), d.and_then(alpha), find(w!("SheenAsk")).is_some());
                    shot(pics, &format!("{name}-{how}-back.png"));
                    press(&[VK_ESCAPE]);
                }
                _ => {
                    let _ = wins::end(wins::pid(a));
                    let seen = until(3000, || d.filter(|d| alpha(*d).is_none_or(|a| a == 255)));
                    println!("    ours was killed, the dialog is back: {}", seen.is_some());
                    wait(300);
                    shot(pics, &format!("{name}-{how}-back.png"));
                    press(&[VK_ESCAPE]);
                }
            }
            wait(1200);
            println!("    the page says “{}”, in front {}", title().map_or("?".into(), |t| t.1), front());
        }
        let _ = b.kill();
        wins::close(w.0 as isize);
        wait(1500);
    }
}

fn programs(pics: &str) {
    for kind in ["one", "many", "old", "extra", "save", "folder"] {
        let p = me(&[kind]);
        let a = until(5000, || find(w!("SheenAsk")));
        wait(900);
        println!("{kind}: ours {}, in front {}", a.is_some(), front());
        shot(pics, &format!("program-{kind}.png"));
        if a.is_some() {
            press(&[VK_END]);
            press(&[VK_RETURN]);
        } else {
            press(&[VK_ESCAPE]);
        }
        println!("  it got {}", end(p));
    }
}

fn game(pics: &str) {
    let mut p = me(&["window", "full"]);
    wait(5000);
    println!("game: in front {}", front());
    shot(pics, "game-1.png");
    for round in 0..3 {
        press(&[VK_LWIN]);
        wait(1500);
        println!("  Windows key, round {round}: {}", front());
        shot(pics, &format!("game-2-start-{round}.png"));
        if round == 1 {
            press(&[VK_LWIN]);
        } else {
            press(&[VK_ESCAPE]);
        }
        wait(1500);
        println!("  closed again: {}", front());
        shot(pics, &format!("game-3-closed-{round}.png"));
        wait(3000);
    }
    // Not ours to see, like the Windows key in a program that runs as administrator.
    press(&[VK_CONTROL, VK_ESCAPE]);
    for _ in 0..5 {
        wait(400);
        println!("    {}", front());
    }
    println!("  Start of Windows was opened: {}", front());
    shot(pics, "game-4-instead.png");
    press(&[VK_ESCAPE]);
    wait(1500);
    println!("  closed again: {}", front());
    press(&[VK_LWIN, VK_E]);
    wait(3000);
    println!("  Win+E: {}", front());
    shot(pics, "game-5-files.png");
    let _ = p.kill();
    if let Some(h) = find(w!("SheenFiles")) {
        wins::close(h.0 as isize);
    }
    wait(3000);
    println!("  over: {}", front());
    shot(pics, "game-6-over.png");
}
