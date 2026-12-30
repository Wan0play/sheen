use sheen_platform::notify::{start, stop, Event};
use std::process::Command;
use std::sync::{mpsc::channel, Arc, Mutex};
use std::time::{Duration, Instant};
#[test]
fn late() {
    let ps = r#"
[Windows.UI.Notifications.ToastNotificationManager,Windows.UI.Notifications,ContentType=WindowsRuntime]>$null
[Windows.Data.Xml.Dom.XmlDocument,Windows.Data.Xml.Dom,ContentType=WindowsRuntime]>$null
$n=[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe')
$x=New-Object Windows.Data.Xml.Dom.XmlDocument; $x.LoadXml("<toast><visual><binding template='ToastGeneric'><text>Title NUM</text><text>b</text></binding></visual></toast>"); $n.Show([Windows.UI.Notifications.ToastNotification]::new($x))"#;
    let toast = |i: usize| assert!(Command::new("powershell").args(["-NoProfile", "-Command", &ps.replace("NUM", &i.to_string())]).status().unwrap().success());
    toast(0);
    let (tx, rx) = channel();
    let tx = Mutex::new(tx);
    let _to = start(Arc::new(move |e| { let _ = tx.lock().unwrap().send((Instant::now(), e)); }));
    std::thread::sleep(Duration::from_secs(8));
    while let Ok((_, e)) = rx.try_recv() { println!("RESULT start {}", match e { Event::Denied => "denied".into(), Event::All(v, n) => format!("{} there, {} new", v.len(), n.len()) }); }
    for i in 1..=8 {
        toast(i);
        let t = Instant::now();
        let mut said = "not within 7 s".to_string();
        while let Ok((at, e)) = rx.recv_timeout(Duration::from_secs(7).saturating_sub(t.elapsed())) {
            if let Event::All(v, n) = e { if v.iter().any(|x| x.title == format!("Title {i}")) { said = format!("{:.1} s, {} new", at.saturating_duration_since(t).as_secs_f32(), n.len()); break; } }
        }
        println!("RESULT toast {i}: {said}");
        std::thread::sleep(Duration::from_millis(5500));
    }
    stop();
}
