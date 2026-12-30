use sheen_platform::notify::{self, ASKED, READS, TURNS};
use std::process::Command;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;
use std::time::Duration;
fn ps(s: &str) -> String {
    let o = Command::new("powershell").args(["-NoProfile", "-Command", s]).output().unwrap();
    format!("{}{}", String::from_utf8_lossy(&o.stdout).trim(), String::from_utf8_lossy(&o.stderr).trim())
}
const IO: &str = "$i=(Get-CimInstance Win32_Service | ? Name -like 'WpnUserService*').ProcessId; $p=Get-CimInstance Win32_Process -Filter \"ProcessId=$i\"; \"$($p.WriteOperationCount) $($p.WriteTransferCount)\"";
fn io() -> (i64, i64) {
    let t = ps(IO);
    let mut v = t.split_whitespace().filter_map(|x| x.parse().ok());
    (v.next().unwrap_or(-1), v.next().unwrap_or(-1))
}
fn files() -> String {
    ps("Get-ChildItem \"$env:LOCALAPPDATA\\Microsoft\\Windows\\Notifications\" -Force | % { \"$($_.Name) $($_.Length) $($_.LastWriteTime.ToString('HH:mm:ss.fff'))\" }").replace("\r\n", " | ")
}
fn toasts(n: usize, pause: u32) {
    let r = ps(&format!("[Windows.UI.Notifications.ToastNotificationManager,Windows.UI.Notifications,ContentType=WindowsRuntime]>$null;[Windows.Data.Xml.Dom.XmlDocument,Windows.Data.Xml.Dom,ContentType=WindowsRuntime]>$null; $id='{{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}}\\WindowsPowerShell\\v1.0\\powershell.exe'; $n=[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier($id); 1..{n} | % {{ $x=New-Object Windows.Data.Xml.Dom.XmlDocument; $x.LoadXml(\"<toast><visual><binding template='ToastGeneric'><text>Title $_</text><text>Body $_</text></binding></visual></toast>\"); $n.Show([Windows.UI.Notifications.ToastNotification]::new($x)); Start-Sleep -Milliseconds {pause} }}; $n.Setting"));
    println!("RESULT toasts {n}: {r}");
}
fn spell(name: &str, secs: u64) {
    let (a, t) = (io(), (TURNS.load(Relaxed), ASKED.load(Relaxed), READS.load(Relaxed)));
    std::thread::sleep(Duration::from_secs(secs));
    let b = io();
    println!("RESULT {name}: {secs}s, service writes {} times {} KB; turns {} asked {} read {}", b.0 - a.0, (b.1 - a.1) / 1024, TURNS.load(Relaxed) - t.0, ASKED.load(Relaxed) - t.1, READS.load(Relaxed) - t.2);
}
#[test]
fn probe() {
    println!("RESULT user services {}", ps("(Get-CimInstance Win32_Service | ? Name -match 'wpn|cbdhsvc|CDPUserSvc' | % { \"$($_.Name) $($_.State) $($_.StartMode) $($_.ProcessId)\" }) -join ' | '"));
    println!("RESULT template {}", ps("Get-ItemProperty HKLM:\\SYSTEM\\CurrentControlSet\\Services\\WpnUserService | % { \"start $($_.Start) type $($_.Type) flags $($_.UserServiceFlags)\" }"));
    println!("RESULT who {}", ps("(Get-Process | ? { $_.Modules.ModuleName -match 'wpncore|wpnuserservice|wpnapps' } | % { \"$($_.Name) $($_.Id)\" }) -join ' | '"));
    println!("RESULT start {}", ps("Get-Service WpnUserService* | Start-Service; (Get-Service WpnUserService* | % { \"$($_.Name) $($_.Status)\" }) -join ' | '"));
    println!("RESULT service {}", ps("Get-Service Wpn* | % { \"$($_.Name) $($_.Status)\" }"));
    println!("RESULT consent {}", ps("foreach($r in 'HKCU:','HKLM:'){ foreach($k in 'userNotificationListener','userNotificationListener\\NonPackaged'){ $p=\"$r\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\$k\"; $was=(Get-ItemProperty $p -ErrorAction SilentlyContinue).Value; if(!(Test-Path $p)){New-Item $p -Force >$null}; Set-ItemProperty $p Value Allow; \"$r $k was $was; \" } }"));
    std::thread::sleep(Duration::from_secs(2));
    println!("RESULT files {}", files());
    toasts(3, 100);
    std::thread::sleep(Duration::from_secs(3));
    println!("RESULT files {}", files());
    spell("without us", 10);
    let tx = notify::start(Arc::new(|e| match e {
        notify::Event::Denied => println!("RESULT denied"),
        notify::Event::All(v, new) => println!("RESULT event {} new {}", v.len(), new.len()),
    }));
    spell("first seconds", 5);
    spell("at rest", 15);
    toasts(20, 100);
    spell("after 20 toasts", 5);
    spell("at rest again", 15);
    println!("RESULT files {}", files());
    let _ = tx.send(notify::Cmd::Clear);
    spell("after clearing", 5);
    spell("at rest, empty", 10);
    notify::stop();
    spell("stopped", 10);
}
