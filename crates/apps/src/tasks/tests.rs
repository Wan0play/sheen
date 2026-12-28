use super::*;
use crate::canvas::Nothing;

const SIZE: (f32, f32) = (1100.0, 700.0);
fn proc(pid: u32, name: &str, cpu: f32, mb: u64, window: bool) -> Proc {
    Proc { pid, exe: format!("C:\\{name}.exe"), name: name.into(), cpu, memory: mb << 20, windows: if window { vec![format!("{name} window")] } else { vec![] }, ..Default::default() }
}
fn some() -> Tasks {
    let mut t = Tasks::default();
    let mut v = vec![proc(1, "back", 0.5, 10, false), proc(2, "web", 0.01, 300, true), proc(3, "web", 0.02, 100, false), proc(4, "edit", 0.1, 50, true)];
    v.push(Proc { pid: 5, name: "System".into(), vital: true, ..Default::default() });
    t.hear(Msg::Now(Box::new(Now { procs: v, memory: 1, memory_total: 2, ..Default::default() })), 1.0);
    t
}
fn frame(t: &mut Tasks, i: &mut Input) {
    let p = Palette::new(true, Color::from_hsl(210.0, 0.7, 0.6), 0.2).lit(1.0);
    t.frame(&mut Nothing, i, &p, SIZE);
    i.settle();
    i.now += 0.016;
}
fn input() -> Input {
    Input { now: 1.0, dt: 0.016, inside: true, focused: true, ..Default::default() }
}

