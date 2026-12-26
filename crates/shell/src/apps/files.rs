//! The file manager as a window: it passes the questions of `smooth_apps::files` on to whoever can answer them.
use super::window::{self, App, Errand, Kind};
use super::{disk, hand, ops, Link};
use smooth_apps::files::{Ask, Files, Msg, Op, Pic, Place};
use smooth_apps::ui::{Input, Out};
use smooth_apps::{Canvas, Palette, Picture};
use smooth_platform::util;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Condvar, Mutex};
use windows::core::w;
use windows::Win32::System::Com::*;

pub const ID: &str = "Smooth.Files";
const KEPT: &str = "files.json";

/// Pictures that are wanted. The last one asked for is the first to be made: it is what is looked at now.
#[derive(Default)]
struct Wanted {
    list: Mutex<Vec<Pic>>,
    bell: Condvar,
}
struct FilesApp {
    f: Files,
    link: Link<Msg>,
    news: Receiver<Msg>,
    watch: Option<disk::Watch>,
    watched: Option<String>,
    /// The search that is under way; any other one is over.
    search: Arc<AtomicU64>,
    wanted: Arc<Wanted>,
}

/// On a thread for things that show windows of their own.
fn apart(name: &str, f: impl FnOnce() + Send + 'static) {
    let r = std::thread::Builder::new().name(name.into()).spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        f();
        CoUninitialize();
    });
    if let Err(e) = r {
        eprintln!("cannot start a thread: {e}");
    }
}

fn painters(wanted: &Arc<Wanted>, link: &Link<Msg>) {
    for _ in 0..4 {
        let (wanted, link) = (wanted.clone(), link.clone());
        apart("pictures", move || loop {
            let p = {
                let mut l = wanted.list.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    match l.pop() {
                        Some(p) => break p,
                        None => l = wanted.bell.wait(l).unwrap_or_else(|e| e.into_inner()),
                    }
                }
            };
            let made = disk::picture(&p.of, p.px).filter(|x| x.w > 0 && x.h > 0).map(|x| Picture::new(x.w, x.h, x.bgra));
            link.send(Msg::Picture(p, made));
        });
    }
}

impl FilesApp {
    fn op(link: &Link<Msg>, op: Op) {
        let (link, busy) = (link.clone(), ops::Busy::new());
        apart("files", move || {
            let m = ops::run(link.win, op);
            drop(busy);
            link.send(m);
        });
    }
    fn answer(&mut self, a: Ask) -> Option<Errand> {
        let link = self.link.clone();
        match a {
            Ask::List { tab, gen, place } => util::thread("list", move || link.send(Msg::Listed { tab, gen, result: disk::list(&place) })),
            Ask::Search { tab, gen, root, query } => {
                let mine = tab << 32 | gen & 0xFFFF_FFFF;
                self.search.store(mine, Relaxed);
                let now = self.search.clone();
                util::thread("search", move || {
                    disk::search(&root, &query, || now.load(Relaxed) == mine, |found| link.send(Msg::Found { tab, gen, found, done: false }));
                    link.send(Msg::Found { tab, gen, found: vec![], done: true });
                });
            }
            Ask::Picture(p) => {
                self.wanted.list.lock().unwrap_or_else(|e| e.into_inner()).push(p);
                self.wanted.bell.notify_one();
            }
            Ask::Forget => {
                // And whoever was still searching can stop.
                self.search.store(0, Relaxed);
                self.wanted.list.lock().unwrap_or_else(|e| e.into_inner()).clear();
            }
            Ask::Sides => util::thread("drives", move || {
                let user = util::user_name();
                let user = user.split_whitespace().next().unwrap_or_default().to_string();
                let (spots, drives) = (disk::spots(), disk::drives());
                link.send(Msg::Sides { spots: spots.clone(), drives: drives.clone(), recent: vec![], user: user.clone() });
                link.send(Msg::Sides { spots, drives, recent: disk::recent(), user });
            }),
            Ask::Watch(dir) => {
                if dir != self.watched {
                    self.watch = dir.as_ref().and_then(|d| {
                        let own = d.clone();
                        disk::Watch::new(d, move || link.send(Msg::Changed(own.clone())))
                    });
                    self.watched = dir;
                }
            }
            Ask::Op(op) => Self::op(&link, op),
            Ask::Open(v) => apart("open", move || {
                if let Some(e) = hand::open(link.win, &v) {
                    link.send(Msg::Done { made: vec![], undo: None, error: Some(e) });
                }
            }),
            Ask::Clip { paths, cut } => {
                return Some(Box::new(move |_| {
                    hand::copy(&paths, cut);
                }))
            }
            Ask::Paste { into } => {
                return Some(Box::new(move |h| {
                    if let Some(op) = hand::paste(h, &into) {
                        Self::op(&link, op);
                    }
                }))
            }
            Ask::Say(s) => {
                return Some(Box::new(move |h| {
                    smooth_platform::clipboard::write(h, &smooth_platform::clipboard::Clip::Text(s));
                }))
            }
            Ask::Properties(v) => return Some(Box::new(move |h| hand::properties(h, &v))),
            Ask::Terminal { dir, admin } => util::thread("terminal", move || terminal(&dir, admin)),
            Ask::Window(p) => {
                super::open_files(&match p {
                    Place::Folder(p) => p,
                    Place::Home => "home".into(),
                    Place::Pc => "pc".into(),
                    Place::Bin => "bin".into(),
                });
            }
            Ask::Foreign(p) => util::thread("explorer", move || {
                util::run("explorer.exe", &format!("\"{p}\""), false);
            }),
            Ask::More { paths, dir, .. } => return Some(Box::new(move |h| hand::more(h, &paths, &dir))),
            Ask::Drag(v) => return Some(Box::new(move |h| hand::drag(h, &v))),
            Ask::EmptyBin => {
                return Some(Box::new(move |h| {
                    hand::empty_bin(h);
                    link.send(Msg::Done { made: vec![], undo: None, error: None });
                }))
            }
            Ask::Glance(p) => util::thread("glance", move || {
                let t = disk::glance(&p);
                link.send(Msg::Glance(p, t));
            }),
            Ask::Save(s) => {
                let _ = std::fs::write(crate::app::file(KEPT), s);
            }
        }
        None
    }
}

