//! Black-box acceptance tests for Sheen v1.2 `sheen-apps` (V8, F3, F6).
use sheen_apps::canvas::{Canvas, Picture, Text};
use sheen_apps::files::{Ask, Entry, Files, Msg, Op, OpId, Place};
use sheen_apps::tasks::{Ask as TaskAsk, Msg as TaskMsg, Now, Page, Proc, ProcConn, Tasks};
use sheen_apps::ui::{Input, Key, Memory, Ui};
use sheen_apps::{rect, Color, LockInfo, Palette, Rect};
use std::sync::Arc;

#[derive(Default)]
struct RecordingCanvas {
    fills: Vec<(Rect, f32, Color)>,
    strokes: Vec<(Rect, f32, f32, Color)>,
    texts: Vec<String>,
}

impl Canvas for RecordingCanvas {
    fn fill(&mut self, r: Rect, rad: f32, c: Color) {
        self.fills.push((r, rad, c));
    }
    fn gradient(&mut self, _: Rect, _: f32, _: &[(f32, Color)], _: bool) {}
    fn stroke(&mut self, r: Rect, rad: f32, w: f32, c: Color) {
        self.strokes.push((r, rad, w, c));
    }
    fn rim(&mut self, _: Rect, _: f32, _: f32, _: &[(f32, Color)]) {}
    fn light(&mut self, _: Rect, _: f32, _: (f32, f32), _: f32, _: Color, _: f32) {}
    fn circle(&mut self, _: f32, _: f32, _: f32, _: Color) {}
    fn arc(&mut self, _: f32, _: f32, _: f32, _: f32, _: (f32, f32), _: Color) {}
    fn chart(&mut self, _: Rect, _: &[f32], _: f32, _: Color, _: bool) {}
    fn text(&mut self, s: &str, _: Rect, _: Text) {
        self.texts.push(s.to_string());
    }
    fn paragraph(&mut self, s: &str, _: Rect, _: Text) {
        self.texts.push(s.to_string());
    }
    fn measure(&self, s: &str, size: f32, _: u16) -> f32 {
        s.chars().count() as f32 * size * 0.5
    }
    fn char_at(&self, s: &str, size: f32, _: u16, x: f32) -> usize {
        ((x / size * 2.0).round().max(0.0) as usize).min(s.chars().count())
    }
    fn icon(&mut self, _: char, _: Rect, _: f32, _: Color) {}
    fn picture(&mut self, _: &Arc<Picture>, _: Rect, _: f32, _: f32, _: bool) {}
    fn clip(&mut self, _: Rect) {}
    fn unclip(&mut self) {}
    fn layer(&mut self, _: f32) {}
    fn unlayer(&mut self) {}
}

fn palette(dark: bool) -> Palette {
    Palette::new(dark, Color::from_hsl(215.0, 0.8, 0.6), 0.25).lit(1.0)
}

#[test]
fn v8_apps_ui_top_sheen_uses_0_085_dark_and_0_62_light_alpha() {
    for (dark, expected_a) in [(true, 0.085f32), (false, 0.62f32)] {
        let p = palette(dark);
        let mut mem = Memory::default();
        let mut canvas = RecordingCanvas::default();
        let i = Input { now: 1.0, dt: 0.016, ..Default::default() };
        {
            let mut ui = Ui::new(&mut canvas, &i, &mut mem, &p, (400.0, 200.0));
            ui.card(rect(10.0, 10.0, 200.0, 60.0), 12.0);
            ui.top_sheen(rect(10.0, 90.0, 200.0, 40.0), 0.0);
        }
        assert!(
            canvas.strokes.iter().any(|(_, _, _, c)| (c.r - 1.0).abs() < 1e-4 && (c.g - 1.0).abs() < 1e-4 && (c.b - 1.0).abs() < 1e-4 && (c.a - expected_a).abs() < 1e-4),
            "expected rounded top_sheen stroke alpha {expected_a} for dark={dark}, got {:?}",
            canvas.strokes
        );
        assert!(
            canvas.fills.iter().any(|(_, _, c)| (c.r - 1.0).abs() < 1e-4 && (c.a - expected_a).abs() < 1e-4),
            "expected square top_sheen fill alpha {expected_a} for dark={dark}, got {:?}",
            canvas.fills
        );
    }
}

