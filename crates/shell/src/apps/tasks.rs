//! The task manager as a window.
use super::window::{self, App, Errand, Kind};
use super::{hand, procs, Link};
use sheen_apps::raw;
use sheen_apps::tasks::{Ask, LockInfo, Msg, Priority, ProcConn, Tasks};
use sheen_apps::ui::{Input, Out};
use sheen_apps::{Canvas, Palette, Picture};
use sheen_core::i18n::tr;
use sheen_core::rules::{BalanceTracker, ProcSample, RuleStore, RunawayAlert, RunawayTracker};
use sheen_core::trf;
use sheen_platform::{live_ops, locker, netproc, util, wins};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Acquire, Ordering::Relaxed, Ordering::Release};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const ID: &str = "Sheen.Tasks";
pub const LOCK_COPYDATA: usize = 0x544C_4B01;
const KEPT: &str = "tasks.json";

const RUNAWAY_SUSTAIN_SECS: u64 = 30;

struct TasksApp {
    t: Tasks,
    link: Link<Msg>,
    news: Receiver<Msg>,
    /// Wakes the one who measures before its second is over.
    now: Sender<()>,
    seen: Arc<AtomicBool>,
    gpu_index: Arc<AtomicUsize>,
    rules: Arc<Mutex<RuleStore>>,
    rules_gen: Arc<AtomicU64>,
    foreground_balance: Arc<AtomicBool>,
}

struct GuardCfg {
    enabled: bool,
    ram_gb: f32,
    cpu_pct: f32,
}

/// Measures once a second, but not while nobody can see it.
#[allow(clippy::too_many_arguments)]
fn measure(
    link: Link<Msg>,
    now: Receiver<()>,
    seen: Arc<AtomicBool>,
    gpu_index: Arc<AtomicUsize>,
    rules: Arc<Mutex<RuleStore>>,
    rules_gen: Arc<AtomicU64>,
    foreground_balance: Arc<AtomicBool>,
    guard_cfg: GuardCfg,
) {
    util::thread("measure", move || {
        let mut s = procs::Sampler::default();
        let mut applied_pids: HashMap<u32, String> = HashMap::new();
        let mut cached_rules = rules.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let mut seen_gen = rules_gen.load(Acquire);
        let mut runaway = RunawayTracker::new();
        let mut last_runaway: Option<RunawayAlert> = None;
        let mut balance = BalanceTracker::new();
        let started = Instant::now();
        let my_pid = std::process::id();

        loop {
            if seen.load(Relaxed) {
                s.gpu_index = gpu_index.load(Relaxed);
                let sample = s.read();

                let cur_gen = rules_gen.load(Acquire);
                let rules_changed = cur_gen != seen_gen;
                if rules_changed {
                    cached_rules = rules.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    seen_gen = cur_gen;
                }

                // Apply persisted ProcessRules to newly seen PIDs (and matching live PIDs after edits).
                let alive: HashSet<u32> = sample.procs.iter().map(|p| p.pid).collect();
                applied_pids.retain(|pid, _| alive.contains(pid));
                if !cached_rules.rules.is_empty() {
                    let mut changed_any = false;
                    for p in &sample.procs {
                        if p.vital || p.pid <= 4 || p.pid == my_pid {
                            continue;
                        }
                        let exe_key = if p.exe.is_empty() { p.name.as_str() } else { p.exe.as_str() };
                        let newly_seen = applied_pids.get(&p.pid).is_none_or(|prev| !prev.eq_ignore_ascii_case(exe_key));
                        if newly_seen || rules_changed {
                            if let Some(rule) = cached_rules.find(exe_key) {
                                if live_ops::apply_process_rule(p.pid, rule) {
                                    changed_any = true;
                                }
                            }
                            applied_pids.insert(p.pid, exe_key.to_string());
                        }
                    }
                    if changed_any {
                        procs::mark_eco_dirty();
                    }
                } else {
                    for p in &sample.procs {
                        let exe_key = if p.exe.is_empty() { p.name.as_str() } else { p.exe.as_str() };
                        applied_pids.entry(p.pid).or_insert_with(|| exe_key.to_string());
                    }
                }

                // Feed RunawayTracker and Foreground BalanceTracker.
                let fg_pid = procs::foreground_pid();
                let proc_samples: Vec<ProcSample> = sample
                    .procs
                    .iter()
                    .map(|p| ProcSample {
                        pid: p.pid,
                        exe: if p.exe.is_empty() { p.name.clone() } else { p.exe.clone() },
                        name: p.name.clone(),
                        ram_bytes: p.memory,
                        cpu_pct: p.cpu * 100.0,
                        vital: p.vital || p.pid <= 4 || p.pid == my_pid,
                    })
                    .collect();

                if guard_cfg.enabled {
                    let alert = runaway.update(&proc_samples, fg_pid, started.elapsed().as_secs(), guard_cfg.ram_gb, guard_cfg.cpu_pct, RUNAWAY_SUSTAIN_SECS);
                    if alert != last_runaway {
                        last_runaway = alert.clone();
                        link.send(Msg::Runaway(alert));
                    }
                } else if last_runaway.take().is_some() {
                    link.send(Msg::Runaway(None));
                }

                let restore_pid = |pid: u32| {
                    let restored_by_rule = proc_samples.iter().find(|ps| ps.pid == pid).and_then(|ps| cached_rules.find(&ps.exe)).is_some_and(|rule| live_ops::apply_process_rule(pid, rule));
                    if !restored_by_rule {
                        let _ = procs::set_priority(pid, Priority::Normal);
                    }
                };
                if foreground_balance.load(Relaxed) {
                    let plan = balance.update_with_rules(&proc_samples, fg_pid, &cached_rules);
                    for pid in plan.lower_pids {
                        let _ = procs::set_priority(pid, Priority::Below);
                    }
                    for pid in plan.restore_pids {
                        restore_pid(pid);
                    }
                } else {
                    for pid in balance.clear() {
                        restore_pid(pid);
                    }
                }

                link.send(Msg::Now(Box::new(sample)));
            }
            match now.recv_timeout(Duration::from_millis(1000)) {
                Err(RecvTimeoutError::Disconnected) => {
                    for pid in balance.clear() {
                        let _ = procs::set_priority(pid, Priority::Normal);
                    }
                    return;
                }
                Ok(()) => std::thread::sleep(Duration::from_millis(150)),
                Err(_) => {}
            }
        }
    });
}

