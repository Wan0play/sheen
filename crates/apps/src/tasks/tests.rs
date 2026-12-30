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
fn rows_stay_put_while_the_pointer_is_on_them() {
    let (mut t, mut i) = (some(), input());
    let names = |t: &Tasks| t.groups.iter().map(|g| g.name.clone()).collect::<Vec<_>>();
    let news = |v: Vec<Proc>| Msg::Now(Box::new(Now { procs: v, memory: 1, memory_total: 2, ..Default::default() }));
    i.mouse = (600.0, 300.0);
    frame(&mut t, &mut i);
    assert_eq!(names(&t), ["edit", "web", "back", "System"]);
    // Now "web" works hardest, "back" is gone and "late" has come, with a window.
    let v = vec![proc(4, "edit", 0.0, 50, true), proc(2, "web", 0.9, 300, true), proc(5, "System", 0.0, 1, false), proc(9, "late", 0.5, 9, true)];
    let v: Vec<Proc> = v.into_iter().map(|p| if p.pid == 5 { Proc { exe: String::new(), ..p } } else { p }).collect();
    t.hear(news(v.clone()), 2.0);
    assert_eq!(names(&t), ["edit", "web", "back", "System", "late"]);
    assert_eq!(t.groups[1].cpu, 0.9, "the numbers are the new ones");
    assert_eq!(t.groups[1].procs.iter().map(|p| p.pid).collect::<Vec<_>>(), [3, 2], "also inside a group");
    // What has ended cannot be ended again: its number may belong to something else by now.
    t.chosen = Some((t.groups[2].key.clone(), 0));
    assert_eq!(t.pids(), [0u32; 0]);
    t.chosen = Some((t.groups[1].key.clone(), 0));
    assert_eq!(t.pids(), [2]);
    t.hear(news(v.clone()), 3.0);
    assert_eq!(names(&t).len(), 5, "and it goes on like that");
    // The pointer leaves, and the next numbers put everything in order.
    i.inside = false;
    frame(&mut t, &mut i);
    t.hear(news(v), 4.0);
    assert_eq!(names(&t), ["web", "late", "edit", "System"]);
    assert!(t.ended.is_empty());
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

#[derive(Default)]
struct TextRecorder {
    texts: Vec<String>,
}
impl Canvas for TextRecorder {
    fn fill(&mut self, _: Rect, _: f32, _: Color) {}
    fn gradient(&mut self, _: Rect, _: f32, _: &[(f32, Color)], _: bool) {}
    fn stroke(&mut self, _: Rect, _: f32, _: f32, _: Color) {}
    fn rim(&mut self, _: Rect, _: f32, _: f32, _: &[(f32, Color)]) {}
    fn light(&mut self, _: Rect, _: f32, _: (f32, f32), _: f32, _: Color, _: f32) {}
    fn circle(&mut self, _: f32, _: f32, _: f32, _: Color) {}
    fn arc(&mut self, _: f32, _: f32, _: f32, _: f32, _: (f32, f32), _: Color) {}
    fn chart(&mut self, _: Rect, _: &[f32], _: f32, _: Color, _: bool) {}
    fn text(&mut self, s: &str, _: Rect, _: crate::canvas::Text) {
        self.texts.push(s.to_string());
    }
    fn paragraph(&mut self, s: &str, _: Rect, _: crate::canvas::Text) {
        self.texts.push(s.to_string());
    }
    fn measure(&self, s: &str, size: f32, w: u16) -> f32 {
        Nothing.measure(s, size, w)
    }
    fn char_at(&self, s: &str, size: f32, w: u16, x: f32) -> usize {
        Nothing.char_at(s, size, w, x)
    }
    fn icon(&mut self, _: char, _: Rect, _: f32, _: Color) {}
    fn picture(&mut self, _: &Arc<Picture>, _: Rect, _: f32, _: f32, _: bool) {}
    fn clip(&mut self, _: Rect) {}
    fn unclip(&mut self) {}
    fn layer(&mut self, _: f32) {}
    fn unlayer(&mut self) {}
}

fn click_at(t: &mut Tasks, i: &mut Input, x: f32, y: f32) {
    i.mouse = (x, y);
    (i.press[0], i.down[0]) = (true, true);
    frame(t, i);
    (i.release[0], i.down[0]) = (true, false);
    frame(t, i);
}

#[test]
fn process_rules_context_menu_save_delete_and_badge_rendering() {
    let mut t = Tasks::default();
    let v = vec![proc(101, "back", 0.2, 40, false), proc(104, "edit", 0.1, 80, true), Proc { pid: 5, name: "System".into(), vital: true, ..Default::default() }];
    t.hear(Msg::Now(Box::new(Now { procs: v, memory: 1, memory_total: 2, ..Default::default() })), 1.0);
    let mut i = input();
    frame(&mut t, &mut i);

    // Right-click on first app row ("edit": y = 56 + 48 + 50 + 4 + 34 + 19 = 211)
    i.mouse = (400.0, 211.0);
    i.release[1] = true;
    frame(&mut t, &mut i);
    let rule_menu_act = t.menu.as_ref().expect("context menu opened").items.iter().find(|it| it.label == "Always apply rule…").expect("Always apply rule submenu item").clone_act_enabled();
    assert!(rule_menu_act.is_some(), "Always apply rule… should be enabled for non-vital process");

    let pal = Palette::new(true, Color::from_hsl(210.0, 0.7, 0.6), 0.2).lit(1.0);
    let (mut c, mut mem) = (Nothing, Memory::default());
    {
        let ui = Ui::new(&mut c, &i, &mut mem, &pal, SIZE);
        t.act(rule_menu_act.unwrap(), &ui);
    }

    // Submenu exposes all 4 rule actions, with Clear saved rule initially disabled
    let sub = t.menu.as_ref().expect("rule submenu opened");
    let labels: Vec<&str> = sub.items.iter().map(|it| it.label.as_str()).collect();
    assert_eq!(labels, ["Always Below Normal + Eco", "Always High Priority", "Save current Priority/Eco as rule", "Clear saved rule"]);
    assert!(!sub.items[3].on, "Clear saved rule must be disabled before a rule exists");
    let below_eco_act = sub.items[0].act.clone().unwrap();
    let high_prio_act = sub.items[1].act.clone().unwrap();

    // Save "Always Below Normal + Eco" rule -> emits Ask::SaveRule and renders badge pill
    t.menu = None;
    t.asks();
    {
        let ui = Ui::new(&mut c, &i, &mut mem, &pal, SIZE);
        t.act(below_eco_act, &ui);
    }
    let want_below = ProcessRule { exe: "edit.exe".into(), priority: Some(PRIORITY_BELOW), eco: Some(true), affinity: None, auto_balance: false };
    assert_eq!(t.asks(), [Ask::SaveRule(want_below.clone())]);
    assert_eq!(t.rules.find(r"C:\edit.exe"), Some(&want_below));

    let mut rec = TextRecorder::default();
    t.frame(&mut rec, &i, &pal, SIZE);
    assert!(rec.texts.iter().any(|s| s == "Below · Eco"), "expected rule pill badge 'Below · Eco', got {:?}", rec.texts);

    // Save "Always High Priority" -> updates rule and renders "Rule: High"
    t.asks();
    {
        let ui = Ui::new(&mut c, &i, &mut mem, &pal, SIZE);
        t.act(high_prio_act, &ui);
    }
    let want_high = ProcessRule { exe: "edit.exe".into(), priority: Some(PRIORITY_HIGH), eco: Some(false), affinity: None, auto_balance: false };
    assert_eq!(t.asks(), [Ask::SaveRule(want_high.clone())]);
    rec.texts.clear();
    t.frame(&mut rec, &i, &pal, SIZE);
    assert!(rec.texts.iter().any(|s| s == "Rule: High"), "expected rule pill badge 'Rule: High', got {:?}", rec.texts);

    // Save current Priority/Eco after changing Priority to Above normal
    t.asks();
    {
        let ui = Ui::new(&mut c, &i, &mut mem, &pal, SIZE);
        t.act(Do::Set(Priority::Above), &ui);
    }
    i.mouse = (400.0, 211.0);
    i.release[1] = true;
    frame(&mut t, &mut i);
    let rule_menu_act2 = t.menu.as_ref().unwrap().items.iter().find(|it| it.label == "Always apply rule…").unwrap().act.clone().unwrap();
    {
        let ui = Ui::new(&mut c, &i, &mut mem, &pal, SIZE);
        t.act(rule_menu_act2, &ui);
    }
    let sub2 = t.menu.as_ref().expect("rule submenu reopened");
    assert!(sub2.items[3].on, "Clear saved rule must be enabled when a rule exists");
    let save_cur_act = sub2.items[2].act.clone().unwrap();
    let delete_act = sub2.items[3].act.clone().unwrap();
    t.menu = None;
    t.asks();
    {
        let ui = Ui::new(&mut c, &i, &mut mem, &pal, SIZE);
        t.act(save_cur_act, &ui);
    }
    assert_eq!(t.asks(), [Ask::SaveRule(ProcessRule { exe: "edit.exe".into(), priority: Some(PRIORITY_ABOVE), eco: Some(false), affinity: None, auto_balance: false })]);

    // Delete saved rule -> emits Ask::DeleteRule and removes badge pill
    t.asks();
    {
        let ui = Ui::new(&mut c, &i, &mut mem, &pal, SIZE);
        t.act(delete_act, &ui);
    }
    assert_eq!(t.asks(), [Ask::DeleteRule("edit.exe".into())]);
    assert!(t.rules.find(r"C:\edit.exe").is_none());
    rec.texts.clear();
    t.frame(&mut rec, &i, &pal, SIZE);
    assert!(!rec.texts.iter().any(|s| s.contains("Rule:") || s == "Below · Eco"));

    // Msg::Rules replaces rule store cleanly
    let mut external = RuleStore::default();
    external.upsert(want_below.clone());
    t.hear(Msg::Rules(external), 2.0);
    assert_eq!(t.rules.find(r"C:\edit.exe"), Some(&want_below));

    // Vital process ("System") cannot save rules via context menu or direct action
    t.chosen = Some(("System".into(), 0));
    t.asks();
    {
        let ui = Ui::new(&mut c, &i, &mut mem, &pal, SIZE);
        t.act(Do::SaveRule(ProcessRule { exe: "System".into(), priority: Some(PRIORITY_LOW), eco: Some(true), affinity: None, auto_balance: false }), &ui);
    }
    assert!(t.asks().is_empty(), "vital process must refuse SaveRule");
    assert!(t.say.is_some());
}

trait ItemTestExt<A: Clone> {
    fn clone_act_enabled(&self) -> Option<A>;
}
impl<A: Clone> ItemTestExt<A> for Item<A> {
    fn clone_act_enabled(&self) -> Option<A> {
        self.on.then(|| self.act.clone()).flatten()
    }
}

#[test]
fn foreground_balance_toolbar_toggle_and_persistence() {
    let (mut t, mut i) = (some(), input());
    assert!(!t.foreground_balance);
    frame(&mut t, &mut i);
    t.asks();

    // Compute exact center of the "Foreground balance" chip in Processes toolbar.
    let chip_w = |label: &str| 20.0 + 23.0 + Nothing.measure(label, 12.5, 500);
    let card_x = 10.0 + 188.0 + 10.0;
    let x = card_x + 9.0 + chip_w("Run new task") + 6.0 + chip_w("Command line") + 6.0 + chip_w("Find file lock") + 6.0;
    let cx = x + chip_w("Foreground balance") * 0.5;
    let cy = 56.0 + 8.0 + 16.0;

    click_at(&mut t, &mut i, cx, cy);
    assert!(t.foreground_balance);
    let asks = t.asks();
    assert!(asks.contains(&Ask::SetForegroundBalance(true)), "expected SetForegroundBalance(true), got {asks:?}");
    let saved_json = asks.iter().rev().find_map(|a| if let Ask::Save(s) = a { Some(s.clone()) } else { None }).unwrap();
    let restored = Tasks::new(&saved_json);
    assert!(restored.foreground_balance, "foreground_balance must persist across restart");

    click_at(&mut t, &mut i, cx, cy);
    assert!(!t.foreground_balance);
    assert!(t.asks().contains(&Ask::SetForegroundBalance(false)));
}

#[test]
fn runaway_banner_actions_dismissal_and_vital_protection() {
    use sheen_core::rules::RunawayReason;

    let mut t = Tasks::default();
    let v = vec![proc(101, "leak", 0.92, 7168, false), proc(102, "edit", 0.05, 80, true), Proc { pid: 5, name: "System".into(), vital: true, ..Default::default() }];
    t.hear(Msg::Now(Box::new(Now { procs: v.clone(), memory: 8 << 30, memory_total: 16 << 30, ..Default::default() })), 1.0);
    let mut i = input();
    let pal = Palette::new(true, Color::from_hsl(210.0, 0.7, 0.6), 0.2).lit(1.0);

    let alert = RunawayAlert { pid: 101, exe: r"C:\leak.exe".into(), name: "leak".into(), ram_bytes: 7 << 30, cpu_pct: 92.0, sustained_secs: 45, reason: RunawayReason::Both };
    t.hear(Msg::Runaway(Some(alert.clone())), 1.1);
    assert_eq!(t.runaway, Some(alert.clone()));

    let mut rec = TextRecorder::default();
    t.frame(&mut rec, &i, &pal, SIZE);
    assert!(rec.texts.iter().any(|s| s.contains("Runaway process: leak")), "banner title missing: {:?}", rec.texts);
    assert!(rec.texts.iter().any(|s| s.contains("7.00 GB RAM") && s.contains("92% CPU")), "banner metrics missing: {:?}", rec.texts);
    assert!(rec.texts.iter().any(|s| s == "Efficiency Mode"));
    assert!(rec.texts.iter().any(|s| s == "Suspend"));
    assert!(rec.texts.iter().any(|s| s == "End Tree"));
    assert!(rec.texts.iter().any(|s| s == "Dismiss"));

    // Compute exact banner button rectangles at SIZE (1100, 700):
    // Card rect: x=208, y=56, w=882, h=634; bar takes top 48 (y=56..104); banner_slot is y=104..158.
    let banner = rect(208.0, 104.0, 882.0, 54.0).inset(12.0, 4.0);
    let mut q = banner.inset(12.0, 0.0);
    q.cut_left(18.0 + 10.0);
    let dismiss_r = q.cut_right(68.0).center(68.0, 28.0);
    q.cut_right(6.0);
    let end_r = q.cut_right(78.0).center(78.0, 28.0);
    q.cut_right(6.0);
    let susp_r = q.cut_right(74.0).center(74.0, 28.0);
    q.cut_right(6.0);
    let eco_r = q.cut_right(116.0).center(116.0, 28.0);

    // 1. Click Efficiency Mode
    t.asks();
    click_at(&mut t, &mut i, eco_r.cx(), eco_r.cy());
    assert_eq!(t.asks(), [Ask::Eco(vec![101], true)]);
    assert!(t.runaway.is_none());

    // 2. Click Suspend
    t.hear(Msg::Runaway(Some(alert.clone())), 1.2);
    t.asks();
    click_at(&mut t, &mut i, susp_r.cx(), susp_r.cy());
    assert_eq!(t.asks(), [Ask::Suspend(101)]);
    assert!(t.runaway.is_none());

    // 3. Click End Tree
    t.hear(Msg::Runaway(Some(alert.clone())), 1.3);
    t.asks();
    click_at(&mut t, &mut i, end_r.cx(), end_r.cy());
    assert_eq!(t.asks(), [Ask::EndTree(101)]);
    assert!(t.runaway.is_none());

    // 4. Click Dismiss -> clears alert and suppresses re-delivery while pid stays alive
    t.hear(Msg::Runaway(Some(alert.clone())), 1.4);
    t.asks();
    click_at(&mut t, &mut i, dismiss_r.cx(), dismiss_r.cy());
    assert!(t.asks().is_empty());
    assert!(t.runaway.is_none());
    t.hear(Msg::Runaway(Some(alert.clone())), 1.5);
    assert!(t.runaway.is_none(), "dismissed PID must stay suppressed while alive");

    // Once pid 101 exits, dismissal clears so a fresh run can alert again
    t.hear(Msg::Now(Box::new(Now { procs: vec![v[1].clone(), v[2].clone()], memory: 1, memory_total: 2, ..Default::default() })), 2.0);
    t.hear(Msg::Runaway(Some(alert.clone())), 2.1);
    assert_eq!(t.runaway, Some(alert));

    // 5. Vital-process protection on Runaway banner actions (buttons disabled + act refuses)
    let vital_alert = RunawayAlert { pid: 5, exe: "System".into(), name: "System".into(), ram_bytes: 8 << 30, cpu_pct: 95.0, sustained_secs: 60, reason: RunawayReason::Both };
    t.hear(Msg::Runaway(Some(vital_alert.clone())), 2.2);
    t.asks();
    for btn in [eco_r, susp_r, end_r] {
        click_at(&mut t, &mut i, btn.cx(), btn.cy());
    }
    assert!(t.asks().is_empty(), "disabled banner buttons on vital PID must emit zero asks");
    assert_eq!(t.runaway, Some(vital_alert));

    let (mut c, mut mem) = (Nothing, Memory::default());
    let ui = Ui::new(&mut c, &i, &mut mem, &pal, SIZE);
    for bad_act in [Do::RunawayEco(5), Do::RunawaySuspend(5), Do::RunawayEndTree(5), Do::RunawayEndTree(4)] {
        t.say = None;
        t.act(bad_act, &ui);
        assert!(t.asks().is_empty(), "vital/low PID runaway action must be refused");
        assert!(t.say.is_some());
    }
    // Dismiss still clears even a vital banner cleanly
    click_at(&mut t, &mut i, dismiss_r.cx(), dismiss_r.cy());
    assert!(t.runaway.is_none());
}

#[test]
fn frame_scaled_applies_dpi_scale_to_top_sheen() {
    #[derive(Default)]
    struct StrokeRec {
        strokes: Vec<(Rect, f32, f32, Color)>,
    }
    impl Canvas for StrokeRec {
        fn fill(&mut self, _: Rect, _: f32, _: Color) {}
        fn gradient(&mut self, _: Rect, _: f32, _: &[(f32, Color)], _: bool) {}
        fn stroke(&mut self, r: Rect, rad: f32, w: f32, c: Color) {
            self.strokes.push((r, rad, w, c));
        }
        fn rim(&mut self, _: Rect, _: f32, _: f32, _: &[(f32, Color)]) {}
        fn light(&mut self, _: Rect, _: f32, _: (f32, f32), _: f32, _: Color, _: f32) {}
        fn circle(&mut self, _: f32, _: f32, _: f32, _: Color) {}
        fn arc(&mut self, _: f32, _: f32, _: f32, _: f32, _: (f32, f32), _: Color) {}
        fn chart(&mut self, _: Rect, _: &[f32], _: f32, _: Color, _: bool) {}
        fn text(&mut self, _: &str, _: Rect, _: crate::canvas::Text) {}
        fn paragraph(&mut self, _: &str, _: Rect, _: crate::canvas::Text) {}
        fn measure(&self, s: &str, size: f32, w: u16) -> f32 {
            Nothing.measure(s, size, w)
        }
        fn char_at(&self, s: &str, size: f32, w: u16, x: f32) -> usize {
            Nothing.char_at(s, size, w, x)
        }
        fn icon(&mut self, _: char, _: Rect, _: f32, _: Color) {}
        fn picture(&mut self, _: &Arc<Picture>, _: Rect, _: f32, _: f32, _: bool) {}
        fn clip(&mut self, _: Rect) {}
        fn unclip(&mut self) {}
        fn layer(&mut self, _: f32) {}
        fn unlayer(&mut self) {}
    }

    let mut t = some();
    let i = input();
    let pal = Palette::new(true, Color::from_hsl(210.0, 0.7, 0.6), 0.2).lit(1.0);
    let mut rec = StrokeRec::default();
    t.frame_scaled(&mut rec, &i, &pal, SIZE, 1.5);
    let px = 1.0 / 1.5;
    assert!(rec.strokes.iter().any(|(_, _, w, c)| (*w - px).abs() < 1e-5 && (c.a - 0.085).abs() < 1e-4 && c.r == 1.0), "expected 1/1.5 physical px top_sheen stroke, got {:?}", rec.strokes);
}

#[test]
fn draw_locks_refreshes_after_end_clears_loading_on_fail_and_jump_clears_find_filter() {
    let mut t = Tasks::default();
    let v = vec![proc(103, "web", 0.02, 100, false), proc(104, "edit", 0.1, 50, true), Proc { pid: 4, name: "System".into(), vital: true, ..Default::default() }];
    t.hear(Msg::Now(Box::new(Now { procs: v, memory: 1, memory_total: 2, ..Default::default() })), 1.0);
    let mut i = input();
    // Type a filter in FIND that excludes pid 103 ("web")
    i.ctrl = true;
    i.keys = vec![Key::Char('F')];
    frame(&mut t, &mut i);
    i.ctrl = false;
    i.text = "edit".into();
    frame(&mut t, &mut i);
    assert_eq!(t.groups.len(), 1);

    t.find_locks(r"C:\work\locked.db", 1.5);
    i.now = 2.0;
    t.asks();
    // Msg::Failed resets lock_loading cleanly so the view is not wedged.
    t.hear(Msg::Failed("Access denied".into()), 1.55);
    assert!(!t.lock_loading);

    t.hear(Msg::Locks(r"C:\work\locked.db".into(), vec![LockInfo { pid: 103, name: "web".into(), exe: r"C:\web.exe".into(), kind: "Other".into(), vital: false }]), 1.6);
    frame(&mut t, &mut i);
    t.asks();

    // Exact button rects for row 0 in draw_locks at SIZE (1100, 700):
    // card x=208, y=56, w=882, h=634; inset(16, 14) -> a.x=224, a.y=70, a.w=850
    // head(38) + gap(6) + bar(38) + gap(12) + line(0) + gap(8) = +102 -> list a.y = 172
    // row 0 inset(0,2) -> y=174..228, cy=201; inset(12,0) -> right=224+850-14-12 = 1048
    // end_btn is [952..1048], jump_btn is [832..944]
    click_at(&mut t, &mut i, 1000.0, 201.0);
    let asks = t.asks();
    assert_eq!(asks, [Ask::End(vec![103]), Ask::FindLocks(r"C:\work\locked.db".into())]);
    assert!(t.lock_loading);

    // Simulate race: FindLocks arrived before End completed (pid 103 still in Locks), then Msg::Now reports pid 103 exited.
    t.hear(Msg::Locks(r"C:\work\locked.db".into(), vec![LockInfo { pid: 103, name: "web".into(), exe: r"C:\web.exe".into(), kind: "Other".into(), vital: false }]), 1.7);
    assert!(!t.lock_loading);
    t.asks();
    let mut n = Now::clone(&t.now);
    n.procs.retain(|p| p.pid != 103);
    t.hear(Msg::Now(Box::new(n)), 1.8);
    assert_eq!(t.asks(), [Ask::FindLocks(r"C:\work\locked.db".into())]);

    // Clicking "Show process" (jump_btn) clears active FIND filter and selects pid 103
    let restore = vec![proc(103, "web", 0.02, 100, false), proc(104, "edit", 0.1, 50, true)];
    t.hear(Msg::Now(Box::new(Now { procs: restore, memory: 1, memory_total: 2, ..Default::default() })), 1.9);
    t.hear(Msg::Locks(r"C:\work\locked.db".into(), vec![LockInfo { pid: 103, name: "web".into(), exe: r"C:\web.exe".into(), kind: "Other".into(), vital: false }]), 1.95);
    frame(&mut t, &mut i);
    click_at(&mut t, &mut i, 888.0, 201.0);
    assert_eq!(t.page, Page::Procs);
    assert_eq!(t.pids(), [103]);
}

#[test]
fn altgr_does_not_trigger_ctrl_shortcuts_while_real_ctrl_f_focuses_find() {
    let (mut t, mut i) = (some(), input());
    assert!(!t.typing());
    assert!(t.running.is_none());

    // AltGr sets ctrl=true && alt=true; Key::Char('F') / ('N') / ('2') must NOT hijack focus, open Run, or switch tabs.
    i.ctrl = true;
    i.alt = true;
    i.keys = vec![Key::Char('F'), Key::Char('N'), Key::Char('2')];
    frame(&mut t, &mut i);
    assert!(!t.typing(), "AltGr+F must not focus FIND");
    assert!(t.running.is_none(), "AltGr+N must not open Run new task");
    assert_eq!(t.page, Page::Procs, "AltGr+2 must not switch page");

    // Genuine Ctrl+F (ctrl=true, alt=false) focuses FIND.
    i.ctrl = true;
    i.alt = false;
    i.keys = vec![Key::Char('F')];
    frame(&mut t, &mut i);
    assert!(t.typing(), "Ctrl+F must focus FIND");
}

#[test]
fn what_slowed_the_pc_has_a_page_only_while_it_is_remembered() {
    use sheen_core::slow::{Full, Slow, Who};
    let mut t = Tasks::new(r#"{"page":"Slow"}"#);
    assert!(matches!(t.asks()[..], [Ask::Slow]), "it was open the last time");
    t.hear(Msg::Slow(None), 1.0);
    assert_eq!(t.page, Page::Procs);
    assert_eq!(t.pages().len(), 5);
    let s = Slow { what: Full::Cpu, from: 1_000_000, to: 1_000_400, most: 1.0, who: vec![Who { exe: "render.exe".into(), part: 0.8 }] };
    t.hear(Msg::Slow(Some((vec![s], 1_003_600))), 1.1);
    let mut i = Input { heard: true, ctrl: true, keys: vec![Key::Char('6')], now: 2.0, ..Default::default() };
    let pal = Palette::new(true, Color::WHITE, 0.2);
    t.frame(&mut Nothing, &i, &pal, (1000.0, 700.0));
    assert_eq!(t.page, Page::Slow);
    i.settle();
    i.now = 3.0;
    let out = t.frame(&mut Nothing, &i, &pal, (1000.0, 700.0));
    assert!(out.said.iter().any(|s| s.name.ends_with("Processor full for 7 minutes. render 80%")), "{:?}", out.said);
}
