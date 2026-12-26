//! `perf <sheen.exe>`: processor time of the running program in a few situations.
#![allow(clippy::zombie_processes, dead_code)]
use std::process::Command;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
windows::core::link!("kernel32.dll" "system" fn QueryThreadCycleTime(h: HANDLE, c: *mut u64) -> BOOL);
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
fn threads(pid: u32) -> std::collections::BTreeMap<String, f64> {
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    let mut out = std::collections::BTreeMap::new();
    unsafe {
        let s = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0).unwrap();
        let mut e = THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let mut more = Thread32First(s, &mut e).is_ok();
        while more {
            if e.th32OwnerProcessID == pid {
                if let Ok(h) = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, e.th32ThreadID) {
                    let name = GetThreadDescription(h).ok().map_or(String::new(), |n| n.to_string().unwrap_or_default());
                    let mut c = 0u64;
                    let _ = QueryThreadCycleTime(h, &mut c);
                    *out.entry(if name.is_empty() { "other".into() } else { name }).or_default() += c as f64 / 1e6;
                    let _ = CloseHandle(h);
                }
            }
            more = Thread32Next(s, &mut e).is_ok();
        }
        let _ = CloseHandle(s);
    }
    out
}
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let exe = &args[1];
    let home = std::env::temp_dir().join(format!("sheen perf {}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("config.toml"), "[general]\nwelcomed = true\nupdates = false\n[bar]\norder = [\"disk\", \"memory\", \"cpu\", \"gpu\", \"status\", \"pill\", \"ai\", \"apps\"]\n").unwrap();
    let mut p = Command::new(exe).env("SHEEN_HOME", &home).spawn().unwrap();
    wait(10000);
    let was = threads(p.id());
    press(VK_LWIN);
    wait(5000);
    let now = threads(p.id());
    let mut v: Vec<_> = now.iter().map(|(k, v)| (k, v - was.get(k).unwrap_or(&0.0))).filter(|x| x.1 > 5.0).collect();
    v.sort_by(|a, b| b.1.total_cmp(&a.1));
    println!("RESULT first Start, millions of cycles: {}", v.iter().map(|(k, v)| format!("{k} {v:.0}")).collect::<Vec<_>>().join(", "));
    press(VK_LWIN);
    wait(1000);
    let _ = Command::new(exe).arg("--quit").env("SHEEN_HOME", &home).status();
    let _ = p.wait();
}
