//! `perf <sheen.exe>`: processor time of the running program in a few situations.
#![allow(clippy::zombie_processes)]
use std::process::Command;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
fn wait(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}
fn used(h: HANDLE) -> f64 {
    let (mut a, mut b, mut k, mut u) = Default::default();
    unsafe { GetProcessTimes(h, &mut a, &mut b, &mut k, &mut u).unwrap() };
    let t = |f: FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
    (t(k) + t(u)) as f64 / 1e4
}
fn press(v: VIRTUAL_KEY) {
    for f in [KEYBD_EVENT_FLAGS(0), KEYEVENTF_KEYUP] {
        unsafe { SendInput(&[INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: v, dwFlags: f, ..Default::default() } } }], size_of::<INPUT>() as i32) };
        wait(40);
    }
}
fn sweep(secs: u64, y: i32, w: i32) {
    let t = Instant::now();
    let mut n = 0i32;
    while t.elapsed() < Duration::from_secs(secs) {
        n += 1;
        let x = w / 4 + (n % w).abs() / 2;
        unsafe {
            SendInput(
                &[INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: x * 65535 / w, dy: y, dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE, ..Default::default() } } }],
                size_of::<INPUT>() as i32,
            )
        };
        let s = Instant::now();
        while s.elapsed() < Duration::from_micros(1000) {
            std::hint::spin_loop();
        }
    }
    println!("    {n} moves");
}
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let exe = &args[1];
    let home = std::env::temp_dir().join(format!("sheen perf {}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("config.toml"), "[general]\nwelcomed = true\nupdates = false\n[bar]\norder = [\"disk\", \"memory\", \"cpu\", \"gpu\", \"status\", \"pill\", \"ai\", \"apps\"]\n").unwrap();
    let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let mut p = Command::new(exe).env("SHEEN_HOME", &home).spawn().unwrap();
    wait(12000);
    let me = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, p.id()).unwrap() };
    let mut was = used(me);
    let mut say = |what: &str| {
        let now = used(me);
        println!("RESULT {what}: {:.0} ms", now - was);
        was = now;
    };
    say("start");
    unsafe { SetCursorPos(w / 2, h / 3).unwrap() };
    wait(1500);
    say("(skip)");
    wait(15000);
    say("rest 15 s");
    for n in 0..3 {
        press(VK_LWIN);
        wait(4000);
        say(&format!("Start open 4 s, round {n}"));
        press(VK_LWIN);
        wait(1500);
        say("Start closing");
    }
    sweep(8, (h - 26) * 65535 / h, w);
    say("pointer over the bar 8 s");
    press(VK_LWIN);
    wait(2500);
    say("(skip)");
    sweep(8, (h / 2) * 65535 / h, w);
    say("pointer over Start 8 s");
    press(VK_LWIN);
    wait(1000);
    let mut t = Command::new(exe).arg("--tasks").env("SHEEN_HOME", &home).spawn().unwrap();
    wait(6000);
    let th = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, t.id()).unwrap() };
    unsafe { SetCursorPos(w / 2, 5).unwrap() };
    wait(1500);
    let a = used(th);
    wait(15000);
    println!("RESULT Task Manager 15 s: {:.0} ms", used(th) - a);
    println!("crash: {:?}", std::fs::read_to_string(home.join("crash.txt")).ok());
    unsafe {
        if let Ok(x) = FindWindowW(w!("SheenTasks"), None) {
            let _ = PostMessageW(Some(x), WM_CLOSE, Default::default(), Default::default());
        }
    }
    wait(1000);
    let _ = t.kill();
    let _ = Command::new(exe).arg("--quit").env("SHEEN_HOME", &home).status();
    let _ = p.wait();
}