impl TasksApp {
    fn answer(&mut self, a: Ask) -> Option<Errand> {
        let link = self.link.clone();
        let (ask, now) = (link.clone(), self.now.clone());
        // Something was done to processes: say what did not work, and measure again at once.
        let after = move |bad: usize, what: &str| {
            if bad > 0 {
                ask.send(Msg::Failed(trf!("{} needs administrator rights", what)));
            }
            let _ = now.send(());
        };
        match a {
            Ask::End(v) => util::thread("end", move || after(v.iter().filter(|p| procs::end(**p).is_err()).count(), tr("Ending this"))),
            Ask::EndTree(p) => util::thread("end", move || after(procs::tree(p).into_iter().filter(|p| procs::end(*p).is_err()).count(), tr("Ending all of this"))),
            Ask::Priority(v, to) => after(v.iter().filter(|p| procs::set_priority(**p, to).is_err()).count(), tr("Changing this")),
            Ask::Eco(v, on) => after(v.iter().filter(|p| procs::set_eco(**p, on).is_err()).count(), tr("Changing this")),
            Ask::Suspend(pid) => {
                let now = self.now.clone();
                util::thread("suspend", move || match procs::suspend(pid, true) {
                    Ok(()) => {
                        let _ = now.send(());
                    }
                    Err(e) => link.send(Msg::Failed(e)),
                })
            }
            Ask::Resume(pid) => {
                let now = self.now.clone();
                util::thread("resume", move || match procs::suspend(pid, false) {
                    Ok(()) => {
                        let _ = now.send(());
                    }
                    Err(e) => link.send(Msg::Failed(e)),
                })
            }
            Ask::GetAffinity(pid) => util::thread("affinity", move || match procs::get_affinity(pid) {
                Ok((proc_mask, sys_mask)) => link.send(Msg::Affinity { pid, proc_mask, sys_mask }),
                Err(_) => link.send(Msg::Failed(tr("Reading affinity needs administrator rights").into())),
            }),
            Ask::SetAffinity(v, mask) => util::thread("affinity", move || after(v.iter().filter(|p| procs::set_affinity(**p, mask).is_err()).count(), tr("Changing affinity"))),
            Ask::Connections(pid) => util::thread("connections", move || {
                let conns = netproc::connections()
                    .into_iter()
                    .filter(|c| c.pid == pid)
                    .map(|c| {
                        let proto = match c.proto {
                            netproc::Proto::Tcp => "TCP".into(),
                            netproc::Proto::Udp => "UDP".into(),
                        };
                        let remote = if c.remote_port == 0 && (c.remote_addr == "0.0.0.0" || c.remote_addr == "::" || c.remote_addr.is_empty()) {
                            "*:*".into()
                        } else {
                            format!("{}:{}", c.remote_addr, c.remote_port)
                        };
                        ProcConn { proto, local: format!("{}:{}", c.local_addr, c.local_port), remote, state: c.state.to_string() }
                    })
                    .collect();
                link.send(Msg::Connections(pid, conns));
            }),
            Ask::FindLocks(path) => util::thread("find-locks", move || match locker::who_locks(&path) {
                Ok(v) => {
                    let locks = v.into_iter().map(|l| LockInfo { vital: procs::is_vital(l.pid), pid: l.pid, name: l.name, exe: l.exe, kind: l.app_type }).collect();
                    link.send(Msg::Locks(path, locks));
                }
                Err(e) => link.send(Msg::Failed(e)),
            }),
            Ask::Show(pid) => {
                if let Some(x) = wins::Lister::default().list().into_iter().find(|x| x.pid == pid) {
                    wins::activate(x.hwnd);
                }
            }
            Ask::Reveal(p) => super::show_in_files(&p),
            Ask::Properties(p) => return Some(Box::new(move |h| hand::properties(h, &[p]))),
            Ask::Web(q) => {
                let e = sheen_core::config::Config::load(&crate::app::file("config.toml")).search.engine;
                util::open(&e.url(&q));
            }
            Ask::Say(s) => {
                return Some(Box::new(move |h| {
                    sheen_platform::clipboard::write(h, &sheen_platform::clipboard::Clip::Text(s));
                }))
            }
            Ask::Picture(exe) => util::thread("icon", move || {
                let p = sheen_platform::apps::icon(&exe, 48).map(|p| Picture::new(p.w, p.h, p.bgra));
                link.send(Msg::Picture(exe, p));
            }),
            Ask::Starts => util::thread("starts", move || link.send(Msg::Starts(procs::starts()))),
            Ask::SetStart(s, on) => util::thread("starts", move || {
                if sheen_core::in_store() {
                    link.send(Msg::Failed(tr("The version from the Store cannot change this. Windows can, under Settings > Apps > Startup").into()));
                } else if !procs::set_start(&s, on) {
                    link.send(Msg::Failed(tr("This could not be changed").into()));
                }
                link.send(Msg::Starts(procs::starts()));
            }),
            Ask::Slow => util::thread("slow", move || link.send(Msg::Slow(slow()))),
            Ask::Services => util::thread("services", move || link.send(Msg::Services(procs::services()))),
            Ask::SetService(n, on) => util::thread("services", move || {
                if !procs::set_service(&n, on) {
                    link.send(Msg::Failed(tr("Windows did not allow this").into()));
                }
                // It takes a moment, longer if somebody has to say yes first.
                for _ in 0..3 {
                    std::thread::sleep(Duration::from_millis(900));
                    link.send(Msg::Services(procs::services()));
                }
            }),
            Ask::SetServiceMode(n, mode) => util::thread("services", move || {
                if !procs::set_service_mode(&n, mode) {
                    link.send(Msg::Failed(tr("Changing service startup type needs administrator rights").into()));
                }
                link.send(Msg::Services(procs::services()));
            }),
            Ask::Gpu(idx) => {
                self.gpu_index.store(idx, Relaxed);
                let _ = self.now.send(());
            }
            Ask::Save(s) => {
                let _ = std::fs::write(crate::app::file(KEPT), s);
            }
            Ask::Run(line, admin) => util::thread("run", move || {
                let (exe, args) = raw::command(&line, |p| std::path::Path::new(p).exists());
                if !util::run(&exe, &args, admin) {
                    link.send(Msg::Failed(trf!("Windows cannot find {}", exe)));
                }
            }),
            Ask::Admin => {
                return Some(Box::new(|h| {
                    if let Ok(me) = std::env::current_exe() {
                        if util::run(&me.to_string_lossy(), "--tasks --again", true) {
                            unsafe {
                                let _ = PostMessageW(Some(util::hwnd(h)), WM_CLOSE, Default::default(), Default::default());
                            }
                        }
                    }
                }))
            }
            Ask::SaveRule(rule) => {
                let rules = self.rules.clone();
                let gen = self.rules_gen.clone();
                let now = self.now.clone();
                util::thread("save-rule", move || {
                    let store = {
                        let mut g = rules.lock().unwrap_or_else(|e| e.into_inner());
                        g.upsert(rule);
                        g.clone()
                    };
                    if let Err(e) = procs::save_rules(&store) {
                        link.send(Msg::Failed(trf!("Could not save process rule: {}", e)));
                    } else {
                        gen.fetch_add(1, Release);
                        link.send(Msg::Rules(store));
                        let _ = now.send(());
                    }
                });
            }
            Ask::DeleteRule(exe) => {
                let rules = self.rules.clone();
                let gen = self.rules_gen.clone();
                let now = self.now.clone();
                util::thread("delete-rule", move || {
                    let store = {
                        let mut g = rules.lock().unwrap_or_else(|e| e.into_inner());
                        g.remove(&exe);
                        g.clone()
                    };
                    if let Err(e) = procs::save_rules(&store) {
                        link.send(Msg::Failed(trf!("Could not save process rules: {}", e)));
                    } else {
                        gen.fetch_add(1, Release);
                        link.send(Msg::Rules(store));
                        let _ = now.send(());
                    }
                });
            }
            Ask::SetForegroundBalance(on) => {
                self.foreground_balance.store(on, Relaxed);
                let _ = self.now.send(());
            }
        }
        None
    }
}

