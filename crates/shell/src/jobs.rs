//! Work done away from the interface: files, network, pictures. Each job sends its result back.
use sheen_core::agents::Agent;
use sheen_core::color::Color;
use sheen_core::date::{self, Date};
use sheen_core::feeds::{self, Town, Weather};
use sheen_core::i18n::tr;
use sheen_core::ics::{self, Event};
use sheen_core::removal::Remove;
use sheen_core::stash::{is_shot, Picture, StashKind};
use sheen_core::usage::{self, CodexTail, Plan};
use sheen_platform as os;
use sheen_platform::image::Pixels;
use sheen_platform::util::{data_dir, hwnd, to_local, CoInitGuard};
use sheen_platform::Post;
use std::collections::{HashSet, VecDeque};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

const POOL_WORKERS: usize = 4;
const MAX_FETCHED: usize = 64;

struct WorkerPool {
    queue: Mutex<VecDeque<Box<dyn FnOnce() + Send>>>,
    wake: Condvar,
}

impl WorkerPool {
    fn global() -> &'static WorkerPool {
        static POOL: OnceLock<WorkerPool> = OnceLock::new();
        POOL.get_or_init(|| WorkerPool { queue: Mutex::new(VecDeque::new()), wake: Condvar::new() })
    }

    fn ensure_started(&'static self) {
        static STARTED: OnceLock<()> = OnceLock::new();
        STARTED.get_or_init(|| {
            for i in 0..POOL_WORKERS {
                let _ = std::thread::Builder::new().name(format!("jobs-{i}")).stack_size(512 * 1024).spawn(move || {
                    let _com = CoInitGuard::mta();
                    loop {
                        let task = {
                            let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
                            while q.is_empty() {
                                q = self.wake.wait(q).unwrap_or_else(|e| e.into_inner());
                            }
                            q.pop_front()
                        };
                        if let Some(job) = task {
                            let _ = catch_unwind(AssertUnwindSafe(job));
                        }
                    }
                });
            }
        });
    }

    fn spawn(&'static self, job: impl FnOnce() + Send + 'static) {
        self.ensure_started();
        self.queue.lock().unwrap_or_else(|e| e.into_inner()).push_back(Box::new(job));
        self.wake.notify_one();
    }
}

fn pool_spawn(job: impl FnOnce() + Send + 'static) {
    WorkerPool::global().spawn(job);
}

fn supervise(name: &'static str, mut run: impl FnMut() -> bool + Send + 'static) {
    let _ = std::thread::Builder::new().name(name.into()).stack_size(512 * 1024).spawn(move || {
        let mut backoff_ms = 50u64;
        loop {
            let started = Instant::now();
            let done = catch_unwind(AssertUnwindSafe(|| {
                let _com = CoInitGuard::mta();
                run()
            }));
            if matches!(done, Ok(true)) {
                break;
            }
            if started.elapsed() > Duration::from_secs(30) {
                backoff_ms = 50;
            }
            std::thread::sleep(Duration::from_millis(backoff_ms));
            backoff_ms = (backoff_ms * 2).min(5000);
        }
    });
}

/// Everything that arrives from other threads.
pub enum Msg {
    Key(os::keys::Key),
    Track(Option<os::media::Track>),
    Players(Vec<os::media::Player>),
    Levels([f32; os::audio::BANDS]),
    Sound(os::audio::Sound),
    Net(os::net::Net),
    Screens(Vec<os::power::Screen>),
    Schemes((Option<os::power::Mode>, Vec<os::power::Plan>)),
    InUse(os::privacy::InUse),
    Notes(os::notify::Event),
    Tray(os::tray::Event),
    Windows(os::wins::Change),
    Stats(os::stats::Stats, Option<Vec<os::stats::Process>>),
    Copied(Copied),
    /// The pointer moves with something dragged out of the stash.
    Dragged,
    /// It has been let go; `true` when somebody took it.
    Taken(bool),
    Icon(String, Option<Pixels>),
    /// The id and the name of an app that is gone, or what went wrong.
    Uninstalled(String, String, Result<(), String>),
    Apps(Vec<os::apps::App>),
    /// Installed apps changed on this computer.
    AppsChanged,
    TasksEverywhere(bool),
    ElevatedMode(bool),
    /// What is pinned to the Windows taskbar.
    Pins(Vec<sheen_core::tasks::Shortcut>),
    Name(String, String),
    Recent(Vec<(String, String)>),
    Files(String, Vec<os::files::Hit>),
    Weather(Option<Weather>),
    Towns(Vec<Town>),
    Events(Vec<Event>, Vec<(String, Result<usize, String>)>),
    Github(Vec<(Date, u8, u32)>),
    Limits(Vec<Plan>, Found, crate::state::AiStatus),
    CityDetected(Option<Town>),
    VirtualDesktops(Vec<os::wins::VirtualDesktop>),
    DisplayRates(Vec<os::power::DisplayMode>),
    ExportedBackup(Result<String, String>),
    ImportedConfig(Box<Result<sheen_core::config::Config, String>>),
    Release(crate::update::Answer),
    /// How much of the new version is here, 0–1.
    Fetched(f32),
    /// It is in place (`Ok(true)`), deferred because the user returned (`Ok(false)`), or what went wrong.
    Updated(Result<bool, String>),
    /// The threads of T3 Code, if they could be read.
    Agents(Option<Vec<Agent>>),
    /// A small picture of the desktop, its colour, and blurred ones for glass, by screen.
    Wallpaper(Pixels, Option<Color>, Vec<(isize, Pixels)>),
    Wallpapers(Vec<String>),
    ChosenIcon(String, String),
    /// Colour under the pointer while picking; `true` when it was clicked.
    Picked(Option<(Color, i32, i32, bool)>),
    /// Direct NTFS MFT index readiness & entry count.
    MftStatus {
        ready: bool,
        count: usize,
    },
    /// Completed screen OCR or magnified color eyedropper overlay session.
    CaptureDone(crate::capture::CaptureOutcome),
    /// Completed off-thread WinRT OCR on a clipboard image file.
    OcrDone(Result<String, String>),
    /// Passive browser download progress / completion event.
    Download(os::live_ops::DownloadActivity),
    /// Passive AI agent status feed (Claude Code / Codex / Antigravity hooks).
    AgentsExt(Vec<os::live_ops::AgentActivity>),
    /// Results of a `.toml` extension search command for a Start query.
    ExtSearch(String, Vec<sheen_core::extensions::ExtItem>),
    /// Refreshed bar mini-widget output from a periodic `.toml` extension.
    ExtWidget(sheen_core::extensions::ExtWidget),
    /// Completion of an off-thread Shelf or Contextual Action file operation.
    ShelfOpDone {
        title: String,
        body: String,
        reveal: Option<String>,
        copy: Option<String>,
    },
    /// Window move/size start or end from `MoveWatcher` (for Drag-to-Snap glass zones).
    Move(os::pip::MoveEvent),
    /// Lightweight per-process telemetry snapshot for Runaway Guard & Foreground Balance.
    GuardSample {
        procs: Vec<sheen_core::rules::ProcSample>,
        fg_pid: u32,
    },
    /// Completed off-thread working-set RAM trim (manual or automatic).
    RamTrimmed {
        result: os::stats::TrimResult,
        auto: bool,
    },
}