#[test]
fn programs_are_grouped_and_those_with_windows_come_first() {
    let t = some();
    let v: Vec<_> = t.groups.iter().map(|g| (g.name.as_str(), g.procs.len(), g.app)).collect();
    assert_eq!(v, [("edit", 1, true), ("web", 2, true), ("back", 1, false), ("System", 1, false)]);
    assert_eq!(t.groups[1].memory, 400 << 20);
    assert!((t.groups[1].cpu - 0.03).abs() < 1e-6);
}
#[test]
fn a_group_opens_and_one_of_it_can_be_ended() {
    let (mut t, mut i) = (some(), input());
    i.keys = vec![Key::Down];
    frame(&mut t, &mut i);
    i.keys = vec![Key::Down];
    frame(&mut t, &mut i);
    assert_eq!(t.pids(), [3, 2]);
    i.keys = vec![Key::Right];
    frame(&mut t, &mut i);
    i.keys = vec![Key::Down];
    frame(&mut t, &mut i);
    assert_eq!(t.pids(), [3]);
    t.asks();
    i.keys = vec![Key::Delete];
    frame(&mut t, &mut i);
    assert_eq!(t.asks(), [Ask::End(vec![3])]);
}
#[test]
fn windows_itself_is_not_ended() {
    let (mut t, mut i) = (some(), input());
    t.chosen = Some(("System".into(), 0));
    t.asks();
    i.keys = vec![Key::Delete];
    frame(&mut t, &mut i);
    assert!(!t.asks().iter().any(|a| matches!(a, Ask::End(_))));
    assert!(t.say.is_some());
}
#[test]
fn the_filter_looks_at_names_numbers_and_titles() {
    let (mut t, mut i) = (some(), input());
    i.ctrl = true;
    i.keys = vec![Key::Char('F')];
    frame(&mut t, &mut i);
    i.ctrl = false;
    i.text = "edit win".into();
    frame(&mut t, &mut i);
    assert_eq!(t.groups.len(), 1);
    // It stays when new numbers come.
    let n = Now::clone(&t.now);
    t.hear(Msg::Now(Box::new(n)), 2.0);
    assert_eq!(t.groups.len(), 1);
    i.keys = vec![Key::Escape];
    frame(&mut t, &mut i);
    assert_eq!(t.groups.len(), 4);
}
#[test]
fn something_new_is_run() {
    let (mut t, mut i) = (some(), input());
    i.ctrl = true;
    i.keys = vec![Key::Char('N')];
    frame(&mut t, &mut i);
    i.ctrl = false;
    i.text = " calc ".into();
    frame(&mut t, &mut i);
    t.asks();
    i.keys = vec![Key::Enter];
    frame(&mut t, &mut i);
    assert_eq!(t.asks(), [Ask::Run("calc".into(), false)]);
    assert!(t.running.is_none());
}
#[test]
fn history_ends_and_every_page_can_be_drawn() {
    let (mut t, mut i) = (some(), input());
    for n in 0..200 {
        let mut x = Now::clone(&t.now);
        (x.cpu, x.cores) = (n as f32 / 200.0, vec![0.1; 16]);
        x.nets = vec![NetNow { name: "a".into(), down: 1e9, up: f64::from(n), speed: 0 }];
        t.hear(Msg::Now(Box::new(x)), n as f64);
    }
    assert_eq!(t.history["cpu"].len(), KEEP);
    assert!(t.most("net a") >= 1e9);
    let p = Palette::new(false, Color::from_hsl(210.0, 0.7, 0.6), 0.2).lit(1.0);
    for page in [Page::Procs, Page::Speed, Page::Starts, Page::Services] {
        t.turn(page, 1.0);
        for what in ["cpu", "memory", "net a", "gone"] {
            t.what = what.into();
            t.cores ^= true;
            for s in [(1.0, 1.0), (300.0, 200.0), (3440.0, 1400.0)] {
                t.frame(&mut Nothing, &i, &p, s);
            }
        }
    }
    i.now += 1.0;
}
#[test]
fn it_rests_while_nobody_touches_it() {
    let (mut t, mut i) = (some(), input());
    let p = Palette::new(true, Color::from_hsl(210.0, 0.7, 0.6), 0.2).lit(1.0);
    i.now = 5.0;
    i.mouse = (300.0, 300.0);
    t.frame(&mut Nothing, &i, &p, SIZE);
    let mut n = Now::clone(&t.now);
    n.cpu = 0.9;
    i.now = 6.0;
    t.hear(Msg::Now(Box::new(n)), i.now);
    let o = t.frame(&mut Nothing, &i, &p, SIZE);
    i.now += 0.01;
    let o2 = t.frame(&mut Nothing, &i, &p, SIZE);
    assert!(!o.moving && !o2.moving && o2.at.is_some_and(|a| a > i.now + 0.02), "{:?}", o2.at);
    i.mouse.0 += 5.0;
    assert!(t.frame(&mut Nothing, &i, &p, SIZE).moving, "but it follows the hand at once");
}
#[test]
fn a_graph_moves_no_oftener_than_can_be_seen() {
    let (mut t, mut i) = (some(), input());
    let p = Palette::new(true, Color::from_hsl(210.0, 0.7, 0.6), 0.2).lit(1.0);
    let mut wait = |page| {
        t.turn(page, 1.0);
        for n in 0..90 {
            i.now += 1.0 / 30.0;
            if n % 30 == 0 {
                let same = Now::clone(&t.now);
                t.hear(Msg::Now(Box::new(same)), i.now);
            }
            t.frame(&mut Nothing, &i, &p, SIZE);
        }
        i.now += 0.01;
        t.hear(Msg::Now(Box::new(Now::clone(&t.now))), i.now);
        let o = t.frame(&mut Nothing, &i, &p, SIZE);
        o.at.map_or(0.0, |a| a - i.now)
    };
    let (small, large) = (wait(Page::Procs), wait(Page::Speed));
    assert!((0.05..=0.2).contains(&small), "{small}");
    assert!((0.033..0.05).contains(&large), "{large}");
}
#[test]
fn startup_app_toggle_can_be_clicked() {
    let (mut t, mut i) = (some(), input());
    t.turn(Page::Starts, i.now);
    let item = Start { name: "Demo".into(), command: "C:\\demo.exe".into(), exe: "C:\\demo.exe".into(), key: "user|Run|Demo".into(), on: true, admin: false };
    t.hear(Msg::Starts(vec![item.clone()]), i.now);
    frame(&mut t, &mut i);
    t.asks();
    // Center of the first row's toggle switch (sw) at SIZE (1100, 700).
    i.mouse = (1038.0, 139.0);
    (i.press[0], i.down[0]) = (true, true);
    frame(&mut t, &mut i);
    (i.release[0], i.down[0]) = (true, false);
    frame(&mut t, &mut i);
    assert_eq!(t.asks(), [Ask::SetStart(item, false)]);
    assert!(!t.starts.as_ref().unwrap()[0].on);
}
#[test]
fn end_tree_refuses_vital_process_and_menu_recomputes_eco() {
    let (mut t, mut i) = (some(), input());
    t.chosen = Some(("System".into(), 0));
    let p = Palette::new(true, Color::from_hsl(210.0, 0.7, 0.6), 0.2).lit(1.0);
    let (mut c, mut mem) = (Nothing, Memory::default());
    let ui = Ui::new(&mut c, &i, &mut mem, &p, SIZE);
    t.act(Do::EndTree(5), &ui);
    assert!(!t.asks().iter().any(|a| matches!(a, Ask::EndTree(_))));
    assert!(t.say.is_some());

    // First select an eco process, then right-click a non-eco process without left-clicking it first.
    let mut n = Now::clone(&t.now);
    n.procs.iter_mut().find(|x| x.name == "edit").unwrap().eco = true;
    t.hear(Msg::Now(Box::new(n)), 2.0);
    frame(&mut t, &mut i);
    t.chosen = Some((r"c:\edit.exe".into(), 0));
    // Right-click on the third group row ("back", non-eco) after Apps head + 2 app groups + Background head.
    // y: 56 (top) + 48 (bar) + 50 (head) + 4 (pad) + 34 (Apps head) + 38 (edit) + 38 (web) + 34 (Bg head) + 19 (mid of back) = 321.
    i.mouse = (400.0, 321.0);
    i.release[1] = true;
    frame(&mut t, &mut i);
    let menu = t.menu.as_ref().expect("context menu opened");
    let eco_item = menu.items.iter().find(|it| matches!(it.act, Some(Do::Eco(_)))).unwrap();
    assert_eq!(eco_item.act, Some(Do::Eco(true)));
}
#[test]
fn duplicate_network_adapters_keep_separate_histories_and_scroll_uses_row_heights() {
    let mut t = some();
    let mut n = Now::clone(&t.now);
    n.nets = vec![NetNow { name: "Ethernet".into(), down: 100.0, up: 10.0, speed: 1000 }, NetNow { name: "Ethernet".into(), down: 5000.0, up: 50.0, speed: 1000 }];
    t.hear(Msg::Now(Box::new(n.clone())), 1.0);
    t.hear(Msg::Now(Box::new(n)), 2.0);
    assert_eq!(t.history["net Ethernet"].len(), 2);
    assert_eq!(t.history["net Ethernet #2"].len(), 2);
    assert_eq!(t.history["net Ethernet"][0], 100.0);
    assert_eq!(t.history["net Ethernet #2"][0], 5000.0);

    // Pressing Down on a small viewport scrolls using actual Row heights.
    let mut i = input();
    let p = Palette::new(true, Color::from_hsl(210.0, 0.7, 0.6), 0.2).lit(1.0);
    i.keys = vec![Key::Down];
    t.frame(&mut Nothing, &i, &p, (900.0, 240.0));
    i.settle();
    i.keys = vec![Key::Down];
    t.frame(&mut Nothing, &i, &p, (900.0, 240.0));
    assert!(t.scroll[0].to > 0.0);
}

