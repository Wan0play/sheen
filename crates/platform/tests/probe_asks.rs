use std::process::Command;
use std::time::Duration;
use std::ffi::{c_char, c_int, c_void, CString};
use std::ptr::{null, null_mut};
#[link(name = "winsqlite3", kind = "raw-dylib")]
extern "system" {
    fn sqlite3_open_v2(path: *const c_char, db: *mut *mut c_void, flags: c_int, vfs: *const c_char) -> c_int;
    fn sqlite3_busy_timeout(db: *mut c_void, ms: c_int) -> c_int;
    fn sqlite3_exec(db: *mut c_void, sql: *const c_char, cb: *const c_void, arg: *mut c_void, err: *mut *mut c_char) -> c_int;
    fn sqlite3_close(db: *mut c_void) -> c_int;
}
fn path() -> std::path::PathBuf { std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join(r"Microsoft\Windows\Notifications\wpndatabase.db") }
#[allow(dead_code)]
fn exec(sql: &str) -> c_int {
    let (p, s) = (CString::new(path().to_string_lossy().as_bytes()).unwrap(), CString::new(sql).unwrap());
    let mut db = null_mut();
    unsafe { sqlite3_open_v2(p.as_ptr(), &mut db, 2, null()); sqlite3_busy_timeout(db, 500); let r = sqlite3_exec(db, s.as_ptr(), null(), null_mut(), null_mut()); sqlite3_close(db); r }
}
fn ps(s: &str) -> String {
    let o = Command::new("powershell").args(["-NoProfile", "-Command", s]).output().unwrap();
    format!("{}{}", String::from_utf8_lossy(&o.stdout).trim(), String::from_utf8_lossy(&o.stderr).trim()).replace("\r\n", " | ")
}
const HEAD: &str = "[Windows.UI.Notifications.ToastNotificationManager,Windows.UI.Notifications,ContentType=WindowsRuntime]>$null;[Windows.Data.Xml.Dom.XmlDocument,Windows.Data.Xml.Dom,ContentType=WindowsRuntime]>$null;$id='{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\WindowsPowerShell\\v1.0\\powershell.exe';$n=[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier($id);function T($k,$tag,$exp,$quiet){$x=New-Object Windows.Data.Xml.Dom.XmlDocument;$x.LoadXml(\"<toast><visual><binding template='ToastGeneric'><text>$k</text><text>body</text></binding></visual></toast>\");$t=[Windows.UI.Notifications.ToastNotification]::new($x);if($tag){$t.Tag=$tag};if($exp){$t.ExpirationTime=[DateTimeOffset]::Now.AddSeconds($exp)};if($quiet){$t.SuppressPopup=$true};$n.Show($t)};";
fn post(s: &str) { let r = ps(&format!("{HEAD}{s}")); if !r.is_empty() { println!("RESULT post said {r}"); } }
fn consent() { ps("foreach($r in 'HKCU:','HKLM:'){ foreach($k in 'userNotificationListener','userNotificationListener\\NonPackaged'){ $p=\"$r\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\$k\"; if(!(Test-Path $p)){New-Item $p -Force >$null}; Set-ItemProperty $p Value Allow } }"); }
fn wait(s: u64) { std::thread::sleep(Duration::from_secs(s)); }
use sheen_platform::notify::{self, ASKED, HOOK, Event};
use std::sync::{Arc, Mutex, atomic::Ordering::Relaxed};
#[test]
fn asks() {
    consent();
    post("1..16 | % { T \"seed$_\" }");
    wait(2);
    println!("RESULT may write there {}", exec("UPDATE HandlerSettings SET Value = Value"));
    *HOOK.lock().unwrap() = Some(|| { exec("UPDATE HandlerSettings SET Value = Value"); });
    let got = Arc::new(Mutex::new(std::collections::BTreeSet::new()));
    let g = got.clone();
    let _tx = notify::start(Arc::new(move |e| if let Event::All(v, _) = e { let mut g = g.lock().unwrap(); for n in v { g.insert(n.title); } }));
    let mut was = 0;
    let mut say = |what: &str| { let n = ASKED.load(Relaxed); println!("RESULT {what}: Windows asked {} times", n - was); was = n; };
    wait(2); say("start, 2 s");
    wait(8); say("next 8 s");
    wait(60); say("next 60 s");
    post("1..5 | % { T \"new$_\"; Start-Sleep 8 }"); say("5 notifications in 40 s");
    println!("RESULT of those seen {}", got.lock().unwrap().iter().filter(|t| t.starts_with("new")).count());
    wait(20); say("20 s after");
    notify::stop();
}