/// A way back to the interface's thread, which it wakes up.
#[derive(Clone)]
pub struct Link {
    tx: Sender<Msg>,
    host: isize,
    woken: Arc<AtomicBool>,
}
impl Link {
    pub fn new(host: isize) -> (Link, Receiver<Msg>) {
        let (tx, rx) = channel();
        (Link { tx, host, woken: Default::default() }, rx)
    }
    pub fn send(&self, m: Msg) {
        let _ = self.tx.send(m);
        // One wake-up is enough for any number of messages.
        if !self.woken.swap(true, SeqCst) {
            unsafe {
                if PostMessageW(Some(hwnd(self.host)), crate::win::WAKE, WPARAM(0), LPARAM(0)).is_err() {
                    self.woken.store(false, SeqCst);
                }
            }
        }
    }
    /// Call before reading the messages.
    pub fn awake(&self) {
        self.woken.store(false, SeqCst);
    }
    pub fn post<T: 'static>(&self, wrap: fn(T) -> Msg) -> Post<T> {
        let me = Mutex::new(self.clone());
        Arc::new(move |v| me.lock().unwrap().send(wrap(v)))
    }
}

/// Loads pictures. Windows takes some 35 ms for one icon of a store app, hence several threads.
pub struct Loader(Sender<String>);
impl Loader {
    pub fn new(link: &Link) -> Loader {
        let (tx, rx) = channel::<String>();
        let rx = Arc::new(Mutex::new(rx));
        for _ in 0..4 {
            let (rx, link) = (rx.clone(), link.clone());
            supervise("pictures", move || loop {
                let Ok(key) = rx.lock().unwrap_or_else(|e| e.into_inner()).recv() else { return true };
                let p = crate::icons::load(&key);
                link.send(Msg::Icon(key, p));
            });
        }
        Loader(tx)
    }
    pub fn load(&self, key: String) {
        let _ = self.0.send(key);
    }
}

pub struct Copied {
    pub kind: StashKind,
    pub picture: Option<Picture>,
    /// A small version of a screenshot, to show at once.
    pub small: Option<Pixels>,
    pub sensitive: bool,
}

/// Reads what was copied, when told that something was. Programs may take their time to hand it over,
/// and a big picture takes a while to save.
pub fn clips(link: &Link) -> Sender<()> {
    let (tx, rx) = channel::<()>();
    let rx = Arc::new(Mutex::new(rx));
    let seq = Arc::new(Mutex::new(0u32));
    let link = link.clone();
    supervise("clipboard", move || {
        loop {
            {
                let rx = rx.lock().unwrap_or_else(|e| e.into_inner());
                if rx.recv().is_err() {
                    return true;
                }
                // Of several in a row only the last is still there.
                while rx.try_recv().is_ok() {}
            }
            // What we copied ourselves is already where it belongs.
            if os::clipboard::owner() == link.host {
                continue;
            }
            // Asked first: the program may be gone once its picture has been read.
            let from = os::clipboard::owner_program().unwrap_or_default();
            let plain = |kind, sensitive| Some(Copied { kind, picture: None, small: None, sensitive });
            let mut sequence = *seq.lock().unwrap_or_else(|e| e.into_inner());
            let clip = os::clipboard::read_changed_with_privacy(0, &mut sequence);
            *seq.lock().unwrap_or_else(|e| e.into_inner()) = sequence;
            let c = clip.and_then(|(c, priv_flag)| match c {
                os::clipboard::Clip::Text(t) => plain(StashKind::Text(t), priv_flag),
                os::clipboard::Clip::Files(f) => plain(StashKind::Files(f), priv_flag),
                os::clipboard::Clip::Image(p) => keep_picture(&p, None, &from).map(|mut cp| {
                    cp.sensitive = priv_flag;
                    cp
                }),
                os::clipboard::Clip::Png(b) => keep_picture(&os::image::decode(&b, 0).ok()?, Some(&b), &from).map(|mut cp| {
                    cp.sensitive = priv_flag;
                    cp
                }),
            });
            if let Some(c) = c {
                link.send(Msg::Copied(c));
            }
        }
    });
    tx
}
/// The longer side of a picture that is looked at closely.
pub const BIG: u32 = 720;
fn picture_hash(p: &Pixels) -> u64 {
    let (chunks, rem) = p.bgra.as_chunks::<8>();
    let mut h = chunks.iter().fold(p.w as u64 * 31 + p.h as u64, |h, c| (h.rotate_left(5) ^ u64::from_le_bytes(*c)).wrapping_mul(0x517c_c1b7_2722_0a95));
    if !rem.is_empty() {
        let mut tail = [0u8; 8];
        tail[..rem.len()].copy_from_slice(rem);
        h = (h.rotate_left(5) ^ u64::from_le_bytes(tail)).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    h
}

/// Save a picture that was copied. It gets a name that says something wherever it is dragged to, in a
/// folder of its own.
fn keep_picture(p: &Pixels, png: Option<&[u8]>, from: &str) -> Option<Copied> {
    let shot = is_shot(from, os::keys::since_snip());
    let dir = data_dir().join("stash");
    // The same picture gets the same name, so copying it twice keeps it once.
    let sum = picture_hash(p);
    let own = dir.join(format!("{sum:016x}"));
    // Versions before 0.4 had no folders.
    let old = own.with_extension("png");
    let there = || std::fs::read_dir(&own).ok()?.flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == "png"));
    let path = match Some(old).filter(|o| o.exists()).or_else(there) {
        Some(p) => p,
        None => {
            std::fs::create_dir_all(&own).ok()?;
            let what = if shot { tr("Screenshot") } else { tr("Picture") };
            let path = own.join(format!("{what} {}.png", date::stamp(os::util::local_now())));
            match png {
                Some(b) => sheen_core::store::write_atomic(&path, b).ok()?,
                None => os::image::save_png(&path, p).ok()?,
            }
            path
        }
    };
    let k = (BIG as f32 / p.w.max(p.h) as f32).min(1.0);
    Some(Copied {
        picture: Some(Picture { w: p.w, h: p.h, bytes: path.metadata().map_or(0, |m| m.len()), shot }),
        small: shot.then(|| p.shrink((p.w as f32 * k) as u32, (p.h as f32 * k) as u32)),
        kind: StashKind::Image(path.to_string_lossy().into_owned()),
        sensitive: false,
    })
}

/// What to measure. Nothing is asked of Windows that nobody can see.
#[derive(Clone, Copy)]
pub struct StatsAsk {
    pub disks: bool,
    pub disk_activity: bool,
    pub gpu: bool,
    pub gpu_details: bool,
    /// `Some(true)` also lists what takes the most memory, `Some(false)` processor.
    pub top: Option<bool>,
}
pub fn stats(link: &Link) -> Sender<StatsAsk> {
    let (tx, rx) = channel::<StatsAsk>();
    let rx = Arc::new(Mutex::new(rx));
    let link = link.clone();
    supervise("stats", move || {
        let mut s = os::stats::Sampler::default();
        loop {
            let mut ask = {
                let rx = rx.lock().unwrap_or_else(|e| e.into_inner());
                let Ok(first) = rx.recv() else { return true };
                let mut cur = first;
                while let Ok(next) = rx.try_recv() {
                    cur = next;
                }
                cur
            };
            let _ = &mut ask;
            let now = s.sample(ask.disks, ask.disk_activity, ask.gpu, ask.gpu_details);
            let list = match ask.top {
                Some(m) => Some(s.top(6, m)),
                None => {
                    s.clear_top();
                    None
                }
            };
            link.send(Msg::Stats(now, list));
        }
    });
    tx
}