#[test]
fn power_user_suite_cmdline_affinity_dump_service_mode_gpu_and_persistence() {
    let mut t = Tasks::default();
    let mut p = proc(42, "worker", 0.2, 64, false);
    p.cmd = "C:\\worker.exe --secret-flag".into();
    t.hear(
        Msg::Now(Box::new(Now {
            procs: vec![p],
            memory: 1,
            memory_total: 2,
            gpu_adapters: vec!["Intel UHD".into(), "RTX 4090".into()],
            gpu_index: 0,
            gpu_name: "Intel UHD".into(),
            ..Default::default()
        })),
        1.0,
    );

    // Command line filtering
    let mut i = input();
    i.ctrl = true;
    i.keys = vec![Key::Char('F')];
    frame(&mut t, &mut i);
    i.ctrl = false;
    i.text = "secret-flag".into();
    frame(&mut t, &mut i);
    assert_eq!(t.groups.len(), 1);
    assert_eq!(t.groups[0].procs[0].pid, 42);
    i.keys = vec![Key::Escape];
    frame(&mut t, &mut i);

    // Toggle Cmd column + Affinity + Dump + ServiceMode + Gpu + Persistence
    let pal = Palette::new(true, Color::from_hsl(210.0, 0.7, 0.6), 0.2).lit(1.0);
    let (mut c, mut mem) = (Nothing, Memory::default());
    let ui = Ui::new(&mut c, &i, &mut mem, &pal, SIZE);
    t.asks();
    t.act(Do::ToggleCmd, &ui);
    t.act(Do::Affinity(42), &ui);
    t.act(Do::Dump(42), &ui);
    t.act(Do::ServiceMode("Spooler".into(), ServiceMode::Delayed), &ui);
    t.act(Do::Gpu(1), &ui);
    let asks = t.asks();
    assert!(asks.contains(&Ask::GetAffinity(42)));
    assert!(asks.contains(&Ask::Dump(42)));
    assert!(asks.contains(&Ask::SetServiceMode("Spooler".into(), ServiceMode::Delayed)));
    assert!(asks.contains(&Ask::Gpu(1)));
    let saved_json = asks.iter().rev().find_map(|a| if let Ask::Save(s) = a { Some(s.clone()) } else { None }).unwrap();

    // Persistence restores show_cmd and gpu_index
    let mut restored = Tasks::new(&saved_json);
    assert!(restored.show_cmd);
    assert_eq!(restored.gpu_index, 1);
    assert!(restored.asks().contains(&Ask::Gpu(1)));

    // Affinity modal Apply emits Ask::SetAffinity
    t.hear(Msg::Affinity { pid: 42, proc_mask: 0b0011, sys_mask: 0b1111 }, 2.0);
    assert!(t.affinity.is_some());
    t.asks();
    let cols = 4usize;
    let rows = 1usize;
    let h = 154.0 + rows as f32 * 32.0;
    let w = (SIZE.0 - 40.0).min(460.0);
    let modal = rect((SIZE.0 - w) / 2.0, (SIZE.1 - h) / 2.0, w, h);
    let mut inner = modal.inset(22.0, 18.0);
    inner.cut_top(26.0 + 6.0 + 30.0 + 8.0 + rows as f32 * 32.0 + 12.0);
    let mut btns = inner.cut_top(34.0);
    let ok = btns.cut_right(92.0);
    let _ = cols;
    i.mouse = (ok.cx(), ok.cy());
    (i.press[0], i.down[0]) = (true, true);
    frame(&mut t, &mut i);
    (i.release[0], i.down[0]) = (true, false);
    frame(&mut t, &mut i);
    assert!(t.asks().contains(&Ask::SetAffinity(vec![42], 0b0011)));
    assert!(t.affinity.is_none());

    // Bounded picture cache <= 256
    for k in 0..320 {
        t.hear(Msg::Picture(format!("C:\\app_{k}.exe"), None), 3.0);
    }
    assert!(t.pics.len() <= MAX_PICS);
}