/// What the bar wrote down, if it is meant to.
fn slow() -> Option<(Vec<sheen_core::slow::Slow>, i64)> {
    let on = sheen_core::config::Config::load(&crate::app::file("config.toml")).trying.slow;
    on.then(|| {
        let now = util::now();
        let mut v = sheen_core::slow::Watch::load(&crate::app::file(crate::jobs::SLOW), now).past;
        for s in &mut v {
            (s.from, s.to) = (util::to_local(s.from), util::to_local(s.to));
        }
        (v, util::to_local(now))
    })
}

impl App for TasksApp {
    fn title(&self) -> String {
        tr("Task Manager").into()
    }
    fn frame(&mut self, c: &mut dyn Canvas, i: &Input, p: &Palette, size: (f32, f32), scale: f32) -> Out {
        self.t.frame_scaled(c, i, p, size, scale)
    }
    fn hear(&mut self, now: f64) -> bool {
        let mut any = false;
        while let Ok(m) = self.news.try_recv() {
            self.t.hear(m, now);
            any = true;
        }
        any
    }
    fn errands(&mut self, _: isize, _: f64) -> Vec<Errand> {
        self.t.asks().into_iter().filter_map(|a| self.answer(a)).collect()
    }
    fn shown(&mut self, on: bool) {
        self.seen.store(on, Relaxed);
    }
    fn copy_data(&mut self, dw_data: usize, bytes: &[u8]) {
        if dw_data == LOCK_COPYDATA {
            if let Ok(path) = std::str::from_utf8(bytes) {
                if !path.is_empty() {
                    self.link.send(Msg::FindLock(path.to_string()));
                }
            }
        }
    }
}