/// Where the slow moments are kept. Task Manager reads them.
pub const SLOW: &str = "slow.json";
/// Look at everything each half minute and keep the times when something was full, or stop doing so.
pub fn slow(on: bool) {
    static AT_WORK: Mutex<Option<(Sender<()>, std::thread::JoinHandle<()>)>> = Mutex::new(None);
    let mut now = AT_WORK.lock().unwrap_or_else(|e| e.into_inner());
    if on == now.is_some() {
        return;
    }
    if let Some((bell, work)) = now.take() {
        // Without its bell it writes down what it has and is gone.
        drop(bell);
        let _ = work.join();
        return;
    }
    let (bell, stop) = channel::<()>();
    let work = std::thread::Builder::new().name("slow".into()).spawn(move || {
        use sheen_core::slow::{Watch, EVERY};
        let file = data_dir().join(SLOW);
        let mut census = os::stats::Census::default();
        let mut watch = Watch::load(&file, os::util::now());
        census.look(os::util::now());
        while let Err(std::sync::mpsc::RecvTimeoutError::Timeout) = stop.recv_timeout(Duration::from_secs(EVERY)) {
            if watch.look(&census.look(os::util::now())) {
                watch.save(&file);
            }
        }
        if watch.close() {
            watch.save(&file);
        }
    });
    *now = work.ok().map(|w| (bell, w));
}

static APPS: AtomicU64 = AtomicU64::new(0);
pub fn apps(link: &Link) {
    let link = link.clone();
    let turn = APPS.fetch_add(1, SeqCst) + 1;
    pool_spawn(move || {
        // Quick to read, so the bar does not wait for the list of apps to have its pins.
        link.send(Msg::Pins(os::apps::taskbar_pins()));
        let mut v = os::apps::installed();
        for g in os::apps::steam() {
            // Steam puts shortcuts of its own into the Start menu.
            if !v.iter().any(|a| a.name == g.name) {
                v.push(g);
            }
        }
        // Two of the program's own, which Windows does not know about.
        for (id, name) in [(crate::apps::files::ID, tr("Files")), (crate::apps::tasks::ID, tr("Task Manager"))] {
            v.retain(|a| a.id != id);
            v.push(os::apps::App { id: id.into(), name: name.into(), folded: sheen_core::search::fold_name(name), ..Default::default() });
        }
        v.sort_by_key(|a| a.name.chars().flat_map(|c| sheen_core::search::fold(c).to_lowercase()).collect::<String>());
        // A newer scan has started in the meantime.
        if APPS.load(SeqCst) == turn {
            link.send(Msg::Apps(v));
        }
    });
}
/// Remove an app, and tell when it is gone. An uninstaller asks questions and starts others to do the
/// work, so what counts is the list of Windows. After ten minutes nobody waits any more.
pub fn uninstall(link: &Link, a: os::apps::App) {
    let link = link.clone();
    sheen_platform::util::thread("uninstall", move || {
        let there = || match &a.remove {
            Remove::Entry(e) => os::apps::listed(e),
            Remove::Steam(_) => os::apps::steam().iter().any(|g| g.id == a.id),
            _ => false,
        };
        let done = match os::apps::uninstall(&a.remove) {
            Ok(false) => return,
            Ok(true) => {
                let mut turns = 0;
                while there() {
                    turns += 1;
                    if turns > 300 {
                        return;
                    }
                    std::thread::sleep(Duration::from_secs(2));
                }
                Ok(())
            }
            Err(e) => Err(e),
        };
        link.send(Msg::Uninstalled(a.id, a.name, done));
    });
}
pub fn describe(link: &Link, exe: String) {
    let link = link.clone();
    pool_spawn(move || {
        let name = os::wins::describe(&exe);
        link.send(Msg::Name(exe, name));
    });
}
pub fn recent(link: &Link) {
    let link = link.clone();
    pool_spawn(move || link.send(Msg::Recent(os::apps::recent(6))));
}
pub fn wallpapers(link: &Link) {
    let link = link.clone();
    pool_spawn(move || link.send(Msg::Wallpapers(os::wallpaper::choices(60))));
}

static MFT_INDEX: OnceLock<Mutex<Option<Arc<os::mft::MftIndex>>>> = OnceLock::new();
static MFT_GEN: AtomicU64 = AtomicU64::new(0);

fn mft_slot() -> &'static Mutex<Option<Arc<os::mft::MftIndex>>> {
    MFT_INDEX.get_or_init(|| Mutex::new(None))
}

/// Lazily starts the non-blocking NTFS MFT/USN index on a background thread when enabled.
/// Silently reports `ready: false` when unelevated so file search falls back to Windows Search.
pub fn start_mft(link: &Link) {
    {
        let g = mft_slot().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(idx) = g.as_ref() {
            link.send(Msg::MftStatus { ready: idx.is_ready(), count: idx.entry_count() });
            return;
        }
    }
    let gen = MFT_GEN.fetch_add(1, SeqCst) + 1;
    let link = link.clone();
    pool_spawn(move || match os::mft::MftIndex::try_start() {
        Ok(idx) => {
            let idx = Arc::new(idx);
            if MFT_GEN.load(SeqCst) != gen {
                return;
            }
            *mft_slot().lock().unwrap_or_else(|e| e.into_inner()) = Some(idx.clone());
            for _ in 0..800 {
                if MFT_GEN.load(SeqCst) != gen {
                    return;
                }
                if idx.is_ready() {
                    link.send(Msg::MftStatus { ready: true, count: idx.entry_count() });
                    return;
                }
                std::thread::sleep(Duration::from_millis(150));
            }
            link.send(Msg::MftStatus { ready: idx.is_ready(), count: idx.entry_count() });
        }
        Err(_) => {
            link.send(Msg::MftStatus { ready: false, count: 0 });
        }
    });
}

/// Stops and drops the NTFS MFT index off the UI thread.
pub fn stop_mft() {
    MFT_GEN.fetch_add(1, SeqCst);
    let old = mft_slot().lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(idx) = old {
        pool_spawn(move || drop(idx));
    }
}

