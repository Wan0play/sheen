use super::*;
use crate::canvas::Nothing;

const SIZE: (f32, f32) = (1100.0, 700.0);
struct Rig {
    f: Files,
    i: Input,
    out: Out,
}
fn entry(dir: &str, name: &str, is: bool, size: u64) -> Entry {
    Entry { name: name.into(), path: join(dir, name), dir: is, size, modified: size as i64, ..Default::default() }
}
impl Rig {
    fn new() -> Rig {
        let mut r = Rig { f: Files::new("", Place::Folder("E:\\a".into()), None), i: Input { now: 1.0, dt: 0.016, inside: true, focused: true, ..Default::default() }, out: Out::default() };
        r.list(&[("b10.txt", false, 5), ("b2.txt", false, 9), ("sub", true, 0), (".git", true, 0), ("a.png", false, 7)]);
        r
    }
    /// Answer the last wish for a list.
    fn list(&mut self, v: &[(&str, bool, u64)]) -> Vec<Ask> {
        let asks = self.f.asks();
        let mut got = false;
        for a in &asks {
            if let Ask::List { tab, gen, place } = a {
                let dir = place.path().unwrap_or("bin").to_string();
                let v = v.iter().map(|(n, d, s)| Entry { hidden: n.starts_with('.'), ..entry(&dir, n, *d, *s) }).collect();
                self.f.hear(Msg::Listed { tab: *tab, gen: *gen, result: Ok(v) }, self.i.now);
                got = true;
            }
        }
        assert!(got, "nothing was to be listed: {asks:?}");
        asks
    }
    fn frame(&mut self) {
        let p = Palette::new(true, Color::from_hsl(210.0, 0.7, 0.6), 0.2).lit(1.0);
        self.out = self.f.frame(&mut Nothing, &self.i, &p, SIZE, 1.0, 1_700_000_000);
        self.i.settle();
        self.i.now += 0.016;
    }
    fn key(&mut self, k: Key) {
        self.i.keys.push(k);
        self.frame();
    }
    fn ctrl(&mut self, k: Key) {
        self.i.ctrl = true;
        self.key(k);
        self.i.ctrl = false;
    }
    fn mouse(&mut self, x: f32, y: f32) {
        self.i.mouse = (x, y);
        self.frame();
    }
    fn click(&mut self, x: f32, y: f32) {
        self.i.mouse = (x, y);
        (self.i.press[0], self.i.down[0]) = (true, true);
        self.frame();
        (self.i.release[0], self.i.down[0]) = (true, false);
        self.frame();
    }
    fn row(&self, n: usize) -> (f32, f32) {
        let l = self.f.layout(SIZE);
        let c = self.f.cell(l.list, n);
        (c.x + 90.0, c.cy())
    }
    fn names(&self) -> Vec<String> {
        let t = self.f.t();
        t.shown.iter().map(|i| t.all[*i].name.clone()).collect()
    }
    fn chosen(&self) -> Vec<String> {
        self.f.t().chosen().iter().map(|e| e.name.clone()).collect()
    }
}

#[test]
fn folders_first_then_as_people_count() {
    let mut r = Rig::new();
    assert_eq!(r.names(), ["sub", "a.png", "b2.txt", "b10.txt"]);
    r.ctrl(Key::Char('H'));
    assert_eq!(r.names(), [".git", "sub", "a.png", "b2.txt", "b10.txt"]);
    r.f.set_view(|v| (v.by, v.down) = (By::Size, true));
    assert_eq!(r.names()[2..], ["b2.txt", "a.png", "b10.txt"]);
}
#[test]
fn into_a_folder_and_back() {
    let mut r = Rig::new();
    r.frame();
    let (x, y) = r.row(0);
    r.i.double = true;
    r.click(x, y);
    assert_eq!(r.f.t().place, Place::Folder("E:\\a\\sub".into()));
    r.list(&[("x", false, 1)]);
    r.i.alt = true;
    r.key(Key::Left);
    r.i.alt = false;
    assert_eq!(r.f.t().place, Place::Folder("E:\\a".into()));
    r.list(&[("sub", true, 0), ("z", false, 1)]);
    assert_eq!(r.chosen(), ["sub"], "where one came from is chosen");
    r.i.side = 1;
    r.frame();
    assert_eq!(r.f.t().place, Place::Folder("E:\\a\\sub".into()));
    r.i.alt = true;
    r.key(Key::Up);
    r.key(Key::Up);
    r.key(Key::Up);
    assert_eq!(r.f.t().place, Place::Pc);
}
#[test]
fn choosing_with_the_mouse_and_the_keyboard() {
    let mut r = Rig::new();
    r.frame();
    let (x, y) = r.row(1);
    r.click(x, y);
    assert_eq!(r.chosen(), ["a.png"]);
    r.i.shift = true;
    let (x, y) = r.row(3);
    r.click(x, y);
    r.i.shift = false;
    assert_eq!(r.chosen(), ["a.png", "b2.txt", "b10.txt"]);
    r.i.ctrl = true;
    let (x, y) = r.row(2);
    r.click(x, y);
    r.i.ctrl = false;
    assert_eq!(r.chosen(), ["a.png", "b10.txt"]);
    r.key(Key::Home);
    assert_eq!(r.chosen(), ["sub"]);
    r.i.shift = true;
    r.key(Key::Down);
    r.i.shift = false;
    assert_eq!(r.chosen(), ["sub", "a.png"]);
    r.i.text = "b1".into();
    r.frame();
    assert_eq!(r.chosen(), ["b10.txt"]);
    r.ctrl(Key::Char('A'));
    assert_eq!(r.chosen().len(), 4);
}
#[test]
fn a_rubber_band_takes_what_it_touches() {
    let mut r = Rig::new();
    r.frame();
    let (x, y) = r.row(3);
    r.i.mouse = (x, y + 60.0);
    (r.i.press[0], r.i.down[0]) = (true, true);
    r.frame();
    let to = r.row(2);
    r.mouse(to.0 + 50.0, to.1);
    assert_eq!(r.chosen(), ["b2.txt", "b10.txt"]);
    r.i.down[0] = false;
    r.i.release[0] = true;
    r.frame();
    assert_eq!(r.chosen().len(), 2);
    assert!(r.f.around.is_none());
}
#[test]
fn dragging_starts_with_what_is_chosen() {
    let mut r = Rig::new();
    r.frame();
    let (x, y) = r.row(1);
    r.i.mouse = (x, y);
    (r.i.press[0], r.i.down[0]) = (true, true);
    r.frame();
    r.f.asks();
    r.mouse(x + 30.0, y + 10.0);
    assert!(r.f.asks().contains(&Ask::Drag(vec!["E:\\a\\a.png".into()])));
}
#[test]
fn a_new_name_keeps_the_ending_unless_it_is_typed_over() {
    let mut r = Rig::new();
    r.frame();
    let (x, y) = r.row(1);
    r.click(x, y);
    r.key(Key::F(2));
    r.frame();
    r.i.text = "shot".into();
    r.frame();
    r.f.asks();
    r.key(Key::Enter);
    assert!(matches!(r.f.asks().as_slice(), [Ask::Op(_, Op::Rename { path, name })] if path == "E:\\a\\a.png" && name == "shot.png"));
    // A name Windows would not take is not sent on.
    r.key(Key::F(2));
    r.frame();
    r.i.text = "a?b".into();
    r.frame();
    r.key(Key::Enter);
    assert!(r.f.asks().is_empty());
    assert!(r.f.say.as_ref().is_some_and(|s| s.2));
    // Escape changes nothing, and a click elsewhere keeps the new name.
    r.key(Key::F(2));
    r.frame();
    r.i.text = "q".into();
    r.frame();
    r.key(Key::Escape);
    assert!(r.f.asks().is_empty() && r.f.rename.is_none());
    r.key(Key::F(2));
    r.frame();
    r.i.text = "q".into();
    r.frame();
    r.click(1000.0, 600.0);
    assert!(r.f.asks().iter().any(|a| matches!(a, Ask::Op(_, Op::Rename { path, name }) if path == "E:\\a\\a.png" && name == "q.png")));
}
#[test]
fn copy_cut_paste_delete_and_undo() {
    let mut r = Rig::new();
    r.frame();
    let (x, y) = r.row(1);
    r.click(x, y);
    r.f.asks();
    let p = vec!["E:\\a\\a.png".to_string()];
    r.ctrl(Key::Char('C'));
    r.ctrl(Key::Char('X'));
    r.ctrl(Key::Char('V'));
    r.key(Key::Delete);
    r.i.shift = true;
    r.key(Key::Delete);
    r.i.shift = false;
    let asks = r.f.asks();
    assert_eq!(asks.len(), 5);
    assert_eq!(asks[0], Ask::Clip { paths: p.clone(), cut: false });
    assert_eq!(asks[1], Ask::Clip { paths: p.clone(), cut: true });
    assert_eq!(asks[2], Ask::Paste { into: "E:\\a".into() });
    assert!(matches!(&asks[3], Ask::Op(_, Op::Delete { paths, forever: false }) if paths == &p));
    assert!(matches!(&asks[4], Ask::Op(_, Op::Delete { paths, forever: true }) if paths == &p));
    let Ask::Op(del_id, _) = asks[3] else { panic!() };
    let back = Op::Back { pairs: vec![("bin".into(), "E:\\a\\a.png".into())] };
    r.f.hear(Msg::Done { id: del_id, made: vec![], undo: Some(back.clone()), error: None }, r.i.now);
    r.f.asks();
    r.ctrl(Key::Char('Z'));
    let undo_asks = r.f.asks();
    assert!(matches!(undo_asks.as_slice(), [Ask::Op(_, op)] if op == &back));
    r.ctrl(Key::Char('Z'));
    assert!(r.f.asks().is_empty());
}
#[test]
fn a_new_folder_wants_a_name_at_once() {
    let mut r = Rig::new();
    r.i.shift = true;
    r.ctrl(Key::Char('N'));
    r.i.shift = false;
    let asks = r.f.asks();
    let Some(Ask::Op(op_id, _)) = asks.iter().find(|a| matches!(a, Ask::Op(_, Op::NewFolder { into }) if into == "E:\\a")) else {
        panic!("expected NewFolder ask: {asks:?}");
    };
    r.f.hear(Msg::Done { id: *op_id, made: vec!["E:\\a\\New folder".into()], undo: None, error: None }, r.i.now);
    r.list(&[("New folder", true, 0), ("z", false, 0)]);
    r.frame();
    r.frame();
    assert_eq!(r.chosen(), ["New folder"]);
    assert!(r.f.rename.is_some() && r.f.typing());
}
#[test]
fn search_waits_for_the_last_letter() {
    let mut r = Rig::new();
    r.ctrl(Key::Char('F'));
    r.f.asks();
    for c in ["r", "e", "p"] {
        r.i.text = c.into();
        r.frame();
    }
    assert!(r.f.asks().is_empty());
    r.i.now += 0.3;
    r.frame();
    let a = r.f.asks();
    let Some(Ask::Search { tab, gen, root, query }) = a.first() else { panic!("{a:?}") };
    assert_eq!((root.as_str(), query.as_str()), ("E:\\a", "rep"));
    r.f.hear(Msg::Found { tab: *tab, gen: *gen - 1, found: vec![entry("E:\\a", "old", false, 1)], done: true }, r.i.now);
    assert!(r.names().is_empty(), "an answer to an earlier question");
    r.f.hear(Msg::Found { tab: *tab, gen: *gen, found: vec![entry("E:\\a\\sub", "report", false, 1)], done: true }, r.i.now);
    assert_eq!(r.names(), ["report"]);
    r.key(Key::Escape);
    r.list(&[("z", false, 1)]);
    assert_eq!(r.names(), ["z"]);
}
#[test]
fn tabs_come_and_go() {
    let mut r = Rig::new();
    r.ctrl(Key::Char('T'));
    assert_eq!((r.f.tabs.len(), r.f.on), (2, 1));
    r.ctrl(Key::Tab);
    assert_eq!(r.f.on, 0);
    r.ctrl(Key::Char('2'));
    assert_eq!(r.f.on, 1);
    r.ctrl(Key::Char('W'));
    assert_eq!((r.f.tabs.len(), r.f.on), (1, 0));
    r.ctrl(Key::Char('W'));
    assert_eq!(r.out.cmds, [Cmd::Close]);
}
#[test]
fn a_late_list_goes_to_its_own_tab() {
    let mut r = Rig::new();
    r.f.refresh();
    let a = r.f.asks();
    r.ctrl(Key::Char('T'));
    let Some(Ask::List { tab, gen, .. }) = a.iter().find(|a| matches!(a, Ask::List { .. })) else { panic!() };
    r.f.hear(Msg::Listed { tab: *tab, gen: *gen, result: Ok(vec![entry("E:\\a", "new", false, 1)]) }, 2.0);
    assert_eq!(r.f.on, 1);
    assert_eq!(r.f.tabs[0].all[0].name, "new");
}
#[test]
fn a_typed_path_is_gone_to() {
    let mut r = Rig::new();
    r.ctrl(Key::Char('L'));
    r.frame();
    assert!(r.f.typing());
    r.i.text = "\"D:\"".into();
    r.frame();
    r.key(Key::Enter);
    assert_eq!(r.f.t().place, Place::Folder("D:\\".into()));
}
#[test]
fn every_size_can_be_drawn() {
    let p = Palette::new(false, Color::from_hsl(20.0, 0.7, 0.6), 0.2).lit(1.0);
    let mut r = Rig::new();
    r.f.kept.pane = true;
    for look in [Look::Details, Look::Tiles, Look::Icons] {
        r.f.tab().view.look = look;
        for s in [(1.0, 1.0), (200.0, 90.0), (480.0, 320.0), (3440.0, 1400.0)] {
            r.f.frame(&mut Nothing, &r.i, &p, s, 1.5, 0);
        }
    }
    for place in [Place::Home, Place::Pc, Place::Bin] {
        r.f.go(place, 3.0);
        r.f.frame(&mut Nothing, &r.i, &p, (300.0, 200.0), 1.0, 0);
    }
}
#[test]
fn what_is_kept_comes_back() {
    let mut r = Rig::new();
    r.f.asks();
    r.f.set_view(|v| v.look = Look::Icons);
    let a = r.f.asks();
    let Some(Ask::Save(s)) = a.last() else { panic!("{a:?}") };
    let f = Files::new(s, Place::Folder("E:\\A".into()), None);
    assert_eq!(f.t().view.look, Look::Icons, "whatever the case of the letters");
    assert_eq!(Files::new("rubbish", Place::Home, None).kept, Kept::default());
}

// Choosing files for another program.