fn terminal(dir: &str, admin: bool) {
    // A backslash before the closing quote would swallow it.
    let dir = if dir.ends_with('\\') { format!("{dir}.") } else { dir.to_string() };
    let wt = std::env::var_os("LOCALAPPDATA").is_some_and(|d| std::path::Path::new(&d).join("Microsoft\\WindowsApps\\wt.exe").symlink_metadata().is_ok());
    if !(wt && util::run("wt.exe", &format!("-d \"{dir}\""), admin)) {
        util::run("powershell.exe", &format!("-NoExit -Command \"Set-Location -LiteralPath '{}'\"", dir.replace('\'', "''")), admin);
    }
}

impl App for FilesApp {
    fn title(&self) -> String {
        self.f.title()
    }
    fn frame(&mut self, c: &mut dyn Canvas, i: &Input, p: &Palette, size: (f32, f32), scale: f32) -> Out {
        self.f.frame(c, i, p, size, scale, util::local_now())
    }
    fn hear(&mut self, now: f64) -> bool {
        let mut any = false;
        while let Ok(m) = self.news.try_recv() {
            self.f.hear(m, now);
            any = true;
        }
        any
    }
    fn errands(&mut self, _: isize, _: f64) -> Vec<Errand> {
        let mut out: Vec<Errand> = vec![];
        for a in self.f.asks() {
            out.extend(self.answer(a));
        }
        if window::clipboard_changed() {
            let link = self.link.clone();
            out.push(Box::new(move |_| {
                let (v, cut) = hand::clip();
                link.send(Msg::Clip { files: !v.is_empty(), cut: if cut { v } else { vec![] } });
            }));
        }
        out
    }
    fn dragged(&mut self, at: Option<(f32, f32)>, size: (f32, f32)) -> Option<String> {
        let to = at.and_then(|(x, y)| self.f.target(x, y, size));
        self.f.drop_over(to.clone());
        to
    }
}

/// `what`: a folder, or `home`, `pc`, `bin`. `choose`: something to be selected in it.
pub fn run(what: &str, choose: Option<String>) -> windows::core::Result<()> {
    let place = match what {
        "" | "home" => Place::Home,
        "pc" => Place::Pc,
        "bin" => Place::Bin,
        p => {
            // Windows hands folders over in several ways.
            let p = p.trim().trim_matches('"');
            let p = if p.len() == 2 && p.ends_with(':') { format!("{p}\\") } else { p.replace('/', "\\") };
            Place::Folder(if p.len() > 3 { p.trim_end_matches('\\').into() } else { p })
        }
    };
    let kind = Kind { class: w!("SmoothFiles"), app_id: ID, icon: 2, name: "Files", size: (1180.0, 760.0), least: (460.0, 320.0) };
    window::run(kind, move |win| {
        let (link, news) = Link::new(win);
        let wanted = Arc::<Wanted>::default();
        painters(&wanted, &link);
        let kept = std::fs::read_to_string(crate::app::file(KEPT)).unwrap_or_default();
        let post = link.clone();
        hand::accept(win, Box::new(move |op| FilesApp::op(&post, op)));
        Box::new(FilesApp { f: Files::new(&kept, place, choose), link, news, watch: None, watched: None, search: Default::default(), wanted })
    })
}