static QUERY: AtomicU64 = AtomicU64::new(0);
pub fn files(link: &Link, query: String, use_mft: bool) {
    let link = link.clone();
    let turn = QUERY.fetch_add(1, SeqCst) + 1;
    pool_spawn(move || {
        const MAX: usize = 8;
        // Something else may be typed in the meantime.
        let current = || QUERY.load(SeqCst) == turn;
        if use_mft {
            let idx = mft_slot().lock().unwrap_or_else(|e| e.into_inner()).clone();
            if let Some(idx) = idx.filter(|i| i.is_ready()) {
                let mut hits: Vec<_> = idx
                    .search(&query, MAX * 3)
                    .into_iter()
                    .filter(|h| {
                        let low = h.path.to_lowercase();
                        !low.contains(r"\appdata\") && !low.contains(r"\start menu\") && !low.contains(r"\$recycle.bin\")
                    })
                    .collect();
                hits.truncate(MAX);
                if !hits.is_empty() && current() {
                    link.send(Msg::MftStatus { ready: true, count: idx.entry_count() });
                    link.send(Msg::Files(query, hits));
                    return;
                }
            }
        }
        let mut hits = os::files::search(&query, MAX).unwrap_or_default();
        if current() {
            link.send(Msg::Files(query.clone(), hits.clone()));
        }
        if hits.len() < MAX && current() {
            let more = os::files::elsewhere(&query, MAX - hits.len());
            if !more.is_empty() && current() {
                hits.extend(more);
                link.send(Msg::Files(query, hits));
            }
        }
    });
}

pub fn weather(link: &Link, t: &Town) {
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={:.3}&longitude={:.3}&current=temperature_2m,apparent_temperature,relative_humidity_2m,wind_speed_10m,weather_code,is_day&hourly=temperature_2m,weather_code,precipitation_probability&daily=weather_code,temperature_2m_max,temperature_2m_min&timezone=auto&forecast_days=7",
        t.lat, t.lon
    );
    let link = link.clone();
    pool_spawn(move || link.send(Msg::Weather(os::web::get(&url).ok().and_then(|j| feeds::weather(&j)))));
}
pub fn towns(link: &Link, name: &str) {
    let lang = if sheen_core::i18n::polish() { "pl" } else { "en" };
    let url = format!("https://geocoding-api.open-meteo.com/v1/search?count=6&language={lang}&name={}", sheen_core::search::encode(name));
    let link = link.clone();
    pool_spawn(move || link.send(Msg::Towns(os::web::get(&url).map(|j| feeds::towns(&j)).unwrap_or_default())));
}
/// Calendars from last year to next year; a calendar that cannot be fetched keeps its last copy.
pub fn calendars(link: &Link, urls: Vec<String>) {
    let link = link.clone();
    pool_spawn(move || {
        let today = Date::of(os::util::local_now());
        let dir = data_dir().join("calendars");
        let _ = std::fs::create_dir_all(&dir);
        let mut all = vec![];
        let mut status = Vec::with_capacity(urls.len());
        for u in &urls {
            let copy = dir.join(format!("{:016x}.ics", hash(u)));
            let st = match os::web::get(u) {
                Ok(t) if t.contains("BEGIN:VCALENDAR") => {
                    let _ = sheen_core::store::write_atomic(&copy, t.as_bytes());
                    let evs = ics::events(&t, today.add(-60), today.add(370), &to_local);
                    let n = evs.len();
                    all.extend(evs);
                    Ok(n)
                }
                Ok(_) => {
                    let cached = std::fs::read_to_string(&copy).unwrap_or_default();
                    all.extend(ics::events(&cached, today.add(-60), today.add(370), &to_local));
                    Err("Invalid ICS feed".to_string())
                }
                Err(e) => {
                    let cached = std::fs::read_to_string(&copy).unwrap_or_default();
                    all.extend(ics::events(&cached, today.add(-60), today.add(370), &to_local));
                    Err(e.to_string())
                }
            };
            status.push((u.clone(), st));
        }
        all.sort_by_key(|e| e.start);
        link.send(Msg::Events(all, status));
    });
}
fn hash(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}
pub fn github(link: &Link, user: &str) {
    if user.is_empty() || !user.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return;
    }
    let url = format!("https://github.com/users/{user}/contributions");
    let link = link.clone();
    pool_spawn(move || {
        if let Ok(t) = os::web::get(&url) {
            link.send(Msg::Github(feeds::contributions(&t)));
        }
    });
}

/// Where the status line command leaves what Claude Code told it.
pub fn claude_file() -> PathBuf {
    data_dir().join("claude.json")
}
fn age(p: &std::path::Path) -> Option<i64> {
    Some(p.metadata().ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64)
}
/// What the search for limits came upon.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    /// Accounts T3 Code knows; `None` when it is not on this PC.
    pub t3: Option<usize>,
    /// Services the tool of Antigravity told about; `None` when it is not on this PC.
    pub antigravity: Option<usize>,
    /// Accounts in each source of one's own.
    pub own: Vec<usize>,
}

/// Where T3 Code keeps the state of its providers, one file for each.
fn t3_files() -> Option<Vec<PathBuf>> {
    let dir = std::fs::read_dir(os::agents::root()?.join("caches")).ok()?;
    let mut v: Vec<_> = dir.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json")).collect();
    v.sort();
    Some(v)
}
pub fn agents(link: &Link) {
    let link = link.clone();
    pool_spawn(move || {
        let rows = os::agents::root().and_then(|r| os::agents::read(&r));
        link.send(Msg::Agents(rows.map(|r| sheen_core::agents::agents(&r))));
    });
}
/// Reads the limits the tools left on this computer, and whatever else the settings name.
pub fn limits(link: &Link, cfg: &sheen_core::config::Ai) {
    let (link, cfg) = (link.clone(), cfg.clone());
    pool_spawn(move || {
        let f = claude_file();
        let claude_plan = std::fs::read_to_string(&f).ok().and_then(|t| usage::claude(&t, age(&f)?));
        let mut all: Vec<Plan> = claude_plan.clone().into_iter().collect();
        let codex_plan = if cfg.codex { codex() } else { None };
        if let Some(p) = &codex_plan {
            all.push(p.clone());
        }
        let files = t3_files();
        let mut t3: Vec<Plan> = files.iter().flatten().filter_map(|f| usage::t3(&std::fs::read_to_string(f).ok()?)).collect();
        // It reads all accounts together, so one that stayed behind was removed there.
        let newest = t3.iter().map(|p| p.seen).max().unwrap_or(0);
        t3.retain(|p| p.seen > newest - 86400);
        let agy_exe = agy();
        let agy = if cfg.antigravity { agy_exe.as_ref().map(|exe| antigravity(exe)) } else { None };
        let mut found = Found { t3: files.as_ref().map(|_| t3.len()), antigravity: agy.as_ref().map(|a| a.len()), own: vec![] };
        let t3_len = t3.len();
        all.extend(agy.as_ref().into_iter().flatten().cloned());
        if cfg.t3 {
            all.extend(t3);
        }
        for s in &cfg.sources {
            let own = match s.starts_with("https://") {
                true => usage::own(&fetched(s), s, os::util::now()),
                false => std::fs::read_to_string(s).map(|t| usage::own(&t, s, age(s.as_ref()).unwrap_or(0))).unwrap_or_default(),
            };
            found.own.push(own.len());
            all.extend(own);
        }
        all = usage::merge(all);
        // Claude first, then Gemini, Antigravity and Codex, accounts of one service together.
        let maker: Vec<String> = all.iter().map(|p| p.maker.clone()).collect();
        all.sort_by_key(|p| match p.id.as_str() {
            "claude" => 0,
            "gemini" => 1,
            "antigravity" => 2,
            "codex" => 3,
            _ => 4 + maker.iter().position(|m| *m == p.maker).unwrap_or(0),
        });
        use crate::state::AiProviderStatus as S;
        let claude_dir = std::env::var_os("USERPROFILE").map(PathBuf::from).is_some_and(|u| u.join(".claude").is_dir());
        let codex_dir = std::env::var_os("USERPROFILE").map(PathBuf::from).is_some_and(|u| u.join(".codex").is_dir());
        let ai_status = crate::state::AiStatus {
            claude: if claude_plan.is_some() {
                S::Connected
            } else if crate::install::claude_ready() {
                S::Waiting
            } else if claude_dir {
                S::NeedsSignIn
            } else {
                S::NotInstalled
            },
            codex: if !cfg.codex {
                S::Offline
            } else if codex_plan.is_some() {
                S::Connected
            } else if codex_dir {
                S::NeedsSignIn
            } else {
                S::NotInstalled
            },
            antigravity: if !cfg.antigravity {
                S::Offline
            } else if agy.as_ref().is_some_and(|a| !a.is_empty()) {
                S::Connected
            } else if agy_exe.is_some() {
                S::NeedsSignIn
            } else {
                S::NotInstalled
            },
            t3: if !cfg.t3 && files.is_some() {
                S::Offline
            } else if t3_len > 0 {
                S::Connected
            } else if os::agents::root().is_some() {
                S::NeedsSignIn
            } else {
                S::NotInstalled
            },
        };
        link.send(Msg::Limits(all, found, ai_status));
    });
}

#[derive(Default)]
struct FetchCache {
    entries: VecDeque<(String, Instant, String)>,
    in_flight: HashSet<String>,
}