fn asked(many: bool, kinds: &[&str]) -> Rig {
    let mut r = Rig::new();
    r.f.hear(Msg::Wish(Wish { many, kinds: kinds.iter().map(|k| k.to_string()).collect(), kind: 0, mode: WishKind::Open, ..Default::default() }), 1.0);
    r.frame();
    r
}
fn answer(r: &mut Rig) -> Option<Answer> {
    r.f.asks().into_iter().find_map(|a| if let Ask::Answer(a) = a { Some(a) } else { None })
}
#[test]
fn a_program_gets_the_file_it_asked_for() {
    let mut r = asked(false, &[]);
    let (x, y) = r.row(1);
    r.i.double = true;
    r.click(x, y);
    assert_eq!(answer(&mut r), Some(Answer::Files(vec!["E:\\a\\a.png".into()])));
    assert_eq!(r.f.kept.asked, "E:\\a", "and next time it begins there");
}
#[test]
fn a_folder_is_opened_and_not_handed_over() {
    let mut r = asked(true, &[]);
    let (x, y) = r.row(0);
    r.click(x, y);
    r.key(Key::Enter);
    assert_eq!((answer(&mut r), r.f.t().place.clone()), (None, Place::Folder("E:\\a\\sub".into())));
}
#[test]
fn one_file_or_several() {
    for (many, want) in [(false, 1), (true, 3)] {
        let mut r = asked(many, &[]);
        let (x, y) = r.row(1);
        r.click(x, y);
        r.i.shift = true;
        let (x, y) = r.row(3);
        r.click(x, y);
        r.i.shift = false;
        r.key(Key::Enter);
        let Some(Answer::Files(v)) = answer(&mut r) else { panic!() };
        assert_eq!(v.len(), want);
    }
    let mut r = asked(false, &[]);
    r.ctrl(Key::Char('A'));
    assert!(r.chosen().is_empty());
}
#[test]
fn only_the_kinds_that_were_asked_for() {
    let mut r = asked(true, &["Pictures (*.PNG;*.jpg)", "Everything (*.*)"]);
    assert_eq!(r.names(), ["sub", "a.png"]);
    r.f.wish.as_mut().unwrap().kind = 1;
    r.f.arrange();
    assert_eq!(r.names().len(), 4);
    let w = |k: &str| Wish { kinds: vec![k.into()], ..Default::default() }.ends();
    assert_eq!(w("Custom Files"), None, "Windows leaves the endings out if it hides those of files");
    assert_eq!(w("Backup (old) (*.tar.gz)"), Some(vec![".tar.gz".into()]));
    assert_eq!(w("Odd (*.p?g)"), None);
    assert_eq!(w("Files ) (*.txt"), None);
    assert_eq!(w("Backup (old) ("), None);
}
#[test]
fn escape_closes_only_a_window_that_was_asked() {
    let mut r = asked(false, &[]);
    r.key(Key::Escape);
    assert!(r.out.cmds.contains(&Cmd::Close));
    assert_eq!(answer(&mut r), None);
    let mut r = Rig::new();
    r.key(Key::Escape);
    assert!(r.out.cmds.is_empty());
}
#[test]
fn undoing_copy_does_not_ping_pong_and_cut_paste_clears_clip_only_on_success() {
    let mut r = Rig::new();
    r.frame();
    let del = Op::Delete { paths: vec!["E:\\a\\copy.txt".into()], forever: false };
    r.f.hear(Msg::Done { id: OpId(10), made: vec!["E:\\a\\copy.txt".into()], undo: Some(del.clone()), error: None }, r.i.now);
    r.f.asks();
    r.ctrl(Key::Char('Z'));
    let asks = r.f.asks();
    let Some(Ask::Op(undo_id, op)) = asks.first() else { panic!("{asks:?}") };
    assert_eq!(op, &del);
    let undo_id = *undo_id;
    // The undo's own Delete returns an Op::Back, which must go onto redo and NOT back onto undo.
    let back = Op::Back { pairs: vec![("bin".into(), "E:\\a\\copy.txt".into())] };
    r.f.hear(Msg::Done { id: undo_id, made: vec![], undo: Some(back.clone()), error: None }, r.i.now);
    r.f.asks();
    r.ctrl(Key::Char('Z'));
    assert!(r.f.asks().is_empty());
    // Ctrl+Y redoes it using the symmetric redo stack.
    r.ctrl(Key::Char('Y'));
    assert!(matches!(r.f.asks().as_slice(), [Ask::Op(_, op)] if op == &back));

    // Cut-paste emits Ask::ClearClip only when made is non-empty.
    r.f.hear(Msg::Clip { files: true, cut: vec!["E:\\b\\x.txt".into()] }, r.i.now);
    r.ctrl(Key::Char('V'));
    assert!(r.f.asks().contains(&Ask::Paste { into: "E:\\a".into() }));
    r.f.hear(Msg::Done { id: OpId(0), made: vec![], undo: None, error: Some("cancelled".into()) }, r.i.now);
    assert!(!r.f.asks().contains(&Ask::ClearClip));

    r.ctrl(Key::Char('V'));
    r.f.asks();
    r.f.hear(Msg::Done { id: OpId(0), made: vec!["E:\\a\\x.txt".into()], undo: Some(Op::Back { pairs: vec![("E:\\a\\x.txt".into(), "E:\\b\\x.txt".into())] }), error: None }, r.i.now);
    assert!(r.f.asks().contains(&Ask::ClearClip));
}
#[test]
fn wanted_retries_within_three_seconds_and_background_tab_does_not_steal_focus() {
    let mut r = Rig::new();
    r.f.tab().want = vec!["E:\\a\\soon.txt".into()];
    r.f.tab().came = 1.0;
    // Missing at t=2.0 (< 3s): retained.
    r.f.refresh();
    r.list(&[("other.txt", false, 1)]);
    assert_eq!(r.f.tab().want, vec!["E:\\a\\soon.txt"]);
    // Missing at t=5.0 (> 3s): dropped.
    r.i.now = 5.0;
    r.f.refresh();
    r.list(&[("other.txt", false, 1)]);
    assert!(r.f.tab().want.is_empty());

    // Background tab with pending rename must not steal focus from the active tab.
    r.f.tab().want = vec!["E:\\a\\New folder".into()];
    r.f.tab().rename = true;
    r.f.refresh();
    let asks = r.f.asks();
    let Some(Ask::List { tab, gen, .. }) = asks.iter().find(|a| matches!(a, Ask::List { .. })) else { panic!() };
    r.ctrl(Key::Char('T'));
    assert_eq!(r.f.on, 1);
    r.f.hear(Msg::Listed { tab: *tab, gen: *gen, result: Ok(vec![entry("E:\\a", "New folder", true, 0)]) }, r.i.now);
    assert!(!r.f.typing() && r.f.rename.is_none(), "background tab must not steal focus");
    // Switching back to tab 0 activates the deferred rename.
    r.ctrl(Key::Char('1'));
    assert_eq!(r.f.on, 0);
    assert!(r.f.typing() && r.f.rename.is_some());
}
#[test]
fn altgr_type_ahead_selects_matching_file() {
    let mut r = Rig::new();
    r.frame();
    (r.i.ctrl, r.i.alt) = (true, true);
    r.i.text = "b1".into();
    r.frame();
    assert_eq!(r.chosen(), ["b10.txt"]);
}

#[test]
fn op_progress_cancel_and_conflict_resolution() {
    let mut r = Rig::new();
    r.frame();
    let (x, y) = r.row(1);
    r.click(x, y);
    r.f.asks();
    r.key(Key::Delete);
    let asks = r.f.asks();
    let Some(Ask::Op(op_id, _)) = asks.first() else { panic!("{asks:?}") };
    let op_id = *op_id;

    r.f.hear(Msg::Progress { id: op_id, done: 1, total: 4, current: "a.png".into() }, r.i.now);
    assert_eq!(r.f.active_ops.len(), 1);
    r.i.now += 0.3;
    r.frame();

    // Conflict modal: toggle apply_all and click "Keep both"
    r.f.hear(Msg::Conflict { id: op_id, path: "E:\\a\\a.png".into(), is_dir: false }, r.i.now);
    r.frame();
    assert!(r.f.conflict.is_some());
    // Toggle "Apply to all remaining items"
    let (w, h) = ((SIZE.0 - 40.0).min(480.0), 218.0);
    let modal = rect((SIZE.0 - w) / 2.0, (SIZE.1 - h) / 2.0, w, h);
    let mut inner = modal.inset(22.0, 18.0);
    inner.cut_top(26.0 + 4.0 + 22.0 + 20.0 + 12.0);
    let mut row = inner.cut_top(28.0);
    let toggle_r = row.cut_left(42.0);
    r.click(toggle_r.cx(), toggle_r.cy());
    inner.cut_top(14.0);
    let mut btns = inner.cut_top(34.0);
    let bw = (btns.w / 4.0 - 6.0).max(70.0);
    let _replace = btns.cut_left(bw);
    btns.cut_left(8.0);
    let keep_both = btns.cut_left(bw);
    r.click(keep_both.cx(), keep_both.cy());

    assert!(r.f.asks().contains(&Ask::ResolveConflict { id: op_id, choice: ConflictChoice::KeepBoth, apply_all: true }));
    assert!(r.f.conflict.is_none());

    r.f.hear(Msg::Done { id: op_id, made: vec![], undo: None, error: None }, r.i.now);
    assert!(r.f.active_ops.is_empty());
}

#[test]
fn save_and_folder_pickers_and_destructive_action_gating() {
    // Save picker with filename field and destructive actions disabled
    let mut f = Files::asking_wish("", Place::Folder("E:\\a".into()), Wish { mode: WishKind::Save, kinds: vec!["Text (*.txt)".into()], kind: 0, many: false, name: "draft.txt".into() });
    let asks = f.asks();
    let Some(Ask::List { tab, gen, .. }) = asks.iter().find(|a| matches!(a, Ask::List { .. })) else { panic!() };
    f.hear(Msg::Listed { tab: *tab, gen: *gen, result: Ok(vec![entry("E:\\a", "sub", true, 0), entry("E:\\a", "notes.txt", false, 10)]) }, 1.0);
    let p = Palette::new(true, Color::from_hsl(210.0, 0.7, 0.6), 0.2).lit(1.0);
    let mut i = Input { now: 1.0, dt: 0.016, inside: true, focused: true, ..Default::default() };
    f.frame(&mut Nothing, &i, &p, SIZE, 1.0, 0);
    f.asks();
    // Pre-filled suggested filename from the Save As dialog is immediately ready to submit.
    assert_eq!(f.answer(), vec!["E:\\a\\draft.txt"]);

    // Select all files and try every destructive action while wish.is_some(): none should emit Ask::Op / Ask::EmptyBin / Cut
    i.keys = vec![Key::Down, Key::Delete, Key::F(2)];
    f.frame(&mut Nothing, &i, &p, SIZE, 1.0, 0);
    i.settle();
    i.ctrl = true;
    i.keys = vec![Key::Char('X')];
    f.frame(&mut Nothing, &i, &p, SIZE, 1.0, 0);
    i.settle();
    i.shift = true;
    i.keys = vec![Key::Delete];
    f.frame(&mut Nothing, &i, &p, SIZE, 1.0, 0);
    i.settle();
    i.ctrl = false;
    i.shift = false;
    let blocked = f.asks();
    assert!(!blocked.iter().any(|a| matches!(a, Ask::Op(_, _) | Ask::EmptyBin | Ask::Clip { cut: true, .. })), "picker must block destructive ops: {blocked:?}");

    // Clicking "notes.txt" populates SAVE_NAME and clicking Save hands over "E:\\a\\notes.txt"
    let l = f.layout(SIZE);
    let c = f.cell(l.list, 1);
    i.mouse = (c.x + 80.0, c.cy());
    (i.press[0], i.down[0]) = (true, true);
    f.frame(&mut Nothing, &i, &p, SIZE, 1.0, 0);
    i.settle();
    (i.release[0], i.down[0]) = (true, false);
    f.frame(&mut Nothing, &i, &p, SIZE, 1.0, 0);
    i.settle();
    let ans = f.answer();
    assert_eq!(ans, vec!["E:\\a\\notes.txt"]);

    // Folder picker selects chosen folder or current folder
    let mut fp = Files::asking_wish("", Place::Folder("E:\\a".into()), Wish { mode: WishKind::Folder, ..Default::default() });
    let asks = fp.asks();
    let Some(Ask::List { tab, gen, .. }) = asks.iter().find(|a| matches!(a, Ask::List { .. })) else { panic!() };
    fp.hear(Msg::Listed { tab: *tab, gen: *gen, result: Ok(vec![entry("E:\\a", "sub", true, 0)]) }, 1.0);
    assert_eq!(fp.answer(), vec!["E:\\a"]);
    fp.pick(0, false, false);
    assert_eq!(fp.answer(), vec!["E:\\a\\sub"]);
}

#[test]
fn glance_scrolls_and_caches_are_bounded() {
    let mut r = Rig::new();
    for k in 0..80 {
        r.f.hear(Msg::Glance(format!("E:\\a\\file_{k}.txt"), Some(format!("content {k}"))), r.i.now);
    }
    assert!(r.f.texts.len() <= MAX_TEXTS);

    for k in 0..600u32 {
        r.f.ask_picture(Pic { of: format!("E:\\a\\img_{k}.png"), px: 64 });
    }
    assert!(r.f.pics.len() <= MAX_PICS);

    // Long text in Glance scrolls with PageDown
    let long_text = (0..120).map(|n| format!("line {n}")).collect::<Vec<_>>().join("\n");
    r.f.hear(Msg::Glance("E:\\a\\b2.txt".into(), Some(long_text)), r.i.now);
    r.f.look_at("E:\\a\\b2.txt", r.i.now);
    r.i.now += 0.3;
    r.frame();
    r.key(Key::PageDown);
    assert!(r.f.glance_scroll.to > 0.0);
}

#[test]
fn glance_wrap_lines_handles_consecutive_spaces_and_expanded_tabs() {
    // Regression: consecutive spaces (such as `\t` expanded to `"    "`) crossing the wrap width must not invert `start..end` and panic.
    let mut r = Rig::new();
    let sample = [
        "    indented_identifier_that_is_fairly_long_and_crosses_width_boundary",
        "word                                                                         after_many_spaces",
        "    let x = 1;        // comment with    multiple    consecutive    spaces    wrapping    here",
        "                                                                                                      ",
        "a   b   c   d   e   f   g   h   i   j   k   l   m   n   o   p   q   r   s   t   u   v   w   x   y   z",
    ]
    .join("\n");
    r.f.hear(Msg::Glance("E:\\a\\b2.txt".into(), Some(sample.clone())), r.i.now);
    r.f.look_at("E:\\a\\b2.txt", r.i.now);
    r.i.now += 0.3;
    r.frame();

    // Also exercise `wrap_lines` directly across tight widths and multibyte text.
    let mem = &mut r.f.mem;
    let p = Palette::new(true, Color::from_hsl(210.0, 0.7, 0.6), 0.2).lit(1.0);
    let mut nothing = Nothing;
    let ui = Ui::new(&mut nothing, &r.i, mem, &p, SIZE);
    for w in [24.0, 60.0, 120.0, 380.0] {
        let lines = wrap_lines(&sample, w, 13.0, &ui);
        assert!(!lines.is_empty());
        let mb = wrap_lines("zażółć        gęślą        jaźń", w, 13.0, &ui);
        assert!(!mb.is_empty());
    }
}

