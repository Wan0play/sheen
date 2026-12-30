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
use sheen_platform::sqlite::Db;
use windows::UI::Notifications::{Management::UserNotificationListener, NotificationKinds};
fn compare(what: &str) {
    let l = UserNotificationListener::Current().unwrap();
    let list = l.GetNotificationsAsync(NotificationKinds::Toast).unwrap().join().unwrap();
    let mut a: Vec<u32> = (&list).into_iter().map(|n| n.Id().unwrap()).collect();
    a.sort();
    let rows = Db::open(&path()).unwrap().rows(c"SELECT Id, Type, ExpiryTime, ArrivalTime, DataVersion, Tag, HandlerId FROM Notification ORDER BY Id", 0).unwrap();
    let mut b: Vec<u32> = rows.iter().filter(|r| r[1] == "toast").map(|r| r[0].parse().unwrap()).collect();
    b.sort();
    let (x, y): (Vec<_>, Vec<_>) = (a.iter().filter(|i| !b.contains(i)).collect(), b.iter().filter(|i| !a.contains(i)).collect());
    println!("RESULT {what}: Windows {} database {} only Windows {x:?} only database {y:?}", a.len(), b.len());
    for r in rows.iter().filter(|r| y.iter().any(|i| i.to_string() == r[0])).take(3) { println!("RESULT   {r:?}"); }
}
#[test]
fn sets() {
    consent();
    let _c = sheen_platform::util::CoInitGuard::mta();
    let l = UserNotificationListener::Current().unwrap();
    post("1..3 | % { T \"a$_\" }"); wait(1);
    for r in Db::open(&path()).unwrap().rows(c"SELECT sql FROM sqlite_master WHERE name IN ('Notification','HandlerSettings','NotificationHandler')", 0).unwrap() { println!("RESULT {}", r[0].replace(['\r', '\n'], " ")); }
    println!("RESULT handlers {:?}", Db::open(&path()).unwrap().rows(c"SELECT (SELECT count(*) FROM NotificationHandler), (SELECT count(*) FROM HandlerSettings)", 0));
    println!("RESULT kinds {:?}", Db::open(&path()).unwrap().rows(c"SELECT DISTINCT SettingKey, count(*) FROM HandlerSettings GROUP BY SettingKey", 0));
    compare("three");
    post("T 'gone' $null 6"); compare("one that expires"); wait(9); compare("after it expired");
    post("T 'quiet' $null $null $true"); compare("a quiet one");
    post("T 'x' 'tag'; T 'y' 'tag'"); compare("one replaced");
    post("1..25 | % { T \"m$_\" }"); compare("25 more at once"); wait(5); compare("5 s later");
    let list = l.GetNotificationsAsync(NotificationKinds::Toast).unwrap().join().unwrap();
    let id = list.GetAt(2).unwrap().Id().unwrap();
    println!("RESULT remove {:?}", l.RemoveNotification(id)); compare("one removed, at once"); wait(2); compare("2 s later");
    println!("RESULT one alone {:?}", l.GetNotification(list.GetAt(0).unwrap().Id().unwrap()).map(|n| n.Id()));
    println!("RESULT clear {:?}", l.ClearNotifications()); wait(3); compare("cleared through the listener");
    println!("RESULT {}", ps(&format!("{HEAD}[Windows.UI.Notifications.ToastNotificationManager]::History.Clear($id)"))); wait(2); compare("cleared by the app");
    ps("$p='HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Notifications\\Settings\\{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\WindowsPowerShell\\v1.0\\powershell.exe'; New-Item $p -Force >$null; Set-ItemProperty $p ShowInActionCenter 0 -Type DWord"); wait(1);
    post("T 'hidden'"); compare("not in the action center"); wait(8); compare("8 s later");
    ps("$p='HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Notifications\\Settings\\{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\WindowsPowerShell\\v1.0\\powershell.exe'; Set-ItemProperty $p Enabled 0 -Type DWord"); wait(1);
    post("T 'off'"); compare("switched off");
}
