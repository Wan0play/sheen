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
    assert_eq!(r.f.asks(), [Ask::Op(Op::Rename { path: "E:\\a\\a.png".into(), name: "shot.png".into() })]);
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
    assert!(r.f.asks().contains(&Ask::Op(Op::Rename { path: "E:\\a\\a.png".into(), name: "q.png".into() })));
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
    assert_eq!(
        r.f.asks(),
        [
            Ask::Clip { paths: p.clone(), cut: false },
            Ask::Clip { paths: p.clone(), cut: true },
            Ask::Paste { into: "E:\\a".into() },
            Ask::Op(Op::Delete { paths: p.clone(), forever: false }),
            Ask::Op(Op::Delete { paths: p, forever: true }),
        ]
    );
    let back = Op::Back { pairs: vec![("bin".into(), "E:\\a\\a.png".into())] };
    r.f.hear(Msg::Done { made: vec![], undo: Some(back.clone()), error: None }, r.i.now);
    r.f.asks();
    r.ctrl(Key::Char('Z'));
    assert_eq!(r.f.asks(), [Ask::Op(back)]);
    r.ctrl(Key::Char('Z'));
    assert!(r.f.asks().is_empty());
}
#[test]
fn a_new_folder_wants_a_name_at_once() {
    let mut r = Rig::new();
    r.i.shift = true;
    r.ctrl(Key::Char('N'));
    r.i.shift = false;
    assert!(r.f.asks().contains(&Ask::Op(Op::NewFolder { into: "E:\\a".into() })));
    r.f.hear(Msg::Done { made: vec!["E:\\a\\New folder".into()], undo: None, error: None }, r.i.now);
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
    r.f.hear(Msg::Wish(Wish { many, kinds: kinds.iter().map(|k| k.to_string()).collect(), kind: 0 }), 1.0);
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
    r.f.hear(Msg::Done { made: vec!["E:\\a\\copy.txt".into()], undo: Some(del.clone()), error: None }, r.i.now);
    r.f.asks();
    r.ctrl(Key::Char('Z'));
    assert_eq!(r.f.asks(), [Ask::Op(del)]);
    // The undo's own Delete returns an Op::Back, which must not be pushed back onto undo.
    let back = Op::Back { pairs: vec![("bin".into(), "E:\\a\\copy.txt".into())] };
    r.f.hear(Msg::Done { made: vec![], undo: Some(back), error: None }, r.i.now);
    r.f.asks();
    r.ctrl(Key::Char('Z'));
    assert!(r.f.asks().is_empty());

    // Cut-paste emits Ask::ClearClip only when made is non-empty.
    r.f.hear(Msg::Clip { files: true, cut: vec!["E:\\b\\x.txt".into()] }, r.i.now);
    r.ctrl(Key::Char('V'));
    assert!(r.f.asks().contains(&Ask::Paste { into: "E:\\a".into() }));
    r.f.hear(Msg::Done { made: vec![], undo: None, error: Some("cancelled".into()) }, r.i.now);
    assert!(!r.f.asks().contains(&Ask::ClearClip));

    r.ctrl(Key::Char('V'));
    r.f.asks();
    r.f.hear(Msg::Done { made: vec!["E:\\a\\x.txt".into()], undo: Some(Op::Back { pairs: vec![("E:\\a\\x.txt".into(), "E:\\b\\x.txt".into())] }), error: None }, r.i.now);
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