#[test]
fn dual_pane_split_view_navigation_tab_switch_and_cross_pane_ops() {
    let mut r = Rig::new();
    r.frame();
    r.f.asks();

    // F3 toggles dual-pane split view and lists right pane
    r.key(Key::F(3));
    assert!(r.f.right.is_some());
    assert!(r.f.kept.split);
    assert_eq!(r.f.active_pane, 0);
    r.list(&[("b10.txt", false, 5), ("b2.txt", false, 9), ("sub", true, 0), ("a.png", false, 7)]);

    // Tab switches active pane to right, navigate right pane independently to E:\dest
    r.key(Key::Tab);
    assert_eq!(r.f.active_pane, 1);
    r.f.go(Place::Folder("E:\\dest".into()), r.i.now);
    r.list(&[("existing.txt", false, 10)]);
    assert_eq!(r.f.tabs[0].place, Place::Folder("E:\\a".into()));
    assert_eq!(r.f.right.as_ref().unwrap().place, Place::Folder("E:\\dest".into()));

    // Drop target over left pane vs right pane resolves independently
    let l = r.f.layout(SIZE);
    assert_eq!(r.f.target(l.left_list.cx(), l.left_list.bottom() - 20.0, SIZE), Some("E:\\a".into()));
    assert_eq!(r.f.target(l.right_list.cx(), l.right_list.bottom() - 20.0, SIZE), Some("E:\\dest".into()));

    // Switch back to left pane via Tab, select a.png, copy to other pane (E:\dest)
    r.key(Key::Tab);
    assert_eq!(r.f.active_pane, 0);
    r.f.pick(1, false, false);
    assert_eq!(r.chosen(), ["a.png"]);
    r.f.asks();
    let pal = Palette::new(true, Color::from_hsl(210.0, 0.7, 0.6), 0.2).lit(1.0);
    let mut mem = Memory::default();
    let mut nothing = Nothing;
    let mut ui = Ui::new(&mut nothing, &r.i, &mut mem, &pal, SIZE);
    r.f.act(Do::CopyToOther, &mut ui);
    let asks = r.f.asks();
    assert!(asks.iter().any(|a| matches!(a, Ask::Op(_, Op::Copy { from, into }) if from == &vec!["E:\\a\\a.png".to_string()] && into == "E:\\dest")));

    // F3 again closes split view
    r.key(Key::F(3));
    assert!(r.f.right.is_none());
    assert!(!r.f.kept.split);
    assert_eq!(r.f.active_pane, 0);
}

#[test]
fn batch_rename_modal_preview_collision_and_undo() {
    let mut r = Rig::new();
    r.frame();
    // Select b2.txt (row 2) and b10.txt (row 3)
    r.f.pick(2, false, false);
    r.f.pick(3, true, false);
    assert_eq!(r.chosen(), ["b2.txt", "b10.txt"]);

    // F2 with multi-selection opens Batch Rename modal
    r.key(Key::F(2));
    assert!(r.f.batch_rename.is_some());
    assert!(r.f.rename.is_none());
    r.frame();

    // Test collision detection: setting pattern to "same" causes collision -> Apply does nothing
    r.f.mem.boxes.insert(id(BR_PATTERN), TextBox::new("same"));
    r.frame();
    let modal_r = {
        let (w, h) = ((SIZE.0 - 40.0).min(680.0), (SIZE.1 - 40.0).min(540.0));
        rect((SIZE.0 - w) / 2.0, (SIZE.1 - h) / 2.0, w, h)
    };
    let mut a = modal_r.inset(22.0, 18.0);
    a.cut_top(30.0 + 8.0 + 32.0 + 8.0 + 32.0 + 8.0 + 32.0 + 10.0);
    let mut foot = a.cut_bottom(36.0);
    let apply_btn = foot.cut_right(112.0);
    r.f.asks();
    r.click(apply_btn.cx(), apply_btn.cy());
    assert!(r.f.batch_rename.is_some(), "collision must prevent Apply from closing/emitting op");
    assert!(r.f.asks().is_empty());

    // Valid pattern "doc_{n}" -> Apply emits Op::RenameBatch
    r.f.mem.boxes.insert(id(BR_PATTERN), TextBox::new("doc_{n}"));
    r.frame();
    r.click(apply_btn.cx(), apply_btn.cy());
    assert!(r.f.batch_rename.is_none());
    let asks = r.f.asks();
    let Some(Ask::Op(op_id, Op::RenameBatch { pairs })) = asks.first() else {
        panic!("expected Ask::Op(_, Op::RenameBatch), got {asks:?}");
    };
    assert_eq!(pairs, &vec![("E:\\a\\b2.txt".into(), "doc_1.txt".into()), ("E:\\a\\b10.txt".into(), "doc_2.txt".into())]);

    // Undo batch rename via Msg::Done + Ctrl+Z
    let undo_op = Op::RenameBatch { pairs: vec![("E:\\a\\doc_1.txt".into(), "b2.txt".into()), ("E:\\a\\doc_2.txt".into(), "b10.txt".into())] };
    r.f.hear(Msg::Done { id: *op_id, made: vec!["E:\\a\\doc_1.txt".into(), "E:\\a\\doc_2.txt".into()], undo: Some(undo_op.clone()), error: None }, r.i.now);
    r.f.asks();
    r.ctrl(Key::Char('Z'));
    assert!(matches!(r.f.asks().as_slice(), [Ask::Op(_, op)] if op == &undo_op));
}

#[test]
fn inline_checksums_folder_sizes_and_locker_sharing_violation() {
    let mut r = Rig::new();
    r.f.kept.pane = true;
    r.f.pick(1, false, false); // a.png
    r.frame();

    // Request checksums via context action
    r.f.asks();
    let pal = Palette::new(true, Color::from_hsl(210.0, 0.7, 0.6), 0.2).lit(1.0);
    let mut mem = Memory::default();
    let mut nothing = Nothing;
    let mut ui = Ui::new(&mut nothing, &r.i, &mut mem, &pal, SIZE);
    r.f.act(Do::Checksums("E:\\a\\a.png".into()), &mut ui);
    assert!(r.f.asks().contains(&Ask::Checksums("E:\\a\\a.png".into())));

    // Receive checksums + compare hash match & mismatch
    r.f.hear(Msg::Checksums { path: "E:\\a\\a.png".into(), sha256: "deadbeef".into(), sha512: "cafebabe".into() }, r.i.now);
    r.f.mem.boxes.insert(id(COMPARE_HASH), TextBox::new("DEADBEEF"));
    r.frame();
    r.f.mem.boxes.insert(id(COMPARE_HASH), TextBox::new("wrong"));
    r.frame();

    // Folder-size analyzer: request + receive sizes -> updates subfolder size and draws analyzer
    r.f.asks();
    let mut ui2 = Ui::new(&mut nothing, &r.i, &mut mem, &pal, SIZE);
    r.f.act(Do::FolderSizes("E:\\a".into()), &mut ui2);
    assert!(r.f.asks().contains(&Ask::FolderSizes("E:\\a".into())));
    r.f.hear(Msg::FolderSizes { path: "E:\\a".into(), sizes: vec![("sub".into(), 4096), ("a.png".into(), 7)] }, r.i.now);
    assert_eq!(r.f.t().all.iter().find(|e| e.name == "sub").unwrap().size, 4096);
    r.frame();

    // Sharing violation on delete automatically queries Ask::Lockers and displays LockerModal
    r.f.asks();
    r.key(Key::Delete);
    let asks = r.f.asks();
    let Some(Ask::Op(del_id, _)) = asks.first() else { panic!("{asks:?}") };
    r.f.hear(Msg::Done { id: *del_id, made: vec![], undo: None, error: Some("Sharing violation: file is being used by another process".into()) }, r.i.now);
    assert!(r.f.asks().contains(&Ask::Lockers("E:\\a\\a.png".into())));

    r.f.hear(Msg::Lockers("E:\\a\\a.png".into(), vec![LockerInfo { pid: 777, name: "notepad.exe".into(), exe: "C:\\Windows\\notepad.exe".into(), kind: "MainWindow".into(), vital: false }]), r.i.now);
    assert!(r.f.locker_modal.is_some());
    r.frame();
}

#[test]
fn zip_archive_browse_navigate_and_picker_preservation() {
    let mut r = Rig { f: Files::new("", Place::Folder("E:\\a".into()), None), i: Input { now: 1.0, dt: 0.016, inside: true, focused: true, ..Default::default() }, out: Out::default() };
    r.list(&[("pack.zip", false, 2048), ("notes.txt", false, 10)]);
    r.frame();

    // Double-click pack.zip in normal Files mode enters Place::Archive instead of launching Explorer.
    let idx = r.names().iter().position(|n| n == "pack.zip").unwrap();
    let (x, y) = r.row(idx);
    r.i.double = true;
    r.click(x, y);
    assert_eq!(r.f.t().place, Place::Archive { archive: "E:\\a\\pack.zip".into(), inner: String::new() });

    // Confirm Ask::List for the archive and Ask::Watch for its parent directory.
    let asks = r.f.asks();
    let list_ask = asks.iter().find_map(|a| match a {
        Ask::List { tab, gen, place } if place == &Place::Archive { archive: "E:\\a\\pack.zip".into(), inner: String::new() } => Some((*tab, *gen)),
        _ => None,
    });
    assert!(list_ask.is_some(), "expected archive Ask::List, got {asks:?}");
    assert!(asks.contains(&Ask::Watch(Some("E:\\a".into()))), "expected parent dir Watch, got {asks:?}");

    let (tab, gen) = list_ask.unwrap();
    r.f.hear(
        Msg::Listed {
            tab,
            gen,
            result: Ok(vec![
                Entry { name: "docs".into(), path: pack::entry_path("E:\\a\\pack.zip", "docs"), dir: true, kind: "ZIP folder".into(), ..Default::default() },
                Entry { name: "readme.txt".into(), path: pack::entry_path("E:\\a\\pack.zip", "readme.txt"), dir: false, size: 12, ..Default::default() },
            ]),
        },
        r.i.now,
    );
    r.frame();
    assert_eq!(r.names(), ["docs", "readme.txt"]);

    // Double-click inner folder "docs" -> navigates deeper inside archive.
    let (dx, dy) = r.row(0);
    r.i.double = true;
    r.click(dx, dy);
    assert_eq!(r.f.t().place, Place::Archive { archive: "E:\\a\\pack.zip".into(), inner: "docs".into() });
    let asks = r.f.asks();
    let (tab, gen) = asks
        .iter()
        .find_map(|a| match a {
            Ask::List { tab, gen, place } if place == &Place::Archive { archive: "E:\\a\\pack.zip".into(), inner: "docs".into() } => Some((*tab, *gen)),
            _ => None,
        })
        .expect("expected nested archive Ask::List");
    r.f.hear(
        Msg::Listed { tab, gen, result: Ok(vec![Entry { name: "guide.md".into(), path: pack::entry_path("E:\\a\\pack.zip", "docs/guide.md"), dir: false, size: 55, ..Default::default() }]) },
        r.i.now,
    );
    r.frame();

    // Double-click a file inside the archive emits Ask::Open with virtual entry path.
    let (fx, fy) = r.row(0);
    r.i.double = true;
    r.click(fx, fy);
    let open_asks = r.f.asks();
    assert!(open_asks.contains(&Ask::Open(vec![pack::entry_path("E:\\a\\pack.zip", "docs/guide.md")])), "got {open_asks:?}");

    // Alt+Up goes from docs -> archive root -> parent disk folder selecting pack.zip.
    r.i.alt = true;
    r.key(Key::Up);
    r.i.alt = false;
    assert_eq!(r.f.t().place, Place::Archive { archive: "E:\\a\\pack.zip".into(), inner: String::new() });
    assert_eq!(r.f.t().want, vec![pack::entry_path("E:\\a\\pack.zip", "docs")]);
    r.i.alt = true;
    r.key(Key::Up);
    r.i.alt = false;
    assert_eq!(r.f.t().place, Place::Folder("E:\\a".into()));
    assert_eq!(r.f.t().want, vec!["E:\\a\\pack.zip".to_string()]);

    // In file-picker mode (wish.is_some()), double-clicking pack.zip selects it instead of browsing inside.
    let mut picker = Rig {
        f: Files::asking_wish("", Place::Folder("E:\\a".into()), Wish { many: false, kinds: vec![], kind: 0, mode: WishKind::Open, ..Default::default() }),
        i: Input { now: 1.0, dt: 0.016, inside: true, focused: true, ..Default::default() },
        out: Out::default(),
    };
    picker.list(&[("pack.zip", false, 2048)]);
    picker.frame();
    let (px, py) = picker.row(0);
    picker.i.double = true;
    picker.click(px, py);
    assert_eq!(picker.f.t().place, Place::Folder("E:\\a".into()));
    assert_eq!(answer(&mut picker), Some(Answer::Files(vec!["E:\\a\\pack.zip".into()])));
}

