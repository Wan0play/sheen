//! The file manager as a window: it passes the questions of `sheen_apps::files` on to whoever can answer them.
use super::window::{self, App, Errand, Kind};
use super::{disk, hand, ops, procs, Link};
use sheen_apps::files::{Answer, Ask, Files, Kept, LockerInfo, Msg, Op, OpId, Pic, Place, Session, Wish, WishKind};
use sheen_apps::films::{self, Film};
use sheen_apps::ui::{Input, Out};
use sheen_apps::{pack, preview, raw, space, tags};
use sheen_apps::{Canvas, Palette, Picture};
use sheen_core::i18n::tr;
use sheen_platform::{asking, film, locker, pdf, util, wins};
use std::collections::HashMap;
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Condvar, Mutex};
use std::time::UNIX_EPOCH;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Documents, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, SendMessageW, WM_COPYDATA};

pub const ID: &str = "Sheen.Files";
const KEPT: &str = "files.json";
const TABS: &str = "tabs.json";
type OpMap = Arc<Mutex<HashMap<OpId, Arc<ops::OpControl>>>>;
static NEXT_OP_ID: AtomicU64 = AtomicU64::new(1);

fn next_op_id() -> OpId {
    OpId(0x8000_0000_0000_0000 | NEXT_OP_ID.fetch_add(1, Relaxed))
}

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
    has_sides: bool,
    /// The search that is under way; any other one is over.
    search: Arc<AtomicU64>,
    pdf_seq: Arc<AtomicU64>,
    dup_seq: Arc<AtomicU64>,
    last_folder: Option<String>,
    wanted: Arc<Wanted>,
    films: Arc<Films>,
    /// The film whose pictures are wanted; any other one is over.
    frames: Arc<AtomicU64>,
    ops: OpMap,
}
/// What was chosen for another program. It gets it once the window is closed.
static ANSWER: Mutex<Option<Answer>> = Mutex::new(None);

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

/// Films and sounds that are to be looked into.
#[derive(Default)]
struct Films {
    list: Mutex<Vec<String>>,
    busy: Mutex<bool>,
}
/// The longer side of the pictures out of a film.
const SKIM: u32 = 384;
/// Goes through the list, the last one asked for first, and ends with it.
fn look_into(films: &Arc<Films>, link: &Link<Msg>) {
    let (films, link) = (films.clone(), link.clone());
    apart("films", move || loop {
        let p = {
            let mut l = films.list.lock().unwrap_or_else(|e| e.into_inner());
            match l.pop() {
                Some(p) => p,
                None => {
                    *films.busy.lock().unwrap_or_else(|e| e.into_inner()) = false;
                    return;
                }
            }
        };
        let known = if disk::streams(&p) { None } else { film::info(&p).map(|i| Film { secs: i.secs, w: i.w, h: i.h, fps: i.fps }) };
        link.send(Msg::Film(p, known));
    });
}