fn fetch_cached_with(cache: &(Mutex<FetchCache>, Condvar), url: &str, max_entries: usize, fetch: impl FnOnce(&str) -> String) -> String {
    let (lock, cvar) = cache;
    let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
    while state.in_flight.contains(url) {
        state = cvar.wait(state).unwrap_or_else(|e| e.into_inner());
    }
    if let Some(pos) = state.entries.iter().position(|k| k.0 == url && k.1.elapsed().as_secs() < 290) {
        let entry = state.entries.remove(pos).unwrap();
        let out = entry.2.clone();
        state.entries.push_back(entry);
        return out;
    }
    state.in_flight.insert(url.to_string());
    drop(state);

    let text = fetch(url);

    let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
    state.in_flight.remove(url);
    state.entries.retain(|k| k.0 != url);
    state.entries.push_back((url.into(), Instant::now(), text.clone()));
    while state.entries.len() > max_entries {
        state.entries.pop_front();
    }
    cvar.notify_all();
    text
}

/// A page, asked for at most every five minutes, bounded by LRU without holding any lock across network I/O.
fn fetched(url: &str) -> String {
    static KEPT: OnceLock<(Mutex<FetchCache>, Condvar)> = OnceLock::new();
    let cache = KEPT.get_or_init(|| (Mutex::new(FetchCache::default()), Condvar::new()));
    fetch_cached_with(cache, url, MAX_FETCHED, |u| os::web::get(u).unwrap_or_default())
}

/// Where the command line tool of Antigravity is.
fn agy() -> Option<PathBuf> {
    let under = |var: &str, rest: &[&str]| std::env::var_os(var).map(PathBuf::from).into_iter().flat_map(|d| rest.iter().map(move |r| d.join(r)).collect::<Vec<_>>()).collect::<Vec<_>>();
    let mut places = under("LOCALAPPDATA", &[r"agy\bin\agy.exe", r"Programs\agy\bin\agy.exe", r"agy\agy.exe"]);
    places.extend(under("USERPROFILE", &[r".gemini\bin\agy.exe", r".local\bin\agy.exe"]));
    // Only whole paths: an empty or relative entry would mean whatever folder this was started in.
    places.extend(std::env::var_os("PATH").into_iter().flat_map(|p| std::env::split_paths(&p).filter(|d| d.is_absolute()).map(|d| d.join("agy.exe")).collect::<Vec<_>>()));
    places.into_iter().find(|p| p.is_file())
}

#[derive(Default)]
struct AgyCache {
    last: Option<(Instant, Vec<Plan>)>,
    in_flight: bool,
}

/// It asks Google and takes a few seconds, so not more often than every five minutes, without holding a static lock across CLI I/O.
fn antigravity(exe: &std::path::Path) -> Vec<Plan> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    static KEPT: OnceLock<(Mutex<AgyCache>, Condvar)> = OnceLock::new();
    let cache = KEPT.get_or_init(|| (Mutex::new(AgyCache::default()), Condvar::new()));
    let (lock, cvar) = cache;
    let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
    while state.in_flight {
        state = cvar.wait(state).unwrap_or_else(|e| e.into_inner());
    }
    if let Some((_, plans)) = state.last.as_ref().filter(|k| k.0.elapsed().as_secs() < 290) {
        return plans.clone();
    }
    state.in_flight = true;
    drop(state);

    let ask = || {
        const NO_WINDOW: u32 = 0x0800_0000;
        let mut p = Command::new(exe).args(["usage", "--json"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(NO_WINDOW).spawn().ok()?;
        // Read on the side: with a full pipe it would never end.
        let mut from = p.stdout.take()?;
        let text = std::thread::spawn(move || {
            let mut b = vec![];
            std::io::Read::read_to_end(&mut std::io::Read::take(&mut from, 1 << 20), &mut b).ok().map(|_| b)
        });
        let since = Instant::now();
        // It may never answer, and the other limits must not wait for that.
        while matches!(p.try_wait(), Ok(None)) {
            if since.elapsed() > Duration::from_secs(20) {
                let _ = p.kill();
                let _ = p.wait();
                return None;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Some(usage::antigravity(&String::from_utf8_lossy(&text.join().ok()??), os::util::now()))
    };
    let plans = ask().unwrap_or_default();

    let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
    state.in_flight = false;
    state.last = Some((Instant::now(), plans.clone()));
    cvar.notify_all();
    plans
}

fn codex() -> Option<Plan> {
    static TAIL: OnceLock<Mutex<CodexTail>> = OnceLock::new();
    let root = PathBuf::from(std::env::var_os("USERPROFILE")?).join(r".codex\sessions");
    // Year, month, day: the newest folders are the last ones by name.
    let newest = |p: &PathBuf| {
        let mut v: Vec<PathBuf> = std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).collect();
        v.sort();
        v.reverse();
        v
    };
    let days = newest(&root).into_iter().take(2).flat_map(|y| newest(&y).into_iter().take(2)).flat_map(|m| newest(&m).into_iter().take(4));
    let mut files: Vec<_> = days.take(6).flat_map(|d| newest(&d)).filter_map(|f| Some((age(&f)?, f))).collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    let (newest_at, newest_file) = files.first()?;
    let tail_mutex = TAIL.get_or_init(|| Mutex::new(CodexTail::new()));
    if let Some(plan) = tail_mutex.lock().unwrap_or_else(|e| e.into_inner()).poll_at(newest_file, *newest_at).cloned() {
        return Some(plan);
    }
    files.iter().skip(1).take(4).find_map(|(at, f)| CodexTail::new().poll_at(f, *at).cloned())
}

/// `screens`: the ones that need a blurred picture, as id, x, y, width, height. `exact`: none at all rather than one
/// that differs from what is on screen.
pub fn wallpaper(link: &Link, main: (i32, i32), screens: Vec<(isize, i32, i32, i32, i32)>, exact: bool) {
    let link = link.clone();
    pool_spawn(move || {
        let small = os::wallpaper::pixels(&os::wallpaper::current(main.0, main.1), 320, 180);
        let accent = sheen_core::color::accent(&small.rgba());
        let blurred = screens
            .into_iter()
            .filter_map(|(id, x, y, w, h)| {
                let (picture, w, h) = (os::wallpaper::current(x + w / 2, y + h / 2), (w / 8).max(1) as u32, (h / 8).max(1) as u32);
                // Three is what the compositor's own blur looks like, which it takes turns with.
                let p = os::wallpaper::blurred(&picture, w, h, if exact { 3 } else { 9 }, exact)?;
                Some((id, p))
            })
            .collect();
        link.send(Msg::Wallpaper(small, accent, blurred));
    });
}

/// Let the user choose a picture for an app.
pub fn choose_icon(link: &Link, id: String) {
    let link = link.clone();
    sheen_platform::util::thread("icon", move || {
        if let Some(p) = crate::pick::file() {
            link.send(Msg::ChosenIcon(id, p));
        }
    });
}

/// Explicit user-triggered HTTPS geolocation lookup (`ipwho.is`). Never called automatically in background.
pub fn detect_city(link: &Link) {
    let link = link.clone();
    pool_spawn(move || {
        let town = os::web::get("https://ipwho.is/").ok().and_then(|body| {
            let v: serde_json::Value = serde_json::from_str(&body).ok()?;
            if v.get("success").and_then(|s| s.as_bool()) == Some(false) {
                return None;
            }
            let name = v.get("city")?.as_str()?.trim().to_string();
            let region = v.get("country").and_then(|c| c.as_str()).unwrap_or("").trim().to_string();
            let lat = v.get("latitude")?.as_f64()?;
            let lon = v.get("longitude")?.as_f64()?;
            (!name.is_empty()).then_some(Town { name, region, lat, lon })
        });
        link.send(Msg::CityDetected(town));
    });
}

pub fn virtual_desktops(link: &Link) {
    let link = link.clone();
    pool_spawn(move || link.send(Msg::VirtualDesktops(os::wins::virtual_desktops())));
}

pub fn display_rates(link: &Link) {
    let link = link.clone();
    pool_spawn(move || link.send(Msg::DisplayRates(os::power::display_rates())));
}

pub fn export_backup(link: &Link, cfg: sheen_core::config::Config) {
    let link = link.clone();
    os::util::thread("export-backup", move || {
        use windows::core::{w, HSTRING, PCWSTR};
        use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED};
        use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
        use windows::Win32::UI::Shell::{FileSaveDialog, IFileSaveDialog, SIGDN_FILESYSPATH};
        let picked = unsafe {
            CoUninitialize();
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            (|| -> Option<String> {
                let d: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_ALL).ok()?;
                let name = HSTRING::from("TOML");
                d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: PCWSTR(name.as_ptr()), pszSpec: w!("*.toml") }]).ok()?;
                d.SetDefaultExtension(w!("toml")).ok()?;
                d.SetFileName(w!("sheen-backup.toml")).ok()?;
                d.Show(None).ok()?;
                d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok().map(os::util::take)
            })()
        };
        if let Some(p) = picked {
            let res = cfg.save(std::path::Path::new(&p)).map(|_| p).map_err(|e| e.to_string());
            link.send(Msg::ExportedBackup(res));
        }
    });
}