#[test]
fn zip_archive_operations_search_glance_split_pane_and_drop() {
    let arch_place = Place::archive("E:\\a\\pack.zip", "docs");
    let mut r = Rig { f: Files::new("", arch_place.clone(), None), i: Input { now: 1.0, dt: 0.016, inside: true, focused: true, ..Default::default() }, out: Out::default() };
    let asks = r.f.asks();
    let (tab, gen) = asks
        .iter()
        .find_map(|a| match a {
            Ask::List { tab, gen, .. } => Some((*tab, *gen)),
            _ => None,
        })
        .unwrap();
    r.f.hear(
        Msg::Listed {
            tab,
            gen,
            result: Ok(vec![
                Entry { name: "sub".into(), path: pack::entry_path("E:\\a\\pack.zip", "docs/sub"), dir: true, kind: "ZIP folder".into(), ..Default::default() },
                Entry { name: "notes.txt".into(), path: pack::entry_path("E:\\a\\pack.zip", "docs/notes.txt"), dir: false, size: 42, ..Default::default() },
            ]),
        },
        r.i.now,
    );
    r.frame();

    // Drag-drop over empty archive pane targets archive_target("E:\\a\\pack.zip", "docs").
    let l = r.f.layout(SIZE);
    assert_eq!(r.f.target(l.list.cx(), l.list.bottom() - 20.0, SIZE), Some(pack::archive_target("E:\\a\\pack.zip", "docs")));

    // Quick Glance on an archive file emits Ask::Glance with its virtual entry path.
    r.f.pick(1, false, false);
    r.f.asks();
    r.key(Key::Space);
    assert!(r.f.asks().contains(&Ask::Glance(pack::entry_path("E:\\a\\pack.zip", "docs/notes.txt"))));
    r.key(Key::Space); // close glance

    // New folder inside archive -> Op::ZipNewFolder.
    r.f.asks();
    r.i.shift = true;
    r.ctrl(Key::Char('N'));
    r.i.shift = false;
    assert!(r.f.asks().iter().any(|a| matches!(a, Ask::Op(_, Op::ZipNewFolder { archive, inner }) if archive == "E:\\a\\pack.zip" && inner == "docs")));

    // Paste into archive -> Ask::Paste with archive_target.
    r.f.asks();
    r.ctrl(Key::Char('V'));
    assert!(r.f.asks().contains(&Ask::Paste { into: pack::archive_target("E:\\a\\pack.zip", "docs") }));

    // Rename inside archive -> Op::ZipRename.
    r.f.pick(1, false, false);
    r.f.asks();
    r.key(Key::F(2));
    assert!(r.f.rename.is_some());
    r.f.mem.boxes.insert(id(NAME), TextBox::new("renamed.txt"));
    r.f.end_rename(true, r.i.now);
    assert!(r.f.asks().iter().any(|a| matches!(
        a,
        Ask::Op(_, Op::ZipRename { archive, entry, name }) if archive == "E:\\a\\pack.zip" && entry == "docs/notes.txt" && name == "renamed.txt"
    )));

    // Delete inside archive -> Op::ZipDelete.
    r.f.pick(1, false, false);
    r.f.asks();
    r.key(Key::Delete);
    assert!(r.f.asks().iter().any(|a| matches!(
        a,
        Ask::Op(_, Op::ZipDelete { archive, entries }) if archive == "E:\\a\\pack.zip" && entries == &vec!["docs/notes.txt".to_string()]
    )));

    // Extract selected & Extract all -> Op::ZipExtract + success info toast.
    r.f.pick(1, false, false);
    r.f.asks();
    let pal = Palette::new(true, Color::from_hsl(210.0, 0.7, 0.6), 0.2).lit(1.0);
    let mut mem = Memory::default();
    let mut nothing = Nothing;
    {
        let mut ui = Ui::new(&mut nothing, &r.i, &mut mem, &pal, SIZE);
        r.f.act(Do::ArchiveExtractSelected, &mut ui);
    }
    assert!(r.f.asks().iter().any(|a| matches!(
        a,
        Ask::Op(_, Op::ZipExtract { archive, entries, into })
            if archive == "E:\\a\\pack.zip" && entries == &vec!["docs/notes.txt".to_string()] && into == "E:\\a"
    )));
    {
        let mut ui = Ui::new(&mut nothing, &r.i, &mut mem, &pal, SIZE);
        r.f.act(Do::ArchiveExtractAll, &mut ui);
    }
    let ext_asks = r.f.asks();
    let ext_id = ext_asks
        .iter()
        .find_map(|a| match a {
            Ask::Op(id, Op::ZipExtract { archive, entries, into }) if archive == "E:\\a\\pack.zip" && entries.is_empty() && into == "E:\\a" => Some(*id),
            _ => None,
        })
        .expect("expected Extract All Op::ZipExtract");
    r.f.hear(Msg::Done { id: ext_id, made: vec!["E:\\a\\pack".into()], undo: None, error: None }, r.i.now);
    assert!(matches!(&r.f.say, Some((msg, _, false)) if msg == "Extracted to pack"), "got {:?}", r.f.say);

    // Search inside archive emits Ask::Search with archive_target root, then refresh restores entries.
    r.f.asks();
    r.f.tab().query = "note".into();
    r.f.search();
    assert!(r.f.asks().iter().any(|a| matches!(a, Ask::Search { root, query, .. } if root == &pack::archive_target("E:\\a\\pack.zip", "docs") && query == "note")));
    r.f.tab().query.clear();
    r.f.refresh();
    let (rtab, rgen) =
        r.f.asks()
            .iter()
            .find_map(|a| match a {
                Ask::List { tab, gen, .. } => Some((*tab, *gen)),
                _ => None,
            })
            .unwrap();
    r.f.hear(
        Msg::Listed {
            tab: rtab,
            gen: rgen,
            result: Ok(vec![
                Entry { name: "sub".into(), path: pack::entry_path("E:\\a\\pack.zip", "docs/sub"), dir: true, kind: "ZIP folder".into(), ..Default::default() },
                Entry { name: "notes.txt".into(), path: pack::entry_path("E:\\a\\pack.zip", "docs/notes.txt"), dir: false, size: 42, ..Default::default() },
            ]),
        },
        r.i.now,
    );

    // Split view: extract from archive pane -> folder pane, and add from folder pane -> archive pane.
    r.f.toggle_split(r.i.now);
    r.f.right.as_mut().unwrap().place = Place::Folder("E:\\dest".into());
    r.f.right.as_mut().unwrap().all = vec![entry("E:\\dest", "add.txt", false, 99)];
    r.f.right.as_mut().unwrap().shown = vec![0];
    r.f.active_pane = 0;
    r.f.pick(1, false, false);
    r.f.asks();
    {
        let mut ui = Ui::new(&mut nothing, &r.i, &mut mem, &pal, SIZE);
        r.f.act(Do::CopyToOther, &mut ui);
    }
    assert!(r.f.asks().iter().any(|a| matches!(
        a,
        Ask::Op(_, Op::ZipExtract { archive, entries, into })
            if archive == "E:\\a\\pack.zip" && entries == &vec!["docs/notes.txt".to_string()] && into == "E:\\dest"
    )));

    r.f.active_pane = 1;
    r.f.pick(0, false, false);
    r.f.asks();
    {
        let mut ui = Ui::new(&mut nothing, &r.i, &mut mem, &pal, SIZE);
        r.f.act(Do::CopyToOther, &mut ui);
    }
    assert!(r.f.asks().iter().any(|a| matches!(
        a,
        Ask::Op(_, Op::ZipAdd { archive, inner, paths })
            if archive == "E:\\a\\pack.zip" && inner == "docs" && paths == &vec!["E:\\dest\\add.txt".to_string()]
    )));

    // Dropping onto a .zip file item in a normal folder targets that archive's root.
    let mut disk_rig = Rig { f: Files::new("", Place::Folder("E:\\a".into()), None), i: Input { now: 1.0, dt: 0.016, inside: true, focused: true, ..Default::default() }, out: Out::default() };
    disk_rig.list(&[("pack.zip", false, 2048)]);
    disk_rig.frame();
    let (zx, zy) = disk_rig.row(0);
    assert_eq!(disk_rig.f.target(zx, zy, SIZE), Some(pack::archive_target("E:\\a\\pack.zip", "")));
}

#[derive(Default)]
struct SpyCanvas {
    fills: Vec<(Rect, f32, Color)>,
    strokes: Vec<(Rect, Color)>,
    circles: Vec<(f32, f32, f32, Color)>,
    texts: Vec<(String, Color)>,
    pictures: usize,
}
impl Canvas for SpyCanvas {
    fn fill(&mut self, r: Rect, rad: f32, c: Color) {
        assert!([r.x, r.y, r.w, r.h, c.a].iter().all(|v| v.is_finite()), "{r:?} {c:?}");
        self.fills.push((r, rad, c));
    }
    fn gradient(&mut self, _: Rect, _: f32, _: &[(f32, Color)], _: bool) {}
    fn stroke(&mut self, r: Rect, _: f32, _: f32, c: Color) {
        self.strokes.push((r, c));
    }
    fn rim(&mut self, _: Rect, _: f32, _: f32, _: &[(f32, Color)]) {}
    fn light(&mut self, _: Rect, _: f32, _: (f32, f32), _: f32, _: Color, _: f32) {}
    fn circle(&mut self, x: f32, y: f32, radius: f32, c: Color) {
        self.circles.push((x, y, radius, c));
    }
    fn arc(&mut self, _: f32, _: f32, _: f32, _: f32, _: (f32, f32), _: Color) {}
    fn chart(&mut self, _: Rect, v: &[f32], _: f32, _: Color, _: bool) {
        assert!(v.iter().all(|x| x.is_finite()));
    }
    fn text(&mut self, s: &str, _: Rect, t: Text) {
        self.texts.push((s.to_string(), t.color));
    }
    fn paragraph(&mut self, s: &str, _: Rect, t: Text) {
        self.texts.push((s.to_string(), t.color));
    }
    fn measure(&self, s: &str, size: f32, _: u16) -> f32 {
        s.chars().count() as f32 * size * 0.5
    }
    fn char_at(&self, s: &str, size: f32, _: u16, x: f32) -> usize {
        ((x / size * 2.0).round().max(0.0) as usize).min(s.chars().count())
    }
    fn icon(&mut self, _: char, _: Rect, _: f32, _: Color) {}
    fn picture(&mut self, _: &Arc<Picture>, _: Rect, _: f32, _: f32, _: bool) {
        self.pictures += 1;
    }
    fn clip(&mut self, _: Rect) {}
    fn unclip(&mut self) {}
    fn layer(&mut self, _: f32) {}
    fn unlayer(&mut self) {}
}

#[test]
fn foreign_archive_read_only_gating_picker_preservation_and_encrypted_banner() {
    // Normal mode: double-clicking a foreign archive (.7z / .tar.gz) enters Place::Archive.
    let mut r = Rig { f: Files::new("", Place::Folder("E:\\a".into()), None), i: Input { now: 1.0, dt: 0.016, inside: true, focused: true, ..Default::default() }, out: Out::default() };
    r.list(&[("bundle.7z", false, 4096), ("backup.tar.gz", false, 8192)]);
    r.frame();

    // Drag-drop target onto foreign archive file in disk folder must NOT target archive_target; falls back to folder.
    let (fx, fy) = r.row(1); // bundle.7z
    assert_eq!(r.f.target(fx, fy, SIZE), Some("E:\\a".into()));

    r.i.double = true;
    r.click(fx, fy);
    assert_eq!(r.f.t().place, Place::Archive { archive: "E:\\a\\bundle.7z".into(), inner: String::new() });
    assert!(!r.f.t().place.is_writable_archive());

    let asks = r.f.asks();
    let (tab, gen) = asks
        .iter()
        .find_map(|a| match a {
            Ask::List { tab, gen, place } if place == &Place::Archive { archive: "E:\\a\\bundle.7z".into(), inner: String::new() } => Some((*tab, *gen)),
            _ => None,
        })
        .expect("expected foreign archive Ask::List");
    r.f.hear(
        Msg::Listed {
            tab,
            gen,
            result: Ok(vec![
                Entry { name: "src".into(), path: pack::entry_path("E:\\a\\bundle.7z", "src"), dir: true, kind: "Archive folder".into(), ..Default::default() },
                Entry { name: "readme.md".into(), path: pack::entry_path("E:\\a\\bundle.7z", "readme.md"), dir: false, size: 120, ..Default::default() },
            ]),
        },
        r.i.now,
    );
    r.frame();

    // Drop target inside a read-only foreign archive is None.
    let l = r.f.layout(SIZE);
    assert_eq!(r.f.target(l.list.cx(), l.list.bottom() - 20.0, SIZE), None);

    // Mutating keyboard shortcuts & actions (New folder, Paste, Rename, Delete) are gated on read-only foreign archives.
    r.f.pick(1, false, false);
    r.f.can_paste = true;
    r.f.asks();
    r.i.shift = true;
    r.ctrl(Key::Char('N'));
    r.i.shift = false;
    r.ctrl(Key::Char('V'));
    r.key(Key::F(2));
    r.key(Key::Delete);
    let gated = r.f.asks();
    assert!(
        !gated.iter().any(|a| matches!(a, Ask::Op(_, Op::ZipNewFolder { .. } | Op::ZipRename { .. } | Op::ZipDelete { .. } | Op::Delete { .. }) | Ask::Paste { .. })),
        "mutating ops must be blocked on read-only foreign archive: {gated:?}"
    );
    assert!(r.f.rename.is_none());

    // Context menu disables Rename / Delete while keeping Extract selected & Extract all enabled.
    r.f.menu_here((400.0, 260.0), r.i.now);
    let (menu, _) = r.f.menu.as_ref().expect("archive context menu");
    let item_on = |label: &str| menu.items.iter().find(|it| it.label == label).map(|it| it.on);
    assert_eq!(item_on("Extract all"), Some(true));
    assert_eq!(item_on("Extract selected"), Some(true));
    assert_eq!(item_on("Rename"), Some(false));
    assert_eq!(item_on("Delete from archive"), Some(false));
    r.f.menu = None;

    // Extract selected, Extract all, Extract to other pane, Search, and Quick Glance remain fully active.
    r.f.asks();
    r.key(Key::Space);
    assert!(r.f.asks().contains(&Ask::Glance(pack::entry_path("E:\\a\\bundle.7z", "readme.md"))));
    r.key(Key::Space);

    let pal = Palette::new(true, Color::from_hsl(210.0, 0.7, 0.6), 0.2).lit(1.0);
    let mut mem = Memory::default();
    let mut spy = SpyCanvas::default();
    {
        let mut ui = Ui::new(&mut spy, &r.i, &mut mem, &pal, SIZE);
        r.f.act(Do::ArchiveExtractSelected, &mut ui);
        r.f.act(Do::ArchiveExtractAll, &mut ui);
    }
    let ext_asks = r.f.asks();
    assert!(ext_asks
        .iter()
        .any(|a| matches!(a, Ask::Op(_, Op::ZipExtract { archive, entries, into }) if archive == "E:\\a\\bundle.7z" && entries == &vec!["readme.md".to_string()] && into == "E:\\a")));
    assert!(ext_asks.iter().any(|a| matches!(a, Ask::Op(_, Op::ZipExtract { archive, entries, into }) if archive == "E:\\a\\bundle.7z" && entries.is_empty() && into == "E:\\a")));

    r.f.tab().query = "read".into();
    r.f.search();
    assert!(r.f.asks().iter().any(|a| matches!(a, Ask::Search { root, query, .. } if root == &pack::archive_target("E:\\a\\bundle.7z", "") && query == "read")));
    r.f.tab().query.clear();
    r.f.refresh();
    let (rtab, rgen) =
        r.f.asks()
            .iter()
            .find_map(|a| match a {
                Ask::List { tab, gen, .. } => Some((*tab, *gen)),
                _ => None,
            })
            .unwrap();
    r.f.hear(
        Msg::Listed {
            tab: rtab,
            gen: rgen,
            result: Ok(vec![
                Entry { name: "src".into(), path: pack::entry_path("E:\\a\\bundle.7z", "src"), dir: true, kind: "Archive folder".into(), ..Default::default() },
                Entry { name: "readme.md".into(), path: pack::entry_path("E:\\a\\bundle.7z", "readme.md"), dir: false, size: 120, ..Default::default() },
            ]),
        },
        r.i.now,
    );
    // Confirm read-only badge renders on toolbar for foreign archives, while writable .zip shows none.
    let mut spy_ro = SpyCanvas::default();
    r.f.frame(&mut spy_ro, &r.i, &pal, SIZE, 1.0, 1_700_000_000);
    assert!(spy_ro.texts.iter().any(|(t, _)| t == "Read-only"), "expected Read-only toolbar chip on foreign archive");
    assert!(spy_ro.texts.iter().any(|(t, _)| t == "Archive (read-only)"), "expected read-only status label");

    // Split view: Extract to other pane works, but adding from folder pane into read-only foreign archive is blocked.
    r.f.toggle_split(r.i.now);
    r.f.right.as_mut().unwrap().place = Place::Folder("E:\\dest".into());
    r.f.right.as_mut().unwrap().all = vec![entry("E:\\dest", "extra.txt", false, 10)];
    r.f.right.as_mut().unwrap().shown = vec![0];
    r.f.active_pane = 0;
    r.f.pick(1, false, false);
    r.f.asks();
    {
        let mut ui = Ui::new(&mut spy, &r.i, &mut mem, &pal, SIZE);
        r.f.act(Do::CopyToOther, &mut ui);
    }
    assert!(r.f.asks().iter().any(|a| matches!(a, Ask::Op(_, Op::ZipExtract { archive, into, .. }) if archive == "E:\\a\\bundle.7z" && into == "E:\\dest")));
    r.f.active_pane = 1;
    r.f.pick(0, false, false);
    r.f.asks();
    {
        let mut ui = Ui::new(&mut spy, &r.i, &mut mem, &pal, SIZE);
        r.f.act(Do::CopyToOther, &mut ui);
    }
    assert!(!r.f.asks().iter().any(|a| matches!(a, Ask::Op(_, Op::ZipAdd { .. }))), "must not add into read-only foreign archive");

    // Encrypted archive reports a clear friendly banner.
    r.f.active_pane = 0;
    r.f.toggle_split(r.i.now);
    r.f.asks();
    r.f.go(Place::archive("E:\\a\\secret.zip", ""), r.i.now);
    let enc_asks = r.f.asks();
    let (etab, egen) = enc_asks
        .iter()
        .find_map(|a| match a {
            Ask::List { tab, gen, place } if place == &Place::archive("E:\\a\\secret.zip", "") => Some((*tab, *gen)),
            _ => None,
        })
        .unwrap();
    r.f.hear(Msg::Listed { tab: etab, gen: egen, result: Err("Password-protected archive: encrypted entries cannot be opened yet.".into()) }, r.i.now);
    r.i.now += 0.3;
    let mut spy2 = SpyCanvas::default();
    r.f.frame(&mut spy2, &r.i, &pal, SIZE, 1.0, 1_700_000_000);
    assert!(spy2.texts.iter().any(|(t, _)| t.contains("Password-protected archive")), "expected friendly encrypted banner: {:?}", spy2.texts);

    // Picker mode returns foreign archive file as selection instead of browsing inside.
    let mut picker = Rig {
        f: Files::asking_wish("", Place::Folder("E:\\a".into()), Wish { many: false, kinds: vec![], kind: 0, mode: WishKind::Open, ..Default::default() }),
        i: Input { now: 1.0, dt: 0.016, inside: true, focused: true, ..Default::default() },
        out: Out::default(),
    };
    picker.list(&[("bundle.7z", false, 4096)]);
    picker.frame();
    let (px, py) = picker.row(0);
    picker.i.double = true;
    picker.click(px, py);
    assert_eq!(picker.f.t().place, Place::Folder("E:\\a".into()));
    assert_eq!(answer(&mut picker), Some(Answer::Files(vec!["E:\\a\\bundle.7z".into()])));
}