impl FilesApp {
    fn op(link: &Link<Msg>, ops: &OpMap, id: OpId, op: Op) {
        let ctrl = ops::OpControl::new();
        ops.lock().unwrap_or_else(|e| e.into_inner()).insert(id, ctrl.clone());
        let (link, ops, busy) = (link.clone(), ops.clone(), ops::Busy::new());
        apart("files", move || {
            let m = ops::run_with(link.win, id, op, Some(link.clone()), Some(ctrl));
            ops.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
            drop(busy);
            link.send(m);
        });
    }
    fn answer(&mut self, a: Ask) -> Option<Errand> {
        let link = self.link.clone();
        match a {
            Ask::List { tab, gen, place } => {
                if let Place::Folder(ref d) = place {
                    self.last_folder = Some(d.clone());
                }
                if let Place::Smart(q) = place {
                    let scope = self.last_folder.clone();
                    let tagged = match &q {
                        tags::SmartQuery::Tagged(id) => self.f.kept.tags.paths_with_tag(id),
                        _ => vec![],
                    };
                    util::thread("smart-list", move || {
                        let entries = disk::list_smart(&q, scope.as_deref(), &tagged);
                        link.send(Msg::Listed { tab, gen, result: Ok(entries) });
                    });
                } else {
                    util::thread("list", move || link.send(Msg::Listed { tab, gen, result: disk::list(&place) }));
                }
            }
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
                self.frames.fetch_add(1, Relaxed);
                self.films.list.lock().unwrap_or_else(|e| e.into_inner()).clear();
                self.wanted.list.lock().unwrap_or_else(|e| e.into_inner()).clear();
            }
            Ask::Sides => {
                let first = !self.has_sides;
                self.has_sides = true;
                util::thread("drives", move || {
                    let user = util::user_name();
                    let user = user.split_whitespace().next().unwrap_or_default().to_string();
                    let (spots, drives) = (disk::spots(), disk::drives());
                    if first {
                        link.send(Msg::Sides { spots: spots.clone(), drives: drives.clone(), recent: vec![], user: user.clone() });
                    }
                    link.send(Msg::Sides { spots, drives, recent: disk::recent(), user });
                });
            }
            Ask::Watch(dir) => {
                if dir != self.watched {
                    self.watch = dir.as_ref().and_then(|d| {
                        let own = d.clone();
                        disk::Watch::new(d, move || link.send(Msg::Changed(own.clone())))
                    });
                    self.watched = if self.watch.is_some() { dir } else { None };
                }
            }
            Ask::Op(id, op) => Self::op(&link, &self.ops, id, op),
            Ask::CancelOp(id) => {
                if let Some(ctrl) = self.ops.lock().unwrap_or_else(|e| e.into_inner()).get(&id).cloned() {
                    ctrl.cancel();
                }
            }
            Ask::ResolveConflict { id, choice, apply_all } => {
                if let Some(ctrl) = self.ops.lock().unwrap_or_else(|e| e.into_inner()).get(&id).cloned() {
                    ctrl.resolve_conflict(choice, apply_all);
                }
            }
            Ask::Open(v) => apart("open", move || {
                let mut resolved = Vec::with_capacity(v.len());
                for p in v {
                    if let Some((archive, inner)) = pack::parse_entry_path(&p) {
                        if !pack::is_zip_ext(archive) {
                            match disk::extract_archive_entry(archive, inner) {
                                Ok(extracted) => {
                                    resolved.push(extracted.to_string_lossy().into_owned());
                                    continue;
                                }
                                Err(e) => {
                                    link.send(Msg::Done { id: next_op_id(), made: vec![], undo: None, error: Some(e) });
                                    return;
                                }
                            }
                        }
                    }
                    resolved.push(p);
                }
                if let Some(e) = hand::open(link.win, &resolved) {
                    link.send(Msg::Done { id: next_op_id(), made: vec![], undo: None, error: Some(e) });
                }
            }),
            Ask::Clip { paths, cut } => {
                return Some(Box::new(move |_| {
                    hand::copy(&paths, cut);
                }))
            }
            Ask::Paste { into } => {
                let ops = self.ops.clone();
                return Some(Box::new(move |h| {
                    if let Some(op) = hand::paste(h, &into) {
                        Self::op(&link, &ops, next_op_id(), op);
                    }
                }));
            }
            Ask::Say(s) => {
                return Some(Box::new(move |h| {
                    sheen_platform::clipboard::write(h, &sheen_platform::clipboard::Clip::Text(s));
                }))
            }
            Ask::Properties(v) => return Some(Box::new(move |h| hand::properties(h, &v))),
            Ask::Terminal { dir, admin } => util::thread("terminal", move || terminal(&dir, admin)),
            Ask::Window(p) => {
                super::open_files(&match p {
                    Place::Folder(p) => p,
                    Place::Archive { archive, inner } => sheen_apps::pack::entry_path(&archive, &inner),
                    Place::Home | Place::Smart(_) => "home".into(),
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
                    link.send(Msg::Done { id: next_op_id(), made: vec![], undo: None, error: None });
                }))
            }
            Ask::Glance(p) => util::thread("glance", move || {
                let t = disk::glance(&p);
                link.send(Msg::Glance(p, t));
            }),
            Ask::Diff(left, right) => util::thread("diff", move || {
                let lines = match (disk::read_text_for_diff(&left), disk::read_text_for_diff(&right)) {
                    (Some(a), Some(b)) => preview::diff_texts(&a, &b, 2000),
                    _ => vec![preview::DiffLine { kind: preview::DiffKind::Removed, left_no: None, right_no: None, text: tr("Cannot diff binary or unreadable files").into() }],
                };
                link.send(Msg::Diff(lines));
            }),
            Ask::PdfPage { path, page } => {
                let mine = self.pdf_seq.fetch_add(1, Relaxed) + 1;
                let seq = self.pdf_seq.clone();
                util::thread("pdf-page", move || {
                    if seq.load(Relaxed) != mine {
                        return;
                    }
                    let disk_path = if let Some((archive, inner)) = pack::parse_entry_path(&path) {
                        match disk::extract_archive_entry(archive, inner) {
                            Ok(p) => p.to_string_lossy().into_owned(),
                            Err(_) => {
                                link.send(Msg::PdfPage { path, page, total: 0, picture: None });
                                return;
                            }
                        }
                    } else {
                        raw::display_path(&path)
                    };
                    let total = pdf::page_count(&disk_path).unwrap_or(0);
                    if seq.load(Relaxed) != mine {
                        return;
                    }
                    let picture =
                        if total > 0 && page < total { pdf::render_page(&disk_path, page, 1200).ok().filter(|px| px.w > 0 && px.h > 0).map(|px| Picture::new(px.w, px.h, px.bgra)) } else { None };
                    if seq.load(Relaxed) == mine {
                        link.send(Msg::PdfPage { path, page, total, picture });
                    }
                });
            }
            Ask::GitInfo(dir) => util::thread("git-info", move || {
                let clean = raw::display_path(&dir);
                let info = tags::inspect_git_dir(Path::new(&clean));
                link.send(Msg::GitInfo(dir, info));
            }),
            Ask::FindDuplicates(dir) => {
                let mine = self.dup_seq.fetch_add(1, Relaxed) + 1;
                let seq = self.dup_seq.clone();
                util::thread("find-dups", move || {
                    let clean = raw::long_path(&dir);
                    if disk::streams(&dir) {
                        let e = tr("Google Drive keeps these files online, and comparing them would download them all").to_string();
                        link.send(Msg::Done { id: next_op_id(), made: vec![], undo: None, error: Some(e) });
                        return link.send(Msg::Duplicates { dir, groups: vec![], online: 0 });
                    }
                    let online = std::cell::Cell::new(0);
                    let away = |m: &std::fs::Metadata| {
                        let away = raw::online(m.file_attributes());
                        online.set(online.get() + away as u64);
                        away
                    };
                    match space::find_duplicates_with(Path::new(&clean), |_, _, _| {}, || seq.load(Relaxed) != mine, away) {
                        Ok(mut groups) => {
                            // Keep newest file first (index 0) so the modal leaves the newest copy unchecked by default.
                            for g in &mut groups {
                                g.paths.sort_by(|a, b| {
                                    let mtime = |p: &str| {
                                        std::fs::metadata(raw::long_path(p)).ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0u64, |d| d.as_secs())
                                    };
                                    mtime(b).cmp(&mtime(a)).then_with(|| a.cmp(b))
                                });
                            }
                            if seq.load(Relaxed) == mine {
                                link.send(Msg::Duplicates { dir, groups, online: online.get() });
                            }
                        }
                        Err(e) if e == "Cancelled" => {}
                        Err(e) => {
                            if seq.load(Relaxed) == mine {
                                link.send(Msg::Done { id: next_op_id(), made: vec![], undo: None, error: Some(e) });
                                link.send(Msg::Duplicates { dir, groups: vec![], online: 0 });
                            }
                        }
                    }
                });
            }
            Ask::Checksums(p) => util::thread("checksums", move || match disk::checksums(&p) {
                Ok((sha256, sha512)) => link.send(Msg::Checksums { path: p, sha256, sha512 }),
                Err(e) => link.send(Msg::Done { id: next_op_id(), made: vec![], undo: None, error: Some(e) }),
            }),
            Ask::FolderSizes(p) => util::thread("folder-sizes", move || {
                let sizes = disk::folder_sizes(&p);
                link.send(Msg::FolderSizes { path: p, sizes });
            }),
            Ask::Lockers(p) => util::thread("lockers", move || {
                let list = match locker::who_locks(&p) {
                    Ok(v) => v.into_iter().map(|l| LockerInfo { vital: procs::is_vital(l.pid), pid: l.pid, name: l.name, exe: l.exe, kind: l.app_type }).collect(),
                    Err(e) => {
                        link.send(Msg::Done { id: next_op_id(), made: vec![], undo: None, error: Some(e) });
                        vec![]
                    }
                };
                link.send(Msg::Lockers(p, list));
            }),
            Ask::OpenTasksLock(p) => util::thread("open-tasks-lock", move || {
                if let Ok(h) = unsafe { FindWindowW(w!("SheenTasks"), None) } {
                    let bytes = p.as_bytes();
                    let cds = COPYDATASTRUCT { dwData: super::tasks::LOCK_COPYDATA, cbData: bytes.len() as u32, lpData: bytes.as_ptr() as _ };
                    unsafe {
                        let _ = SendMessageW(h, WM_COPYDATA, Some(WPARAM(0)), Some(LPARAM((&raw const cds) as isize)));
                    }
                    wins::activate(util::id(h));
                } else if let Ok(me) = std::env::current_exe() {
                    let escaped = p.replace('"', "\\\"");
                    let _ = util::run(&me.to_string_lossy(), &format!("--tasks --locks \"{escaped}\""), false);
                }
            }),
            Ask::EndLocker(pid) => {
                if procs::is_vital(pid) {
                    link.send(Msg::Done { id: next_op_id(), made: vec![], undo: None, error: Some(tr("Cannot end a vital system process").into()) });
                } else {
                    util::thread("end-locker", move || {
                        if let Err(e) = procs::end(pid) {
                            link.send(Msg::Done { id: next_op_id(), made: vec![], undo: None, error: Some(e.message()) });
                        }
                    });
                }
            }
            Ask::Answer(a) => *ANSWER.lock().unwrap_or_else(|e| e.into_inner()) = Some(a),
            Ask::Save(s) => {
                let _ = std::fs::write(crate::app::file(KEPT), s);
            }
            Ask::Fetch(p) => util::thread("fetch", move || {
                let r = disk::fetch(&p);
                link.send(Msg::Fetched(p, r));
            }),
            Ask::Film(p) => {
                // One after the other: a folder can hold hundreds, and each is a look into a file.
                let mut l = self.films.list.lock().unwrap_or_else(|e| e.into_inner());
                l.push(p);
                if !std::mem::replace(&mut *self.films.busy.lock().unwrap_or_else(|e| e.into_inner()), true) {
                    drop(l);
                    look_into(&self.films, &self.link);
                }
            }
            Ask::Frames { path, first } => {
                let mine = self.frames.fetch_add(1, Relaxed) + 1;
                let now = self.frames.clone();
                apart("skim", move || {
                    if disk::streams(&path) {
                        return;
                    }
                    let give = |n, p: sheen_platform::image::Pixels| link.send(Msg::Frame { path: path.clone(), n, picture: Picture::new(p.w, p.h, p.bgra) });
                    film::frames(&path, films::PICTURES, first, SKIM, || now.load(Relaxed) == mine, give);
                });
            }
            Ask::Tabs(s) => {
                let _ = sheen_core::store::write_atomic(&crate::app::file(TABS), s.as_bytes());
            }
            Ask::ClearClip => return Some(Box::new(|_| hand::clear_clip())),
            Ask::Users(p) => util::thread("users", move || {
                let u = disk::users(&p);
                link.send(Msg::Users(p, u));
            }),
            Ask::PageFile => util::thread("page-file", || {
                util::run("SystemPropertiesPerformance.exe", "", false);
            }),
            Ask::Format { path, volume } => {
                // A window that closes meanwhile must not take the disk down halfway.
                let busy = ops::Busy::new();
                apart("format", move || {
                    let error = disk::format(link.win, &path, &volume).err();
                    drop(busy);
                    link.send(Msg::Done { id: next_op_id(), made: vec![], undo: None, error });
                });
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
        if window::disks_changed() {
            self.answer(Ask::Sides);
        }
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
    fn disk(&mut self, letter: char, leave: bool, now: f64) {
        disk::keep_index(!leave);
        if leave {
            let root = format!("{letter}:\\");
            self.f.leave(&root, now);
            // A minimised window does not answer its own questions until it is back.
            if self.watched.as_ref().is_some_and(|w| w.to_lowercase().starts_with(&root.to_lowercase())) {
                (self.watch, self.watched) = (None, None);
            }
        }
    }
}

