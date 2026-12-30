use sheen_platform::notify::{self, Event, Note};
use std::collections::BTreeMap;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
fn ps(s: &str) -> String {
    let o = Command::new("powershell").args(["-NoProfile", "-Command", s]).output().unwrap();
    format!("{}{}", String::from_utf8_lossy(&o.stdout).trim(), String::from_utf8_lossy(&o.stderr).trim()).replace("\r\n", " | ")
}
fn ms() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64 }
/// Bytes and writes of the notification service, and of every other service host together.
fn io() -> (i64, i64, i64) {
    let t = ps("$i=(Get-CimInstance Win32_Service | ? { $_.Name -like 'WpnUserService_*' }).ProcessId; $a=Get-CimInstance Win32_Process; $p=$a | ? ProcessId -eq $i; $o=($a | ? { $_.Name -eq 'svchost.exe' -and $_.ProcessId -ne $i } | measure WriteTransferCount -Sum).Sum; \"$($p.WriteOperationCount) $($p.WriteTransferCount) $o\"");
    let mut v = t.split_whitespace().filter_map(|x| x.parse().ok());
    let r = (v.next().unwrap_or(-1), v.next().unwrap_or(-1), v.next().unwrap_or(-1));
    if r.1 < 0 { println!("RESULT io? {t}"); }
    r
}
const HEAD: &str = "[Windows.UI.Notifications.ToastNotificationManager,Windows.UI.Notifications,ContentType=WindowsRuntime]>$null;[Windows.Data.Xml.Dom.XmlDocument,Windows.Data.Xml.Dom,ContentType=WindowsRuntime]>$null;$n=[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\WindowsPowerShell\\v1.0\\powershell.exe');function T($k,$tag){$x=New-Object Windows.Data.Xml.Dom.XmlDocument;$m=[DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds();$x.LoadXml(\"<toast><visual><binding template='ToastGeneric'><text>$k $m</text><text>body</text></binding></visual></toast>\");$t=[Windows.UI.Notifications.ToastNotification]::new($x);if($tag){$t.Tag=$tag};$n.Show($t)};";
fn post(s: &str) { let r = ps(&format!("{HEAD}{s}")); if !r.is_empty() { println!("RESULT post said {r}"); } }
type Seen = Arc<Mutex<(BTreeMap<String, i64>, usize, u32)>>;
fn spell(name: &str, secs: u64, a: &mut (i64, i64, i64)) {
    std::thread::sleep(Duration::from_secs(secs));
    let b = io();
    println!("RESULT {name} ({secs}s): notification service {} KB in {} writes, other services {} KB", (b.1 - a.1) / 1024, b.0 - a.0, (b.2 - a.2) / 1024);
    *a = b;
}
#[test]
fn probe() {
    println!("RESULT os {}", ps("$v=Get-ItemProperty 'HKLM:\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion'; \"$($v.ProductName) $($v.DisplayVersion) $($v.CurrentBuild).$($v.UBR)\"; (Get-CimInstance Win32_Service | ? Name -like 'WpnUserService*' | % { \"$($_.Name) $($_.State)\" })"));
    println!("RESULT consent {}", ps("foreach($r in 'HKCU:','HKLM:'){ foreach($k in 'userNotificationListener','userNotificationListener\\NonPackaged'){ $p=\"$r\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\$k\"; if(!(Test-Path $p)){New-Item $p -Force >$null}; Set-ItemProperty $p Value Allow } }"));
    post("1..16 | % { T \"seed$_\" }");
    std::thread::sleep(Duration::from_secs(3));
    let mut a = io();
    spell("before", 8, &mut a);
    let seen: Seen = Arc::new(Mutex::new((BTreeMap::new(), 0, 0)));
    let s = seen.clone();
    let _to = notify::start(Arc::new(move |e| match e {
        Event::Denied => println!("RESULT denied"),
        Event::All(v, _) => {
            let mut s = s.lock().unwrap();
            for n in &v { if let Some((k, t)) = n.title.split_once(' ') { let late = ms() - t.parse::<i64>().unwrap_or(0); s.0.entry(k.to_string()).or_insert(late); } }
            s.1 = v.len();
            s.2 = v.iter().map(|n: &Note| n.id).max().unwrap_or(0);
        }
    }));
    let count = |k: &str| { let s = seen.lock().unwrap(); let l: Vec<_> = s.0.iter().filter(|x| x.0.starts_with(k)).map(|x| *x.1).collect(); (l.len(), l.iter().copied().max().unwrap_or(0), s.1) };
    spell("start", 3, &mut a);
    spell("nothing new", 20, &mut a);
    println!("RESULT seeds seen {:?}", count("seed").0);
    post("1..6 | % { T \"slow$_\"; Start-Sleep 4 }");
    spell("6 slow ones", 1, &mut a);
    let c = count("slow"); println!("RESULT slow seen {} of 6, latest after {} ms", c.0, c.1);
    post("1..12 | % { T \"fast$_\"; Start-Sleep -Milliseconds 60 }");
    spell("12 fast ones", 9, &mut a);
    let c = count("fast"); println!("RESULT fast seen {} of 12, latest after {} ms", c.0, c.1);
    post("T 'first' 'same'; Start-Sleep 5; T 'second' 'same'");
    spell("one replaced", 7, &mut a);
    println!("RESULT replaced seen {} {}", count("first").0, count("second").0);
    let (was, id) = { let s = seen.lock().unwrap(); (s.1, s.2) };
    let _ = _to.send(notify::Cmd::Remove(id));
    spell("one removed", 8, &mut a);
    println!("RESULT there {was} then {}", seen.lock().unwrap().1);
    let _ = _to.send(notify::Cmd::Clear);
    spell("cleared", 8, &mut a);
    println!("RESULT there then {}", seen.lock().unwrap().1);
    notify::stop();
    spell("stopped", 8, &mut a);
}