#[test]
fn rich_quick_glance_diff_code_markdown_csv_and_pdf_navigation() {
    let mut r = Rig { f: Files::new("", Place::Folder("E:\\a".into()), None), i: Input { now: 1.0, dt: 0.016, inside: true, focused: true, ..Default::default() }, out: Out::default() };
    r.list(&[("a.rs", false, 64), ("b.rs", false, 72), ("data.csv", false, 50), ("manual.pdf", false, 4096)]);
    r.frame();

    // 1. 2-file visual diff trigger when 2 non-dir files are selected and Space is pressed.
    r.f.pick(0, false, false);
    r.f.pick(1, true, false);
    assert_eq!(r.chosen(), ["a.rs", "b.rs"]);
    r.f.asks();
    r.key(Key::Space);
    assert!(r.f.asks().contains(&Ask::Diff("E:\\a\\a.rs".into(), "E:\\a\\b.rs".into())));

    let diff_lines = preview::diff_texts("fn main() {\n    let x = 1;\n}\n", "fn main() {\n    let x = 2;\n    println!(\"{x}\");\n}\n", 100);
    r.f.hear(Msg::Diff(diff_lines), r.i.now);
    let pal = Palette::new(true, Color::from_hsl(210.0, 0.7, 0.6), 0.2).lit(1.0);
    let mut spy = SpyCanvas::default();
    r.i.now += 0.3;
    r.f.frame(&mut spy, &r.i, &pal, SIZE, 1.0, 1_700_000_000);
    r.i.settle();
    assert!(spy.texts.iter().any(|(t, _)| t.contains("Diff: a.rs")), "expected diff header: {:?}", spy.texts);
    assert!(spy.texts.iter().any(|(t, _)| t == "+") && spy.texts.iter().any(|(t, _)| t == "-"), "expected +/- diff markers");
    r.key(Key::Escape);
    assert!(r.f.glance.is_none());

    // 2. Syntax-highlighted Rust code preview in Quick Glance.
    r.f.pick(0, false, false);
    r.f.asks();
    r.key(Key::Space);
    assert!(r.f.asks().contains(&Ask::Glance("E:\\a\\a.rs".into())));
    r.f.hear(Msg::Glance("E:\\a\\a.rs".into(), Some("pub fn demo() -> u32 {\n    // comment\n    let s = \"hi\";\n    42\n}\n".into())), r.i.now);
    let mut spy_code = SpyCanvas::default();
    r.i.now += 0.3;
    r.f.frame(&mut spy_code, &r.i, &pal, SIZE, 1.0, 1_700_000_000);
    r.i.settle();
    assert!(spy_code.texts.iter().any(|(t, col)| t == "pub" && *col == pal.accent), "expected keyword accent highlight");
    assert!(spy_code.texts.iter().any(|(t, col)| t == "\"hi\"" && *col == pal.good), "expected string good highlight");
    assert!(spy_code.texts.iter().any(|(t, col)| t == "42" && *col == pal.warn), "expected number warn highlight");
    r.key(Key::Escape);

    // 3. CSV formatted column grid preview in Quick Glance.
    r.f.pick(2, false, false);
    r.f.asks();
    r.key(Key::Space);
    r.f.hear(Msg::Glance("E:\\a\\data.csv".into(), Some("Name,Size,Status\nalpha,1024,OK\nbeta,2048,Done\n".into())), r.i.now);
    let mut spy_csv = SpyCanvas::default();
    r.i.now += 0.3;
    r.f.frame(&mut spy_csv, &r.i, &pal, SIZE, 1.0, 1_700_000_000);
    r.i.settle();
    assert!(spy_csv.texts.iter().any(|(t, _)| t == "Name") && spy_csv.texts.iter().any(|(t, _)| t == "alpha") && spy_csv.texts.iter().any(|(t, _)| t == "Done"));
    r.key(Key::Escape);

    // 4. Native PDF multi-page Quick Glance request & Prev/Next page navigation.
    r.f.pick(3, false, false);
    r.f.asks();
    r.key(Key::Space);
    assert!(r.f.asks().contains(&Ask::PdfPage { path: "E:\\a\\manual.pdf".into(), page: 0 }));

    let pic = Picture::new(100, 140, vec![200u8; 100 * 140 * 4]);
    r.f.hear(Msg::PdfPage { path: "E:\\a\\manual.pdf".into(), page: 0, total: 3, picture: Some(pic.clone()) }, r.i.now);
    let mut spy_pdf = SpyCanvas::default();
    r.i.now += 0.3;
    r.f.frame(&mut spy_pdf, &r.i, &pal, SIZE, 1.0, 1_700_000_000);
    r.i.settle();
    assert!(spy_pdf.pictures >= 1, "expected rendered PDF page picture");
    assert!(spy_pdf.texts.iter().any(|(t, _)| t == "Page 1 / 3"), "expected Page 1 / 3 indicator: {:?}", spy_pdf.texts);

    // PageDown flips to page 1 (emits Ask::PdfPage { page: 1 }), PageUp returns to page 0.
    r.f.asks();
    r.key(Key::PageDown);
    assert!(r.f.asks().contains(&Ask::PdfPage { path: "E:\\a\\manual.pdf".into(), page: 1 }));
    r.f.hear(Msg::PdfPage { path: "E:\\a\\manual.pdf".into(), page: 1, total: 3, picture: Some(pic) }, r.i.now);
    let mut spy_pdf2 = SpyCanvas::default();
    r.f.frame(&mut spy_pdf2, &r.i, &pal, SIZE, 1.0, 1_700_000_000);
    assert!(spy_pdf2.texts.iter().any(|(t, _)| t == "Page 2 / 3"));

    r.f.asks();
    r.key(Key::PageUp);
    assert!(r.f.asks().contains(&Ask::PdfPage { path: "E:\\a\\manual.pdf".into(), page: 0 }));
}

#[test]
fn color_tags_persistence_smart_collections_and_git_badges() {
    let mut r = Rig::new();
    r.frame();

    // Toggle "red" (Urgent) tag on a.png via right-click Tag submenu -> persists in Kept JSON and renders tag dot.
    r.f.pick(1, false, false);
    assert_eq!(r.chosen(), ["a.png"]);
    r.f.menu_here((400.0, 260.0), r.i.now);
    assert!(r.f.menu.as_ref().is_some_and(|(m, _)| m.items.iter().any(|it| it.label == "Tag…")), "expected Tag… submenu entry in context menu");
    r.f.menu = None;
    r.f.asks();
    let pal = Palette::new(true, Color::from_hsl(210.0, 0.7, 0.6), 0.2).lit(1.0);
    let mut mem = Memory::default();
    let mut nothing = Nothing;
    {
        let mut ui = Ui::new(&mut nothing, &r.i, &mut mem, &pal, SIZE);
        r.f.act(Do::TagMenu((400.0, 260.0)), &mut ui);
    }
    assert!(r.f.menu.as_ref().is_some_and(|(m, tag)| tag == "tags" && m.items.len() == 8), "expected 8 color tag entries in Tag submenu");
    r.f.menu = None;
    {
        let mut ui = Ui::new(&mut nothing, &r.i, &mut mem, &pal, SIZE);
        r.f.act(Do::ToggleTag("red".into()), &mut ui);
    }
    assert!(r.f.kept.tags.has_tag("E:\\a\\a.png", "red"));
    let saved_json = r.f.asks().into_iter().rev().find_map(|a| if let Ask::Save(s) = a { Some(s) } else { None }).expect("toggling tag must persist Kept");
    let reloaded = Files::new(&saved_json, Place::Folder("E:\\a".into()), None);
    assert!(reloaded.kept.tags.has_tag("E:\\a\\a.png", "red"), "tag must survive Kept JSON roundtrip");

    // Git folder inspector: Ask::GitInfo emitted on folder navigation; Msg::GitInfo renders branch chip & file status dots.
    r.f.go(Place::Folder("E:\\repo".into()), r.i.now);
    let nav_asks = r.f.asks();
    assert!(nav_asks.contains(&Ask::GitInfo("E:\\repo".into())), "expected Ask::GitInfo: {nav_asks:?}");
    let (gtab, ggen) = nav_asks
        .iter()
        .find_map(|a| match a {
            Ask::List { tab, gen, .. } => Some((*tab, *gen)),
            _ => None,
        })
        .unwrap();
    r.f.hear(Msg::Listed { tab: gtab, gen: ggen, result: Ok(vec![entry("E:\\repo", "main.rs", false, 100), entry("E:\\repo", "new.rs", false, 50)]) }, r.i.now);
    let mut statuses = HashMap::new();
    statuses.insert("main.rs".into(), tags::GitState::Modified);
    statuses.insert("new.rs".into(), tags::GitState::Untracked);
    r.f.hear(Msg::GitInfo("E:\\repo".into(), Some(tags::GitFolderInfo { root: "E:\\repo".into(), branch: "feat/sheen-2".into(), dirty_count: 2, statuses })), r.i.now);
    let mut spy_git = SpyCanvas::default();
    r.f.frame(&mut spy_git, &r.i, &pal, SIZE, 1.0, 1_700_000_000);
    assert!(spy_git.texts.iter().any(|(t, _)| t == "feat/sheen-2 · 2"), "expected git branch chip with dirty count: {:?}", spy_git.texts);
    assert!(spy_git.texts.iter().any(|(t, _)| t == "M") && spy_git.texts.iter().any(|(t, _)| t == "U"), "expected Modified/Untracked row badges");

    // Smart Collections filtering (Archives + Tagged).
    r.f.go(Place::Smart(tags::SmartQuery::Archives), r.i.now);
    let s_asks = r.f.asks();
    let (stab, sgen) = s_asks
        .iter()
        .find_map(|a| match a {
            Ask::List { tab, gen, place: Place::Smart(tags::SmartQuery::Archives) } => Some((*tab, *gen)),
            _ => None,
        })
        .expect("expected Smart Archives Ask::List");
    r.f.hear(Msg::Listed { tab: stab, gen: sgen, result: Ok(vec![entry("E:\\a", "pack.7z", false, 500), entry("E:\\a", "photo.png", false, 200), entry("E:\\a", "a.png", false, 7)]) }, r.i.now);
    assert_eq!(r.names(), ["pack.7z"], "SmartQuery::Archives must filter to archives only");

    r.f.go(Place::Smart(tags::SmartQuery::Tagged("red".into())), r.i.now);
    let t_asks = r.f.asks();
    let (ttab, tgen) = t_asks
        .iter()
        .find_map(|a| match a {
            Ask::List { tab, gen, place: Place::Smart(tags::SmartQuery::Tagged(id)) } if id == "red" => Some((*tab, *gen)),
            _ => None,
        })
        .unwrap();
    r.f.hear(Msg::Listed { tab: ttab, gen: tgen, result: Ok(vec![entry("E:\\a", "a.png", false, 7), entry("E:\\a", "b2.txt", false, 9)]) }, r.i.now);
    assert_eq!(r.names(), ["a.png"], "SmartQuery::Tagged must show only tagged entries");
    let mut spy_tag = SpyCanvas::default();
    r.f.frame(&mut spy_tag, &r.i, &pal, SIZE, 1.0, 1_700_000_000);
    let red_col = Color::parse("#E55353").unwrap();
    assert!(spy_tag.circles.iter().any(|(_, _, _, c)| (c.r - red_col.r).abs() < 0.02 && (c.g - red_col.g).abs() < 0.02), "expected red tag dot circle");
}