pub fn import_backup(link: &Link) {
    let link = link.clone();
    os::util::thread("import-backup", move || {
        use windows::core::{w, HSTRING, PCWSTR};
        use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED};
        use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
        use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH};
        let picked = unsafe {
            CoUninitialize();
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            (|| -> Option<String> {
                let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
                let name = HSTRING::from("TOML");
                d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: PCWSTR(name.as_ptr()), pszSpec: w!("*.toml") }]).ok()?;
                d.Show(None).ok()?;
                d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok().map(os::util::take)
            })()
        };
        if let Some(p) = picked {
            let res = std::fs::read_to_string(&p).map_err(|e| e.to_string()).map(|t| sheen_core::config::Config::parse(&t));
            link.send(Msg::ImportedConfig(Box::new(res)));
        }
    });
}

/// Runs the full-screen frozen-frame OCR or 12x magnified Eyedropper overlay off the UI thread.
pub fn capture(link: &Link, mode: crate::capture::CaptureMode) {
    let link = link.clone();
    os::util::thread("capture", move || {
        // Let any open Sheen panel vanish before freezing the desktop frame.
        std::thread::sleep(Duration::from_millis(120));
        let outcome = crate::capture::run_capture(mode);
        link.send(Msg::CaptureDone(outcome));
    });
}

/// Runs offline WinRT OCR on an image file off the UI thread.
pub fn ocr_file(link: &Link, path: String) {
    let link = link.clone();
    pool_spawn(move || {
        let res = os::ocr::recognize_file(&path).map(|r| r.text);
        link.send(Msg::OcrDone(res));
    });
}

/// Probes passive AI agent activity files (Claude Code / Codex / Antigravity hooks).
pub fn agents_ext(link: &Link) {
    let link = link.clone();
    pool_spawn(move || {
        link.send(Msg::AgentsExt(os::live_ops::probe_ai_agents()));
    });
}

static EXT_QUERY: AtomicU64 = AtomicU64::new(0);

/// Runs a prefix-matched `.toml` extension off-thread with superseding turn cancellation.
pub fn ext_search(link: &Link, query: String, ext: sheen_core::extensions::ExtensionManifest, arg: String) {
    let link = link.clone();
    let turn = EXT_QUERY.fetch_add(1, SeqCst) + 1;
    pool_spawn(move || {
        let items = os::live_ops::run_extension(&ext, &arg).unwrap_or_default();
        if EXT_QUERY.load(SeqCst) == turn {
            link.send(Msg::ExtSearch(query, items));
        }
    });
}

/// Runs a periodic bar mini-widget `.toml` extension off-thread, supporting both
/// `{ "label", "detail" }` widget JSON and `{ "items": [{ "title", "subtitle" }] }` JSON.
pub fn ext_widget(link: &Link, ext: sheen_core::extensions::ExtensionManifest) {
    let link = link.clone();
    pool_spawn(move || {
        if let Some(widget) = run_widget_extension(&ext) {
            link.send(Msg::ExtWidget(widget));
        }
    });
}

fn run_widget_extension(ext: &sheen_core::extensions::ExtensionManifest) -> Option<sheen_core::extensions::ExtWidget> {
    use sheen_core::extensions::{parse_output, parse_widget, ExtWidget, DEFAULT_EXT_TIMEOUT_MS, MAX_EXT_OUTPUT_BYTES, MAX_EXT_TIMEOUT_MS};
    use std::io::Read;
    use std::os::windows::io::AsRawHandle;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{WaitForSingleObject, CREATE_NO_WINDOW};

    if !ext.enabled || ext.command.trim().is_empty() {
        return None;
    }
    let timeout_ms = if ext.timeout_ms == 0 { DEFAULT_EXT_TIMEOUT_MS } else { ext.timeout_ms.min(MAX_EXT_TIMEOUT_MS) } as u32;
    let mut child = Command::new(ext.command.trim())
        .args(&ext.args)
        .env("SHEEN_QUERY", "")
        .env("SHEEN_EXT_ID", &ext.id)
        .env("SHEEN_WIDGET", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let mut limited = (&mut stdout).take((MAX_EXT_OUTPUT_BYTES + 1) as u64);
        let _ = limited.read_to_end(&mut buf);
        buf
    });
    let wait = unsafe { WaitForSingleObject(HANDLE(child.as_raw_handle() as _), timeout_ms) };
    if wait != WAIT_OBJECT_0 {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    }
    let status = child.wait().ok()?;
    let bytes = reader.join().ok()?;
    if !status.success() || bytes.len() > MAX_EXT_OUTPUT_BYTES {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?;
    if let Ok(w) = parse_widget(&ext.id, &text) {
        return Some(w);
    }
    if let Ok(items) = parse_output(&text) {
        if let Some(first) = items.into_iter().next() {
            return Some(ExtWidget { id: ext.id.clone(), label: first.title, detail: first.subtitle });
        }
    }
    None
}

/// Image pipeline operation run off-thread for Drop Shelf or Contextual Action Palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageOp {
    Convert(os::pdf::ImgFmt),
    ResizeHalf,
    StripExif,
}

fn default_output_dir() -> PathBuf {
    if let Some(dl) = os::live_ops::downloads_dir() {
        return dl;
    }
    if let Some(home) = std::env::var_os("USERPROFILE") {
        let desk = PathBuf::from(home).join("Desktop");
        if desk.is_dir() {
            return desk;
        }
    }
    std::env::temp_dir()
}

fn free_file_path(dir: &std::path::Path, stem: &str, ext: &str) -> PathBuf {
    let base = if ext.is_empty() { stem.to_string() } else { format!("{stem}.{ext}") };
    let name = sheen_apps::raw::free_name(&base, false, |cand| dir.join(cand).exists());
    dir.join(name)
}

fn free_dir_path(dir: &std::path::Path, stem: &str) -> PathBuf {
    let name = sheen_apps::raw::free_name(stem, true, |cand| dir.join(cand).exists());
    dir.join(name)
}

fn fmt_for_path(path: &std::path::Path) -> (os::pdf::ImgFmt, &'static str) {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" => (os::pdf::ImgFmt::Jpg, "jpg"),
        "bmp" => (os::pdf::ImgFmt::Bmp, "bmp"),
        _ => (os::pdf::ImgFmt::Png, "png"),
    }
}

