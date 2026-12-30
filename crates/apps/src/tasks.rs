//! The task manager: what runs, what it costs, and what starts by itself. The host measures; this decides and draws.
use crate::canvas::Picture;
use crate::text::{bytes, count, natural, rate, span, when};
use crate::ui::{g, id, nth, Hit, Input, Item, Key, Memory, Menu, Out, Part, Picked, Poke, Scroll, Ui};
pub use crate::LockInfo;
use crate::{rect, Canvas, Color, Palette, Rect};
use serde::{Deserialize, Serialize};
use sheen_core::edit::TextBox;
use sheen_core::i18n::{plural, tr, tr_ctx};
use sheen_core::rules::{ProcessRule, RuleStore, RunawayAlert, PRIORITY_ABOVE, PRIORITY_BELOW, PRIORITY_HIGH, PRIORITY_LOW, PRIORITY_NORMAL, PRIORITY_REALTIME};
use sheen_core::slow::{Full, Slow};
use sheen_core::trf;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Proc {
    pub pid: u32,
    pub parent: u32,
    pub exe: String,
    pub cmd: String,
    /// What the program calls itself, or the name of its file.
    pub name: String,
    /// The titles of its windows.
    pub windows: Vec<String>,
    pub hung: bool,
    /// 0–1 of the whole processor.
    pub cpu: f32,
    pub memory: u64,
    /// Bytes a second, read and written.
    pub disk: f64,
    pub gpu: f32,
    pub threads: u32,
    pub handles: u32,
    /// Slowed down on purpose.
    pub eco: bool,
    /// Current Windows process priority level (`0..=5`), if known.
    pub priority: Option<u8>,
    /// Suspended via NtSuspendProcess.
    pub suspended: bool,
    /// Windows itself; ending it ends everything.
    pub vital: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProcConn {
    pub proto: String,
    pub local: String,
    pub remote: String,
    pub state: String,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DiskNow {
    pub name: String,
    pub busy: f32,
    pub read: f64,
    pub write: f64,
    pub free: u64,
    pub total: u64,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NetNow {
    pub name: String,
    pub down: f64,
    pub up: f64,
    /// Bits a second the connection could do.
    pub speed: u64,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Now {
    pub procs: Vec<Proc>,
    pub cpu: f32,
    pub cores: Vec<f32>,
    pub cpu_name: String,
    /// GHz.
    pub clock: f32,
    pub memory: u64,
    pub memory_total: u64,
    pub committed: u64,
    pub commit_limit: u64,
    pub cached: u64,
    pub disks: Vec<DiskNow>,
    pub nets: Vec<NetNow>,
    /// Load of each kind of engine, the busiest first.
    pub gpu: Vec<(String, f32)>,
    pub gpu_name: String,
    pub gpu_memory: u64,
    pub gpu_total: u64,
    pub gpu_heat: Option<u32>,
    pub gpu_adapters: Vec<String>,
    pub gpu_index: usize,
    pub threads: u32,
    pub handles: u32,
    pub uptime: u64,
    pub admin: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Start {
    pub name: String,
    pub command: String,
    pub exe: String,
    /// Where Windows keeps it; the host understands this.
    pub key: String,
    pub on: bool,
    /// Only an administrator can change it.
    pub admin: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Service {
    pub name: String,
    pub title: String,
    pub pid: u32,
    pub running: bool,
    /// How it starts, in words.
    pub mode: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Priority {
    Realtime,
    High,
    Above,
    Normal,
    Below,
    Low,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceMode {
    Automatic,
    Delayed,
    Manual,
    Disabled,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    End(Vec<u32>),
    EndTree(u32),
    Priority(Vec<u32>, Priority),
    Eco(Vec<u32>, bool),
    Suspend(u32),
    Resume(u32),
    GetAffinity(u32),
    SetAffinity(Vec<u32>, usize),
    Connections(u32),
    FindLocks(String),
    Dump(u32),
    /// Bring its window forward.
    Show(u32),
    Reveal(String),
    Properties(String),
    Web(String),
    Say(String),
    Picture(String),
    Starts,
    SetStart(Start, bool),
    Services,
    Slow,
    SetService(String, bool),
    SetServiceMode(String, ServiceMode),
    Gpu(usize),
    Save(String),
    Run(String, bool),
    Admin,
    SaveRule(ProcessRule),
    DeleteRule(String),
    SetForegroundBalance(bool),
}
#[derive(Clone, Debug)]
pub enum Msg {
    Now(Box<Now>),
    Picture(String, Option<Arc<Picture>>),
    Starts(Vec<Start>),
    Services(Vec<Service>),
    /// What was full, in local time, and the time now. Nothing where that is not remembered.
    Slow(Option<(Vec<Slow>, i64)>),
    Affinity {
        pid: u32,
        proc_mask: usize,
        sys_mask: usize,
    },
    Dumped {
        pid: u32,
        result: Result<String, String>,
    },
    Connections(u32, Vec<ProcConn>),
    Locks(String, Vec<LockInfo>),
    FindLock(String),
    FocusPid(u32),
    Failed(String),
    Rules(RuleStore),
    Runaway(Option<RunawayAlert>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Page {
    #[default]
    Procs,
    Speed,
    Starts,
    Services,
    Locks,
    /// Only while that is remembered.
    Slow,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum By {
    Name,
    #[default]
    Cpu,
    Memory,
    Disk,
    Gpu,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeptTasks {
    pub page: Page,
    pub by: By,
    pub down: bool,
    pub open: Vec<String>,
    pub cores: bool,
    pub show_cmd: bool,
    pub gpu_index: usize,
    pub foreground_balance: bool,
}
impl Default for KeptTasks {
    fn default() -> Self {
        KeptTasks { page: Page::Procs, by: By::Cpu, down: true, open: vec![], cores: false, show_cmd: false, gpu_index: 0, foreground_balance: false }
    }
}
#[derive(Clone, Debug, PartialEq)]
enum Do {
    End,
    EndTree(u32),
    Set(Priority),
    Eco(bool),
    Suspend(u32),
    Resume(u32),
    Connections(u32),
    FindLocks,
    Affinity(u32),
    Dump(u32),
    Show(u32),
    Reveal(String),
    Properties(String),
    Web(String),
    Copy(String),
    Priorities,
    RuleMenu { exe: String, delete_key: String, eco: bool, priority: Option<u8>, has_rule: bool },
    SaveRule(ProcessRule),
    DeleteRule(String),
    ToggleForegroundBalance,
    RunawayEco(u32),
    RunawaySuspend(u32),
    RunawayEndTree(u32),
    RunawayDismiss(u32, String),
    ToggleCmd,
    Gpu(usize),
    Service(String, bool),
    ServiceModes(String, String),
    ServiceMode(String, ServiceMode),
}
/// All processes of one program.
#[derive(Clone, Debug, Default)]
struct Group {
    key: String,
    name: String,
    exe: String,
    procs: Vec<Proc>,
    app: bool,
    cpu: f32,
    memory: u64,
    disk: f64,
    gpu: f32,
}
enum Row {
    Head(&'static str, usize),
    Group(usize),
    Proc(usize, usize),
}

const KEEP: usize = 60;
const MAX_PICS: usize = 256;
const MAX_CONNS: usize = 64;
const MAX_HISTORY_KEYS: usize = 512;
const FIND: &str = "find";
const RUN: &str = "run";
const LOCK_PATH: &str = "lock_path";

#[derive(Clone, Debug)]
struct AffinityModal {
    pids: Vec<u32>,
    name: String,
    mask: usize,
    sys_mask: usize,
    born: f64,
}

pub struct Tasks {
    pub page: Page,
    pub rules: RuleStore,
    pub runaway: Option<RunawayAlert>,
    pub foreground_balance: bool,
    now: Rc<Now>,
    /// When the last numbers came.
    at: f64,
    came: f64,
    groups: Vec<Rc<Group>>,
    /// The pointer is on the list, or a menu belongs to one of its rows: rows stay where they are, whatever their numbers do.
    held: bool,
    /// Processes that ended meanwhile. Their rows stay too, or the ones below would move up under the pointer.
    ended: HashSet<u32>,
    open: HashSet<String>,
    chosen: Option<(String, u32)>,
    bring_chosen: bool,
    by: By,
    down: bool,
    scroll: [Scroll; 6],
    history: HashMap<String, VecDeque<f32>>,
    history_use: VecDeque<String>,
    what: String,
    cores: bool,
    show_cmd: bool,
    gpu_index: usize,
    pics: HashMap<String, Option<Arc<Picture>>>,
    pic_use: VecDeque<String>,
    starts: Option<Vec<Start>>,
    services: Option<Vec<Service>>,
    slow: Option<(Vec<Slow>, i64)>,
    conns_open: Option<u32>,
    conns: HashMap<u32, Vec<ProcConn>>,
    conns_use: VecDeque<u32>,
    conns_scroll: Scroll,
    lock_query: String,
    locks: Option<Vec<LockInfo>>,
    lock_loading: bool,
    lock_refresh_pids: HashSet<u32>,
    lock_scroll: Scroll,
    /// Where the pointer was, and until when everything is drawn as often as the screen can show it.
    pointer: (f32, f32),
    lively: f64,
    mem: Memory,
    menu: Option<Menu<Do>>,
    running: Option<(f64, bool)>,
    affinity: Option<AffinityModal>,
    last_priority: HashMap<String, u8>,
    dismissed_runaway: HashMap<u32, String>,
    say: Option<(String, f64)>,
    asks: Vec<Ask>,
}

impl Default for Tasks {
    fn default() -> Self {
        Self::new("")
    }
}

impl Tasks {
    pub fn new(keep: &str) -> Self {
        let kept: KeptTasks = serde_json::from_str(keep).unwrap_or_default();
        let mut asks = vec![];
        match kept.page {
            Page::Starts => asks.push(Ask::Starts),
            Page::Services => asks.push(Ask::Services),
            Page::Slow => asks.push(Ask::Slow),
            _ => {}
        }
        if kept.gpu_index > 0 {
            asks.push(Ask::Gpu(kept.gpu_index));
        }
        Tasks {
            page: kept.page,
            rules: RuleStore::default(),
            runaway: None,
            foreground_balance: kept.foreground_balance,
            now: Rc::default(),
            at: 0.0,
            came: 0.0,
            groups: vec![],
            held: false,
            ended: HashSet::new(),
            open: kept.open.into_iter().collect(),
            chosen: None,
            bring_chosen: false,
            by: kept.by,
            down: kept.down,
            scroll: Default::default(),
            history: HashMap::new(),
            history_use: VecDeque::new(),
            what: "cpu".into(),
            cores: kept.cores,
            show_cmd: kept.show_cmd,
            gpu_index: kept.gpu_index,
            pics: HashMap::new(),
            pic_use: VecDeque::new(),
            starts: None,
            services: None,
            slow: None,
            conns_open: None,
            conns: HashMap::new(),
            conns_use: VecDeque::new(),
            conns_scroll: Scroll::default(),
            lock_query: String::new(),
            locks: None,
            lock_loading: false,
            lock_refresh_pids: HashSet::new(),
            lock_scroll: Scroll::default(),
            pointer: (0.0, 0.0),
            lively: 0.0,
            mem: Memory::default(),
            menu: None,
            running: None,
            affinity: None,
            last_priority: HashMap::new(),
            dismissed_runaway: HashMap::new(),
            say: None,
            asks,
        }
    }
    fn save(&mut self) {
        let mut open: Vec<String> = self.open.iter().cloned().collect();
        open.sort();
        let kept =
            KeptTasks { page: self.page, by: self.by, down: self.down, open, cores: self.cores, show_cmd: self.show_cmd, gpu_index: self.gpu_index, foreground_balance: self.foreground_balance };
        self.asks.retain(|a| !matches!(a, Ask::Save(_)));
        self.asks.push(Ask::Save(serde_json::to_string(&kept).unwrap_or_default()));
    }
    pub fn asks(&mut self) -> Vec<Ask> {
        std::mem::take(&mut self.asks)
    }
    pub fn typing(&self) -> bool {
        self.mem.focus.is_some()
    }
    pub fn find_locks(&mut self, path: &str, now: f64) {
        let trimmed = path.trim().trim_matches('"').to_string();
        self.turn(Page::Locks, now);
        self.mem.boxes.insert(id(LOCK_PATH), TextBox::new(&trimmed));
        self.lock_refresh_pids.clear();
        if !trimmed.is_empty() {
            self.lock_query = trimmed.clone();
            self.lock_loading = true;
            self.locks = None;
            self.asks.push(Ask::FindLocks(trimmed));
        }
    }
    pub fn focus_pid(&mut self, pid: u32, now: f64) {
        self.turn(Page::Procs, now);
        if self.mem.boxes.get(&id(FIND)).is_some_and(|b| !b.text.is_empty()) {
            self.mem.boxes.insert(id(FIND), TextBox::default());
            self.group();
        }
        if let Some(g) = self.groups.iter().find(|g| g.procs.iter().any(|p| p.pid == pid)).cloned() {
            let sub_pid = if g.procs.len() > 1 {
                self.open.insert(g.key.clone());
                self.save();
                pid
            } else {
                0
            };
            self.chosen = Some((g.key.clone(), sub_pid));
            self.bring_chosen = true;
        }
    }
    pub fn hear(&mut self, m: Msg, t: f64) {
        match m {
            Msg::Now(n) => {
                let alive: HashMap<u32, &str> = n.procs.iter().map(|p| (p.pid, p.exe.as_str())).collect();
                self.dismissed_runaway.retain(|pid, exe| alive.get(pid).is_some_and(|cur| exe.is_empty() || cur.eq_ignore_ascii_case(exe)));
                if !n.procs.is_empty() && !self.lock_refresh_pids.is_empty() && !self.lock_loading {
                    let any_gone = self.locks.as_ref().is_some_and(|ls| ls.iter().any(|l| self.lock_refresh_pids.contains(&l.pid) && !alive.contains_key(&l.pid)));
                    self.lock_refresh_pids.retain(|pid| alive.contains_key(pid));
                    if any_gone && self.page == Page::Locks && !self.lock_query.is_empty() {
                        self.lock_loading = true;
                        self.asks.push(Ask::FindLocks(self.lock_query.clone()));
                    }
                }
                self.now = Rc::new(*n);
                self.at = t;
                self.remember();
                let was = std::mem::take(&mut self.groups);
                self.group();
                if self.held {
                    self.hold(was);
                }
            }
            Msg::Picture(k, p) => {
                self.touch_pic(&k);
                self.pics.insert(k, p);
            }
            Msg::Starts(v) => self.starts = Some(v),
            Msg::Services(v) => self.services = Some(v),
            Msg::Slow(v) => {
                self.slow = v;
                if self.slow.is_none() && self.page == Page::Slow {
                    self.page = Page::Procs;
                }
            }
            Msg::Affinity { pid, proc_mask, sys_mask } => {
                let name = self.now.procs.iter().find(|p| p.pid == pid).map_or_else(|| format!("PID {pid}"), |p| p.name.clone());
                let pids = {
                    let v = self.pids();
                    if v.contains(&pid) {
                        v
                    } else {
                        vec![pid]
                    }
                };
                self.affinity = Some(AffinityModal { pids, name, mask: proc_mask, sys_mask, born: t });
            }
            Msg::Dumped { result, .. } => match result {
                Ok(path) => self.say = Some((trf!("Saved dump: {}", path), t)),
                Err(e) => self.say = Some((e, t)),
            },
            Msg::Connections(pid, list) => {
                if let Some(pos) = self.conns_use.iter().position(|x| *x == pid) {
                    self.conns_use.remove(pos);
                }
                while self.conns.len() >= MAX_CONNS {
                    if let Some(old) = self.conns_use.pop_front() {
                        self.conns.remove(&old);
                    } else {
                        break;
                    }
                }
                self.conns_use.push_back(pid);
                self.conns.insert(pid, list);
            }
            Msg::Locks(path, list) => {
                self.lock_query = path;
                self.lock_loading = false;
                self.lock_refresh_pids.retain(|pid| list.iter().any(|l| l.pid == *pid));
                self.locks = Some(list);
                self.lock_scroll = Scroll::default();
            }
            Msg::FindLock(path) => self.find_locks(&path, t),
            Msg::FocusPid(pid) => self.focus_pid(pid, t),
            Msg::Failed(s) => {
                self.lock_loading = false;
                self.lock_refresh_pids.clear();
                self.say = Some((s, t));
            }
            Msg::Rules(store) => self.rules = store,
            Msg::Runaway(alert) => {
                self.runaway = alert.filter(|a| !self.dismissed_runaway.get(&a.pid).is_some_and(|exe| exe.eq_ignore_ascii_case(&a.exe)));
            }
        }
    }
    fn touch_pic(&mut self, k: &str) {
        if let Some(pos) = self.pic_use.iter().position(|x| x == k) {
            self.pic_use.remove(pos);
        }
        while self.pics.len() >= MAX_PICS {
            if let Some(old) = self.pic_use.pop_front() {
                self.pics.remove(&old);
            } else {
                break;
            }
        }
        self.pic_use.push_back(k.to_string());
    }
    fn remember(&mut self) {
        let n = &self.now;
        let part = |a: u64, b: u64| if b > 0 { a as f32 / b as f32 } else { 0.0 };
        let mut v = vec![("cpu".to_string(), n.cpu), ("memory".into(), part(n.memory, n.memory_total)), ("gpu".into(), n.gpu.first().map_or(0.0, |g| g.1))];
        v.extend(n.cores.iter().enumerate().map(|(i, c)| (format!("core {i}"), *c)));
        v.extend(n.disks.iter().map(|d| (format!("disk {}", d.name), d.busy)));
        for (idx, w) in n.nets.iter().enumerate() {
            let k = net_key(&n.nets, idx);
            v.push((format!("net {k}"), w.down as f32));
            v.push((format!("up {k}"), w.up as f32));
        }
        for (k, x) in v {
            if let Some(pos) = self.history_use.iter().position(|u| u == &k) {
                self.history_use.remove(pos);
            } else {
                while self.history.len() >= MAX_HISTORY_KEYS {
                    if let Some(old) = self.history_use.pop_front() {
                        self.history.remove(&old);
                    } else {
                        break;
                    }
                }
            }
            self.history_use.push_back(k.clone());
            let h = self.history.entry(k).or_default();
            h.push_back(x);
            while h.len() > KEEP {
                h.pop_front();
            }
        }
    }
    fn group(&mut self) {
        self.ended.clear();
        let mut v: Vec<Group> = vec![];
        let mut at: HashMap<String, usize> = HashMap::new();
        let q = self.mem.boxes.get(&id(FIND)).map_or(String::new(), |b| b.text.trim().to_lowercase());
        for p in &self.now.procs {
            if !q.is_empty()
                && !p.name.to_lowercase().contains(&q)
                && !p.exe.to_lowercase().contains(&q)
                && !p.cmd.to_lowercase().contains(&q)
                && !p.pid.to_string().starts_with(&q)
                && !p.windows.iter().any(|w| w.to_lowercase().contains(&q))
            {
                continue;
            }
            // Those that hide their file stand alone, by name.
            let key = if p.exe.is_empty() { p.name.clone() } else { p.exe.to_lowercase() };
            let n = *at.entry(key.clone()).or_insert_with(|| {
                v.push(Group { key, name: p.name.clone(), exe: p.exe.clone(), ..Default::default() });
                v.len() - 1
            });
            let g = &mut v[n];
            g.app |= !p.windows.is_empty();
            (g.cpu, g.memory, g.disk, g.gpu) = (g.cpu + p.cpu, g.memory + p.memory, g.disk + p.disk, g.gpu + p.gpu);
            g.procs.push(p.clone());
        }
        let (by, down) = (self.by, self.down);
        let order = |a: (&str, f32, u64, f64, f32), b: (&str, f32, u64, f64, f32)| {
            // Hundredths of a percent would make the list dance.
            let r = |v: f32| (v * 1000.0).round() as i64;
            let o = match by {
                By::Name => natural(a.0, b.0),
                By::Cpu => r(a.1).cmp(&r(b.1)),
                By::Memory => (a.2 >> 20).cmp(&(b.2 >> 20)),
                By::Disk => ((a.3 / 1e4) as i64).cmp(&((b.3 / 1e4) as i64)),
                By::Gpu => r(a.4).cmp(&r(b.4)),
            };
            (if down { o.reverse() } else { o }).then_with(|| b.2.cmp(&a.2)).then_with(|| natural(a.0, b.0))
        };
        for g in &mut v {
            g.gpu = g.gpu.min(1.0);
            g.procs.sort_by(|a, b| order((&a.name, a.cpu, a.memory, a.disk, a.gpu), (&b.name, b.cpu, b.memory, b.disk, b.gpu)));
        }
        v.sort_by(|a, b| b.app.cmp(&a.app).then_with(|| order((&a.name, a.cpu, a.memory, a.disk, a.gpu), (&b.name, b.cpu, b.memory, b.disk, b.gpu))));
        self.groups = v.into_iter().map(Rc::new).collect();
    }
    /// The rows of before, in their old order and with the new numbers. What is new goes to the very end.
    fn hold(&mut self, was: Vec<Rc<Group>>) {
        let mut new: HashMap<String, Group> = std::mem::take(&mut self.groups).into_iter().map(|g| (g.key.clone(), Rc::unwrap_or_clone(g))).collect();
        let fresh: Vec<String> = {
            let mut v: Vec<_> = new.values().filter(|g| was.iter().all(|w| w.key != g.key)).map(|g| (g.name.clone(), g.key.clone())).collect();
            v.sort();
            v.into_iter().map(|x| x.1).collect()
        };
        let mut out = vec![];
        for old in was {
            let mut g = new.remove(&old.key).unwrap_or_else(|| Group { key: old.key.clone(), name: old.name.clone(), exe: old.exe.clone(), ..Default::default() });
            g.app = old.app;
            let mut procs = std::mem::take(&mut g.procs);
            for p in &old.procs {
                match procs.iter().position(|q| q.pid == p.pid) {
                    Some(i) => g.procs.push(procs.remove(i)),
                    None => {
                        self.ended.insert(p.pid);
                        g.procs.push(Proc { pid: p.pid, name: p.name.clone(), exe: p.exe.clone(), ..Default::default() });
                    }
                }
            }
            g.procs.append(&mut procs);
            out.push(Rc::new(g));
        }
        for k in fresh {
            if let Some(mut g) = new.remove(&k) {
                g.app = false;
                out.push(Rc::new(g));
            }
        }
        self.groups = out;
    }
    fn rows(&self) -> Vec<Row> {
        let apps = self.groups.iter().filter(|g| g.app).count();
        let mut out = vec![];
        for (n, g) in self.groups.iter().enumerate() {
            if n == 0 && apps > 0 {
                out.push(Row::Head(tr("Apps"), apps));
            }
            if n == apps {
                out.push(Row::Head(tr("Background processes"), self.groups.len() - apps));
            }
            out.push(Row::Group(n));
            if self.open.contains(&g.key) && g.procs.len() > 1 {
                out.extend((0..g.procs.len()).map(|k| Row::Proc(n, k)));
            }
        }
        out
    }
    /// The processes that are chosen: one, or a whole program.
    fn pids(&self) -> Vec<u32> {
        let Some((key, pid)) = &self.chosen else { return vec![] };
        let Some(g) = self.groups.iter().find(|g| g.key == *key) else { return vec![] };
        g.procs.iter().filter(|p| (*pid == 0 || p.pid == *pid) && !self.ended.contains(&p.pid)).map(|p| p.pid).collect()
    }
    fn vital(&self) -> bool {
        let v = self.pids();
        self.now.procs.iter().any(|p| p.vital && v.contains(&p.pid))
    }
    fn is_vital_pid(&self, pid: u32) -> bool {
        pid <= 4 || self.now.procs.iter().any(|p| p.pid == pid && p.vital)
    }
    fn rule_for(&self, exe: &str, name: &str) -> Option<&ProcessRule> {
        if !exe.is_empty() {
            if let Some(r) = self.rules.find(exe) {
                return Some(r);
            }
        }
        if !name.is_empty() {
            self.rules.find(name)
        } else {
            None
        }
    }
    fn rule_key_for(&self, exe: &str, name: &str) -> String {
        if let Some(existing) = self.rule_for(exe, name) {
            return existing.exe.clone();
        }
        if !exe.is_empty() {
            crate::text::name_of(exe).to_string()
        } else {
            name.trim().to_string()
        }
    }
    fn act(&mut self, d: Do, ui: &Ui) {
        let v = self.pids();
        match d {
            Do::End if !v.is_empty() => {
                if self.vital() {
                    self.say = Some((tr("Windows needs this one to run").into(), ui.i.now));
                } else {
                    self.asks.push(Ask::End(v));
                }
            }
            Do::EndTree(p) => {
                if self.vital() || self.now.procs.iter().any(|x| x.pid == p && x.vital) {
                    self.say = Some((tr("Windows needs this one to run").into(), ui.i.now));
                } else {
                    self.asks.push(Ask::EndTree(p));
                }
            }
            Do::Set(p) => {
                if let Some((key, _)) = &self.chosen {
                    self.last_priority.insert(key.to_lowercase(), priority_to_u8(p));
                }
                self.asks.push(Ask::Priority(v, p));
            }
            Do::Eco(on) => self.asks.push(Ask::Eco(v, on)),
            Do::Suspend(p) => {
                if self.vital() || self.now.procs.iter().any(|x| x.pid == p && x.vital) || p <= 4 {
                    self.say = Some((tr("Windows needs this one to run").into(), ui.i.now));
                } else {
                    self.asks.push(Ask::Suspend(p));
                }
            }
            Do::Resume(p) => self.asks.push(Ask::Resume(p)),
            Do::Connections(p) => {
                self.conns_open = Some(p);
                self.conns_scroll = Scroll::default();
                self.asks.push(Ask::Connections(p));
            }
            Do::FindLocks => self.turn(Page::Locks, ui.i.now),
            Do::Affinity(p) => self.asks.push(Ask::GetAffinity(p)),
            Do::Dump(p) => self.asks.push(Ask::Dump(p)),
            Do::Show(p) => self.asks.push(Ask::Show(p)),
            Do::Reveal(p) => self.asks.push(Ask::Reveal(p)),
            Do::Properties(p) => self.asks.push(Ask::Properties(p)),
            Do::Web(s) => self.asks.push(Ask::Web(s)),
            Do::Copy(s) => self.asks.push(Ask::Say(s)),
            Do::ToggleCmd => {
                self.show_cmd ^= true;
                self.save();
            }
            Do::ToggleForegroundBalance => {
                self.foreground_balance ^= true;
                self.asks.push(Ask::SetForegroundBalance(self.foreground_balance));
                self.save();
            }
            Do::Gpu(idx) => {
                self.gpu_index = idx;
                self.asks.push(Ask::Gpu(idx));
                self.save();
            }
            Do::Priorities => {
                let at = self.menu.as_ref().map_or(ui.i.mouse, |m| m.at);
                let m = [
                    (tr("Realtime"), Priority::Realtime),
                    (tr("High"), Priority::High),
                    (tr("Above normal"), Priority::Above),
                    (tr("Normal"), Priority::Normal),
                    (tr("Below normal"), Priority::Below),
                    (tr("Low"), Priority::Low),
                ];
                self.menu = Some(Menu::new(at, m.into_iter().map(|(n, p)| Item::new(g::SPEED, n, Do::Set(p))).collect(), ui.i.now));
            }
            Do::RuleMenu { exe, delete_key, eco, priority, has_rule } => {
                let at = self.menu.as_ref().map_or(ui.i.mouse, |m| m.at);
                let cur_prio = priority.or(Some(if eco { PRIORITY_LOW } else { PRIORITY_NORMAL }));
                let items = vec![
                    Item::new(
                        g::LEAF,
                        tr("Always Below Normal + Eco"),
                        Do::SaveRule(ProcessRule { exe: exe.clone(), priority: Some(PRIORITY_BELOW), eco: Some(true), affinity: None, auto_balance: false }),
                    ),
                    Item::new(
                        g::SPEED,
                        tr("Always High Priority"),
                        Do::SaveRule(ProcessRule { exe: exe.clone(), priority: Some(PRIORITY_HIGH), eco: Some(false), affinity: None, auto_balance: false }),
                    ),
                    Item::new(g::PIN, tr("Save current Priority/Eco as rule"), Do::SaveRule(ProcessRule { exe, priority: cur_prio, eco: Some(eco), affinity: None, auto_balance: false })),
                    Item::new(g::DELETE, tr("Clear saved rule"), Do::DeleteRule(delete_key)).when(has_rule).apart(),
                ];
                self.menu = Some(Menu::new(at, items, ui.i.now));
            }
            Do::SaveRule(rule) => {
                if self.vital() || rule.exe.trim().is_empty() {
                    self.say = Some((tr("Windows needs this one to run").into(), ui.i.now));
                } else {
                    let label = rule.exe.clone();
                    self.rules.upsert(rule.clone());
                    self.asks.push(Ask::SaveRule(rule));
                    self.say = Some((trf!("Saved rule for {}", label), ui.i.now));
                }
            }
            Do::DeleteRule(exe) => {
                if self.rules.remove(&exe) {
                    self.asks.push(Ask::DeleteRule(exe.clone()));
                    self.say = Some((trf!("Cleared rule for {}", exe), ui.i.now));
                }
            }
            Do::RunawayEco(pid) => {
                if self.is_vital_pid(pid) {
                    self.say = Some((tr("Windows needs this one to run").into(), ui.i.now));
                } else {
                    self.asks.push(Ask::Eco(vec![pid], true));
                    self.runaway = None;
                }
            }
            Do::RunawaySuspend(pid) => {
                if self.is_vital_pid(pid) {
                    self.say = Some((tr("Windows needs this one to run").into(), ui.i.now));
                } else {
                    self.asks.push(Ask::Suspend(pid));
                    self.runaway = None;
                }
            }
            Do::RunawayEndTree(pid) => {
                if self.is_vital_pid(pid) {
                    self.say = Some((tr("Windows needs this one to run").into(), ui.i.now));
                } else {
                    self.asks.push(Ask::EndTree(pid));
                    self.runaway = None;
                }
            }
            Do::RunawayDismiss(pid, exe) => {
                self.dismissed_runaway.insert(pid, exe);
                self.runaway = None;
            }
            Do::Service(s, on) => self.asks.push(Ask::SetService(s, on)),
            Do::ServiceModes(name, cur) => {
                let at = self.menu.as_ref().map_or(ui.i.mouse, |m| m.at);
                let modes =
                    [(tr("Automatic"), ServiceMode::Automatic), (tr("Automatic (Delayed)"), ServiceMode::Delayed), (tr("Manual"), ServiceMode::Manual), (tr("Disabled"), ServiceMode::Disabled)];
                let items = modes.into_iter().map(|(label, mode)| Item::new(if cur == label { g::CHECK } else { ' ' }, label, Do::ServiceMode(name.clone(), mode))).collect();
                self.menu = Some(Menu::new(at, items, ui.i.now));
            }
            Do::ServiceMode(name, mode) => self.asks.push(Ask::SetServiceMode(name, mode)),
            _ => {}
        }
    }
    fn pages(&self) -> Vec<Page> {
        let mut v = vec![Page::Procs, Page::Speed, Page::Starts, Page::Services, Page::Locks];
        v.extend(self.slow.is_some().then_some(Page::Slow));
        v
    }
    fn turn(&mut self, p: Page, now: f64) {
        if self.page != p {
            (self.page, self.came) = (p, now);
            match p {
                Page::Starts => self.asks.push(Ask::Starts),
                Page::Services => self.asks.push(Ask::Services),
                Page::Slow => self.asks.push(Ask::Slow),
                _ => {}
            }
            self.save();
        }
    }

    pub fn frame(&mut self, c: &mut dyn Canvas, i: &Input, p: &Palette, size: (f32, f32)) -> Out {
        self.frame_scaled(c, i, p, size, 1.0)
    }

    pub fn frame_scaled(&mut self, c: &mut dyn Canvas, i: &Input, p: &Palette, size: (f32, f32), scale: f32) -> Out {
        let mut mem = std::mem::take(&mut self.mem);
        let mut ui = Ui::new(c, i, &mut mem, p, size).with_scale(scale);
        ui.live = self.menu.is_none() && self.running.is_none() && self.affinity.is_none();
        if ui.live {
            self.keys(&mut ui);
        }
        let mut a = rect(10.0, 0.0, size.0 - 20.0, size.1 - 10.0);
        ui.glass();
        let top = a.cut_top(56.0);
        let side = a.cut_left(188.0);
        a.cut_left(10.0);
        self.draw_top(&mut ui, top);
        self.draw_side(&mut ui, side);
        ui.card(a, 16.0);
        let t = ui.since(self.came, 0.28);
        ui.clip(a);
        ui.c.layer(t);
        let b = a.offset(0.0, (1.0 - t) * 12.0);
        match self.page {
            Page::Procs => self.draw_procs(&mut ui, b),
            Page::Speed => self.draw_speed(&mut ui, b),
            Page::Starts => self.draw_starts(&mut ui, b),
            Page::Services => self.draw_services(&mut ui, b),
            Page::Locks => self.draw_locks(&mut ui, b),
            Page::Slow => self.draw_slow(&mut ui, b),
        }
        ui.c.unlayer();
        ui.unclip();
        if self.running.is_some() {
            ui.live = true;
            self.draw_run(&mut ui, size);
        }
        if self.affinity.is_some() {
            ui.live = self.menu.is_none();
            self.draw_affinity(&mut ui, size);
        }
        if let Some(mut m) = self.menu.take() {
            ui.live = true;
            match m.run(&mut ui) {
                Picked::Nothing => self.menu = Some(m),
                Picked::Gone => {}
                Picked::One(d) => {
                    let at = m.at;
                    self.act(d, &ui);
                    if let Some(n) = &mut self.menu {
                        n.at = at;
                    }
                }
            }
            ui.out.moving = true;
        }
        if let Some((s, at)) = self.say.clone() {
            let k = ui.since(at, 0.2);
            if i.now - at > 4.5 {
                self.say = None;
            } else {
                let w = (ui.width(&s, 13.0, 500) + 44.0).min(size.0 - 40.0);
                let b = rect((size.0 - w) / 2.0, size.1 - 64.0 + (1.0 - k) * 10.0, w, 38.0);
                ui.c.layer(k);
                ui.float(b, 19.0);
                ui.say_mid(&s, b.inset(14.0, 0.0), 13.0, 500, p.text);
                ui.c.unlayer();
                ui.again(at + 4.51);
            }
        }
        let mut out = ui.finish();
        if i.mouse != self.pointer || i.wheel != 0.0 || !i.keys.is_empty() || i.down[0] || i.now - self.came < 0.4 {
            (self.pointer, self.lively) = (i.mouse, i.now + 0.6);
        }
        // While nobody touches it only numbers and lines creep along, and thirty pictures a second are plenty for that. Half
        // of that when the user works in another window.
        if out.moving && i.now > self.lively && self.menu.is_none() && self.running.is_none() {
            out.moving = false;
            out.at = Some(out.at.unwrap_or(f64::MAX).min(i.now + if i.focused { 1.0 / 30.0 } else { 1.0 / 15.0 }));
        }
        let started = std::mem::take(&mut self.mem);
        mem.boxes.extend(started.boxes);
        mem.focus = started.focus.or(mem.focus);
        self.mem = mem;
        out
    }
    fn keys(&mut self, ui: &mut Ui) {
        let ctrl = ui.i.ctrl && !ui.i.alt;
        for k in ui.i.keys.clone() {
            match k {
                Key::Char('F') if ctrl => ui.m.focus = Some(id(FIND)),
                Key::Char(c @ '1'..='6') if ctrl => {
                    if let Some(p) = self.pages().get(c as usize - '1' as usize) {
                        self.turn(*p, ui.i.now);
                    }
                }
                Key::Tab if ctrl => {
                    let all = self.pages();
                    let n = all.iter().position(|p| *p == self.page).unwrap_or(0);
                    self.turn(all[(n + if ui.i.shift { all.len() - 1 } else { 1 }) % all.len()], ui.i.now);
                }
                _ if ui.m.focus.is_some() => {}
                Key::Escape if self.conns_open.is_some() => self.conns_open = None,
                Key::Delete => self.act(Do::End, ui),
                Key::Char('N') if ctrl => self.ask_run(ui),
                Key::Up | Key::Down if self.page == Page::Procs => {
                    let mut y = 4.0f32;
                    let mut rows = vec![];
                    for r in self.rows() {
                        let h = match r {
                            Row::Head(..) => 34.0,
                            Row::Group(_) => 38.0,
                            Row::Proc(..) => 32.0,
                        };
                        match r {
                            Row::Head(..) => {}
                            Row::Group(n) => rows.push((self.groups[n].key.clone(), 0u32, y, h)),
                            Row::Proc(n, k) => rows.push((self.groups[n].key.clone(), self.groups[n].procs[k].pid, y, h)),
                        }
                        y += h;
                    }
                    let at = rows.iter().position(|(key, pid, _, _)| self.chosen.as_ref().is_some_and(|c| c.0 == *key && c.1 == *pid));
                    let to = match (at, k) {
                        (None, _) => 0,
                        (Some(n), Key::Up) => n.saturating_sub(1),
                        (Some(n), _) => (n + 1).min(rows.len().saturating_sub(1)),
                    };
                    if let Some((key, pid, ry, rh)) = rows.get(to) {
                        self.chosen = Some((key.clone(), *pid));
                        let view_h = (ui.size.1 - 164.0).max(1.0);
                        let (show_y, show_h) = if to == 0 { (0.0, *ry + *rh) } else { (*ry, *rh + 8.0) };
                        self.scroll[0].show(show_y, show_h, view_h);
                    }
                }
                Key::Left | Key::Right => {
                    if let Some((key, _)) = &self.chosen {
                        if k == Key::Right {
                            self.open.insert(key.clone());
                        } else {
                            self.open.remove(key);
                        }
                        self.save();
                    }
                }
                _ => {}
            }
        }
    }
    fn ask_run(&mut self, ui: &mut Ui) {
        self.running = Some((ui.i.now, false));
        ui.m.boxes.insert(id(RUN), TextBox::default());
        ui.m.focus = Some(id(RUN));
    }

    fn draw_top(&mut self, ui: &mut Ui, r: Rect) {
        let a = ui.frame(rect(0.0, 0.0, ui.size.0, 56.0));
        ui.say(tr("Task Manager"), rect(r.x + 14.0, r.y, 180.0, r.h), 15.0, 600, ui.p.text);
        let w = (a.right() - 330.0 - 210.0).clamp(140.0, 340.0);
        let find = rect((ui.size.0 - w) / 2.0, r.y + 11.0, w, 34.0);
        ui.card(find, 12.0);
        let mut q = find.inset(12.0, 0.0);
        ui.c.icon(g::SEARCH, q.cut_left(16.0), 13.5, ui.p.dim);
        q.cut_left(8.0);
        let i = id(FIND);
        if !ui.typed(i).is_empty() {
            let x = q.cut_right(24.0).center(22.0, 22.0);
            if ui.icon_button("unfind", x, g::CLOSE, "", true) {
                ui.m.boxes.remove(&i);
                self.regroup(ui);
            }
        }
        let t = ui.field(i, q, tr("Name, file or number"), 13.0);
        if t.escape {
            ui.m.boxes.remove(&i);
            ui.m.focus = None;
        }
        if t.changed || t.escape {
            self.regroup(ui);
            if !matches!(self.page, Page::Procs | Page::Services | Page::Starts) {
                self.turn(Page::Procs, ui.i.now);
            }
        }
    }
    /// The filter is with `ui` while we draw.
    fn regroup(&mut self, ui: &Ui) {
        self.mem.boxes.insert(id(FIND), TextBox::new(ui.typed(id(FIND))));
        self.group();
        self.mem.boxes.clear();
    }
    fn draw_side(&mut self, ui: &mut Ui, side: Rect) {
        let mut a = rect(side.x, side.y + 2.0, side.w, side.h);
        let remembered = self.slow.is_some();
        for (n, (p, gl, name)) in [
            (Page::Procs, g::APPS, tr("Processes")),
            (Page::Speed, g::SPEED, tr_ctx("Performance|page", "Performance")),
            (Page::Starts, g::POWER, tr("Startup apps")),
            (Page::Services, g::SERVICE, tr("Services")),
            (Page::Locks, g::LINK, tr("File locks")),
            (Page::Slow, g::CLOCK, tr_ctx("What slowed my PC?|page", "What slowed my PC?")),
        ]
        .into_iter()
        .filter(|p| p.0 != Page::Slow || remembered)
        .enumerate()
        {
            let r = a.cut_top(40.0).inset(1.0, 2.0);
            let i = nth(id("page"), n);
            let on = self.page == p;
            let h = ui.hit(i, r);
            ui.part(i, r, Part::Tab(on), || name.into());
            ui.glow(i, r, 11.0, h, on);
            let m = ui.go(nth(i, 1), on as u8 as f32, 18.0);
            ui.c.fill(rect(r.x + 3.0, r.cy() - 9.0 * m, 3.0, 18.0 * m), 1.5, ui.p.accent.alpha(m));
            let mut q = r.inset(14.0, 0.0);
            ui.c.icon(gl, q.cut_left(18.0), 15.5, if on { ui.p.accent } else { ui.p.dim });
            q.cut_left(11.0);
            ui.say(name, q, 13.0, if on { 600 } else { 400 }, ui.p.text);
            if h.click {
                self.turn(p, ui.i.now);
            }
        }
        a.cut_top(14.0);
        // The four that matter, always in sight.
        let n = self.now.clone();
        let part = |a: u64, b: u64| if b > 0 { a as f32 / b as f32 } else { 0.0 };
        let mut v = vec![("cpu".to_string(), tr("CPU"), n.cpu), ("memory".into(), tr("Memory"), part(n.memory, n.memory_total))];
        if !n.gpu_name.is_empty() {
            v.push(("gpu".into(), tr("GPU"), n.gpu.first().map_or(0.0, |g| g.1)));
        }
        if let Some(d) = n.disks.iter().max_by(|a, b| a.busy.total_cmp(&b.busy)) {
            v.push((format!("disk {}", d.name), tr("Disk"), d.busy));
        }
        // The page about performance has them already.
        if self.page == Page::Speed {
            v.clear();
        }
        for (k, name, x) in v {
            if a.h < 118.0 {
                break;
            }
            let r = a.cut_top(56.0).inset(1.0, 3.0);
            let i = nth(id("mini"), id(&k) as usize);
            let h = ui.hit(i, r);
            ui.part(i, r, Part::Button, || format!("{name}, {:.0}%", x * 100.0));
            ui.c.fill(r, 12.0, ui.p.card);
            ui.top_sheen(r, 12.0);
            ui.glow(i, r, 12.0, h, false);
            ui.lit(r, 12.0, 0.6);
            let x = ui.go(nth(i, 1), x, 6.0);
            self.graph(ui, rect(r.x + 1.0, r.y + 16.0, r.w - 2.0, r.h - 17.0), &k, 1.0, load(ui.p, x), 1.5);
            ui.say(name, rect(r.x + 12.0, r.y + 5.0, 100.0, 20.0), 12.0, 500, ui.p.dim);
            ui.say_right(&pct(x), rect(r.x, r.y + 5.0, r.w - 12.0, 20.0), 12.5, 600, ui.p.text);
            if h.click {
                self.what = k;
                self.turn(Page::Speed, ui.i.now);
            }
        }
        let mut b = rect(side.x, side.bottom() - 44.0, side.w, 40.0);
        if !self.now.admin && self.at > 0.0 {
            let w = ui.width(tr("Run as administrator"), 12.5, 500);
            if w + 50.0 < b.w {
                let (_, c) = ui.chip("admin", b.x + 1.0, b.y + 4.0, Some(g::SHIELD), tr("Run as administrator"), false, false);
                if c {
                    self.asks.push(Ask::Admin);
                }
            }
        }
        b.cut_top(0.0);
    }

    fn icon_of(&mut self, exe: &str) -> Option<Arc<Picture>> {
        if exe.is_empty() {
            return None;
        }
        if let Some(p) = self.pics.get(exe).cloned() {
            self.touch_pic(exe);
            return p;
        }
        self.touch_pic(exe);
        self.pics.insert(exe.into(), None);
        self.asks.push(Ask::Picture(exe.into()));
        None
    }
    fn columns(&self, r: Rect) -> ([Rect; 5], Rect, Rect) {
        let mut a = rect(r.x + 16.0, r.y, r.w - 40.0, r.h);
        let mut out = [rect(0.0, r.y, 0.0, r.h); 5];
        for n in (1..5).rev() {
            let w = [0.0, 78.0, 96.0, 96.0, 78.0][n];
            if a.w - w > 200.0 {
                out[n] = a.cut_right(w);
                a.cut_right(4.0);
            }
        }
        let cmd_col = if self.show_cmd && a.w > 380.0 {
            let w = (a.w * 0.42).clamp(140.0, 280.0);
            let r = a.cut_right(w);
            a.cut_right(8.0);
            r
        } else {
            rect(0.0, r.y, 0.0, r.h)
        };
        out[0] = a;
        (out, a, cmd_col)
    }
    fn draw_procs(&mut self, ui: &mut Ui, r: Rect) {
        let mut a = r;
        let mut bar = a.cut_top(48.0);
        // What can be done with the one that is chosen.
        let v = self.pids();
        let compact_bar = bar.w < if v.is_empty() { 560.0 } else { 860.0 };
        let mut x = bar.x + 9.0;
        let max_x = bar.right() - 8.0;
        let (w, c) = ui.chip("runnew", x, bar.y + 8.0, Some(g::ADD), if compact_bar { tr("Run") } else { tr("Run new task") }, false, false);
        if c {
            self.ask_run(ui);
        }
        x += w + 6.0;
        let (wc, c) = ui.chip("cmdcol", x, bar.y + 8.0, Some(g::TERMINAL), if compact_bar { tr("Cmd") } else { tr("Command line") }, false, self.show_cmd);
        if c {
            self.act(Do::ToggleCmd, ui);
        }
        x += wc + 6.0;
        let (wl, c) = ui.chip("findlock", x, bar.y + 8.0, Some(g::LINK), if compact_bar { tr("Locks") } else { tr("Find file lock") }, false, false);
        if c {
            self.act(Do::FindLocks, ui);
        }
        x += wl + 6.0;
        let (wb, c) = ui.chip("fgbalance", x, bar.y + 8.0, Some(g::SPEED), if compact_bar { tr("Balance") } else { tr("Foreground balance") }, false, self.foreground_balance);
        if c {
            self.act(Do::ToggleForegroundBalance, ui);
        }
        x += wb + 6.0;
        let eco = !v.is_empty() && self.now.procs.iter().filter(|p| v.contains(&p.pid)).all(|p| p.eco);
        if !v.is_empty() {
            let label = if v.len() > 1 {
                if compact_bar {
                    trf!("End ({})", v.len())
                } else {
                    trf!("End {} processes", v.len())
                }
            } else if compact_bar {
                tr("End").into()
            } else {
                tr("End task").into()
            };
            let (w2, c) = ui.chip("end", x, bar.y + 8.0, Some(g::STOP), &label, false, true);
            if c {
                self.act(Do::End, ui);
            }
            x += w2 + 6.0;
            if x + 64.0 < max_x {
                let eco_lbl = if compact_bar {
                    if eco {
                        tr("Full")
                    } else {
                        tr("Eco")
                    }
                } else if eco {
                    tr("Full speed")
                } else {
                    tr("Efficiency mode")
                };
                let (w3, c) = ui.chip("eco", x, bar.y + 8.0, Some(g::LEAF), eco_lbl, false, false);
                if c {
                    self.act(Do::Eco(!eco), ui);
                }
                x += w3 + 6.0;
            }
            if let Some(&first_pid) = v.first().filter(|&&pid| pid > 0 && x + 70.0 < max_x) {
                let (w4, c) = ui.chip("ports", x, bar.y + 8.0, Some(g::NETWORK), if compact_bar { tr("Ports") } else { tr("Network ports") }, false, self.conns_open == Some(first_pid));
                if c {
                    if self.conns_open == Some(first_pid) {
                        self.conns_open = None;
                    } else {
                        self.act(Do::Connections(first_pid), ui);
                    }
                }
                x += w4 + 6.0;
            }
        }
        bar.cut_right(18.0);
        let proc_count_text = plural(self.now.procs.len() as u64, "process", "processes", ["proces", "procesy", "procesów"]);
        if x + ui.width(&proc_count_text, 12.0, 400) + 12.0 <= bar.right() {
            ui.say_right(&proc_count_text, bar, 12.0, 400, ui.p.faint);
        }
        if let Some(alert) = self.runaway.clone() {
            let banner_slot = a.cut_top(54.0);
            self.draw_runaway_banner(ui, banner_slot, &alert);
        }
        // The head: the whole computer above each column.
        let head = a.cut_top(50.0);
        let (c, _, cmd_col) = self.columns(head);
        let n = &self.now;
        let part = |a: u64, b: u64| if b > 0 { a as f32 / b as f32 } else { 0.0 };
        let disk = n.disks.iter().map(|d| d.busy).fold(0.0, f32::max);
        let whole = [0.0, n.cpu, part(n.memory, n.memory_total), disk, n.gpu.first().map_or(0.0, |g| g.1)];
        for (k, (name, by)) in [(tr("Name"), By::Name), (tr("CPU"), By::Cpu), (tr("Memory"), By::Memory), (tr("Disk"), By::Disk), (tr("GPU"), By::Gpu)].into_iter().enumerate() {
            if c[k].w < 20.0 {
                continue;
            }
            let i = nth(id("by"), k);
            let b = c[k].inset(-2.0, 2.0);
            let h = ui.hit(i, b);
            ui.part(i, b, Part::Button, || if k == 0 { format!("{} {name}", tr("Sort by")) } else { format!("{} {name}, {:.0}%", tr("Sort by"), whole[k] * 100.0) });
            ui.glow(i, b, 9.0, h, false);
            let on = self.by == by;
            if k == 0 {
                ui.say(name, rect(b.x + 4.0, b.y + 22.0, b.w, 20.0), 12.0, if on { 600 } else { 400 }, if on { ui.p.text } else { ui.p.dim });
            } else {
                let x = ui.go(nth(i, 1), whole[k], 6.0);
                ui.say_right(&pct(x), rect(b.x, b.y + 3.0, b.w - 10.0, 22.0), 15.0, 600, if x > 0.85 { load(ui.p, x) } else { ui.p.text });
                ui.say_right(name, rect(b.x, b.y + 24.0, b.w - 10.0, 18.0), 11.5, if on { 600 } else { 400 }, if on { ui.p.accent } else { ui.p.dim });
            }
            if h.click {
                (self.by, self.down) = (by, if on { !self.down } else { by != By::Name });
                self.regroup(ui);
                self.save();
                ui.out.moving = true;
            }
        }
        if cmd_col.w > 40.0 {
            ui.say(tr("Command line"), rect(cmd_col.x, cmd_col.y + 22.0, cmd_col.w, 20.0), 12.0, 400, ui.p.dim);
        }
        ui.c.fill(rect(a.x + 1.0, a.y - 1.0, a.w - 2.0, 1.0), 0.0, ui.p.line);
        let conns_panel = if self.conns_open.is_some() && a.h > 260.0 {
            let h = (a.h * 0.36).clamp(150.0, 230.0);
            let p = a.cut_bottom(h);
            a.cut_bottom(8.0);
            Some(p)
        } else {
            None
        };
        const H: f32 = 38.0;
        let rows = self.rows();
        if std::mem::take(&mut self.bring_chosen) {
            let mut ry = 4.0f32;
            for row in &rows {
                let rh = match row {
                    Row::Head(..) => 34.0,
                    Row::Group(_) => H,
                    Row::Proc(..) => 32.0,
                };
                let match_row = match row {
                    Row::Group(n) => self.chosen.as_ref().is_some_and(|c| c.0 == self.groups[*n].key && c.1 == 0),
                    Row::Proc(n, k) => self.chosen.as_ref().is_some_and(|c| c.0 == self.groups[*n].key && c.1 == self.groups[*n].procs[*k].pid),
                    Row::Head(..) => false,
                };
                if match_row {
                    self.scroll[0].show(ry, rh + 8.0, a.h.max(1.0));
                    break;
                }
                ry += rh;
            }
        }
        self.held = self.menu.is_some() || ui.i.inside && a.contains(ui.i.mouse.0, ui.i.mouse.1);
        ui.clip(a);
        let at = self.scroll[0].at;
        let mut y = a.y + 4.0 - at;
        let mut total = 12.0;
        let mut menu = None;
        for row in &rows {
            let h = match row {
                Row::Head(..) => 34.0,
                Row::Group(_) => H,
                Row::Proc(..) => 32.0,
            };
            total += h;
            let r = rect(a.x, y, a.w, h);
            y += h;
            if r.bottom() < a.y || r.y > a.bottom() {
                continue;
            }
            match row {
                Row::Head(s, n) => {
                    ui.say(&format!("{s}  {n}"), rect(r.x + 18.0, r.y + 6.0, 200.0, r.h - 6.0), 12.0, 600, ui.p.faint);
                }
                Row::Group(n) => {
                    let g = self.groups[*n].clone();
                    let many = g.procs.len() > 1;
                    let alive = g.procs.iter().filter(|p| !self.ended.contains(&p.pid)).count();
                    let title = if alive == 0 { Some(tr("Ended").into()) } else { g.procs.iter().find_map(|p| p.windows.first().cloned()) };
                    let cmd = g.procs.iter().find(|p| !p.cmd.is_empty()).map_or("", |p| p.cmd.as_str());
                    let hung = g.procs.iter().any(|p| p.hung);
                    let eco = g.procs.iter().all(|p| p.eco);
                    let suspended = g.procs.iter().all(|p| p.suspended);
                    let badge = self.rule_for(&g.exe, &g.name).map(rule_badge);
                    let h = self.draw_row(
                        ui,
                        r,
                        (&g.key, 0),
                        Line {
                            name: &g.name,
                            sub: title.as_deref(),
                            exe: &g.exe,
                            cmd,
                            rule: badge.as_deref(),
                            count: if alive > 1 { alive } else { 0 },
                            load: (g.cpu, g.memory, g.disk, g.gpu),
                            hung,
                            eco,
                            suspended,
                            deep: false,
                        },
                    );
                    let fold = rect(r.x + 8.0, r.y, 24.0, r.h);
                    if many {
                        let open = self.open.contains(&g.key);
                        let t = ui.go(nth(id("fold"), id(&g.key) as usize), open as u8 as f32, 18.0);
                        ui.c.icon(if t > 0.5 { crate::ui::g::DOWN } else { crate::ui::g::RIGHT }, fold, 9.0, ui.p.dim);
                    }
                    if h.click || h.double {
                        if many && (h.double || fold.contains(ui.i.mouse.0, ui.i.mouse.1)) {
                            if !self.open.remove(&g.key) {
                                self.open.insert(g.key.clone());
                            }
                            self.save();
                        }
                        self.chosen = Some((g.key.clone(), 0));
                    }
                    if h.right {
                        self.chosen = Some((g.key.clone(), 0));
                        let live = || g.procs.iter().filter(|p| !self.ended.contains(&p.pid));
                        menu = live().find(|p| !p.windows.is_empty()).or(live().next()).cloned();
                    }
                }
                Row::Proc(n, k) => {
                    let (key, p) = (self.groups[*n].key.clone(), self.groups[*n].procs[*k].clone());
                    let name = p.windows.first().cloned().unwrap_or_else(|| p.name.clone());
                    let ended = self.ended.contains(&p.pid);
                    let sub = if ended { tr("Ended").to_string() } else { format!("{}", p.pid) };
                    let h = self.draw_row(
                        ui,
                        r,
                        (&key, p.pid),
                        Line {
                            name: &name,
                            sub: Some(&sub),
                            exe: "",
                            cmd: &p.cmd,
                            rule: None,
                            count: 0,
                            load: (p.cpu, p.memory, p.disk, p.gpu),
                            hung: p.hung,
                            eco: p.eco,
                            suspended: p.suspended,
                            deep: true,
                        },
                    );
                    if h.click {
                        self.chosen = Some((key.clone(), p.pid));
                    }
                    if h.right {
                        self.chosen = Some((key, p.pid));
                        menu = (!ended).then_some(p);
                    }
                }
            }
        }
        if rows.is_empty() && self.at > 0.0 {
            ui.say_mid(tr("Nothing like that is running"), rect(a.x, a.y + 60.0, a.w, 24.0), 14.0, 500, ui.p.dim);
        }
        let mut s = self.scroll[0];
        s.run(ui, "procs", a, total);
        self.scroll[0] = s;
        ui.unclip();
        if let (Some(pid), Some(panel)) = (self.conns_open, conns_panel) {
            self.draw_connections_panel(ui, panel, pid);
        }
        if let Some(p) = menu {
            let v = self.pids();
            let eco = !v.is_empty() && self.now.procs.iter().filter(|x| v.contains(&x.pid)).all(|x| x.eco);
            let suspended = !v.is_empty() && self.now.procs.iter().filter(|x| v.contains(&x.pid)).all(|x| x.suspended);
            let vital = self.vital();
            let mut m = vec![Item::new(g::STOP, tr("End task"), Do::End).keys("Del").when(!vital).alarm(), Item::new(g::STOP, tr("End process tree"), Do::EndTree(p.pid)).when(!vital).alarm()];
            if !p.windows.is_empty() {
                m.insert(0, Item::new(g::WINDOW, tr("Bring to the front"), Do::Show(p.pid)));
            }
            m.push(Item::new(g::LEAF, if eco { tr("Full speed") } else { tr("Efficiency mode") }, Do::Eco(!eco)).apart());
            if suspended {
                m.push(Item::new(g::PLAY, tr("Resume"), Do::Resume(p.pid)).when(!vital && p.pid > 4));
            } else {
                m.push(Item::new(g::CLOCK, tr("Suspend"), Do::Suspend(p.pid)).when(!vital && p.pid > 4));
            }
            m.push(Item::new(g::NETWORK, tr("Network ports"), Do::Connections(p.pid)).when(p.pid > 0));
            m.push(Item::new(g::SPEED, tr("Priority…"), Do::Priorities));
            m.push(Item::new(g::CPU, tr("Set affinity…"), Do::Affinity(p.pid)).when(p.pid > 4));
            m.push(Item::new(g::INFO, tr("Create dump file"), Do::Dump(p.pid)).when(p.pid > 4));
            let existing_rule = self.rule_for(&p.exe, &p.name);
            let has_rule = existing_rule.is_some();
            let delete_key = existing_rule.map(|r| r.exe.clone()).unwrap_or_default();
            let rule_exe = self.rule_key_for(&p.exe, &p.name);
            let group_key = if p.exe.is_empty() { p.name.to_lowercase() } else { p.exe.to_lowercase() };
            let cur_prio = p.priority.or_else(|| self.last_priority.get(&group_key).copied()).or_else(|| existing_rule.and_then(ProcessRule::clamped_priority));
            m.push(
                Item::new(g::PIN, tr("Always apply rule…"), Do::RuleMenu { exe: rule_exe.clone(), delete_key, eco, priority: cur_prio, has_rule })
                    .when(!vital && p.pid > 4 && !rule_exe.is_empty())
                    .apart(),
            );
            let known = !p.exe.is_empty();
            m.push(Item::new(g::FOLDER, tr("Open file location"), Do::Reveal(p.exe.clone())).when(known).apart());
            m.push(Item::new(g::GLOBE, tr("Search online"), Do::Web(format!("{} {}", crate::text::name_of(&p.exe), p.name))));
            m.push(Item::new(g::COPY, tr("Copy path"), Do::Copy(p.exe.clone())).when(known));
            m.push(Item::new(g::COPY, tr("Copy command line"), Do::Copy(p.cmd.clone())).when(!p.cmd.is_empty()));
            m.push(Item::new(g::INFO, tr("Properties"), Do::Properties(p.exe.clone())).when(known));
            self.menu = Some(Menu::new(ui.i.mouse, m, ui.i.now));
        }
    }
    fn draw_runaway_banner(&mut self, ui: &mut Ui, slot: Rect, alert: &RunawayAlert) {
        let banner = slot.inset(12.0, 4.0);
        ui.c.fill(banner, 12.0, ui.p.warn.alpha(if ui.p.dark { 0.14 } else { 0.12 }));
        ui.c.stroke(banner, 12.0, 1.0, ui.p.warn.alpha(0.38));
        ui.top_sheen(banner, 12.0);
        let mut q = banner.inset(12.0, 0.0);
        ui.c.icon(g::WARN, q.cut_left(18.0), 15.0, ui.p.warn);
        q.cut_left(10.0);
        let is_vital = self.is_vital_pid(alert.pid);
        let dismiss_r = q.cut_right(68.0).center(68.0, 28.0);
        q.cut_right(6.0);
        let end_r = q.cut_right(78.0).center(78.0, 28.0);
        q.cut_right(6.0);
        let susp_r = q.cut_right(74.0).center(74.0, 28.0);
        q.cut_right(6.0);
        let eco_w = if banner.w < 640.0 { 52.0 } else { 116.0 };
        let eco_label = if banner.w < 640.0 { tr("Eco") } else { tr("Efficiency Mode") };
        let eco_r = q.cut_right(eco_w).center(eco_w, 28.0);
        q.cut_right(10.0);
        if q.w > 40.0 {
            ui.say(&trf!("Runaway process: {}", alert.name), rect(q.x, banner.y + 5.0, q.w, 18.0), 12.5, 600, ui.p.text);
            let cpu_pct = if alert.cpu_pct.is_finite() { alert.cpu_pct.max(0.0) } else { 0.0 };
            let detail = trf!("{} RAM · {}% CPU for {}s (PID {})", bytes(alert.ram_bytes), format!("{cpu_pct:.0}"), alert.sustained_secs, alert.pid);
            ui.say(&detail, rect(q.x, banner.y + 23.0, q.w, 17.0), 11.5, 400, ui.p.dim);
        }
        if ui.button("runaway_eco", eco_r, eco_label, false, !is_vital) {
            self.act(Do::RunawayEco(alert.pid), ui);
        }
        if ui.button("runaway_suspend", susp_r, tr("Suspend"), false, !is_vital) {
            self.act(Do::RunawaySuspend(alert.pid), ui);
        }
        if ui.button("runaway_end_tree", end_r, tr("End Tree"), false, !is_vital) {
            self.act(Do::RunawayEndTree(alert.pid), ui);
        }
        if ui.button("runaway_dismiss", dismiss_r, tr("Dismiss"), false, true) {
            self.act(Do::RunawayDismiss(alert.pid, alert.exe.clone()), ui);
        }
    }
    fn draw_connections_panel(&mut self, ui: &mut Ui, r: Rect, pid: u32) {
        let box_r = r.inset(10.0, 4.0);
        ui.c.fill(box_r, 12.0, ui.p.well);
        ui.c.stroke(box_r, 12.0, 1.0, ui.p.line);
        ui.top_sheen(box_r, 12.0);
        let mut a = box_r.inset(14.0, 8.0);
        let head = a.cut_top(28.0);
        let proc_name = self.now.procs.iter().find(|p| p.pid == pid).map_or_else(|| format!("PID {pid}"), |p| format!("{} (PID {pid})", p.name));
        let conns = self.conns.get(&pid).cloned();
        let count_str = conns.as_ref().map_or_else(|| tr("Loading…").into(), |v| plural(v.len() as u64, "connection", "connections", ["połączenie", "połączenia", "połączeń"]));
        ui.say(&trf!("Network ports — {}", proc_name), rect(head.x, head.y, head.w - 180.0, head.h), 13.0, 600, ui.p.text);
        let mut right = head;
        if ui.icon_button("conns_close", right.cut_right(26.0), g::CLOSE, tr("Close"), true) {
            self.conns_open = None;
            return;
        }
        if ui.icon_button("conns_refresh", right.cut_right(28.0), g::REFRESH, tr("Refresh"), true) {
            self.asks.push(Ask::Connections(pid));
        }
        ui.say_right(&count_str, rect(right.x, right.y, right.w - 8.0, right.h), 11.5, 400, ui.p.dim);
        let cols_r = a.cut_top(22.0);
        let (pw, sw) = (56.0, 96.0);
        let lw = ((cols_r.w - pw - sw - 24.0) * 0.5).max(80.0);
        ui.say(tr("Proto"), rect(cols_r.x, cols_r.y, pw, cols_r.h), 11.0, 600, ui.p.faint);
        ui.say(tr("Local"), rect(cols_r.x + pw + 6.0, cols_r.y, lw, cols_r.h), 11.0, 600, ui.p.faint);
        ui.say(tr("Remote"), rect(cols_r.x + pw + lw + 12.0, cols_r.y, lw, cols_r.h), 11.0, 600, ui.p.faint);
        ui.say_right(tr("State"), rect(cols_r.right() - sw - 12.0, cols_r.y, sw, cols_r.h), 11.0, 600, ui.p.faint);
        ui.c.fill(rect(a.x, a.y, a.w, 1.0), 0.0, ui.p.line);
        ui.clip(a);
        const CH: f32 = 24.0;
        let list = conns.unwrap_or_default();
        let total = list.len() as f32 * CH + 4.0;
        let at = self.conns_scroll.at;
        for (idx, c) in list.iter().enumerate() {
            let row = rect(a.x, a.y + 2.0 + idx as f32 * CH - at, a.w - 14.0, CH);
            if row.bottom() < a.y || row.y > a.bottom() {
                continue;
            }
            ui.say(&c.proto, rect(row.x, row.y, pw, row.h), 12.0, 500, ui.p.accent);
            ui.say(&c.local, rect(row.x + pw + 6.0, row.y, lw, row.h), 12.0, 400, ui.p.text);
            ui.say(&c.remote, rect(row.x + pw + lw + 12.0, row.y, lw, row.h), 12.0, 400, ui.p.dim);
            ui.say_right(&c.state, rect(row.right() - sw, row.y, sw, row.h), 11.5, 400, ui.p.dim);
        }
        if list.is_empty() {
            ui.say_mid(tr("No active TCP/UDP sockets"), a, 12.0, 400, ui.p.faint);
        }
        let mut sc = self.conns_scroll;
        sc.run(ui, "conns_scroll", a, total);
        self.conns_scroll = sc;
        ui.unclip();
    }
    fn draw_locks(&mut self, ui: &mut Ui, r: Rect) {
        let mut a = r.inset(16.0, 14.0);
        let head = a.cut_top(38.0);
        ui.say(tr("Find file lock"), rect(head.x, head.y, 260.0, head.h), 15.0, 600, ui.p.text);
        ui.say_right(tr("Windows Restart Manager"), rect(head.x + 260.0, head.y, head.w - 260.0, head.h), 12.0, 400, ui.p.faint);
        a.cut_top(6.0);
        let mut bar = a.cut_top(38.0);
        let go_btn = bar.cut_right(94.0);
        bar.cut_right(8.0);
        ui.c.fill(bar, 11.0, ui.p.well);
        ui.c.stroke(bar, 11.0, 1.0, ui.p.line);
        let mut q = bar.inset(12.0, 0.0);
        ui.c.icon(g::SEARCH, q.cut_left(16.0), 13.5, ui.p.dim);
        q.cut_left(8.0);
        if !ui.typed(id(LOCK_PATH)).is_empty() {
            let clr = q.cut_right(24.0).center(22.0, 22.0);
            if ui.icon_button("lock_clear", clr, g::CLOSE, tr_ctx("Clear|empty", "Clear"), true) {
                ui.m.boxes.remove(&id(LOCK_PATH));
                self.locks = None;
                self.lock_query.clear();
                self.lock_loading = false;
                self.lock_refresh_pids.clear();
            }
        }
        let typed = ui.field(id(LOCK_PATH), q, tr("Enter file or folder path (e.g. C:\\work\\report.docx)"), 13.0);
        if typed.escape {
            ui.m.focus = None;
        }
        let trigger = typed.enter || ui.button("lock_search", go_btn, tr_ctx("Search|do", "Search"), true, !ui.typed(id(LOCK_PATH)).trim().is_empty());
        if trigger {
            let p = ui.typed(id(LOCK_PATH)).trim().trim_matches('"').to_string();
            if !p.is_empty() {
                self.lock_query = p.clone();
                self.lock_loading = true;
                self.locks = None;
                self.lock_refresh_pids.clear();
                self.asks.push(Ask::FindLocks(p));
            }
        }
        a.cut_top(12.0);
        ui.c.fill(rect(a.x, a.y, a.w, 1.0), 0.0, ui.p.line);
        a.cut_top(8.0);
        ui.clip(a);
        if self.lock_loading {
            ui.say_mid(tr("Checking locking processes…"), a, 13.5, 500, ui.p.dim);
        } else if let Some(list) = self.locks.clone() {
            if list.is_empty() {
                ui.say_mid(tr("No locking processes found for this path"), a, 13.5, 500, ui.p.dim);
            } else {
                const LH: f32 = 58.0;
                let total = list.len() as f32 * LH + 8.0;
                let at = self.lock_scroll.at;
                for (idx, l) in list.iter().enumerate() {
                    let row = rect(a.x, a.y + idx as f32 * LH - at, a.w - 14.0, LH).inset(0.0, 2.0);
                    if row.bottom() < a.y || row.y > a.bottom() {
                        continue;
                    }
                    ui.c.fill(row, 11.0, ui.p.well);
                    ui.top_sheen(row, 11.0);
                    let mut q = row.inset(12.0, 0.0);
                    let pic = q.cut_left(26.0).center(24.0, 24.0);
                    match self.icon_of(&l.exe) {
                        Some(p) => ui.c.picture(&p, pic, 0.0, 1.0, false),
                        None => ui.c.icon(g::APPS, pic, 16.0, ui.p.dim),
                    }
                    q.cut_left(10.0);
                    let end_btn = q.cut_right(96.0).center(96.0, 30.0);
                    q.cut_right(8.0);
                    let jump_btn = q.cut_right(112.0).center(112.0, 30.0);
                    q.cut_right(10.0);
                    let title = if l.kind.is_empty() { format!("{}  (PID {})", l.name, l.pid) } else { format!("{}  (PID {} · {})", l.name, l.pid, l.kind) };
                    ui.say(&title, rect(q.x, row.y + 8.0, q.w, 20.0), 13.0, 600, ui.p.text);
                    ui.say(&l.exe, rect(q.x, row.y + 29.0, q.w, 18.0), 11.5, 400, ui.p.faint);
                    if ui.button(&format!("lock_jump_{idx}"), jump_btn, tr("Show process"), false, true) {
                        if !ui.typed(id(FIND)).is_empty() {
                            ui.m.boxes.remove(&id(FIND));
                            self.regroup(ui);
                        }
                        self.focus_pid(l.pid, ui.i.now);
                    }
                    let can_end = !l.vital && l.pid > 4 && !self.now.procs.iter().any(|p| p.pid == l.pid && p.vital);
                    if ui.button(&format!("lock_end_{idx}"), end_btn, if can_end { tr("End task") } else { tr("Critical") }, false, can_end) {
                        self.asks.push(Ask::End(vec![l.pid]));
                        if !self.lock_query.is_empty() {
                            self.lock_refresh_pids.insert(l.pid);
                            self.lock_loading = true;
                            self.asks.push(Ask::FindLocks(self.lock_query.clone()));
                        }
                    }
                }
                let mut sc = self.lock_scroll;
                sc.run(ui, "locks_scroll", a, total);
                self.lock_scroll = sc;
            }
        } else {
            ui.say_mid(tr("Enter a locked file path above to see which processes hold it"), a, 13.0, 400, ui.p.faint);
        }
        ui.unclip();
    }
    fn draw_row(&mut self, ui: &mut Ui, r: Rect, who: (&str, u32), l: Line) -> Hit {
        let i = nth(id(who.0), who.1 as usize);
        let b = r.inset(7.0, 1.0);
        let mut h = ui.hit(i, b);
        h.click |= matches!(ui.poked(i), Some(Poke::Focus));
        let on = self.chosen.as_ref().is_some_and(|c| c.0 == who.0 && c.1 == who.1);
        let name = || {
            let (cpu, memory, disk, gpu) = l.load;
            let hung = if l.hung { format!(", {}", tr("Not responding")) } else { String::new() };
            let sub = l.sub.map_or(String::new(), |s| format!(", {s}"));
            format!("{}{sub}{hung}, {} {:.1}%, {} {}, {} {}, GPU {:.1}%", l.name, tr("CPU"), cpu * 100.0, tr("Memory"), bytes(memory), tr("Disk"), rate(disk), gpu * 100.0)
        };
        ui.part_of(i, b, Part::Item(on), name, on, None);
        let s = ui.go(nth(i, 1), on as u8 as f32, 26.0);
        if s > 0.004 {
            ui.c.fill(b, 10.0, ui.p.accent.alpha(0.24 * s));
            ui.c.stroke(b, 10.0, 1.0, ui.p.accent.alpha(0.38 * s));
        }
        ui.glow(i, b, 10.0, h, false);
        if h.over {
            ui.lit(b, 10.0, 0.4);
        }
        let (c, mut a, cmd_col) = self.columns(r);
        if cmd_col.w > 40.0 && !l.cmd.is_empty() {
            ui.say(l.cmd, rect(cmd_col.x, r.y, cmd_col.w, r.h), 11.5, 400, ui.p.faint);
        }
        a.cut_left(if l.deep { 48.0 } else { 18.0 });
        if !l.deep {
            let pic = a.cut_left(22.0).center(22.0, 22.0);
            match self.icon_of(l.exe) {
                Some(p) => ui.c.picture(&p, pic, 0.0, 1.0, false),
                None => ui.c.icon(g::SERVICE, pic, 15.0, ui.p.faint),
            }
            a.cut_left(11.0);
        }
        let w = ui.width(l.name, 13.0, if l.deep { 400 } else { 500 }).min(a.w);
        ui.say(l.name, a, 13.0, if l.deep { 400 } else { 500 }, ui.p.text);
        let mut rest = rect(a.x + w + 8.0, a.y, a.w - w - 8.0, a.h);
        if l.count > 0 && rest.w > 26.0 {
            let s = l.count.to_string();
            let k = ui.width(&s, 11.0, 600) + 12.0;
            let t = rest.cut_left(k).center(k, 18.0);
            ui.c.fill(t, 9.0, ui.p.track);
            ui.say_mid(&s, t, 11.0, 600, ui.p.dim);
            rest.cut_left(8.0);
        }
        if let Some(badge) = l.rule {
            let k = ui.width(badge, 10.5, 600) + 12.0;
            if rest.w > k + 4.0 {
                let t = rest.cut_left(k).center(k, 18.0);
                ui.c.fill(t, 9.0, ui.p.accent.alpha(0.18));
                ui.c.stroke(t, 9.0, 1.0, ui.p.accent.alpha(0.42));
                ui.say_mid(badge, t, 10.5, 600, ui.p.accent);
                rest.cut_left(6.0);
            }
        }
        if l.eco && rest.w > 20.0 {
            ui.c.icon(g::LEAF, rest.cut_left(16.0), 12.0, ui.p.good);
            rest.cut_left(4.0);
        }
        if l.suspended && rest.w > 70.0 {
            ui.say(tr("Suspended"), rest.cut_left(68.0), 11.5, 600, ui.p.warn);
            rest.cut_left(4.0);
        }
        if l.hung && rest.w > 60.0 {
            ui.say(tr("Not responding"), rest, 12.0, 500, ui.p.bad);
        } else if let Some(s) = l.sub.filter(|s| *s != l.name && rest.w > 50.0) {
            ui.say(s, rest, 12.0, 400, ui.p.faint);
        }
        let (cpu, mem, disk, gpu) = l.load;
        let total = self.now.memory_total.max(1);
        // The more it takes, the warmer its cell.
        for (n, (v, s)) in [
            (cpu * 1.6, if cpu < 0.0005 { "0%".into() } else { format!("{:.1}%", cpu * 100.0) }),
            ((mem as f32 / total as f32) * 3.5, bytes(mem)),
            ((disk / 1.2e8) as f32, rate(disk)),
            (gpu * 1.3, if gpu < 0.0005 { "0%".into() } else { format!("{:.1}%", gpu * 100.0) }),
        ]
        .into_iter()
        .enumerate()
        {
            let q = c[n + 1];
            if q.w < 20.0 {
                continue;
            }
            let v = ui.go(nth(i, 10 + n), v.clamp(0.0, 1.0), 7.0);
            if v > 0.012 {
                ui.c.fill(rect(q.x + 3.0, r.y + 3.0, q.w - 6.0, r.h - 6.0), 8.0, ui.p.accent.mix(ui.p.bad, ((v - 0.55) * 2.2).clamp(0.0, 1.0)).alpha(0.06 + 0.40 * v));
            }
            let quiet = s == "0%" || s == "0";
            ui.say_right(&s, rect(q.x, q.y.max(r.y), q.w - 12.0, r.h), 12.5, 400, if quiet { ui.p.faint } else { ui.p.text });
        }
        h
    }

    /// The last minute of something. It flows: between two numbers the line keeps moving.
    fn graph(&self, ui: &mut Ui, r: Rect, key: &str, most: f32, c: Color, width: f32) {
        let Some(h) = self.history.get(key) else { return };
        let mut v: Vec<f32> = h.iter().map(|x| (x / most).clamp(0.0, 1.0)).collect();
        let step = r.w / (KEEP - 2) as f32;
        let t = ((ui.i.now - self.at) as f32).clamp(0.0, 1.0);
        // One number too many on the right, which slides in.
        let Some(last) = v.last().copied() else { return };
        v.push(last);
        // What has not been measured yet is left empty.
        let w = step * (v.len() - 1) as f32;
        ui.clip(r);
        ui.c.chart(rect(r.right() + (1.0 - t) * step - w, r.y + 2.0, w, r.h - 2.0), &v, width, c, true);
        ui.unclip();
        // It creeps, and a small one crosses only a few pixels in a second: a step of a fifth of a pixel cannot be told from
        // flowing. So the task manager itself stays at the bottom of its own list.
        if t < 1.0 {
            let least = if ui.i.focused { 1.0 / 30.0 } else { 0.1 };
            ui.again(ui.i.now + (0.2 / step.max(0.1) as f64).clamp(least, 0.2));
        }
    }
    fn draw_speed(&mut self, ui: &mut Ui, r: Rect) {
        let n = self.now.clone();
        let part = |a: u64, b: u64| if b > 0 { a as f32 / b as f32 } else { 0.0 };
        // A list of everything that is measured, then one of them in full.
        let mut list =
            vec![("cpu".to_string(), tr("CPU").to_string(), pct(n.cpu), g::CPU), ("memory".into(), tr("Memory").into(), trf!("{} of {}", bytes(n.memory), bytes(n.memory_total)), g::MEMORY)];
        if !n.gpu_name.is_empty() {
            list.push(("gpu".into(), tr("GPU").into(), format!("{}{}", pct(n.gpu.first().map_or(0.0, |g| g.1)), n.gpu_heat.map_or(String::new(), |t| format!(", {t} °C"))), g::DESKTOP));
        }
        list.extend(n.disks.iter().map(|d| (format!("disk {}", d.name), d.name.clone(), trf!("{} busy", pct(d.busy)), g::DRIVE)));
        list.extend(n.nets.iter().enumerate().map(|(idx, w)| {
            let k = net_key(&n.nets, idx);
            let label = if k == w.name { w.name.clone() } else { k.clone() };
            (format!("net {k}"), label, format!("↓ {}  ↑ {}", rate(w.down), rate(w.up)), g::NETWORK)
        }));
        let mut a = r.inset(14.0, 14.0);
        let mut left = a.cut_left(if r.w > 700.0 { 214.0 } else { 0.0 });
        a.cut_left(if left.w > 0.0 { 20.0 } else { 0.0 });
        if left.w > 0.0 {
            let view = rect(left.x, left.y, left.w + 8.0, left.h);
            ui.clip(view);
            let top = left.y;
            left.y -= self.scroll[1].at;
            left.h = 1e4;
            for (k, (key, name, sub, gl)) in list.iter().enumerate() {
                let c = left.cut_top(66.0);
                let b = rect(c.x, c.y, c.w - 2.0, 60.0);
                let i = nth(id("what"), k);
                let h = ui.hit(i, b);
                let on = *key == self.what;
                ui.part(i, b, Part::Tab(on), || format!("{name}, {sub}"));
                ui.c.fill(b, 13.0, ui.p.card);
                ui.glow(i, b, 13.0, h, on);
                if on {
                    ui.c.stroke(b, 13.0, 1.0, ui.p.accent.alpha(0.6));
                }
                ui.lit(b, 13.0, 0.6);
                let g = rect(b.x + 10.0, b.y + 10.0, 58.0, b.h - 20.0);
                ui.c.fill(g, 8.0, ui.p.well);
                self.graph(ui, g, key, self.most(key), ui.p.accent, 1.4);
                let mut q = rect(g.right() + 11.0, b.y + 10.0, b.w - 86.0, 20.0);
                ui.c.icon(*gl, q.cut_left(15.0), 13.0, ui.p.accent);
                q.cut_left(7.0);
                ui.say(name, q, 13.0, 600, ui.p.text);
                ui.say(sub, rect(g.right() + 11.0, b.y + 31.0, b.w - 84.0, 18.0), 11.5, 400, ui.p.dim);
                if h.click {
                    self.what = key.clone();
                }
            }
            let total = left.y + self.scroll[1].at - top;
            let mut s = self.scroll[1];
            s.run(ui, "whats", view, total);
            self.scroll[1] = s;
            ui.unclip();
        }
        let key = if list.iter().any(|l| l.0 == self.what) { self.what.clone() } else { "cpu".into() };
        let c = ui.p.accent;
        let head = a.cut_top(40.0);
        let foot = a.cut_bottom(118.0);
        a.cut_top(8.0);
        a.cut_bottom(14.0);
        let mut facts: Vec<(&str, String)> = vec![];
        let (title, sub, big) = match key.as_str() {
            "cpu" => {
                facts.push((tr("In use"), pct(n.cpu)));
                if n.clock > 0.0 {
                    facts.push((tr("Speed"), format!("{:.2} GHz", n.clock)));
                }
                facts.extend([
                    (tr("Processes"), count(n.procs.len() as u64)),
                    (tr("Threads"), count(n.threads as u64)),
                    (tr("Handles"), count(n.handles as u64)),
                    (tr("Up time"), span(n.uptime)),
                    (tr("Logical processors"), n.cores.len().to_string()),
                ]);
                (tr("CPU").to_string(), n.cpu_name.clone(), n.cpu)
            }
            "memory" => {
                facts.extend([
                    (tr("In use"), bytes(n.memory)),
                    (tr("Available"), bytes(n.memory_total.saturating_sub(n.memory))),
                    (tr("Cached"), bytes(n.cached)),
                    (tr("Committed"), trf!("{} of {}", bytes(n.committed), bytes(n.commit_limit))),
                ]);
                (tr("Memory").into(), bytes(n.memory_total), part(n.memory, n.memory_total))
            }
            "gpu" => {
                facts.extend(n.gpu.iter().take(4).map(|g| (engine(&g.0), pct(g.1))));
                facts.push((tr("Video memory"), if n.gpu_total > 0 { trf!("{} of {}", bytes(n.gpu_memory), bytes(n.gpu_total)) } else { bytes(n.gpu_memory) }));
                if let Some(t) = n.gpu_heat {
                    facts.push((tr("Temperature"), format!("{t} °C")));
                }
                (tr("GPU").into(), n.gpu_name.clone(), n.gpu.first().map_or(0.0, |g| g.1))
            }
            k if k.starts_with("disk ") => {
                let d = n.disks.iter().find(|d| k == format!("disk {}", d.name)).cloned().unwrap_or_default();
                facts.extend([(tr("Active time"), pct(d.busy)), (tr("Read"), rate(d.read)), (tr("Write"), rate(d.write)), (tr("Free"), trf!("{} of {}", bytes(d.free), bytes(d.total)))]);
                (d.name.clone(), String::new(), d.busy)
            }
            k => {
                let w = n.nets.iter().enumerate().find(|(idx, _)| k == format!("net {}", net_key(&n.nets, *idx))).map(|(_, w)| w.clone()).unwrap_or_default();
                facts.extend([(tr("Receive"), rate(w.down)), (tr("Send"), rate(w.up)), (tr("Connection"), if w.speed > 0 { format!("{} Mbit/s", w.speed / 1_000_000) } else { "–".into() })]);
                (w.name.clone(), String::new(), -1.0)
            }
        };
        let cores = if self.cores { tr("One graph") } else { tr("All cores") };
        let cores_w = (20.0 + ui.width(cores, 12.5, 500)).max(92.0);
        let right_pad = if key == "cpu" {
            cores_w + 6.0
        } else if key == "gpu" && n.gpu_adapters.len() > 1 {
            136.0
        } else {
            0.0
        };
        let title_w = (ui.width(&title, 23.0, 600) + 14.0).min((head.w - right_pad).max(0.0) * 0.52);
        ui.say(&title, rect(head.x, head.y, title_w, head.h), 23.0, 600, ui.p.text);
        ui.say_right(&sub, rect(head.x + title_w, head.y, (head.w - title_w - right_pad).max(0.0), head.h), 13.0, 400, ui.p.dim);
        if key == "cpu" {
            let (_, c) = ui.chip("cores", head.right() - cores_w + 4.0, head.y + 4.0, None, cores, false, self.cores);
            if c {
                self.cores ^= true;
                self.save();
            }
        } else if key == "gpu" && n.gpu_adapters.len() > 1 {
            let (_, c) = ui.chip("gpusel", head.right() - 130.0, head.y + 4.0, Some(g::DESKTOP), &format!("GPU {}", n.gpu_index), true, false);
            if c {
                let items = n.gpu_adapters.iter().enumerate().map(|(idx, name)| Item::new(if idx == n.gpu_index { g::CHECK } else { ' ' }, name, Do::Gpu(idx))).collect();
                self.menu = Some(Menu::new((head.right() - 220.0, head.y + 38.0), items, ui.i.now));
            }
        }
        if key == "cpu" && self.cores && !n.cores.is_empty() {
            let k = n.cores.len();
            let cols = ((k as f32 * a.w / a.h.max(1.0) / 1.6).sqrt().round() as usize).clamp(1, k);
            let rows = k.div_ceil(cols);
            let (w, h) = (a.w / cols as f32, a.h / rows as f32);
            for x in 0..k {
                let b = rect(a.x + (x % cols) as f32 * w, a.y + (x / cols) as f32 * h, w - 6.0, h - 6.0);
                ui.c.fill(b, 9.0, ui.p.well);
                self.graph(ui, b, &format!("core {x}"), 1.0, c, 1.5);
                ui.say(&format!("{x}"), rect(b.x + 8.0, b.y + 4.0, 30.0, 16.0), 10.5, 500, ui.p.faint);
            }
        } else {
            ui.c.fill(a, 14.0, ui.p.well);
            for q in 1..4 {
                ui.c.fill(rect(a.x + 1.0, (a.y + a.h * q as f32 / 4.0).round(), a.w - 2.0, 1.0), 0.0, ui.p.line.alpha(ui.p.line.a * 0.6));
            }
            for q in 1..6 {
                ui.c.fill(rect((a.x + a.w * q as f32 / 6.0).round(), a.y + 1.0, 1.0, a.h - 2.0), 0.0, ui.p.line.alpha(ui.p.line.a * 0.35));
            }
            let most = self.most(&key);
            if let Some(name) = key.strip_prefix("net ") {
                self.graph(ui, a, &format!("up {name}"), most, ui.p.text.alpha(0.45), 1.8);
            }
            self.graph(ui, a, &key, most, c, 2.4);
            ui.c.stroke(a, 14.0, 1.0, Color::WHITE.alpha(0.06));
            ui.lit(a, 14.0, 0.7);
            ui.say_right(&if big < 0.0 { rate(most as f64) } else { "100%".into() }, rect(a.x, a.y + 5.0, a.w - 12.0, 18.0), 11.0, 400, ui.p.faint);
            ui.say(tr("60 seconds"), rect(a.x + 12.0, a.bottom() - 23.0, 120.0, 18.0), 11.0, 400, ui.p.faint);
            if big >= 0.0 {
                let v = ui.go(id("big"), big, 5.0);
                ui.say(&pct(v), rect(a.x + 16.0, a.y + 10.0, 180.0, 50.0), 38.0, 600, ui.p.text);
            }
        }
        let cols = facts.len().min(((foot.w / 118.0) as usize).max(2)).max(1);
        let w = foot.w / cols as f32;
        for (k, (name, v)) in facts.iter().enumerate() {
            let q = rect(foot.x + (k % cols) as f32 * w, foot.y + (k / cols) as f32 * 56.0, w - 8.0, 50.0);
            if q.bottom() > foot.bottom() + 8.0 {
                break;
            }
            ui.say(name, rect(q.x, q.y + 2.0, q.w, 18.0), 11.5, 400, ui.p.dim);
            ui.say(v, rect(q.x, q.y + 20.0, q.w, 24.0), 15.5, 600, ui.p.text);
        }
    }
    /// The top of a graph: all of it, or for a network something round above the most there was.
    fn most(&self, key: &str) -> f32 {
        let Some(name) = key.strip_prefix("net ") else { return 1.0 };
        let top = [format!("net {name}"), format!("up {name}")].iter().filter_map(|k| self.history.get(k)).flatten().fold(0.0f32, |a, b| a.max(*b));
        let mut m = 131_072.0;
        while m < top * 1.1 {
            m *= 2.0;
        }
        m
    }

    fn draw_starts(&mut self, ui: &mut Ui, r: Rect) {
        let mut a = r;
        let head = a.cut_top(54.0).inset(18.0, 0.0);
        ui.say(tr("What starts with Windows"), head, 15.0, 600, ui.p.text);
        let q = ui.typed(id(FIND)).to_lowercase();
        let v: Vec<Start> = self.starts.iter().flatten().filter(|s| q.is_empty() || s.name.to_lowercase().contains(&q)).cloned().collect();
        ui.say_right(&trf!("{} on, {} off", v.iter().filter(|s| s.on).count(), v.iter().filter(|s| !s.on).count()), head, 12.0, 400, ui.p.faint);
        ui.clip(a);
        let mut b = rect(a.x + 10.0, a.y - self.scroll[2].at, a.w - 28.0, 1e5);
        for s in &v {
            let c = b.cut_top(58.0).inset(0.0, 2.0);
            let i = nth(id("start"), id(&s.key) as usize);
            if c.bottom() < a.y || c.y > a.bottom() {
                continue;
            }
            let mut q = c.inset(12.0, 0.0);
            let sw = q.cut_right(44.0);
            let can_toggle = !(s.admin && !self.now.admin);
            let sw_hit = sw.center(38.0, 21.0).inset(-4.0, -4.0);
            let h = if can_toggle && ui.over(sw_hit) { Hit { over: true, ..Hit::default() } } else { ui.hit(i, c) };
            ui.part(i, c, Part::Text, || s.name.clone());
            if can_toggle {
                ui.part(nth(i, 1), sw_hit, Part::Toggle(s.on), || s.name.clone());
            }
            ui.glow(i, c, 12.0, h, false);
            if !can_toggle {
                ui.c.icon(g::SHIELD, sw, 15.0, ui.p.faint);
                ui.tip(i, sw, ui.over(sw), tr("Only an administrator can change this one"));
            } else if ui.toggle(nth(i, 1), sw, s.on) {
                self.asks.push(Ask::SetStart(s.clone(), !s.on));
                if let Some(x) = self.starts.iter_mut().flatten().find(|x| x.key == s.key) {
                    x.on = !s.on;
                }
            }
            let pic = q.cut_left(28.0).center(28.0, 28.0);
            match self.icon_of(&s.exe) {
                Some(p) => ui.c.picture(&p, pic, 0.0, if s.on { 1.0 } else { 0.45 }, false),
                None => ui.c.icon(g::APPS, pic, 17.0, ui.p.faint),
            }
            q.cut_left(14.0);
            q.cut_right(12.0);
            let col = if s.on { ui.p.text } else { ui.p.dim };
            ui.say(&s.name, rect(q.x, c.y + 8.0, q.w, 20.0), 13.5, 500, col);
            ui.say(&s.command, rect(q.x, c.y + 28.0, q.w, 18.0), 11.5, 400, ui.p.faint);
        }
        if self.starts.is_some() && v.is_empty() {
            ui.say_mid(tr("Nothing here"), rect(a.x, a.y + 60.0, a.w, 24.0), 14.0, 500, ui.p.dim);
        }
        let mut s = self.scroll[2];
        s.run(ui, "starts", a, v.len() as f32 * 58.0 + 14.0);
        self.scroll[2] = s;
        ui.unclip();
    }
    /// The times when something was full, the last one first.
    fn draw_slow(&mut self, ui: &mut Ui, r: Rect) {
        let mut a = r;
        let head = a.cut_top(54.0).inset(18.0, 0.0);
        ui.say(tr("What slowed my PC?"), head, 15.0, 600, ui.p.text);
        ui.say_right(tr("The last 3 days"), head, 12.0, 400, ui.p.faint);
        let Some((v, now)) = self.slow.clone() else { return };
        let q = ui.typed(id(FIND)).to_lowercase();
        let v: Vec<_> = v.iter().rev().filter(|s| q.is_empty() || s.who.iter().any(|w| w.exe.to_lowercase().contains(&q))).collect();
        ui.clip(a);
        let mut b = rect(a.x + 10.0, a.y - self.scroll[5].at, a.w - 28.0, 1e5);
        for (n, s) in v.iter().enumerate() {
            let c = b.cut_top(62.0).inset(0.0, 2.0);
            if c.bottom() < a.y || c.y > a.bottom() {
                continue;
            }
            let i = nth(id("slow"), n);
            let long = if s.secs() < 90 { trf!("{} seconds", s.secs()) } else { trf!("{} minutes", (s.secs() + 30) / 60) };
            let (glyph, what) = match s.what {
                Full::Cpu => (g::CPU, trf!("Processor full for {}", long)),
                Full::Memory => (g::MEMORY, trf!("Memory full for {}", long)),
                Full::Disk(l) => (g::DRIVE, trf!("Disk {} busy for {}", l, long)),
            };
            let who: Vec<String> =
                s.who.iter().map(|w| format!("{} {}", w.exe.trim_end_matches(".exe"), if s.what == Full::Cpu { format!("{:.0}%", w.part * 100.0) } else { bytes(w.part as u64) })).collect();
            let (who, at) = (who.join("   "), when(s.from, now));
            ui.part(i, c, Part::Text, || format!("{at}: {what}. {who}"));
            let h = ui.hit(i, c);
            ui.glow(i, c, 12.0, h, false);
            let mut q = c.inset(12.0, 0.0);
            // The longer it took, the more it matters.
            let col = if s.secs() >= 600 {
                ui.p.bad
            } else if s.secs() >= 120 {
                ui.p.warn
            } else {
                ui.p.dim
            };
            ui.c.icon(glyph, q.cut_left(28.0), 17.0, col);
            q.cut_left(14.0);
            let right = q.cut_right(140.0);
            ui.say_right(&at, right, 12.0, 400, ui.p.dim);
            ui.say(&what, rect(q.x, c.y + 9.0, q.w, 20.0), 13.5, 500, ui.p.text);
            ui.say(&who, rect(q.x, c.y + 30.0, q.w, 18.0), 12.0, 400, ui.p.dim);
        }
        if v.is_empty() {
            ui.say_mid(tr("Nothing was full"), rect(a.x, a.y + 60.0, a.w, 24.0), 14.0, 500, ui.p.dim);
            ui.say_mid(tr("Processor, memory and disks had room all the time"), rect(a.x, a.y + 84.0, a.w, 22.0), 12.5, 400, ui.p.faint);
        }
        let mut s = self.scroll[5];
        s.run(ui, "slow", a, v.len() as f32 * 62.0 + 14.0);
        self.scroll[5] = s;
        ui.unclip();
    }
    fn draw_services(&mut self, ui: &mut Ui, r: Rect) {
        let mut a = r;
        let head = a.cut_top(54.0).inset(18.0, 0.0);
        ui.say(tr("Services"), head, 15.0, 600, ui.p.text);
        let q = ui.typed(id(FIND)).to_lowercase();
        let v: Vec<Service> = self.services.iter().flatten().filter(|s| q.is_empty() || s.title.to_lowercase().contains(&q) || s.name.to_lowercase().contains(&q)).cloned().collect();
        ui.say_right(&trf!("{} of {} running", v.iter().filter(|s| s.running).count(), v.len()), head, 12.0, 400, ui.p.faint);
        ui.clip(a);
        const H: f32 = 36.0;
        let at = self.scroll[3].at;
        let first = (at / H).floor().max(0.0) as usize;
        for (k, s) in v.iter().enumerate().skip(first).take((a.h / H) as usize + 2) {
            let c = rect(a.x + 8.0, a.y + k as f32 * H - at, a.w - 26.0, H).inset(0.0, 1.0);
            let i = nth(id("service"), id(&s.name) as usize);
            let h = ui.hit(i, c);
            ui.part(i, c, Part::Text, || format!("{}, {}", s.title, if s.running { tr("Running") } else { tr("Stopped") }));
            ui.glow(i, c, 9.0, h, false);
            let mut q = c.inset(12.0, 0.0);
            let dot = q.cut_left(16.0);
            ui.c.circle(dot.x + 5.0, dot.cy(), 4.0, if s.running { ui.p.good } else { ui.p.track });
            ui.say_right(&if s.pid > 0 { s.pid.to_string() } else { String::new() }, q.cut_right(56.0), 12.0, 400, ui.p.faint);
            if q.w > 420.0 {
                ui.say(&s.mode, q.cut_right(110.0), 12.0, 400, ui.p.dim);
                ui.say(&s.name, q.cut_right(170.0), 12.0, 400, ui.p.faint);
            }
            ui.say(&s.title, q, 13.0, 400, if s.running { ui.p.text } else { ui.p.dim });
            if h.right {
                let m = vec![
                    Item::new(g::PLAY, tr("Start"), Do::Service(s.name.clone(), true)).when(!s.running),
                    Item::new(g::STOP, tr("Stop"), Do::Service(s.name.clone(), false)).when(s.running),
                    Item::new(g::SERVICE, tr("Startup type…"), Do::ServiceModes(s.name.clone(), s.mode.clone())).apart(),
                    Item::new(g::GLOBE, tr("Search online"), Do::Web(format!("{} Windows service", s.title))).apart(),
                    Item::new(g::COPY, tr("Copy the name"), Do::Copy(s.name.clone())),
                ];
                self.menu = Some(Menu::new(ui.i.mouse, m, ui.i.now));
            }
        }
        let mut s = self.scroll[3];
        s.run(ui, "services", a, v.len() as f32 * H + 10.0);
        self.scroll[3] = s;
        ui.unclip();
    }
    fn draw_run(&mut self, ui: &mut Ui, size: (f32, f32)) {
        let Some((at, admin)) = self.running else { return };
        let t = ui.since(at, 0.2);
        ui.c.fill(rect(0.0, 0.0, size.0, size.1), 0.0, Color::BLACK.alpha(0.35 * t));
        let r = rect((size.0 - 470.0) / 2.0, size.1 * 0.28 + (1.0 - t) * 14.0, 470.0, 168.0);
        ui.c.layer(t);
        ui.float(r, 22.0);
        let mut a = r.inset(22.0, 16.0);
        ui.say(tr("Run new task"), a.cut_top(28.0), 16.0, 600, ui.p.text);
        a.cut_top(6.0);
        let f = a.cut_top(38.0);
        ui.c.fill(f, 11.0, ui.p.well);
        ui.c.stroke(f, 11.0, 1.0, ui.p.accent.alpha(0.7));
        let e = ui.field(id(RUN), f.inset(13.0, 0.0), tr("A program, folder, document or address"), 13.5);
        a.cut_top(12.0);
        let mut b = a.cut_top(34.0);
        if ui.toggle(id("asadmin"), b.cut_left(42.0), admin) {
            self.running = Some((at, !admin));
            ui.m.focus = Some(id(RUN));
        }
        b.cut_left(8.0);
        ui.say(tr("With administrator rights"), rect(b.x, b.y, (b.w - 66.0).max(0.0), b.h), 13.0, 400, ui.p.dim);
        let (_, go) = ui.chip("go", b.right() - 58.0, b.y + 1.0, None, tr("Run"), false, true);
        ui.c.unlayer();
        if e.enter || go {
            let s = ui.typed(id(RUN)).trim().to_string();
            if !s.is_empty() {
                self.asks.push(Ask::Run(s, admin));
            }
            self.running = None;
            ui.m.focus = None;
        } else if e.escape || ui.i.press[0] && !r.contains(ui.i.mouse.0, ui.i.mouse.1) {
            self.running = None;
            ui.m.focus = None;
        }
    }
    fn draw_affinity(&mut self, ui: &mut Ui, size: (f32, f32)) {
        let Some(mut modal) = self.affinity.clone() else { return };
        for k in &ui.i.keys {
            if *k == Key::Escape {
                self.affinity = None;
                return;
            }
        }
        let cores = (0..usize::BITS as usize).filter(|b| (modal.sys_mask >> b) & 1 != 0).collect::<Vec<_>>();
        let cols = 4usize;
        let rows = cores.len().div_ceil(cols).clamp(1, 8);
        let h = 154.0 + rows as f32 * 32.0;
        let w = (size.0 - 40.0).min(460.0);
        let t = ui.since(modal.born, 0.2);
        ui.c.fill(rect(0.0, 0.0, size.0, size.1), 0.0, Color::BLACK.alpha(0.35 * t));
        let r = rect((size.0 - w) / 2.0, (size.1 - h) / 2.0 + (1.0 - t) * 12.0, w, h);
        ui.c.layer(t);
        ui.float(r, 20.0);
        let mut a = r.inset(22.0, 18.0);
        ui.say(&trf!("Processor affinity — {}", modal.name), a.cut_top(26.0), 15.5, 600, ui.p.text);
        a.cut_top(6.0);
        let all_on = modal.mask == modal.sys_mask;
        let mut all_row = a.cut_top(30.0);
        if ui.toggle(id("aff_all"), all_row.cut_left(42.0), all_on) {
            let first = modal.sys_mask & modal.sys_mask.wrapping_neg();
            modal.mask = if all_on { first.max(1) } else { modal.sys_mask };
        }
        all_row.cut_left(8.0);
        ui.say(tr("All processors"), all_row, 13.0, 500, ui.p.text);
        a.cut_top(8.0);
        let grid_h = rows as f32 * 32.0;
        let grid = a.cut_top(grid_h);
        let cw = grid.w / cols as f32;
        for (idx, cpu) in cores.iter().enumerate().take(cols * 8) {
            let cell = rect(grid.x + (idx % cols) as f32 * cw, grid.y + (idx / cols) as f32 * 32.0, cw - 6.0, 28.0);
            let bit = 1usize << *cpu;
            let on = modal.mask & bit != 0;
            let mut q = cell;
            if ui.toggle(nth(id("aff_cpu"), *cpu), q.cut_left(40.0), on) {
                let next = modal.mask ^ bit;
                if next != 0 {
                    modal.mask = next;
                }
            }
            q.cut_left(6.0);
            ui.say(&format!("CPU {cpu}"), q, 12.5, 400, ui.p.dim);
        }
        a.cut_top(12.0);
        let mut btns = a.cut_top(34.0);
        let mut close = false;
        if ui.button("aff_ok", btns.cut_right(92.0), tr("Apply"), true, modal.mask != 0) {
            self.asks.push(Ask::SetAffinity(modal.pids.clone(), modal.mask));
            close = true;
        }
        btns.cut_right(8.0);
        if ui.button("aff_cancel", btns.cut_right(88.0), tr("Cancel"), false, true) {
            close = true;
        }
        ui.c.unlayer();
        if close || (ui.i.press[0] && !r.contains(ui.i.mouse.0, ui.i.mouse.1)) {
            self.affinity = None;
        } else {
            self.affinity = Some(modal);
        }
    }
}

struct Line<'a> {
    name: &'a str,
    sub: Option<&'a str>,
    exe: &'a str,
    cmd: &'a str,
    rule: Option<&'a str>,
    count: usize,
    load: (f32, u64, f64, f32),
    hung: bool,
    eco: bool,
    suspended: bool,
    deep: bool,
}

fn priority_to_u8(p: Priority) -> u8 {
    match p {
        Priority::Low => PRIORITY_LOW,
        Priority::Below => PRIORITY_BELOW,
        Priority::Normal => PRIORITY_NORMAL,
        Priority::Above => PRIORITY_ABOVE,
        Priority::High => PRIORITY_HIGH,
        Priority::Realtime => PRIORITY_REALTIME,
    }
}

fn rule_badge(rule: &ProcessRule) -> String {
    let prio = rule.clamped_priority().map(|p| match p {
        PRIORITY_LOW => tr("Low"),
        PRIORITY_BELOW => tr("Below"),
        PRIORITY_NORMAL => tr("Normal"),
        PRIORITY_ABOVE => tr("Above"),
        PRIORITY_HIGH => tr("High"),
        _ => tr("Realtime"),
    });
    let eco = rule.eco == Some(true);
    match (prio, eco) {
        (Some(p), true) => trf!("{} · Eco", p),
        (Some(p), false) => trf!("Rule: {}", p),
        (None, true) => tr("Rule: Eco").into(),
        (None, false) if rule.affinity.is_some() => tr("Rule: Affinity").into(),
        (None, false) => tr("Rule").into(),
    }
}

fn net_key(nets: &[NetNow], idx: usize) -> String {
    let name = &nets[idx].name;
    let occ = nets[..=idx].iter().filter(|w| w.name == *name).count();
    if occ <= 1 {
        name.clone()
    } else {
        format!("{name} #{occ}")
    }
}
fn pct(v: f32) -> String {
    format!("{:.0}%", v.clamp(0.0, 1.0) * 100.0)
}
fn load(p: &Palette, v: f32) -> Color {
    if v > 0.9 {
        p.bad
    } else if v > 0.75 {
        p.warn
    } else {
        p.accent
    }
}
fn engine(s: &str) -> &'static str {
    match s.replace(' ', "").as_str() {
        "3D" => "3D",
        "Copy" => tr("Copying"),
        "VideoDecode" => tr("Decoding video"),
        "VideoEncode" => tr("Encoding video"),
        "VideoProcessing" => tr("Processing video"),
        s if s.starts_with("Compute") => tr("Computing"),
        "HighPriorityCompute" => tr("Urgent computing"),
        "HighPriority3D" => tr("Urgent 3D"),
        _ => tr("Other work"),
    }
}

#[cfg(test)]
mod tests;