#[test]
fn treemap_storage_lens_and_duplicate_finder_recycle_bin_delete() {
    let mut r = Rig::new();
    r.frame();

    // 1. Storage Treemap lens renders squarified blocks and clicking a subfolder tile opens it.
    r.f.hear(Msg::FolderSizes { path: "E:\\a".into(), sizes: vec![("sub".into(), 900_000)] }, r.i.now);
    assert!(r.f.sizes_treemap);
    let pal = Palette::new(true, Color::from_hsl(210.0, 0.7, 0.6), 0.2).lit(1.0);
    let mut spy = SpyCanvas::default();
    r.f.frame(&mut spy, &r.i, &pal, SIZE, 1.0, 1_700_000_000);
    assert!(spy.texts.iter().any(|(t, _)| t == "Storage lens") && spy.texts.iter().any(|(t, _)| t == "Treemap") && spy.texts.iter().any(|(t, _)| t == "List"));

    // Compute treemap area to click the largest tile ("sub" -> 900 KB) and confirm subfolder navigation.
    let l = r.f.layout(SIZE);
    let (_, sizes_rect) = r.f.split_sizes_rect(l.list, r.f.t());
    let sr = sizes_rect.expect("treemap panel visible").inset(8.0, 4.0).inset(12.0, 8.0);
    let mut map_a = sr;
    map_a.cut_top(26.0 + 4.0);
    r.click(map_a.x + 40.0, map_a.cy());
    assert_eq!(r.f.t().place, Place::Folder("E:\\a\\sub".into()), "clicking subfolder treemap tile must open it");
    r.list(&[("copy1.bin", false, 4096), ("copy2.bin", false, 4096), ("copy3.bin", false, 4096)]);

    // 2. Duplicate Finder: Do::FindDuplicates -> Ask::FindDuplicates -> Msg::Duplicates -> Move duplicates to Recycle Bin.
    r.f.asks();
    let mut mem = Memory::default();
    let mut nothing = Nothing;
    {
        let mut ui = Ui::new(&mut nothing, &r.i, &mut mem, &pal, SIZE);
        r.f.act(Do::FindDuplicates, &mut ui);
    }
    assert!(r.f.asks().contains(&Ask::FindDuplicates("E:\\a\\sub".into())));
    assert!(r.f.dup_modal.as_ref().is_some_and(|m| m.scanning));

    let grp = space::DupGroup { size: 4096, hash: "deadbeef12345678".into(), paths: vec!["E:\\a\\sub\\copy1.bin".into(), "E:\\a\\sub\\copy2.bin".into(), "E:\\a\\sub\\copy3.bin".into()] };
    r.f.hear(Msg::Duplicates { dir: "E:\\a\\sub".into(), groups: vec![grp], online: 0 }, r.i.now);
    let modal = r.f.dup_modal.as_ref().expect("dup modal open");
    assert!(!modal.scanning);
    assert!(!modal.checked.contains("E:\\a\\sub\\copy1.bin"), "newest/first copy must stay unchecked (kept) by default");
    assert!(modal.checked.contains("E:\\a\\sub\\copy2.bin") && modal.checked.contains("E:\\a\\sub\\copy3.bin"));

    r.i.now += 0.3;
    r.frame();
    r.f.asks();

    // Click "Move duplicates to Recycle Bin" button in modal footer -> emits Op::Delete { forever: false }.
    let (mw, mh) = ((SIZE.0 - 40.0).min(720.0), (SIZE.1 - 40.0).min(560.0));
    let mr = rect((SIZE.0 - mw) / 2.0, (SIZE.1 - mh) / 2.0, mw, mh);
    let mut ma = mr.inset(22.0, 18.0);
    ma.cut_top(28.0 + 4.0 + 20.0 + 10.0);
    let mut foot = ma.cut_bottom(36.0);
    let recycle_btn = foot.cut_right(216.0);
    r.click(recycle_btn.cx(), recycle_btn.cy());

    assert!(r.f.dup_modal.is_none(), "modal closes after emitting Recycle Bin delete");
    let del_asks = r.f.asks();
    assert!(
        del_asks.iter().any(|a| matches!(
            a,
            Ask::Op(_, Op::Delete { paths, forever: false })
                if paths == &vec!["E:\\a\\sub\\copy2.bin".to_string(), "E:\\a\\sub\\copy3.bin".to_string()]
        )),
        "expected Recycle Bin Op::Delete for unchecked duplicates, got {del_asks:?}"
    );
}

#[test]
fn save_picker_enables_save_button_clicks_and_submits_with_enter() {
    let mut r = Rig {
        f: Files::asking_wish("", Place::Folder("E:\\a".into()), Wish { mode: WishKind::Save, kinds: vec!["Text (*.txt)".into()], kind: 0, many: false, name: "draft".into() }),
        i: Input { now: 1.0, dt: 0.016, inside: true, focused: true, ..Default::default() },
        out: Out::default(),
    };
    r.list(&[("sub", true, 0), ("notes.txt", false, 10)]);
    let pal = Palette::new(true, Color::from_hsl(210.0, 0.7, 0.6), 0.2).lit(1.0);
    let mut spy = SpyCanvas::default();
    r.out = r.f.frame(&mut spy, &r.i, &pal, SIZE, 1.0, 1_700_000_000);
    r.i.settle();
    r.i.now += 0.016;

    // Save button must be rendered ENABLED (using on_accent, not faint) on frame 0!
    assert!(spy.texts.iter().any(|(t, c)| t == "Save" && *c == pal.on_accent), "expected enabled Save button, got {:?}", spy.texts);

    // Clicking the actual Save button in the status bar hands over E:\a\draft.txt and closes.
    let l = r.f.layout(SIZE);
    let save_btn = rect(l.status.x + 6.0 + (l.status.w - 12.0) - 112.0, l.status.y + 12.0, 112.0, 34.0);
    r.f.asks();
    r.click(save_btn.cx(), save_btn.cy());
    assert_eq!(answer(&mut r), Some(Answer::Files(vec!["E:\\a\\draft.txt".into()])));
    assert!(r.out.cmds.contains(&Cmd::Close));

    // Typing a new filename into SAVE_NAME and pressing Enter submits the newly typed filename immediately.
    let mut r2 = Rig {
        f: Files::asking_wish("", Place::Folder("E:\\a".into()), Wish { mode: WishKind::Save, kinds: vec!["Text (*.txt)".into()], kind: 0, many: false, name: "".into() }),
        i: Input { now: 1.0, dt: 0.016, inside: true, focused: true, ..Default::default() },
        out: Out::default(),
    };
    r2.list(&[("sub", true, 0)]);
    r2.frame();
    let l2 = r2.f.layout(SIZE);
    let field_x = l2.status.x + 40.0;
    let field_y = l2.status.y + 28.0;
    r2.click(field_x, field_y);
    assert_eq!(r2.f.mem.focus, Some(id(SAVE_NAME)));
    r2.i.text = "custom".into();
    r2.frame();
    assert_eq!(r2.f.answer(), vec!["E:\\a\\custom.txt"]);
    r2.f.asks();
    r2.key(Key::Enter);
    assert_eq!(answer(&mut r2), Some(Answer::Files(vec!["E:\\a\\custom.txt".into()])));
    assert!(r2.out.cmds.contains(&Cmd::Close));

    // Explicit extension is kept, and "All files" mode (w.kind == w.kinds.len()) does not force .txt.
    r2.f.mem.boxes.insert(id(SAVE_NAME), TextBox::new("readme.md"));
    r2.f.save_name = "readme.md".into();
    assert_eq!(r2.f.answer(), vec!["E:\\a\\readme.md"]);
    r2.f.wish.as_mut().unwrap().kind = 1;
    r2.f.mem.boxes.insert(id(SAVE_NAME), TextBox::new("Makefile"));
    r2.f.save_name = "Makefile".into();
    assert_eq!(r2.f.answer(), vec!["E:\\a\\Makefile"]);
}

#[test]
fn save_picker_home_pc_bin_disable_save_and_spot_click_enables_save() {
    let mut r = Rig {
        f: Files::asking_wish("", Place::Home, Wish { mode: WishKind::Save, kinds: vec!["Text (*.txt)".into()], kind: 0, many: false, name: "draft.txt".into() }),
        i: Input { now: 1.0, dt: 0.016, inside: true, focused: true, ..Default::default() },
        out: Out::default(),
    };
    r.f.hear(
        Msg::Sides { spots: vec![Spot { name: "Downloads".into(), path: "C:\\Users\\Demo\\Downloads".into(), glyph: g::DOWNLOAD }], drives: vec![], recent: vec![], user: "Demo".into() },
        r.i.now,
    );
    let pal = Palette::new(true, Color::from_hsl(210.0, 0.7, 0.6), 0.2).lit(1.0);
    let mut spy = SpyCanvas::default();
    r.f.frame(&mut spy, &r.i, &pal, SIZE, 1.0, 1_700_000_000);
    r.i.settle();
    r.i.now += 0.016;

    assert!(r.f.answer().is_empty());
    assert!(spy.texts.iter().any(|(t, c)| t == "Save" && *c == pal.faint), "Save must be disabled in Home");
    assert!(spy.texts.iter().any(|(t, _)| t == "Open a folder to save here"));

    // Click the Downloads spot card in Place::Home -> navigates to Downloads -> Save becomes enabled!
    let l = r.f.layout(SIZE);
    r.click(l.list.x + 60.0, l.list.y + 100.0);
    assert_eq!(r.f.t().place, Place::Folder("C:\\Users\\Demo\\Downloads".into()));
    r.list(&[]);
    let mut spy2 = SpyCanvas::default();
    r.f.frame(&mut spy2, &r.i, &pal, SIZE, 1.0, 1_700_000_000);
    assert!(spy2.texts.iter().any(|(t, c)| t == "Save" && *c == pal.on_accent), "Save must enable after opening a folder");
    assert_eq!(r.f.answer(), vec!["C:\\Users\\Demo\\Downloads\\draft.txt"]);

    // Place::Pc and Place::Bin also keep Save disabled.
    r.f.go(Place::Pc, r.i.now);
    assert!(r.f.answer().is_empty());
    r.f.go(Place::Bin, r.i.now);
    r.list(&[]);
    assert!(r.f.answer().is_empty());
}

#[test]
fn picker_folder_navigation_open_folder_button_and_save_name_preservation() {
    let mut r = Rig {
        f: Files::asking_wish("", Place::Folder("E:\\a".into()), Wish { mode: WishKind::Save, kinds: vec!["Text (*.txt)".into()], kind: 0, many: false, name: "report.txt".into() }),
        i: Input { now: 1.0, dt: 0.016, inside: true, focused: true, ..Default::default() },
        out: Out::default(),
    };
    r.list(&[("sub", true, 0), ("other.txt", false, 10)]);
    r.frame();

    // Double-click "sub" navigates into subfolder while preserving SAVE_NAME.
    let (sx, sy) = r.row(0);
    r.i.double = true;
    r.click(sx, sy);
    assert_eq!(r.f.t().place, Place::Folder("E:\\a\\sub".into()));
    r.list(&[]);
    r.frame();
    assert_eq!(r.f.answer(), vec!["E:\\a\\sub\\report.txt"]);

    // Alt+Up returns to E:\a and preserves SAVE_NAME.
    r.i.alt = true;
    r.key(Key::Up);
    r.i.alt = false;
    assert_eq!(r.f.t().place, Place::Folder("E:\\a".into()));
    r.list(&[("sub", true, 0), ("other.txt", false, 10)]);
    r.frame();
    assert_eq!(r.f.answer(), vec!["E:\\a\\report.txt"]);

    // When SAVE_NAME is empty and a folder is selected, button offers "Open folder" and opens the folder on click.
    r.f.mem.boxes.insert(id(SAVE_NAME), TextBox::default());
    r.f.save_name.clear();
    r.f.pick(0, false, false);
    let pal = Palette::new(true, Color::from_hsl(210.0, 0.7, 0.6), 0.2).lit(1.0);
    let mut spy = SpyCanvas::default();
    r.f.frame(&mut spy, &r.i, &pal, SIZE, 1.0, 1_700_000_000);
    r.i.settle();
    assert!(spy.texts.iter().any(|(t, c)| t == "Open folder" && *c == pal.on_accent));
    let l = r.f.layout(SIZE);
    let btn = rect(l.status.x + 6.0 + (l.status.w - 12.0) - 112.0, l.status.y + 12.0, 112.0, 34.0);
    r.click(btn.cx(), btn.cy());
    assert_eq!(r.f.t().place, Place::Folder("E:\\a\\sub".into()));

    // WishKind::Folder clicking "Choose folder" hands over current folder.
    let mut fp = Rig {
        f: Files::asking_wish("", Place::Folder("E:\\a".into()), Wish { mode: WishKind::Folder, ..Default::default() }),
        i: Input { now: 1.0, dt: 0.016, inside: true, focused: true, ..Default::default() },
        out: Out::default(),
    };
    fp.list(&[("sub", true, 0)]);
    fp.frame();
    let fl = fp.f.layout(SIZE);
    let choose_btn = rect(fl.status.x + 6.0 + (fl.status.w - 12.0) - 132.0, fl.status.y + 12.0, 132.0, 34.0);
    fp.f.asks();
    fp.click(choose_btn.cx(), choose_btn.cy());
    assert_eq!(answer(&mut fp), Some(Answer::Files(vec!["E:\\a".into()])));
}

#[test]
fn picker_allows_new_folder_and_inline_rename_while_blocking_destructive_ops() {
    let mut r = Rig {
        f: Files::asking_wish("", Place::Folder("E:\\a".into()), Wish { mode: WishKind::Save, kinds: vec![], kind: 0, many: false, name: "doc.txt".into() }),
        i: Input { now: 1.0, dt: 0.016, inside: true, focused: true, ..Default::default() },
        out: Out::default(),
    };
    r.list(&[("existing.txt", false, 10)]);
    r.frame();

    // Focus SAVE_NAME, then press Ctrl+Shift+N -> NewFolder must work even while SAVE_NAME is focused!
    let l = r.f.layout(SIZE);
    r.click(l.status.x + 40.0, l.status.y + 28.0);
    assert_eq!(r.f.mem.focus, Some(id(SAVE_NAME)));
    r.f.asks();
    r.i.shift = true;
    r.ctrl(Key::Char('N'));
    r.i.shift = false;
    let asks = r.f.asks();
    let Some(Ask::Op(op_id, Op::NewFolder { into })) = asks.iter().find(|a| matches!(a, Ask::Op(_, Op::NewFolder { .. }))) else {
        panic!("expected NewFolder in picker mode, got {asks:?}");
    };
    assert_eq!(into, "E:\\a");

    // Completing NewFolder selects it and enters inline rename in picker mode!
    r.f.hear(Msg::Done { id: *op_id, made: vec!["E:\\a\\New folder".into()], undo: None, error: None }, r.i.now);
    r.list(&[("New folder", true, 0), ("existing.txt", false, 10)]);
    r.frame();
    assert!(r.f.rename.is_some());
    assert_eq!(r.f.mem.focus, Some(id(NAME)));
    r.i.text = "assets".into();
    r.frame();
    r.f.asks();
    r.key(Key::Enter);
    let ren_asks = r.f.asks();
    assert!(ren_asks.iter().any(|a| matches!(a, Ask::Op(_, Op::Rename { path, name }) if path == "E:\\a\\New folder" && name == "assets")));
    assert!(!ren_asks.iter().any(|a| matches!(a, Ask::Answer(_))), "Enter on inline rename must not submit Save dialog");

    // Clicking the toolbar "New folder" button also emits Op::NewFolder.
    r.f.asks();
    r.click(l.tools.x + 40.0, l.tools.cy());
    assert!(r.f.asks().iter().any(|a| matches!(a, Ask::Op(_, Op::NewFolder { into }) if into == "E:\\a")));

    // Background context menu in picker mode includes "New folder".
    r.f.tab().chosen.clear();
    r.f.menu_here((400.0, 400.0), r.i.now);
    assert!(r.f.menu.as_ref().is_some_and(|(m, _)| m.items.iter().any(|it| it.label == "New folder" && it.on)));
    r.f.menu = None;

    // Toolbar "New folder" is disabled in Place::Home (no Op::NewFolder emitted).
    r.f.go(Place::Home, r.i.now);
    r.frame();
    r.f.asks();
    r.click(l.tools.x + 40.0, l.tools.cy());
    assert!(!r.f.asks().iter().any(|a| matches!(a, Ask::Op(_, Op::NewFolder { .. }))));
}