/// `what`: a folder, a `.zip` archive (or inner path), or `home`, `pc`, `bin`. `choose`: something to be selected in it.
pub fn run(what: &str, mut choose: Option<String>) -> windows::core::Result<()> {
    let place = match what {
        "" | "home" => Place::Home,
        "pc" => Place::Pc,
        "bin" => Place::Bin,
        p => {
            // Windows hands folders over in several ways.
            let p = raw::display_path(p.trim().trim_matches('"'));
            if let Some((archive, inner)) = sheen_apps::pack::split_archive_path(&p) {
                Place::archive(archive, inner)
            } else {
                let p = if p.len() == 2 && p.ends_with(':') { format!("{p}\\") } else { p };
                Place::Folder(if p.len() > 3 { p.trim_end_matches('\\').into() } else { p })
            }
        }
    };
    if place.is_archive() {
        if let Some(c) = choose.take() {
            if let Some((a, inner)) = sheen_apps::pack::split_archive_path(&c) {
                if !inner.is_empty() {
                    choose = Some(sheen_apps::pack::entry_path(&a, &inner));
                }
            } else {
                choose = Some(c);
            }
        }
    }
    let kind = Kind { class: w!("SheenFiles"), app_id: ID, icon: 2, name: "Files", size: (1180.0, 760.0), least: (460.0, 320.0), over: None };
    // The first window goes on where the last one stopped, unless it was opened for a certain folder.
    let alone = unsafe { FindWindowW(kind.class, PCWSTR::null()) }.is_err();
    let session = match (alone, what) {
        (false, _) => Session::No,
        (true, "" | "home") if choose.is_none() => Session::Yes,
        _ => Session::Several,
    };
    let tabs = std::fs::read_to_string(crate::app::file(TABS)).unwrap_or_default();
    window::run(kind, move |win| app(win, |kept| Files::new(kept, place, choose).resume(&tabs, session, 0.0), |_| {}))
}
/// `ready` hears of the link once there is one.
fn app(win: isize, make: impl FnOnce(&str) -> Files, ready: impl FnOnce(&Link<Msg>)) -> Box<dyn App> {
    let (link, news) = Link::new(win);
    let wanted = Arc::<Wanted>::default();
    painters(&wanted, &link);
    let kept = std::fs::read_to_string(crate::app::file(KEPT)).unwrap_or_default();
    let ops = OpMap::default();
    let post = link.clone();
    let post_ops = ops.clone();
    hand::accept(win, Box::new(move |op| FilesApp::op(&post, &post_ops, next_op_id(), op)));
    ready(&link);
    Box::new(FilesApp {
        f: make(&kept),
        link,
        news,
        watch: None,
        watched: None,
        has_sides: false,
        search: Default::default(),
        pdf_seq: Default::default(),
        dup_seq: Default::default(),
        films: Default::default(),
        frames: Default::default(),
        last_folder: None,
        wanted,
        ops,
    })
}

