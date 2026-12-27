use sheen_platform::media::{start, stop, Cmd, Track};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[test]
fn track_now_advances_and_clamps_to_duration() {
    let paused = Track {
        app: "app".into(),
        title: "song".into(),
        artist: "artist".into(),
        cover: None,
        playing: false,
        position: 12.5,
        duration: 60.0,
        at: Instant::now() - Duration::from_secs(10),
        can_next: true,
        can_prev: true,
        can_seek: true,
        sources: 1,
    };
    assert!((paused.now() - 12.5).abs() < 1e-6);

    let playing = Track { playing: true, position: 55.0, ..paused.clone() };
    assert!((playing.now() - 60.0).abs() < 1e-6);
}

#[test]
fn media_actor_starts_processes_commands_and_stops_cleanly() {
    let tx = start(Arc::new(|_| {}), Arc::new(|_| {}));
    let _ = tx.send(Cmd::Sessions);
    let _ = tx.send(Cmd::Players);
    let _ = tx.send(Cmd::Changed);
    // Let the actor settle idle inside `inbox.recv(..., INFINITE)`, then stop BEFORE dropping `tx`.
    std::thread::sleep(Duration::from_millis(80));
    let started = Instant::now();
    stop();
    assert!(started.elapsed() < Duration::from_secs(2), "stop() stalled while Sender<Cmd> was still held");
    drop(tx);
}