#[test]
fn suspend_resume_respects_vital_protection_and_context_menu() {
    let mut t = Tasks::default();
    let v = vec![proc(101, "back", 0.5, 10, false), proc(102, "web", 0.01, 300, true), proc(104, "edit", 0.1, 50, true), Proc { pid: 5, name: "System".into(), vital: true, ..Default::default() }];
    t.hear(Msg::Now(Box::new(Now { procs: v, memory: 1, memory_total: 2, ..Default::default() })), 1.0);
    let mut i = input();
    let pal = Palette::new(true, Color::from_hsl(210.0, 0.7, 0.6), 0.2).lit(1.0);
    let (mut c, mut mem) = (Nothing, Memory::default());

    {
        let ui = Ui::new(&mut c, &i, &mut mem, &pal, SIZE);
        // Vital process (System, pid 5) cannot be suspended
        t.chosen = Some(("System".into(), 0));
        t.asks();
        t.act(Do::Suspend(5), &ui);
        assert!(!t.asks().iter().any(|a| matches!(a, Ask::Suspend(_))));
        assert!(t.say.is_some());

        // Normal process (edit, pid 104) can be suspended and resumed
        t.chosen = Some((r"c:\edit.exe".into(), 0));
        t.asks();
        t.act(Do::Suspend(104), &ui);
        assert_eq!(t.asks(), [Ask::Suspend(104)]);
    }

    // When Proc::suspended is true, context menu offers Resume instead of Suspend
    let mut n = Now::clone(&t.now);
    n.procs.iter_mut().find(|x| x.pid == 104).unwrap().suspended = true;
    t.hear(Msg::Now(Box::new(n)), 2.0);
    frame(&mut t, &mut i);
    // Right-click on the first app row ("edit": 56 top + 48 bar + 50 head + 4 pad + 34 Apps head + 19 mid = 211)
    i.mouse = (400.0, 211.0);
    i.release[1] = true;
    frame(&mut t, &mut i);
    let menu = t.menu.as_ref().expect("context menu opened");
    assert!(menu.items.iter().any(|it| it.act == Some(Do::Resume(104))));
    assert!(!menu.items.iter().any(|it| matches!(it.act, Some(Do::Suspend(_)))));
    t.menu = None;
    t.asks();
    let ui = Ui::new(&mut c, &i, &mut mem, &pal, SIZE);
    t.act(Do::Resume(104), &ui);
    assert_eq!(t.asks(), [Ask::Resume(104)]);
}