fn normalize_folder(p: &str) -> String {
    let p = raw::display_path(p);
    let p = if p.len() == 2 && p.ends_with(':') { format!("{p}\\") } else { p };
    if p.len() > 3 {
        p.trim_end_matches('\\').into()
    } else {
        p
    }
}

fn known_folder_dir(folder_id: &windows::core::GUID) -> Option<std::path::PathBuf> {
    unsafe {
        let raw_pw = SHGetKnownFolderPath(folder_id, KF_FLAG_DEFAULT, None).ok()?;
        let path = util::take(raw_pw);
        (!path.is_empty()).then(|| std::path::PathBuf::from(path)).filter(|p| p.is_dir())
    }
}

fn default_save_dir() -> Option<String> {
    let candidate = sheen_platform::live_ops::downloads_dir()
        .or_else(|| known_folder_dir(&FOLDERID_Documents))
        .or_else(|| known_folder_dir(&FOLDERID_Desktop))
        .or_else(|| std::env::var_os("USERPROFILE").map(std::path::PathBuf::from).filter(|p| p.is_dir()));
    candidate.map(|p| normalize_folder(&p.to_string_lossy()))
}

/// Choose files for the program that opened this dialog of Windows. The dialog is there all the time, but cannot be seen.
pub fn ask(dialog: isize) -> windows::core::Result<()> {
    if !asking::there(dialog) {
        return Ok(());
    }
    let owner = asking::owner(dialog);
    // Upfront `Wish` resolution before/as the picker opens so mode (Open / Save / Folder),
    // suggested filename, initial folder, and filters are active from frame 0.
    let Some(asked) = asking::read(dialog) else {
        if asking::there(dialog) {
            asking::give_back(dialog);
        }
        return Ok(());
    };
    let mode = match asked.mode {
        asking::DialogKind::Open => WishKind::Open,
        asking::DialogKind::Save => WishKind::Save,
        asking::DialogKind::Folder => WishKind::Folder,
    };
    let initial_folder = asked.folder.clone();
    let wish = Wish { many: asked.many, kinds: asked.kinds.clone(), kind: asked.kind, mode, name: asked.name.clone() };
    let title = match mode {
        WishKind::Save => tr("Save file"),
        WishKind::Folder => tr("Choose a folder"),
        WishKind::Open => {
            if wish.many {
                tr("Choose files")
            } else {
                tr("Choose a file")
            }
        }
    };
    *ANSWER.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let kind = Kind { class: w!("SheenAsk"), app_id: ID, icon: 2, name: title, size: (1040.0, 680.0), least: (560.0, 380.0), over: Some(owner.unwrap_or(dialog)) };
    let done = window::run(kind, move |win| {
        let make = |kept: &str| {
            let start_dir = if !initial_folder.is_empty() && std::path::Path::new(&raw::long_path(&initial_folder)).is_dir() {
                Some(normalize_folder(&initial_folder))
            } else {
                let last = normalize_folder(&serde_json::from_str::<Kept>(kept).unwrap_or_default().asked);
                let lp = raw::long_path(&last);
                if !last.is_empty() && std::path::Path::new(&lp).is_dir() {
                    Some(last)
                } else if mode == WishKind::Save {
                    default_save_dir()
                } else {
                    None
                }
            };
            Files::asking_wish(kept, start_dir.map_or(Place::Home, Place::Folder), wish)
        };
        app(win, make, |_| {
            // A click on the program that waits brings its dialog forward, and nobody can see that one.
            util::thread("dialog", move || asking::follow(dialog, move || sheen_platform::wins::activate(win), move || window::shut(win)));
        })
    });
    if !asking::there(dialog) {
        return done;
    }
    let took = match ANSWER.lock().unwrap_or_else(|e| e.into_inner()).take() {
        _ if done.is_err() => false,
        Some(Answer::Files(v)) => asking::answer(dialog, &asked, &v),
        Some(Answer::Windows) => false,
        None => asking::cancel(dialog),
    };
    match owner {
        // The dialog says itself what it does not like.
        _ if !took => asking::give_back(dialog),
        Some(o) => sheen_platform::wins::front(o),
        None => {}
    }
    done
}