pub fn run() -> windows::core::Result<()> {
    const CLASS: windows::core::PCWSTR = w!("SheenTasks");
    let mut args = std::env::args().skip(1);
    let mut lock_path: Option<String> = None;
    let mut again = false;
    while let Some(a) = args.next() {
        if a == "--again" {
            again = true;
        } else if a == "--locks" {
            lock_path = args.next();
        }
    }
    // One is enough. The one that was just started as administrator takes the place of the other.
    if !again {
        if let Ok(h) = unsafe { FindWindowW(CLASS, None) } {
            if let Some(ref p) = lock_path {
                let bytes = p.as_bytes();
                let cds = COPYDATASTRUCT { dwData: LOCK_COPYDATA, cbData: bytes.len() as u32, lpData: bytes.as_ptr() as _ };
                unsafe {
                    let _ = SendMessageW(h, WM_COPYDATA, Some(WPARAM(0)), Some(LPARAM((&raw const cds) as isize)));
                }
            }
            wins::activate(util::id(h));
            return Ok(());
        }
    }
    let kind = Kind { class: CLASS, app_id: ID, icon: 3, name: "Task Manager", size: (1120.0, 740.0), least: (560.0, 380.0), over: None };
    window::run(kind, move |win| {
        let (link, news) = Link::new(win);
        let (now, bell) = channel();
        let seen = Arc::new(AtomicBool::new(true));
        let gpu_index = Arc::new(AtomicUsize::new(0));
        let kept = std::fs::read_to_string(crate::app::file(KEPT)).unwrap_or_default();
        let cfg = sheen_core::config::Config::load(&crate::app::file("config.toml"));
        let initial_rules = procs::load_rules();
        let rules = Arc::new(Mutex::new(initial_rules.clone()));
        let rules_gen = Arc::new(AtomicU64::new(0));
        let mut t = Tasks::new(&kept);
        t.rules = initial_rules.clone();
        if !kept.contains("\"foreground_balance\"") {
            t.foreground_balance = cfg.general.foreground_balance;
        }
        let foreground_balance = Arc::new(AtomicBool::new(t.foreground_balance));
        let guard_cfg = GuardCfg { enabled: cfg.general.runaway_guard, ram_gb: cfg.general.runaway_ram_gb, cpu_pct: cfg.general.runaway_cpu_pct };
        measure(link.clone(), bell, seen.clone(), gpu_index.clone(), rules.clone(), rules_gen.clone(), foreground_balance.clone(), guard_cfg);
        link.send(Msg::Rules(initial_rules));
        link.send(Msg::Slow(slow()));
        if let Some(p) = lock_path {
            link.send(Msg::FindLock(p));
        }
        Box::new(TasksApp { t, link, news, now, seen, gpu_index, rules, rules_gen, foreground_balance })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sheen_apps::{Color, Rect, Text};

    struct RecordingCanvas {
        strokes: Vec<f32>,
    }
    impl Canvas for RecordingCanvas {
        fn fill(&mut self, _: Rect, _: f32, _: Color) {}
        fn gradient(&mut self, _: Rect, _: f32, _: &[(f32, Color)], _: bool) {}
        fn stroke(&mut self, _: Rect, _: f32, width: f32, _: Color) {
            self.strokes.push(width);
        }
        fn rim(&mut self, _: Rect, _: f32, width: f32, _: &[(f32, Color)]) {
            self.strokes.push(width);
        }
        fn light(&mut self, _: Rect, _: f32, _: (f32, f32), _: f32, _: Color, line: f32) {
            if line > 0.0 {
                self.strokes.push(line);
            }
        }
        fn circle(&mut self, _: f32, _: f32, _: f32, _: Color) {}
        fn arc(&mut self, _: f32, _: f32, _: f32, width: f32, _: (f32, f32), _: Color) {
            self.strokes.push(width);
        }
        fn chart(&mut self, _: Rect, _: &[f32], width: f32, _: Color, _: bool) {
            self.strokes.push(width);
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

    #[test]
    fn tasks_app_frame_forwards_dpi_scale_to_tasks() {
        let make_app = || {
            let (link, news) = Link::new(0);
            let (now, _bell) = channel();
            TasksApp {
                t: Tasks::new(""),
                link,
                news,
                now,
                seen: Arc::new(AtomicBool::new(true)),
                gpu_index: Arc::new(AtomicUsize::new(0)),
                rules: Arc::new(Mutex::new(RuleStore::default())),
                rules_gen: Arc::new(AtomicU64::new(0)),
                foreground_balance: Arc::new(AtomicBool::new(false)),
            }
        };
        let pal = Palette::new(true, sheen_core::color::rgb(0x7aa2f7), 0.25);
        let input = Input::default();
        let mut c1 = RecordingCanvas { strokes: vec![] };
        let mut c2 = RecordingCanvas { strokes: vec![] };
        let mut app1 = make_app();
        let mut app2 = make_app();
        let _ = app1.frame(&mut c1, &input, &pal, (1120.0, 740.0), 1.0);
        let _ = app2.frame(&mut c2, &input, &pal, (1120.0, 740.0), 2.0);
        assert!(c1.strokes.iter().any(|w| (*w - 1.0).abs() < 0.01), "expected 1px hairlines at 1x: {:?}", c1.strokes);
        assert!(c2.strokes.iter().any(|w| (*w - 0.5).abs() < 0.01), "expected 0.5 DIP hairlines at 2x HiDPI: {:?}", c2.strokes);
    }
}
