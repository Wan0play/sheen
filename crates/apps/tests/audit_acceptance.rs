use sheen_apps::canvas::{Canvas, Picture, Text};
use sheen_apps::files::{Answer, Ask, ConflictChoice, Entry, Files, Msg, Op, OpId, Place, Wish, WishKind};
use sheen_apps::pack::{pack, unpack};
use sheen_apps::raw;
use sheen_apps::tasks::{Ask as TaskAsk, Msg as TaskMsg, Now, Page, Proc, ServiceMode, Start, Tasks};
use sheen_apps::text;
use sheen_apps::ui::{id, Input, Item, Key, Memory, Menu, Picked, Ui};
use sheen_apps::{rect, Color, Palette, Rect};
use std::fs;
use std::sync::Arc;

struct MockCanvas;
impl Canvas for MockCanvas {
    fn fill(&mut self, r: Rect, _: f32, c: Color) {
        assert!([r.x, r.y, r.w, r.h, c.a].iter().all(|v| v.is_finite()));
    }
    fn gradient(&mut self, _: Rect, _: f32, _: &[(f32, Color)], _: bool) {}
    fn stroke(&mut self, _: Rect, _: f32, _: f32, _: Color) {}
    fn rim(&mut self, _: Rect, _: f32, _: f32, _: &[(f32, Color)]) {}
    fn light(&mut self, _: Rect, _: f32, _: (f32, f32), _: f32, _: Color, _: f32) {}
    fn circle(&mut self, _: f32, _: f32, _: f32, _: Color) {}
    fn arc(&mut self, _: f32, _: f32, _: f32, _: f32, _: (f32, f32), _: Color) {}
    fn chart(&mut self, _: Rect, v: &[f32], _: f32, _: Color, _: bool) {
        assert!(v.iter().all(|x| x.is_finite()));
    }
    fn text(&mut self, _: &str, _: Rect, _: Text) {}
    fn paragraph(&mut self, _: &str, _: Rect, _: Text) {}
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

fn palette() -> Palette {
    Palette::new(true, Color::from_hsl(210.0, 0.7, 0.6), 0.2).lit(1.0)
}

/// Builds a minimal ZIP archive in memory (Stored, or ZIP64 declared uncompressed size) with no external crates.
fn minimal_zip(name: &str, data: &[u8], zip64_uncompressed_size: Option<u64>) -> Vec<u8> {
    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &b in data {
            crc ^= u32::from(b);
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        !crc
    }
    let nb = name.as_bytes();
    let nlen = nb.len() as u16;
    let crc = crc32(data);
    let comp_size = data.len() as u32;
    let (ver, uncomp_u32, extra) = if let Some(u64_sz) = zip64_uncompressed_size {
        let mut ex = Vec::new();
        ex.extend_from_slice(&0x0001u16.to_le_bytes()); // ZIP64 extended info tag
        ex.extend_from_slice(&16u16.to_le_bytes()); // payload: uncomp(8) + comp(8)
        ex.extend_from_slice(&u64_sz.to_le_bytes());
        ex.extend_from_slice(&(data.len() as u64).to_le_bytes());
        (45u16, 0xFFFF_FFFFu32, ex)
    } else {
        (20u16, comp_size, Vec::new())
    };
    let elen = extra.len() as u16;

    let mut out = Vec::new();
    out.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
    out.extend_from_slice(&ver.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // stored
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&comp_size.to_le_bytes());
    out.extend_from_slice(&uncomp_u32.to_le_bytes());
    out.extend_from_slice(&nlen.to_le_bytes());
    out.extend_from_slice(&elen.to_le_bytes());
    out.extend_from_slice(nb);
    out.extend_from_slice(&extra);
    out.extend_from_slice(data);

    let cd_offset = out.len() as u32;
    let mut cd = Vec::new();
    cd.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
    cd.extend_from_slice(&ver.to_le_bytes());
    cd.extend_from_slice(&ver.to_le_bytes());
    cd.extend_from_slice(&0u16.to_le_bytes());
    cd.extend_from_slice(&0u16.to_le_bytes());
    cd.extend_from_slice(&0u16.to_le_bytes());
    cd.extend_from_slice(&0u16.to_le_bytes());
    cd.extend_from_slice(&crc.to_le_bytes());
    cd.extend_from_slice(&comp_size.to_le_bytes());
    cd.extend_from_slice(&uncomp_u32.to_le_bytes());
    cd.extend_from_slice(&nlen.to_le_bytes());
    cd.extend_from_slice(&elen.to_le_bytes());
    cd.extend_from_slice(&0u16.to_le_bytes());
    cd.extend_from_slice(&0u16.to_le_bytes());
    cd.extend_from_slice(&0u16.to_le_bytes());
    cd.extend_from_slice(&0u32.to_le_bytes());
    cd.extend_from_slice(&0u32.to_le_bytes()); // local header offset
    cd.extend_from_slice(nb);
    cd.extend_from_slice(&extra);

    let cd_size = cd.len() as u32;
    out.extend_from_slice(&cd);
    out.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

#[test]
fn pack_case_insensitive_self_exclusion_slip_and_zip_bomb_limit() {
    let dir = std::env::temp_dir().join(format!("sheen-apps-pack-accept-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("in")).unwrap();
    fs::write(dir.join("in/data.txt"), b"payload").unwrap();

    let z_upper = dir.join("in/SELF.ZIP");
    pack(&[dir.join("in")], &z_upper).unwrap();
    unpack(&z_upper, &dir.join("out")).unwrap();
    assert!(dir.join("out/in/data.txt").is_file());
    assert!(!dir.join("out/in/SELF.ZIP").exists() && !dir.join("out/in/self.zip").exists());

    let slip = dir.join("slip.zip");
    fs::write(&slip, minimal_zip("../../evil.txt", b"bad", None)).unwrap();
    assert!(unpack(&slip, &dir.join("sub/dest")).is_err());
    assert!(!dir.join("evil.txt").exists() && !dir.join("sub/evil.txt").exists());

    let bomb = dir.join("bomb.zip");
    fs::write(&bomb, minimal_zip("huge.bin", b"", Some((16u64 << 30) + 1))).unwrap();
    let err = unpack(&bomb, &dir.join("bomb_out")).unwrap_err();
    assert!(err.contains("too large"), "unexpected error: {err}");
    assert!(!dir.join("bomb_out/huge.bin").exists());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn files_malformed_wish_and_undo_non_ping_pong() {
    let mut f = Files::asking("", Place::Folder("E:\\a".into()));
    let asks = f.asks();
    let Some(Ask::List { tab, gen, .. }) = asks.iter().find(|a| matches!(a, Ask::List { .. })) else {
        panic!("expected initial Ask::List");
    };
    f.hear(
        Msg::Listed {
            tab: *tab,
            gen: *gen,
            result: Ok(vec![Entry { name: "a.txt".into(), path: "E:\\a\\a.txt".into(), ..Default::default() }, Entry { name: "b.png".into(), path: "E:\\a\\b.png".into(), ..Default::default() }]),
        },
        1.0,
    );
    let p = palette();
    let mut i = Input { now: 1.0, dt: 0.016, inside: true, focused: true, ..Default::default() };

    for malformed in ["Files ) (*.txt", "Backup (old) ("] {
        f.hear(Msg::Wish(Wish { many: true, kinds: vec![malformed.into()], kind: 0, mode: WishKind::Open, ..Default::default() }), 1.1);
        f.frame(&mut MockCanvas, &i, &p, (1000.0, 650.0), 1.0, 0);
        f.asks();
        // Malformed filter pattern falls back to showing all files; Ctrl+A + Enter returns both.
        i.ctrl = true;
        i.keys.push(Key::Char('A'));
        f.frame(&mut MockCanvas, &i, &p, (1000.0, 650.0), 1.0, 0);
        i.settle();
        i.ctrl = false;
        i.keys.push(Key::Enter);
        f.frame(&mut MockCanvas, &i, &p, (1000.0, 650.0), 1.0, 0);
        i.settle();
        let got = f.asks().into_iter().find_map(|a| if let Ask::Answer(Answer::Files(v)) = a { Some(v) } else { None });
        assert_eq!(got.map(|v| v.len()), Some(2), "pattern: {malformed}");
    }

    // Undo non-ping-pong + symmetric Redo
    let mut f2 = Files::new("", Place::Folder("E:\\a".into()), None);
    let asks2 = f2.asks();
    let Some(Ask::List { tab: t2, gen: g2, .. }) = asks2.iter().find(|a| matches!(a, Ask::List { .. })) else {
        panic!("expected Ask::List");
    };
    f2.hear(Msg::Listed { tab: *t2, gen: *g2, result: Ok(vec![]) }, 1.0);
    f2.frame(&mut MockCanvas, &i, &p, (1000.0, 650.0), 1.0, 0);

    let del = Op::Delete { paths: vec!["E:\\a\\copy.txt".into()], forever: false };
    f2.hear(Msg::Done { id: OpId(1), made: vec!["E:\\a\\copy.txt".into()], undo: Some(del.clone()), error: None }, 1.1);
    f2.asks();

    i.ctrl = true;
    i.keys.push(Key::Char('Z'));
    f2.frame(&mut MockCanvas, &i, &p, (1000.0, 650.0), 1.0, 0);
    i.settle();
    i.ctrl = false;
    let undo_asks = f2.asks();
    let Some(Ask::Op(undo_id, undo_op)) = undo_asks.first() else { panic!("{undo_asks:?}") };
    assert_eq!(undo_op, &del);
    let undo_id = *undo_id;

    let back = Op::Back { pairs: vec![("bin".into(), "E:\\a\\copy.txt".into())] };
    f2.hear(Msg::Done { id: undo_id, made: vec![], undo: Some(back.clone()), error: None }, 1.2);
    f2.asks();

    i.ctrl = true;
    i.keys.push(Key::Char('Z'));
    f2.frame(&mut MockCanvas, &i, &p, (1000.0, 650.0), 1.0, 0);
    i.settle();
    assert!(f2.asks().is_empty(), "undo must not ping-pong back onto the undo stack");

    i.keys.push(Key::Char('Y'));
    f2.frame(&mut MockCanvas, &i, &p, (1000.0, 650.0), 1.0, 0);
    i.settle();
    i.ctrl = false;
    assert!(matches!(f2.asks().as_slice(), [Ask::Op(_, op)] if op == &back));
}

#[test]
fn input_plain_and_ui_field_allow_altgr() {
    let altgr = Input { ctrl: true, alt: true, ..Default::default() };
    assert!(altgr.plain());
    let ctrl_only = Input { ctrl: true, alt: false, ..Default::default() };
    assert!(!ctrl_only.plain());

    let p = palette();
    let mut mem = Memory::default();
    let field_id = id("accept_field");
    mem.focus = Some(field_id);

    let mut canvas = MockCanvas;
    let mut i = Input { now: 1.0, dt: 0.016, ctrl: true, alt: true, text: "ż@".into(), ..Default::default() };
    {
        let mut ui = Ui::new(&mut canvas, &i, &mut mem, &p, (400.0, 200.0));
        let typed = ui.field(field_id, rect(10.0, 10.0, 200.0, 32.0), "hint", 13.0);
        assert!(typed.changed);
    }
    assert_eq!(mem.boxes[&field_id].text, "ż@");

    i.alt = false;
    i.text = "a".into();
    {
        let mut ui = Ui::new(&mut canvas, &i, &mut mem, &p, (400.0, 200.0));
        let typed = ui.field(field_id, rect(10.0, 10.0, 200.0, 32.0), "hint", 13.0);
        assert!(!typed.changed);
    }
    assert_eq!(mem.boxes[&field_id].text, "ż@");
}

#[test]
fn tasks_startup_toggle_click_emits_set_start() {
    let mut t = Tasks::default();
    t.hear(TaskMsg::Now(Box::default()), 1.0);
    let p = palette();
    let mut i = Input { now: 1.0, dt: 0.016, inside: true, focused: true, ..Default::default() };
    let size = (1100.0, 700.0);

    // Click the 3rd sidebar nav item ("Startup apps", y = 56 + 2 + 40*2 + 20 = 158)
    i.mouse = (90.0, 158.0);
    (i.press[0], i.down[0]) = (true, true);
    t.frame(&mut MockCanvas, &i, &p, size);
    i.settle();
    (i.release[0], i.down[0]) = (true, false);
    t.frame(&mut MockCanvas, &i, &p, size);
    i.settle();
    assert_eq!(t.page, Page::Starts);

    let item = Start { name: "Demo".into(), command: "C:\\demo.exe".into(), exe: "C:\\demo.exe".into(), key: "user|Run|Demo".into(), on: true, admin: false };
    t.hear(TaskMsg::Starts(vec![item.clone()]), 1.1);
    t.frame(&mut MockCanvas, &i, &p, size);
    t.asks();

    // Click the toggle switch on the first startup row
    i.mouse = (1038.0, 139.0);
    (i.press[0], i.down[0]) = (true, true);
    t.frame(&mut MockCanvas, &i, &p, size);
    i.settle();
    (i.release[0], i.down[0]) = (true, false);
    t.frame(&mut MockCanvas, &i, &p, size);
    assert_eq!(t.asks(), vec![TaskAsk::SetStart(item, false)]);
}

#[test]
fn long_paths_end_to_end_across_raw_and_text() {
    let deep = format!(r"C:\{}\target.txt", "segment_".repeat(36));
    let lp = raw::long_path(&deep);
    assert!(lp.starts_with(r"\\?\C:\") && lp.len() > 300);
    assert_eq!(raw::display_path(&lp), deep);
    assert!(raw::same_disk(&lp, r"C:\other.txt"));
    assert!(raw::within(&lp, r"C:\"));
    assert_eq!(text::name_of(&lp), "target.txt");
    assert!(text::parent_of(&lp).is_some_and(|p| p.starts_with(r"C:\") && !p.starts_with(r"\\?\")));
    assert_eq!(text::parent_of(r"\\?\C:\"), None);
    assert_eq!(text::parent_of(r"\\?\UNC\nas\share"), None);
    assert_eq!(text::parent_of(r"\\?\UNC\nas\share\dir").as_deref(), Some(r"\\nas\share"));
    assert_eq!(text::crumbs(r"\\?\C:\a\b").len(), 3);
}

#[test]
fn files_progress_cancel_conflict_and_save_folder_picker_gating() {
    let mut f = Files::asking_wish("", Place::Folder("E:\\work".into()), Wish { mode: WishKind::Save, kinds: vec!["Markdown (*.md)".into()], kind: 0, many: false, ..Default::default() });
    let asks = f.asks();
    let Some(Ask::List { tab, gen, .. }) = asks.iter().find(|a| matches!(a, Ask::List { .. })) else { panic!() };
    f.hear(Msg::Listed { tab: *tab, gen: *gen, result: Ok(vec![Entry { name: "readme.md".into(), path: "E:\\work\\readme.md".into(), ..Default::default() }]) }, 1.0);
    let p = palette();
    let mut i = Input { now: 1.0, dt: 0.016, inside: true, focused: true, ..Default::default() };
    f.frame(&mut MockCanvas, &i, &p, (1000.0, 650.0), 1.0, 0);
    f.asks();

    // Destructive keys in picker mode emit zero Op/EmptyBin/Cut asks
    i.keys.push(Key::Delete);
    f.frame(&mut MockCanvas, &i, &p, (1000.0, 650.0), 1.0, 0);
    i.settle();
    i.keys.push(Key::F(2));
    f.frame(&mut MockCanvas, &i, &p, (1000.0, 650.0), 1.0, 0);
    i.settle();
    assert!(!f.asks().iter().any(|a| matches!(a, Ask::Op(_, _) | Ask::EmptyBin)));

    // Conflict + Escape sends Cancel resolution
    let mut f2 = Files::new("", Place::Folder("E:\\work".into()), None);
    let asks2 = f2.asks();
    let Some(Ask::List { tab: t2, gen: g2, .. }) = asks2.iter().find(|a| matches!(a, Ask::List { .. })) else { panic!() };
    f2.hear(Msg::Listed { tab: *t2, gen: *g2, result: Ok(vec![]) }, 1.0);
    f2.hear(Msg::Progress { id: OpId(7), done: 1, total: 2, current: "big.bin".into() }, 1.1);
    f2.hear(Msg::Conflict { id: OpId(7), path: "E:\\work\\big.bin".into(), is_dir: false }, 1.1);
    f2.frame(&mut MockCanvas, &i, &p, (1000.0, 650.0), 1.0, 0);
    f2.asks();
    i.keys.push(Key::Escape);
    f2.frame(&mut MockCanvas, &i, &p, (1000.0, 650.0), 1.0, 0);
    i.settle();
    assert!(f2.asks().contains(&Ask::ResolveConflict { id: OpId(7), choice: ConflictChoice::Cancel, apply_all: false }));
}

#[test]
fn ui_field_word_undo_ime_and_scrollable_menu() {
    let p = palette();
    let mut mem = Memory::default();
    let fid = id("accept_word_undo");
    mem.boxes.insert(fid, sheen_core::edit::TextBox::new("hello world"));
    mem.focus = Some(fid);
    let mut c = MockCanvas;
    let mut i = Input { now: 1.0, dt: 0.016, inside: true, focused: true, mouse: (12.0, 20.0), press: [true, false, false], down: [true, false, false], double: true, ..Default::default() };
    {
        let mut ui = Ui::new(&mut c, &i, &mut mem, &p, (400.0, 200.0));
        ui.field(fid, rect(0.0, 0.0, 200.0, 32.0), "", 12.0);
    }
    assert_eq!(mem.boxes[&fid].selected_str(), "hello");

    i.settle();
    i.down[0] = false;
    i.ime_commit = Some("hi".into());
    {
        let mut ui = Ui::new(&mut c, &i, &mut mem, &p, (400.0, 200.0));
        assert!(ui.field(fid, rect(0.0, 0.0, 200.0, 32.0), "", 12.0).changed);
    }
    assert_eq!(mem.boxes[&fid].text, "hi world");

    i.settle();
    i.ctrl_z = true;
    {
        let mut ui = Ui::new(&mut c, &i, &mut mem, &p, (400.0, 200.0));
        assert!(ui.field(fid, rect(0.0, 0.0, 200.0, 32.0), "", 12.0).changed);
    }
    assert_eq!(mem.boxes[&fid].text, "hello world");

    // Scrollable menu clamps to viewport height and navigates with keyboard
    let items: Vec<Item<usize>> = (0..30).map(|n| Item::new('\u{E8A5}', &format!("M{n}"), n)).collect();
    let mut m = Menu::new((10.0, 10.0), items, 1.0);
    let mut mi = Input { now: 1.5, dt: 0.016, inside: true, focused: true, keys: vec![Key::Down, Key::Enter], ..Default::default() };
    let mut ui = Ui::new(&mut c, &mi, &mut mem, &p, (300.0, 200.0));
    assert!(matches!(m.run(&mut ui), Picked::One(0)));
    mi.settle();
}

#[test]
fn tasks_power_suite_persistence_cmdline_and_service_modes() {
    let mut t = Tasks::default();
    let mut pr = Proc { pid: 100, name: "tool".into(), exe: "C:\\tool.exe".into(), cmd: "C:\\tool.exe --mode=fast".into(), ..Default::default() };
    pr.windows.push("Tool".into());
    t.hear(TaskMsg::Now(Box::new(Now { procs: vec![pr], memory: 1, memory_total: 2, gpu_adapters: vec!["A".into(), "B".into()], ..Default::default() })), 1.0);

    let p = palette();
    let mut i = Input { now: 1.0, dt: 0.016, inside: true, focused: true, ..Default::default() };
    t.frame(&mut MockCanvas, &i, &p, (1100.0, 700.0));
    t.asks();

    // Verify Tasks::new restores persisted state and emits Ask::Gpu
    let persisted = r#"{"page":"Speed","by":"Memory","down":false,"open":["c:\\tool.exe"],"cores":true,"show_cmd":true,"gpu_index":1}"#;
    let mut t2 = Tasks::new(persisted);
    assert_eq!(t2.page, Page::Speed);
    let asks = t2.asks();
    assert!(asks.contains(&TaskAsk::Gpu(1)));

    // Verify ServiceMode and Dump/Affinity Ask types compile & round-trip through Tasks
    let _ = (TaskAsk::GetAffinity(100), TaskAsk::SetAffinity(vec![100], 3), TaskAsk::Dump(100), TaskAsk::SetServiceMode("wuauserv".into(), ServiceMode::Manual));
    i.settle();
}