#[test]
fn f3_files_dual_pane_batch_rename_checksums_folder_sizes_and_lockers() {
    const SIZE: (f32, f32) = (1100.0, 700.0);
    let mut f = Files::new("", Place::Folder("E:\\left".into()), None);
    let mut i = Input { now: 1.0, dt: 0.016, inside: true, focused: true, ..Default::default() };
    let p = palette(true);
    let mut c = RecordingCanvas::default();

    let fulfill_list = |f: &mut Files, items: &[(&str, bool, u64)], now: f64| {
        for a in f.asks() {
            if let Ask::List { tab, gen, place } = a {
                let dir = place.path().unwrap_or("E:\\left");
                let list = items.iter().map(|(n, d, sz)| Entry { name: (*n).into(), path: format!("{dir}\\{n}"), dir: *d, size: *sz, modified: 100, ..Default::default() }).collect();
                f.hear(Msg::Listed { tab, gen, result: Ok(list) }, now);
            }
        }
    };

    let entries = [("sub", true, 0), ("alpha.txt", false, 10), ("beta.txt", false, 20)];
    fulfill_list(&mut f, &entries, i.now);
    f.frame(&mut c, &i, &p, SIZE, 1.0, 1_700_000_000);
    i.settle();

    // Dual-pane F3 toggle + Tab switch
    i.keys.push(Key::F(3));
    f.frame(&mut c, &i, &p, SIZE, 1.0, 1_700_000_000);
    i.settle();
    assert!(f.kept.split, "F3 must enable dual-pane split view");
    let right_asks = f.asks();
    let right_tab = right_asks.iter().find_map(|a| if let Ask::List { tab, .. } = a { Some(*tab) } else { None }).expect("right pane must request Ask::List");
    for a in right_asks {
        if let Ask::List { tab, gen, place } = a {
            let dir = place.path().unwrap_or("E:\\left");
            let list = entries.iter().map(|(n, d, sz)| Entry { name: (*n).into(), path: format!("{dir}\\{n}"), dir: *d, size: *sz, modified: 100, ..Default::default() }).collect();
            f.hear(Msg::Listed { tab, gen, result: Ok(list) }, i.now);
        }
    }

    // Tab switches active pane to right -> Down + Enter opens `sub` in right pane only
    i.keys.push(Key::Tab);
    f.frame(&mut c, &i, &p, SIZE, 1.0, 1_700_000_000);
    i.settle();
    i.keys.push(Key::Down);
    f.frame(&mut c, &i, &p, SIZE, 1.0, 1_700_000_000);
    i.settle();
    i.keys.push(Key::Enter);
    f.frame(&mut c, &i, &p, SIZE, 1.0, 1_700_000_000);
    i.settle();
    let nav_asks = f.asks();
    assert!(
        nav_asks.iter().any(|a| matches!(a, Ask::List { tab, place: Place::Folder(p), .. } if *tab == right_tab && p == "E:\\left\\sub")),
        "expected right pane navigation into E:\\left\\sub, got {nav_asks:?}"
    );
    for a in nav_asks {
        if let Ask::List { tab, gen, .. } = a {
            f.hear(Msg::Listed { tab, gen, result: Ok(vec![]) }, i.now);
        }
    }

    // Tab switches back to left pane, F3 closes split view
    i.keys.push(Key::Tab);
    f.frame(&mut c, &i, &p, SIZE, 1.0, 1_700_000_000);
    i.settle();
    i.keys.push(Key::F(3));
    f.frame(&mut c, &i, &p, SIZE, 1.0, 1_700_000_000);
    i.settle();
    assert!(!f.kept.split, "F3 again must close dual-pane split view");

    // Multi-select alpha.txt (row 1) & beta.txt (row 2) via keyboard -> F2 opens Batch Rename -> Apply emits Op::RenameBatch
    i.keys.push(Key::Down);
    f.frame(&mut c, &i, &p, SIZE, 1.0, 1_700_000_000);
    i.settle();
    i.keys.push(Key::Down);
    f.frame(&mut c, &i, &p, SIZE, 1.0, 1_700_000_000);
    i.settle();
    i.shift = true;
    i.keys.push(Key::Down);
    f.frame(&mut c, &i, &p, SIZE, 1.0, 1_700_000_000);
    i.settle();
    i.shift = false;
    i.keys.push(Key::F(2));
    f.frame(&mut c, &i, &p, SIZE, 1.0, 1_700_000_000);
    i.settle();

    let modal_r = {
        let (w, h) = ((SIZE.0 - 40.0).min(680.0), (SIZE.1 - 40.0).min(540.0));
        rect((SIZE.0 - w) / 2.0, (SIZE.1 - h) / 2.0, w, h)
    };
    let mut a = modal_r.inset(22.0, 18.0);
    a.cut_top(30.0 + 8.0 + 32.0 + 8.0 + 32.0 + 8.0);
    let row3 = a.cut_top(32.0);
    a.cut_top(10.0);
    let mut foot = a.cut_bottom(36.0);
    let apply_btn = foot.cut_right(112.0);

    // Click Pattern input field and type `doc_{n}`
    i.mouse = (row3.x + 40.0, row3.cy());
    (i.press[0], i.down[0]) = (true, true);
    f.frame(&mut c, &i, &p, SIZE, 1.0, 1_700_000_000);
    i.settle();
    (i.release[0], i.down[0]) = (true, false);
    f.frame(&mut c, &i, &p, SIZE, 1.0, 1_700_000_000);
    i.settle();
    i.text = "doc_{n}".into();
    f.frame(&mut c, &i, &p, SIZE, 1.0, 1_700_000_000);
    i.settle();

    f.asks();
    i.mouse = (apply_btn.cx(), apply_btn.cy());
    (i.press[0], i.down[0]) = (true, true);
    f.frame(&mut c, &i, &p, SIZE, 1.0, 1_700_000_000);
    i.settle();
    (i.release[0], i.down[0]) = (true, false);
    f.frame(&mut c, &i, &p, SIZE, 1.0, 1_700_000_000);
    i.settle();
    let asks = f.asks();
    assert!(asks.iter().any(|a| matches!(a, Ask::Op(_, Op::RenameBatch { pairs }) if pairs.len() == 2)), "expected Op::RenameBatch, got {asks:?}");

    // Inline Checksums via Space (Glance) on alpha.txt -> "Compute checksums" button
    i.keys.push(Key::Home);
    f.frame(&mut c, &i, &p, SIZE, 1.0, 1_700_000_000);
    i.settle();
    i.keys.push(Key::Down);
    f.frame(&mut c, &i, &p, SIZE, 1.0, 1_700_000_000);
    i.settle();
    i.keys.push(Key::Space);
    f.frame(&mut c, &i, &p, SIZE, 1.0, 1_700_000_000);
    i.settle();
    i.now += 0.25;
    f.frame(&mut c, &i, &p, SIZE, 1.0, 1_700_000_000);
    i.settle();
    let gw = (SIZE.0 - 90.0).min(1180.0);
    let gh = SIZE.1 - 90.0;
    let gr = rect((SIZE.0 - gw) / 2.0, (SIZE.1 - gh) / 2.0, gw, gh);
    let mut ga = gr.inset(20.0, 14.0);
    ga.cut_top(34.0 + 8.0);
    let cb = ga.cut_bottom(76.0).inset(14.0, 8.0);
    let mut crow = cb.center(cb.w, 32.0);
    let cs_btn = crow.cut_right(160.0);
    f.asks();
    i.mouse = (cs_btn.cx(), cs_btn.cy());
    (i.press[0], i.down[0]) = (true, true);
    f.frame(&mut c, &i, &p, SIZE, 1.0, 1_700_000_000);
    i.settle();
    (i.release[0], i.down[0]) = (true, false);
    f.frame(&mut c, &i, &p, SIZE, 1.0, 1_700_000_000);
    i.settle();
    assert!(f.asks().contains(&Ask::Checksums("E:\\left\\alpha.txt".into())));
    i.keys.push(Key::Escape);
    f.frame(&mut c, &i, &p, SIZE, 1.0, 1_700_000_000);
    i.settle();

    // Folder-size analyzer via toolbar "Scan folder sizes" icon button
    // all.inset(10, 0) -> tabs(48) + bar(44) + gap(8) = tools.y=100, right=1090; q.right=1082 -> pane(34), split(34), sizes(34) -> center (997, 123).
    let sizes_x = SIZE.0 - 10.0 - 8.0 - 34.0 - 34.0 - 17.0;
    let sizes_y = 48.0 + 44.0 + 8.0 + 7.0 + 16.0;
    f.asks();
    i.mouse = (sizes_x, sizes_y);
    (i.press[0], i.down[0]) = (true, true);
    f.frame(&mut c, &i, &p, SIZE, 1.0, 1_700_000_000);
    i.settle();
    (i.release[0], i.down[0]) = (true, false);
    f.frame(&mut c, &i, &p, SIZE, 1.0, 1_700_000_000);
    i.settle();
    assert!(f.asks().contains(&Ask::FolderSizes("E:\\left".into())));

    // Sharing violation on delete triggers Ask::Lockers
    f.asks();
    i.keys.push(Key::Delete);
    f.frame(&mut c, &i, &p, SIZE, 1.0, 1_700_000_000);
    i.settle();
    let del_asks = f.asks();
    let Some(Ask::Op(op_id, _)) = del_asks.first() else { panic!("expected Delete op: {del_asks:?}") };
    f.hear(Msg::Done { id: *op_id, made: vec![], undo: None, error: Some("Sharing violation: file in use".into()) }, i.now);
    assert!(f.asks().contains(&Ask::Lockers("E:\\left\\alpha.txt".into())));
    let _ = OpId(0);
}