#[test]
fn find_file_locks_and_per_process_network_connections() {
    let (mut t, mut i) = (some(), input());
    t.asks();

    // Find file locks emits Ask::FindLocks and switches to Page::Locks
    t.find_locks(r"C:\work\locked.db", 1.5);
    assert_eq!(t.page, Page::Locks);
    assert!(t.asks().contains(&Ask::FindLocks(r"C:\work\locked.db".into())));

    t.hear(
        Msg::Locks(
            r"C:\work\locked.db".into(),
            vec![
                LockInfo { pid: 3, name: "web".into(), exe: r"C:\web.exe".into(), kind: "Other".into(), vital: false },
                LockInfo { pid: 5, name: "System".into(), exe: String::new(), kind: "Critical".into(), vital: true },
            ],
        ),
        1.6,
    );
    frame(&mut t, &mut i);
    assert_eq!(t.locks.as_ref().map(|v| v.len()), Some(2));

    // Jumping to PID 3 switches back to Page::Procs, expands group, and selects pid 3
    t.focus_pid(3, 1.7);
    assert_eq!(t.page, Page::Procs);
    assert_eq!(t.pids(), [3]);

    // Network connections query and display
    let pal = Palette::new(true, Color::from_hsl(210.0, 0.7, 0.6), 0.2).lit(1.0);
    let (mut c, mut mem) = (Nothing, Memory::default());
    let ui = Ui::new(&mut c, &i, &mut mem, &pal, SIZE);
    t.asks();
    t.act(Do::Connections(3), &ui);
    assert_eq!(t.asks(), [Ask::Connections(3)]);
    t.hear(Msg::Connections(3, vec![ProcConn { proto: "TCP".into(), local: "127.0.0.1:8080".into(), remote: "0.0.0.0:0".into(), state: "LISTEN".into() }]), 1.8);
    assert_eq!(t.conns_open, Some(3));
    assert_eq!(t.conns.get(&3).map(|v| v.len()), Some(1));
    frame(&mut t, &mut i);
}