/// Compresses `paths` into a free-named `.zip` archive off-thread (alongside source if `beside`,
/// otherwise in Downloads/Desktop).
pub fn zip_paths(link: &Link, paths: Vec<PathBuf>, beside: bool) {
    let link = link.clone();
    pool_spawn(move || {
        let valid: Vec<PathBuf> = paths.into_iter().filter(|p| p.exists()).collect();
        if valid.is_empty() {
            link.send(Msg::ShelfOpDone { title: tr("That did not work").into(), body: tr("It is no longer there").into(), reveal: None, copy: None });
            return;
        }
        let out_dir = if beside { valid[0].parent().filter(|d| d.is_dir()).map(PathBuf::from).unwrap_or_else(default_output_dir) } else { default_output_dir() };
        let stem = if valid.len() == 1 {
            valid[0].file_stem().and_then(|s| s.to_str()).filter(|s| !s.is_empty()).unwrap_or("Archive").to_string()
        } else {
            format!("Sheen {}", date::Date::of(os::util::local_now()).key())
        };
        let out = free_file_path(&out_dir, &stem, "zip");
        match sheen_apps::pack::pack(&valid, &out) {
            Ok(()) => {
                let name = out.file_name().and_then(|n| n.to_str()).unwrap_or("archive.zip").to_string();
                link.send(Msg::ShelfOpDone { title: tr("Finished").into(), body: name, reveal: Some(out.to_string_lossy().into_owned()), copy: None });
            }
            Err(e) => {
                link.send(Msg::ShelfOpDone { title: tr("That did not work").into(), body: e, reveal: None, copy: None });
            }
        }
    });
}

/// Converts, resizes (50%), or strips EXIF metadata from `paths` off-thread via WIC.
pub fn convert_images(link: &Link, paths: Vec<PathBuf>, op: ImageOp, beside: bool) {
    let link = link.clone();
    pool_spawn(move || {
        let valid: Vec<PathBuf> = paths.into_iter().filter(|p| p.is_file()).collect();
        if valid.is_empty() {
            link.send(Msg::ShelfOpDone { title: tr("That did not work").into(), body: tr("It is no longer there").into(), reveal: None, copy: None });
            return;
        }
        let mut first_out: Option<PathBuf> = None;
        let mut done = 0usize;
        let mut last_err = String::new();
        for src in &valid {
            let out_dir = if beside { src.parent().filter(|d| d.is_dir()).map(PathBuf::from).unwrap_or_else(default_output_dir) } else { default_output_dir() };
            let stem = src.file_stem().and_then(|s| s.to_str()).filter(|s| !s.is_empty()).unwrap_or("image");
            let (fmt, ext, suffix, max_edge) = match op {
                ImageOp::Convert(os::pdf::ImgFmt::Png) => (os::pdf::ImgFmt::Png, "png", "", None),
                ImageOp::Convert(os::pdf::ImgFmt::Jpg) => (os::pdf::ImgFmt::Jpg, "jpg", "", None),
                ImageOp::Convert(os::pdf::ImgFmt::Bmp) => (os::pdf::ImgFmt::Bmp, "bmp", "", None),
                ImageOp::ResizeHalf => {
                    let (fmt, ext) = fmt_for_path(src);
                    let edge = os::image::load(&src.to_string_lossy(), 0).ok().map(|p| (p.w.max(p.h) / 2).max(16));
                    (fmt, ext, " 50%", edge)
                }
                ImageOp::StripExif => {
                    let (fmt, ext) = fmt_for_path(src);
                    (fmt, ext, " clean", None)
                }
            };
            let dst = free_file_path(&out_dir, &format!("{stem}{suffix}"), ext);
            match os::pdf::convert_image(src, &dst, fmt, max_edge, 0.90) {
                Ok(()) => {
                    done += 1;
                    if first_out.is_none() {
                        first_out = Some(dst);
                    }
                }
                Err(e) => last_err = e,
            }
        }
        if done > 0 {
            let label = match (&first_out, done) {
                (Some(p), 1) => p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string(),
                _ => sheen_core::i18n::plural(done as u64, "item", "items", ["plik", "pliki", "plików"]),
            };
            link.send(Msg::ShelfOpDone { title: tr("Finished").into(), body: label, reveal: first_out.map(|p| p.to_string_lossy().into_owned()), copy: None });
        } else {
            link.send(Msg::ShelfOpDone { title: tr("That did not work").into(), body: last_err, reveal: None, copy: None });
        }
    });
}

/// Extracts all entries from a `.zip` or foreign archive (`.7z`, `.rar`, `.tar`, `.gz`, `.xz`, `.zst`, `.iso`) off-thread.
pub fn extract_archive(link: &Link, archive: PathBuf) {
    let link = link.clone();
    pool_spawn(move || {
        if !archive.is_file() {
            link.send(Msg::ShelfOpDone { title: tr("That did not work").into(), body: tr("It is no longer there").into(), reveal: None, copy: None });
            return;
        }
        let parent = archive.parent().filter(|d| d.is_dir()).map(PathBuf::from).unwrap_or_else(default_output_dir);
        let stem = archive.file_stem().and_then(|s| s.to_str()).filter(|s| !s.is_empty()).unwrap_or("Extracted");
        let dest = free_dir_path(&parent, stem);
        let arch_str = archive.to_string_lossy().into_owned();
        let res = if sheen_apps::pack::is_zip_ext(&arch_str) {
            sheen_apps::pack::unpack(&archive, &dest)
        } else {
            sheen_apps::pack::list_foreign_dir(&archive, "").and_then(|items| {
                let entries: Vec<String> = items.into_iter().map(|it| it.inner).collect();
                if entries.is_empty() {
                    std::fs::create_dir_all(&dest).map_err(|e| e.to_string())
                } else {
                    sheen_apps::pack::extract_foreign_selected(&archive, &entries, &dest).map(|_| ())
                }
            })
        };
        match res {
            Ok(()) => {
                let name = dest.file_name().and_then(|n| n.to_str()).unwrap_or(stem).to_string();
                link.send(Msg::ShelfOpDone { title: tr("Finished").into(), body: name, reveal: Some(dest.to_string_lossy().into_owned()), copy: None });
            }
            Err(e) => {
                link.send(Msg::ShelfOpDone { title: tr("That did not work").into(), body: e, reveal: None, copy: None });
            }
        }
    });
}

/// Computes SHA-256 and SHA-512 checksums off-thread and copies SHA-256 to the clipboard.
pub fn checksums(link: &Link, path: String) {
    let link = link.clone();
    pool_spawn(move || match crate::apps::disk::checksums(&path) {
        Ok((sha256, _sha512)) => {
            let short = if sha256.len() > 20 { format!("SHA-256 {}…", &sha256[..16]) } else { format!("SHA-256 {sha256}") };
            link.send(Msg::ShelfOpDone { title: tr("Checksums").into(), body: short, reveal: None, copy: Some(sha256) });
        }
        Err(e) => {
            link.send(Msg::ShelfOpDone { title: tr("That did not work").into(), body: e, reveal: None, copy: None });
        }
    });
}

#[derive(Default)]
struct GuardSampler {
    prev_total: u64,
    prev_procs: std::collections::HashMap<u32, (u64, u64)>,
}