#[test]
fn f6_tasks_find_locks_connections_and_suspend_blocked_on_vital_and_low_pids() {
    const SIZE: (f32, f32) = (1100.0, 700.0);
    let mut t = Tasks::default();
    let procs = vec![
        Proc { pid: 4, name: "System".into(), vital: true, memory: 20 << 20, ..Default::default() },
        Proc { pid: 50, name: "csrss".into(), vital: true, memory: 10 << 20, ..Default::default() },
        Proc { pid: 420, name: "worker".into(), exe: r"C:\worker.exe".into(), windows: vec!["Worker".into()], memory: 60 << 20, ..Default::default() },
    ];
    t.hear(TaskMsg::Now(Box::new(Now { procs, memory: 1, memory_total: 2, ..Default::default() })), 1.0);
    let p = palette(true);
    let mut c = RecordingCanvas::default();
    let mut i = Input { now: 1.0, dt: 0.016, inside: true, focused: true, ..Default::default() };
    t.frame(&mut c, &i, &p, SIZE);
    i.settle();
    t.asks();

    // Msg::FindLock triggers Ask::FindLocks & switches to Page::Locks
    t.hear(TaskMsg::FindLock(r"C:\data\locked.sqlite".into()), 1.1);
    assert_eq!(t.page, Page::Locks);
    assert!(t.asks().contains(&TaskAsk::FindLocks(r"C:\data\locked.sqlite".into())));
    t.hear(TaskMsg::Locks(r"C:\data\locked.sqlite".into(), vec![LockInfo { pid: 420, name: "worker".into(), exe: r"C:\worker.exe".into(), kind: "Window".into(), vital: false }]), 1.2);
    t.frame(&mut c, &i, &p, SIZE);
    i.settle();

    // Jump back to Procs via focus_pid(420)
    t.focus_pid(420, 1.3);
    assert_eq!(t.page, Page::Procs);
    t.frame(&mut c, &i, &p, SIZE);
    i.settle();

    // Right-click on normal process "worker" (first App row: y = 56 + 48 + 50 + 4 + 34 + 19 = 211)
    // Context menu for worker (has window): Bring to front(0), End task(1), End tree(2), Eco(3), Suspend(4), Network ports(5)
    t.asks();
    i.mouse = (400.0, 211.0);
    i.release[1] = true;
    t.frame(&mut c, &i, &p, SIZE);
    i.settle();
    for _ in 0..5 {
        i.keys.push(Key::Down);
        t.frame(&mut c, &i, &p, SIZE);
        i.settle();
    }
    i.keys.push(Key::Enter);
    t.frame(&mut c, &i, &p, SIZE);
    i.settle();
    assert!(t.asks().contains(&TaskAsk::Suspend(420)));

    // Right-click again -> navigate 6 steps to "Network ports"
    i.mouse = (400.0, 211.0);
    i.release[1] = true;
    t.frame(&mut c, &i, &p, SIZE);
    i.settle();
    for _ in 0..6 {
        i.keys.push(Key::Down);
        t.frame(&mut c, &i, &p, SIZE);
        i.settle();
    }
    i.keys.push(Key::Enter);
    t.frame(&mut c, &i, &p, SIZE);
    i.settle();
    assert!(t.asks().contains(&TaskAsk::Connections(420)));
    t.hear(TaskMsg::Connections(420, vec![ProcConn { proto: "TCP".into(), local: "127.0.0.1:9000".into(), remote: "0.0.0.0:0".into(), state: "LISTEN".into() }]), 1.5);

    // Vital / PID<=4 processes MUST block Suspend/Resume in menu (items disabled, zero Ask::Suspend/Resume emitted).
    for (row_y, blocked_pid) in [(321.0, 50u32), (359.0, 4u32)] {
        // Click row then right-click row
        i.mouse = (400.0, row_y);
        (i.press[0], i.down[0]) = (true, true);
        t.frame(&mut c, &i, &p, SIZE);
        i.settle();
        (i.release[0], i.down[0]) = (true, false);
        t.frame(&mut c, &i, &p, SIZE);
        i.settle();
        t.asks();
        i.mouse = (400.0, row_y);
        i.release[1] = true;
        t.frame(&mut c, &i, &p, SIZE);
        i.settle();
        // Try selecting every menu item by pressing Enter repeatedly — Suspend/Resume must NEVER fire for vital/PID<=4.
        for _ in 0..4 {
            i.keys.push(Key::Down);
            t.frame(&mut c, &i, &p, SIZE);
            i.settle();
        }
        i.keys.push(Key::Enter);
        t.frame(&mut c, &i, &p, SIZE);
        i.settle();
        let asks = t.asks();
        assert!(!asks.contains(&TaskAsk::Suspend(blocked_pid)), "vital/low PID {blocked_pid} must never emit Ask::Suspend");
        assert!(!asks.contains(&TaskAsk::Resume(blocked_pid)), "vital/low PID {blocked_pid} must never emit Ask::Resume");
        i.keys.push(Key::Escape);
        t.frame(&mut c, &i, &p, SIZE);
        i.settle();
    }
}