#[test]
fn save_picker_invalid_names_escape_blur_home_recent_and_archive_guard() {
    let mut r = Rig {
        f: Files::asking_wish("", Place::Folder("E:\\a".into()), Wish { mode: WishKind::Save, kinds: vec!["Text (*.txt)".into()], kind: 0, many: false, name: "ok.txt".into() }),
        i: Input { now: 1.0, dt: 0.016, inside: true, focused: true, ..Default::default() },
        out: Out::default(),
    };
    r.list(&[("pack.zip", false, 100)]);
    r.frame();

    // Invalid names keep answer empty and stroke SAVE_NAME with pal.bad.
    let pal = Palette::new(true, Color::from_hsl(210.0, 0.7, 0.6), 0.2).lit(1.0);
    for bad in ["", "   ", "bad?name", "trailing.", "a/b", "CON"] {
        r.f.mem.boxes.insert(id(SAVE_NAME), TextBox::new(bad));
        r.f.save_name = bad.into();
        let mut spy_bad = SpyCanvas::default();
        r.f.frame(&mut spy_bad, &r.i, &pal, SIZE, 1.0, 1_700_000_000);
        r.i.settle();
        assert!(r.f.answer().is_empty(), "invalid name {bad:?} must disable Save");
        if !bad.trim().is_empty() {
            assert!(spy_bad.strokes.iter().any(|(_, c)| *c == pal.bad), "expected bad_name stroke for {bad:?}");
        }
    }

    // "All files" in kinds menu retains its item and displays g::CHECK when w.kind == w.kinds.len().
    r.f.wish.as_mut().unwrap().kind = 1;
    let kl = r.f.layout(SIZE);
    let kinds_x = kl.status.right() - 6.0 - 112.0 - 8.0 - 88.0 - 8.0 - 34.0 - 8.0 - 40.0;
    r.click(kinds_x, kl.status.y + 28.0);
    let (kinds_menu, _) = r.f.menu.as_ref().expect("kinds dropdown menu");
    assert!(kinds_menu.items.iter().any(|it| it.label == "All files" && it.glyph == g::CHECK), "expected checked All files item");
    r.f.menu = None;

    // Escape blurs SAVE_NAME first without closing; second Escape closes the picker window.
    let l = r.f.layout(SIZE);
    r.click(l.status.x + 40.0, l.status.y + 28.0);
    assert_eq!(r.f.mem.focus, Some(id(SAVE_NAME)));
    r.key(Key::Escape);
    assert_eq!(r.f.mem.focus, None);
    assert!(!r.out.cmds.contains(&Cmd::Close));
    r.key(Key::Escape);
    assert!(r.out.cmds.contains(&Cmd::Close));

    // Ctrl+L onto a real archive path in picker mode selects it in its parent folder instead of entering Place::Archive.
    let tmp_dir = std::env::temp_dir().join(format!("sheen_picker_arch_test_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&tmp_dir);
    let tmp_zip = tmp_dir.join("pack.zip");
    std::fs::write(&tmp_zip, b"").unwrap();
    let tmp_dir_str = tmp_dir.to_string_lossy().trim_end_matches('\\').to_string();
    let tmp_zip_str = tmp_zip.to_string_lossy().to_string();

    r.out.cmds.clear();
    r.ctrl(Key::Char('L'));
    r.frame();
    r.i.text = tmp_zip_str.clone();
    r.frame();
    r.key(Key::Enter);
    assert_eq!(r.f.t().place, Place::Folder(tmp_dir_str.clone()));
    assert!(!r.f.t().place.is_archive());
    assert_eq!(r.f.t().want, vec![tmp_zip_str.clone()]);
    assert!(r.f.answer_with("pack.zip").iter().all(|p| !p.contains("::")));
    let _ = std::fs::remove_dir_all(&tmp_dir);

    // go() onto Place::Archive in picker mode also stays out of Place::Archive.
    r.f.go(Place::archive("E:\\b\\arch.zip", "sub"), r.i.now);
    assert_eq!(r.f.t().place, Place::Folder("E:\\b".into()));

    // draw_home Recent click behavior per WishKind:
    // Save navigates to parent folder and populates SAVE_NAME without immediate handover.
    let mut home_save = Rig {
        f: Files::asking_wish("", Place::Home, Wish { mode: WishKind::Save, ..Default::default() }),
        i: Input { now: 1.0, dt: 0.016, inside: true, focused: true, ..Default::default() },
        out: Out::default(),
    };
    home_save.f.hear(Msg::Sides { spots: vec![], drives: vec![], recent: vec![entry("D:\\docs", "plan.md", false, 50)], user: String::new() }, home_save.i.now);
    home_save.frame();
    let hl = home_save.f.layout(SIZE);
    home_save.f.asks();
    home_save.click(hl.list.x + 80.0, hl.list.y + 110.0);
    assert_eq!(home_save.f.t().place, Place::Folder("D:\\docs".into()));
    assert_eq!(home_save.f.save_name, "plan.md");
    assert_eq!(answer(&mut home_save), None);

    // Folder picker Recent click navigates to parent folder without handing over a file.
    let mut home_folder = Rig {
        f: Files::asking_wish("", Place::Home, Wish { mode: WishKind::Folder, ..Default::default() }),
        i: Input { now: 1.0, dt: 0.016, inside: true, focused: true, ..Default::default() },
        out: Out::default(),
    };
    home_folder.f.hear(Msg::Sides { spots: vec![], drives: vec![], recent: vec![entry("D:\\docs", "plan.md", false, 50)], user: String::new() }, home_folder.i.now);
    home_folder.frame();
    let hfl = home_folder.f.layout(SIZE);
    home_folder.f.asks();
    home_folder.click(hfl.list.x + 80.0, hfl.list.y + 110.0);
    assert_eq!(home_folder.f.t().place, Place::Folder("D:\\docs".into()));
    assert_eq!(answer(&mut home_folder), None);

    // Open picker Recent click hands over the file directly.
    let mut home_open = Rig {
        f: Files::asking_wish("", Place::Home, Wish { mode: WishKind::Open, ..Default::default() }),
        i: Input { now: 1.0, dt: 0.016, inside: true, focused: true, ..Default::default() },
        out: Out::default(),
    };
    home_open.f.hear(Msg::Sides { spots: vec![], drives: vec![], recent: vec![entry("D:\\docs", "plan.md", false, 50)], user: String::new() }, home_open.i.now);
    home_open.frame();
    let hol = home_open.f.layout(SIZE);
    home_open.f.asks();
    home_open.click(hol.list.x + 80.0, hol.list.y + 110.0);
    assert_eq!(answer(&mut home_open), Some(Answer::Files(vec!["D:\\docs\\plan.md".into()])));
}

#[test]
fn altgr_characters_do_not_trigger_ctrl_or_alt_shortcuts_in_save_as_or_file_list() {
    // Inside Save As SAVE_NAME: AltGr+E ('ę'), AltGr+L ('ł'), AltGr+Shift+N ('Ń'), AltGr+D, AltGr+P
    // must insert characters cleanly into SAVE_NAME without jumping to SEARCH/PATH or triggering NewFolder.
    let mut r = Rig {
        f: Files::asking_wish("", Place::Folder("E:\\a".into()), Wish { mode: WishKind::Save, kinds: vec!["Text (*.txt)".into()], kind: 0, many: false, name: "".into() }),
        i: Input { now: 1.0, dt: 0.016, inside: true, focused: true, ..Default::default() },
        out: Out::default(),
    };
    r.list(&[("sub", true, 0)]);
    r.frame();

    let l = r.f.layout(SIZE);
    r.click(l.status.x + 40.0, l.status.y + 28.0);
    assert_eq!(r.f.mem.focus, Some(id(SAVE_NAME)));
    r.f.asks();

    for (key, ch, shift) in [(Key::Char('E'), "ę", false), (Key::Char('L'), "ł", false), (Key::Char('N'), "Ń", true)] {
        r.i.ctrl = true;
        r.i.alt = true;
        r.i.shift = shift;
        r.i.keys.push(key);
        r.i.text = ch.into();
        r.frame();
        r.i.ctrl = false;
        r.i.alt = false;
        r.i.shift = false;

        assert_eq!(r.f.mem.focus, Some(id(SAVE_NAME)), "AltGr+{key:?} must not steal focus from SAVE_NAME");
        assert!(!r.f.editing, "AltGr+L must not open path editor");
        assert!(r.f.asks().is_empty(), "AltGr+{key:?} must not emit NewFolder or other ops");
    }
    assert_eq!(r.f.save_name, "ęłŃ");
    assert_eq!(r.f.answer(), vec!["E:\\a\\ęłŃ.txt"]);

    // Outside any text field: AltGr+W / AltGr+T / AltGr+C must not close tabs, open tabs, or copy;
    // instead they perform type-ahead selection.
    let mut normal = Rig::new();
    normal.f.refresh();
    normal.list(&[("ęk.txt", false, 1), ("łza.txt", false, 1), ("b.txt", false, 1)]);
    normal.ctrl(Key::Char('T'));
    assert_eq!(normal.f.tabs.len(), 2);
    normal.f.asks();
    normal.i.ctrl = true;
    normal.i.alt = true;
    normal.i.keys.push(Key::Char('W'));
    normal.i.text = "ę".into();
    normal.frame();
    normal.i.ctrl = false;
    normal.i.alt = false;
    assert_eq!(normal.f.tabs.len(), 2, "AltGr+W must not close the tab");
    assert!(!normal.out.cmds.contains(&Cmd::Close));
}

#[test]
fn tabs_come_back() {
    let dir = |p: &str| Place::Folder(p.into());
    let told = |f: &mut Files| f.asks().into_iter().filter_map(|a| if let Ask::Tabs(t) = a { Some(t) } else { None }).next_back();
    let places = |f: &Files| f.tabs.iter().map(|t| t.place.clone()).collect::<Vec<_>>();
    let mut f = Files::new("", Place::Home, None).resume("", Session::Yes, 0.0);
    f.add_tab(dir("E:\\a"), 0.0);
    f.add_tab(Place::Smart(tags::SmartQuery::Images), 0.0);
    f.add_tab(dir("E:\\b"), 0.0);
    f.on = 1;
    let text = told(&mut f).unwrap();
    assert_eq!(told(&mut f), None, "nothing new, nothing written");
    let mut g = Files::new("", Place::Home, None).resume(&text, Session::Yes, 0.0);
    assert_eq!((places(&g), g.on), (places(&f), 1));
    let lists = g.asks().iter().filter(|a| matches!(a, Ask::List { .. })).count();
    assert_eq!(lists, 1, "only the tab in front is read");
    // A second window, one that was opened for a folder, and one of somebody who does not want this.
    for (keep, session) in [("", Session::No), ("", Session::Several), ("{\"reopen\":false}", Session::Yes)] {
        assert_eq!(places(&Files::new(keep, dir("E:\\c"), None).resume(&text, session, 0.0)), [dir("E:\\c")]);
    }
    let mut h = Files::new("", dir("E:\\c"), None).resume(&text, Session::Several, 0.0);
    assert_eq!(told(&mut h), None, "one folder does not push aside what was open");
    h.add_tab(Place::Pc, 0.0);
    assert!(told(&mut h).is_some());
    for bad in ["", "{", "{\"places\":[\"Nowhere\"]}", "{\"places\":[],\"on\":9}"] {
        assert_eq!(places(&Files::new("", Place::Home, None).resume(bad, Session::Yes, 0.0)), [Place::Home]);
    }
}
#[test]
fn a_closed_tab_is_brought_back() {
    let mut r = Rig::new();
    r.f.add_tab(Place::Folder("E:\\b".into()), 1.0);
    r.list(&[("x.txt", false, 1)]);
    r.f.add_tab(Place::Pc, 1.0);
    r.f.on = 1;
    r.ctrl(Key::Char('W'));
    assert_eq!(r.f.tabs.len(), 2);
    r.i.shift = true;
    r.ctrl(Key::Char('T'));
    r.i.shift = false;
    assert_eq!((r.f.tabs.len(), r.f.on), (3, 1));
    assert_eq!(r.f.tabs[1].place, Place::Folder("E:\\b".into()));
    r.list(&[("x.txt", false, 1)]);
    r.i.shift = true;
    r.ctrl(Key::Char('T'));
    assert_eq!(r.f.tabs.len(), 3, "there is nothing else to bring back");
}

#[test]
fn what_is_stored_online_is_only_fetched_on_request() {
    for (a, online) in [(0x20, false), (0x40_0000, true), (0x4_0020, true), (0x1020, true), (0x410, false), (0x8_0020, false)] {
        assert_eq!(raw::online(a), online, "{a:#x}");
    }
    let mut r = Rig::new();
    let far = "E:\\a\\b2.txt";
    for e in &mut r.f.tabs[0].all {
        e.online = e.path == far;
    }
    r.f.asks();
    r.f.look_at(far, r.i.now);
    r.frame();
    let asks = r.f.asks();
    assert!(!asks.iter().any(|a| matches!(a, Ask::Glance(_) | Ask::PdfPage { .. } | Ask::Fetch(_))), "{asks:?}");
    // Pressed twice, fetched once; then it is looked at like any other.
    r.f.fetch(far);
    r.f.fetch(far);
    assert_eq!(r.f.asks().iter().filter(|a| matches!(a, Ask::Fetch(_))).count(), 1);
    r.f.hear(Msg::Fetched(far.into(), Ok(())), r.i.now);
    assert!(r.f.asks().contains(&Ask::Glance(far.into())));
    r.f.hear(Msg::Fetched(far.into(), Err("no net".into())), r.i.now);
    r.frame();
    // Two files are compared only when both are here.
    r.f.glance = None;
    r.f.tabs[0].all.iter_mut().for_each(|e| e.online = e.path == far);
    r.f.tabs[0].chosen = [far.to_string(), "E:\\a\\b10.txt".to_string()].into();
    r.f.asks();
    r.i.now += 2.0;
    r.key(Key::Space);
    assert!(r.f.glance.is_none() && !r.f.asks().iter().any(|a| matches!(a, Ask::Diff(..))));
}

#[test]
fn rows_glide_when_the_order_changes() {
    let mut r = Rig::new();
    for _ in 0..30 {
        r.frame();
    }
    assert!(!r.out.moving, "at rest");
    let y = |r: &Rig, name: &str| r.f.t().flow.sign(&join("E:\\a", name)).map(|s| s.cy());
    let (sub, a) = (y(&r, "sub").unwrap(), y(&r, "a.png").unwrap());
    r.f.set_view(|v| v.down = true);
    r.frame();
    assert_eq!(r.names(), ["sub", "b10.txt", "b2.txt", "a.png"]);
    let first = y(&r, "a.png").unwrap();
    assert!(first > a && first < a + ROW * 2.0, "on its way: {first}");
    assert_eq!(y(&r, "sub"), Some(sub), "what keeps its place does not move");
    let mut n = 0;
    while r.out.moving {
        r.frame();
        n += 1;
    }
    assert!(n < 25, "{n} frames");
    assert_eq!(y(&r, "a.png"), Some(a + ROW * 2.0));
    // Not when Windows says that nothing should move.
    r.i.still = true;
    r.f.set_view(|v| v.down = false);
    r.frame();
    assert_eq!((y(&r, "a.png"), r.out.moving), (Some(a), false));
}
#[test]
fn a_preview_grows_out_of_its_file_and_shrinks_back() {
    let mut r = Rig::new();
    for _ in 0..30 {
        r.frame();
    }
    let (x, y) = r.row(1);
    r.click(x, y);
    r.key(Key::Space);
    let path = join("E:\\a", "a.png");
    assert_eq!(r.f.glance_from, r.f.t().flow.sign(&path));
    assert!(r.f.glance_from.is_some());
    for _ in 0..30 {
        r.frame();
    }
    assert!(!r.out.moving);
    // On to the next one, and back into that.
    r.key(Key::Down);
    r.key(Key::Escape);
    assert!(r.f.glance.is_none());
    assert_eq!(r.f.unglanced.as_ref().map(|u| u.0.clone()), Some(join("E:\\a", "b2.txt")));
    for _ in 0..30 {
        r.frame();
    }
    assert!(r.f.unglanced.is_none() && !r.out.moving);
}

fn films() -> Rig {
    let mut r = Rig { f: Files::new("", Place::Folder("E:\\a".into()), None), i: Input { now: 1.0, dt: 0.016, inside: true, focused: true, ..Default::default() }, out: Out::default() };
    r.list(&[("boat.mp4", false, 5), ("tide.wav", false, 9), ("z.txt", false, 1)]);
    for _ in 0..30 {
        r.frame();
    }
    r
}
#[test]
fn films_and_sounds_say_how_long_they_are() {
    let mut r = films();
    let mut asked: Vec<String> = r.f.asks().into_iter().filter_map(|a| if let Ask::Film(p) = a { Some(name_of(&p).to_string()) } else { None }).collect();
    asked.sort();
    assert_eq!(asked, ["boat.mp4", "tide.wav"], "once each, and nothing else");
    r.f.hear(Msg::Film(join("E:\\a", "boat.mp4"), Some(Film { secs: 192.0, w: 3840, h: 2160, fps: 24.0 })), r.i.now);
    r.frame();
    assert!(!r.f.asks().iter().any(|a| matches!(a, Ask::Film(_))));
    let e = r.f.t().all[0].clone();
    assert_eq!(r.f.film_of(&e).unwrap().line("mp4"), "MP4 · 3:12 · 4K");
    // Not for a film that would have to be fetched for it.
    assert_eq!(r.f.film_of(&Entry { online: true, path: "E:\\a\\far.mp4".into(), name: "far.mp4".into(), ..e }), None);
    assert!(!r.f.asks().iter().any(|a| matches!(a, Ask::Film(_))));
}
#[test]
fn moving_across_a_film_looks_through_it() {
    let mut r = films();
    r.f.set_view(|v| (v.look, v.icon) = (Look::Icons, 144.0));
    r.i.mouse = (2.0, 2.0);
    for _ in 0..30 {
        r.frame();
    }
    r.f.asks();
    let s = r.f.t().flow.sign(&join("E:\\a", "boat.mp4")).unwrap();
    r.mouse(s.x + s.w * 0.8, s.cy());
    assert!(!r.f.asks().iter().any(|a| matches!(a, Ask::Frames { .. })), "not for a pointer that passes by");
    for _ in 0..10 {
        r.frame();
    }
    let first = r.f.asks().into_iter().find_map(|a| if let Ask::Frames { first, .. } = a { Some(first) } else { None });
    assert_eq!(first, Some(12), "the place under the pointer first");
    r.f.hear(Msg::Frame { path: join("E:\\a", "boat.mp4"), n: 12, picture: Picture::new(1, 1, vec![0; 4]) }, r.i.now);
    r.mouse(s.x + 5.0, s.cy());
    assert!(r.f.skims[0].near(0).is_some());
    // And they go when nobody looks any more.
    r.mouse(2.0, 2.0);
    r.i.now += films::KEPT + 1.0;
    r.frame();
    assert!(r.f.skims.is_empty());
}
#[test]
fn a_preview_plays() {
    let mut r = films();
    let (x, y) = r.row(0);
    r.click(x, y);
    r.key(Key::Space);
    assert!(r.out.film.is_none(), "not while it still grows");
    for _ in 0..30 {
        r.frame();
    }
    let s = r.out.film.clone().unwrap();
    assert!(s.on && !s.muted && s.seen && s.r.w > 100.0 && s.path.ends_with("boat.mp4"));
    let playing = |at: f64, on: bool| crate::films::Playing { path: join("E:\\a", "boat.mp4"), at, len: 60.0, playing: on, ready: true, failed: false, size: (1920, 1080) };
    r.i.film = Some(playing(10.0, true));
    r.i.text = "l".into();
    r.frame();
    assert_eq!(r.out.film.as_ref().unwrap().seek, Some(15.0));
    let shape = r.out.film.as_ref().unwrap().r;
    assert!((shape.w / shape.h - 16.0 / 9.0).abs() < 0.01);
    r.i.text = "k".into();
    r.frame();
    r.frame();
    let s = r.out.film.clone().unwrap();
    assert!(!s.on && s.seek.is_none());
    // At its end it stops by itself, and starts over when it is told to go on.
    r.i.text = "k".into();
    r.frame();
    r.i.film = Some(playing(60.0, false));
    r.frame();
    assert!(!r.f.film_on);
    r.i.text = "k".into();
    r.frame();
    assert_eq!(r.out.film.as_ref().map(|s| (s.on, s.seek)), Some((true, Some(0.0))));
    // On to a sound, which has no picture, and away.
    r.key(Key::Down);
    r.i.film = None;
    r.frame();
    let s = r.out.film.clone().unwrap();
    assert!(s.path.ends_with("tide.wav") && s.r.w == 0.0 && s.on);
    r.key(Key::Space);
    r.frame();
    assert!(r.out.film.is_none());
}

#[test]
fn it_can_be_heard_and_used_without_seeing_it() {
    let mut r = Rig::new();
    r.frame();
    assert!(r.out.said.is_empty(), "nothing is made for nobody");
    r.i.heard = true;
    r.frame();
    let find = |r: &Rig, name: &str| r.out.said.iter().find(|s| s.name.starts_with(name)).cloned().unwrap_or_else(|| panic!("{name}: {:?}", r.out.said));
    let row = find(&r, "b2.txt");
    assert_eq!((row.part.clone(), row.of, row.focus), (Part::Item(false), Some((3, 4)), false));
    assert!(row.name.contains("9 B"), "{}", row.name);
    assert_eq!(find(&r, "Close").part, Part::Button);
    assert!(r.out.said.iter().any(|s| matches!(s.part, Part::Field(_))));
    let mut ids: Vec<u64> = r.out.said.iter().map(|s| s.id).collect();
    let n = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), n, "every thing has a number of its own");
    // Choose it, then open the folder above.
    r.i.poke = Some((row.id, Poke::Focus));
    r.frame();
    r.frame();
    assert_eq!(r.chosen(), ["b2.txt"]);
    assert!(find(&r, "b2.txt").focus);
    r.key(Key::Up);
    r.frame();
    assert!(find(&r, "a.png").focus, "the keyboard is followed");
    let sub = find(&r, "sub");
    r.i.poke = Some((sub.id, Poke::Press));
    r.frame();
    assert_eq!(r.f.t().place.path(), Some("E:\\a\\sub"));
}