fn guard_ft(t: windows::Win32::Foundation::FILETIME) -> u64 {
    (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64
}

fn sample_processes_for_guard(sampler: &mut GuardSampler) -> Vec<sheen_core::rules::ProcSample> {
    use windows::Win32::Foundation::{CloseHandle, FILETIME};
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
    use windows::Win32::System::Threading::{GetProcessTimes, GetSystemTimes, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};

    const VITAL_NAMES: &[&str] = &["system", "registry", "secure system", "memory compression", "smss.exe", "csrss.exe", "wininit.exe", "winlogon.exe", "services.exe", "lsass.exe", "lsaiso.exe"];

    let mut sys_i = FILETIME::default();
    let mut sys_k = FILETIME::default();
    let mut sys_u = FILETIME::default();
    unsafe {
        let _ = GetSystemTimes(Some(&mut sys_i), Some(&mut sys_k), Some(&mut sys_u));
    }
    let total = guard_ft(sys_k) + guard_ft(sys_u);
    let dt = total.saturating_sub(sampler.prev_total);
    let has_prev = sampler.prev_total != 0 && dt > 0;
    sampler.prev_total = total;

    let my_pid = std::process::id();
    let mut next_procs = std::collections::HashMap::with_capacity(sampler.prev_procs.len().max(64));
    let mut out = Vec::new();
    let mut buf = [0u16; 512];

    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ok = Process32FirstW(snap, &mut entry).is_ok();
        while ok {
            let pid = entry.th32ProcessID;
            if pid > 4 {
                let name = os::util::text(&entry.szExeFile);
                let low = name.to_ascii_lowercase();
                let vital = pid == my_pid || VITAL_NAMES.contains(&low.as_str());
                if let Ok(proc_h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                    let mut mem_c = PROCESS_MEMORY_COUNTERS_EX::default();
                    let ram_bytes = if GetProcessMemoryInfo(proc_h, &mut mem_c as *mut _ as _, size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32).is_ok() { mem_c.PrivateUsage as u64 } else { 0 };
                    let (mut a, mut b, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
                    let cpu_pct = if GetProcessTimes(proc_h, &mut a, &mut b, &mut k, &mut u).is_ok() {
                        let created = guard_ft(a);
                        let used = guard_ft(k) + guard_ft(u);
                        let pct = match sampler.prev_procs.get(&pid).copied() {
                            Some((old_c, old_u)) if has_prev && old_c == created => ((used.saturating_sub(old_u) as f64 / dt as f64) * 100.0).clamp(0.0, 100.0) as f32,
                            _ => 0.0,
                        };
                        next_procs.insert(pid, (created, used));
                        pct
                    } else {
                        0.0
                    };
                    let mut len = buf.len() as u32;
                    let exe = if QueryFullProcessImageNameW(proc_h, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut len).is_ok() {
                        String::from_utf16_lossy(&buf[..len as usize])
                    } else {
                        name.clone()
                    };
                    let _ = CloseHandle(proc_h);
                    out.push(sheen_core::rules::ProcSample { pid, exe, name, ram_bytes, cpu_pct, vital });
                }
            }
            ok = Process32NextW(snap, &mut entry).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    sampler.prev_procs = next_procs;
    out
}

/// Runs a lightweight off-thread process snapshot for `RunawayTracker` and `BalanceTracker`.
pub fn guard_sample(link: &Link) {
    static SAMPLER: OnceLock<Mutex<GuardSampler>> = OnceLock::new();
    let link = link.clone();
    pool_spawn(move || {
        let fg_pid = crate::apps::procs::foreground_pid();
        let procs = {
            let mut s = SAMPLER.get_or_init(|| Mutex::new(GuardSampler::default())).lock().unwrap_or_else(|e| e.into_inner());
            sample_processes_for_guard(&mut s)
        };
        link.send(Msg::GuardSample { procs, fg_pid });
    });
}

/// Applies Foreground Balance priority transitions off the UI thread.
pub fn apply_balance_plan(plan: sheen_core::rules::BalancePlan, rules: sheen_core::rules::RuleStore, procs: Vec<sheen_core::rules::ProcSample>) {
    if plan.lower_pids.is_empty() && plan.restore_pids.is_empty() {
        return;
    }
    pool_spawn(move || {
        let below = sheen_core::rules::ProcessRule { exe: String::new(), priority: Some(sheen_core::rules::PRIORITY_BELOW), eco: None, affinity: None, auto_balance: true };
        let normal = sheen_core::rules::ProcessRule { exe: String::new(), priority: Some(sheen_core::rules::PRIORITY_NORMAL), eco: None, affinity: None, auto_balance: true };
        for pid in plan.lower_pids {
            let _ = os::live_ops::apply_process_rule(pid, &below);
        }
        for pid in plan.restore_pids {
            let restored = procs.iter().find(|p| p.pid == pid).and_then(|p| rules.find(&p.exe)).is_some_and(|rule| os::live_ops::apply_process_rule(pid, rule));
            if !restored {
                let _ = os::live_ops::apply_process_rule(pid, &normal);
            }
        }
    });
}

/// Restores a list of previously lowered PIDs back to Normal priority off-thread.
pub fn restore_balanced_pids(pids: Vec<u32>) {
    if pids.is_empty() {
        return;
    }
    pool_spawn(move || {
        let normal = sheen_core::rules::ProcessRule { exe: String::new(), priority: Some(sheen_core::rules::PRIORITY_NORMAL), eco: None, affinity: None, auto_balance: true };
        for pid in pids {
            let _ = os::live_ops::apply_process_rule(pid, &normal);
        }
    });
}

static RAM_TRIM_BUSY: AtomicBool = AtomicBool::new(false);

/// Trims accessible process working sets off the UI thread. Overlapping calls are coalesced.
pub fn trim_ram(link: &Link, auto: bool) {
    if RAM_TRIM_BUSY.swap(true, SeqCst) {
        return;
    }
    let link = link.clone();
    pool_spawn(move || {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                RAM_TRIM_BUSY.store(false, SeqCst);
            }
        }
        let _reset = Reset;
        let result = os::stats::trim_working_sets();
        link.send(Msg::RamTrimmed { result, auto });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keep_picture_odd_pixel_hash_differentiates() {
        let a = Pixels { w: 1, h: 1, bgra: vec![0, 0, 255, 255] };
        let b = Pixels { w: 1, h: 1, bgra: vec![255, 0, 0, 255] };
        assert_ne!(picture_hash(&a), picture_hash(&b));

        let mut c_bytes = vec![10u8; 3 * 3 * 4];
        let mut d_bytes = c_bytes.clone();
        c_bytes[32..36].copy_from_slice(&[1, 2, 3, 255]);
        d_bytes[32..36].copy_from_slice(&[9, 8, 7, 255]);
        assert_ne!(picture_hash(&Pixels { w: 3, h: 3, bgra: c_bytes }), picture_hash(&Pixels { w: 3, h: 3, bgra: d_bytes }));
    }

    #[test]
    fn fetch_cache_evicts_lru_and_does_not_hold_lock_across_io() {
        let cache = (Mutex::new(FetchCache::default()), Condvar::new());
        assert_eq!(fetch_cached_with(&cache, "https://a", 2, |_| "A".into()), "A");
        assert_eq!(fetch_cached_with(&cache, "https://b", 2, |_| "B".into()), "B");
        // Touch "a" so "b" becomes LRU.
        assert_eq!(fetch_cached_with(&cache, "https://a", 2, |_| unreachable!()), "A");
        assert_eq!(fetch_cached_with(&cache, "https://c", 2, |_| "C".into()), "C");
        let guard = cache.0.lock().unwrap();
        assert_eq!(guard.entries.len(), 2);
        assert!(guard.entries.iter().any(|e| e.0 == "https://a"));
        assert!(guard.entries.iter().any(|e| e.0 == "https://c"));
        assert!(!guard.entries.iter().any(|e| e.0 == "https://b"));
        drop(guard);

        // Lock is NOT held during the fetch closure.
        let got = fetch_cached_with(&cache, "https://d", 2, |_| {
            assert!(cache.0.try_lock().is_ok(), "mutex must not be held during network I/O");
            "D".into()
        });
        assert_eq!(got, "D");
    }
}
