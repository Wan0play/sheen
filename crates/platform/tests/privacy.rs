use sheen_platform::privacy::{stop, watch, watch_guarded, InUse};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[test]
fn privacy_watch_guarded_and_stop_do_not_leak_or_hang() {
    let seen: Arc<Mutex<Vec<InUse>>> = Arc::new(Mutex::new(vec![]));
    let s2 = seen.clone();
    let guard = watch_guarded(Arc::new(move |u| {
        s2.lock().unwrap().push(u);
    }));
    std::thread::sleep(Duration::from_millis(80));
    guard.stop();

    for entry in seen.lock().unwrap().iter() {
        for p in entry.microphone.iter().chain(&entry.camera) {
            assert!(!p.to_lowercase().contains(r"\windows\system32\"));
        }
    }

    watch(Arc::new(|_| {}));
    stop();
    stop();
}