fn drive(name: &str, path: &str, volume: &str) -> Drive {
    Drive { name: name.into(), path: path.into(), free: 4 << 30, total: 16 << 30, volume: volume.into(), device: "Maker Stick".into(), ..Default::default() }
}
/// Files with four disks: that of Windows, a stick, one nobody has formatted yet, and one in the network.
fn disks() -> Rig {
    let mut r = Rig::new();
    let drives = vec![
        Drive { needed: Some(Needed::Windows), ..drive("Local Disk (C:)", "C:\\", "v1") },
        drive("Media (E:)", "E:\\", "v2"),
        Drive { blank: true, free: 0, total: 0, ..drive("Local Disk (R:)", "R:\\", "v3") },
        drive("Server (N:)", "N:\\", ""),
    ];
    r.f.hear(Msg::Sides { spots: vec![], drives, recent: vec![], user: String::new() }, r.i.now);
    r.i.heard = true;
    r.frame();
    r
}
impl Rig {
    fn said(&self, name: &str) -> Option<crate::ui::Said> {
        // What was drawn last is on top.
        self.out.said.iter().rev().find(|s| s.name.starts_with(name)).cloned()
    }
    fn press(&mut self, name: &str) {
        let s = self.said(name).unwrap_or_else(|| panic!("{name}: {:?}", self.out.said));
        self.i.poke = Some((s.id, Poke::Press));
        self.frame();
        self.frame();
    }
    fn right(&mut self, name: &str) {
        let s = self.said(name).unwrap_or_else(|| panic!("{name}: {:?}", self.out.said));
        self.i.mouse = (s.r.cx(), s.r.cy());
        self.i.release[1] = true;
        self.frame();
        self.frame();
    }
    fn formats(&mut self) -> Option<(String, String)> {
        self.f.asks().into_iter().find_map(|a| if let Ask::Format { path, volume } = a { Some((path, volume)) } else { None })
    }
}
#[test]
fn this_pc_is_one_click_away_and_has_a_name() {
    let mut r = disks();
    r.press("This PC");
    assert_eq!(r.f.t().place, Place::Pc);
    for name in ["this pc", "shell:MyComputerFolder", "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}"] {
        r.f.go(Place::Home, r.i.now);
        r.ctrl(Key::Char('L'));
        r.frame();
        r.i.text = name.into();
        r.frame();
        r.key(Key::Enter);
        assert_eq!(r.f.t().place, Place::Pc, "{name}");
    }
}
#[test]
fn a_disk_is_formatted_only_after_a_look_at_it() {
    let mut r = disks();
    r.press("This PC");
    r.right("Media (E:)");
    r.f.asks();
    r.press("Format…");
    assert_eq!(r.f.asks(), [Ask::Users("E:\\".into())], "nothing else has happened yet");
    assert!(r.said("Open the format window").is_none(), "not before it is known who uses the disk");
    r.f.hear(Msg::Users("E:\\".into(), Users { pages: false, programs: vec!["Steam".into()] }), r.i.now);
    r.frame();
    assert!(r.said("Open the format window").is_none(), "nor for the second half of a double click");
    r.i.now += 1.0;
    r.frame();
    r.key(Key::Enter);
    assert_eq!(r.formats(), None, "no key says yes");
    r.press("Cancel");
    assert!(r.f.format_modal.is_none() && r.formats().is_none());

    r.right("Media (E:)");
    r.press("Format…");
    r.f.hear(Msg::Users("E:\\".into(), Users::default()), r.i.now);
    r.i.now += 1.0;
    r.frame();
    r.press("Open the format window");
    assert_eq!(r.formats(), Some(("E:\\".into(), "v2".into())));
    assert!(r.f.format_modal.is_none());
}
#[test]
fn what_has_to_stay_cannot_be_formatted() {
    let mut r = disks();
    r.press("This PC");
    // Not in the network.
    r.right("Server (N:)");
    assert!(r.said("Properties").is_some() && r.said("Format…").is_none());
    r.key(Key::Escape);
    r.frame();
    // Not where Windows is, nor where its page file is.
    for (name, path, users, more) in [("Local Disk (C:)", "C:\\", Users::default(), false), ("Media (E:)", "E:\\", Users { pages: true, programs: vec![] }, true)] {
        r.right(name);
        r.press("Format…");
        r.f.hear(Msg::Users(path.into(), users), r.i.now);
        r.i.now += 1.0;
        r.frame();
        assert!(r.said("Open the format window").is_none(), "{name}");
        assert_eq!(r.said("Open the page file settings").is_some(), more, "{name}");
        r.press("Close");
        assert_eq!(r.formats(), None);
        assert!(r.f.format_modal.is_none());
    }
    // One that nobody can read yet says so, and a click offers it at once.
    r.press("Local Disk (R:)");
    assert!(r.f.format_modal.as_ref().is_some_and(|m| m.drive.blank));
}
#[test]
fn a_window_that_chooses_files_formats_nothing() {
    let mut r = disks();
    r.f.wish = Some(Wish::default());
    r.press("This PC");
    r.right("Media (E:)");
    assert!(r.said("Open in a new tab").is_some() && r.said("Format…").is_none());
    r.key(Key::Escape);
    r.frame();
    r.press("Local Disk (R:)");
    assert!(r.f.format_modal.is_none());
}
#[test]
fn nothing_stays_open_on_a_disk_that_is_formatted() {
    let mut r = disks();
    r.f.add_tab(Place::Folder("C:\\x".into()), 1.0);
    r.f.add_tab(Place::archive("E:\\a\\b.zip", ""), 1.0);
    r.f.open_right_pane(Place::Folder("E:\\a\\sub".into()));
    r.f.asks();
    r.f.leave("E:\\", r.i.now);
    assert_eq!(r.f.tabs.iter().map(|t| t.place.clone()).collect::<Vec<_>>(), [Place::Pc, Place::Folder("C:\\x".into()), Place::Pc]);
    assert_eq!(r.f.right.as_ref().map(|t| t.place.clone()), Some(Place::Pc));
    assert!(r.f.asks().contains(&Ask::Watch(None)));
    r.frame();
}
