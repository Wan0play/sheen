//! The program: one thread that waits, hears what happened, changes the state and repaints
//! what the change touched. Between events it sleeps.
use crate::capture::CaptureOutcome;
use crate::hud::{HudSnapshot, PerfHud};
use crate::icons::FACE;
use crate::jobs::{self, Link, Loader, Msg, StatsAsk};
use crate::overlay::{in_the_middle, Overlay, Panel, Scene, Shown, Side, Slot};
use crate::snap_overlay::{FocusDimmer, PipCard, SnapZoneOverlay};
use crate::state::*;
use crate::surface::{Place, Poke, LEAP};
use crate::update::Answer;
use crate::views::topic;
use crate::win::{self, Call, Ev};
use sheen_compose::{Bitmap, Gfx};
use sheen_core::agents::{Agent, Phase};
use sheen_core::color::{Color, Palette};
use sheen_core::config::{Agents, Config, DiskShows, Edge, Glass, Hide, Island, Lang, MotionSpeed, MotionStyle, Seat, Theme, TileMode};
use sheen_core::edit::TextBox;
use sheen_core::extensions;
use sheen_core::i18n::tr;
use sheen_core::notify_rules::{self, NoteEntry, NotifyHistory, RuleAction};
use sheen_core::release::{Memory, News, Version};
use sheen_core::rules::{BalanceTracker, RuleStore, RunawayTracker};
use sheen_core::snippets::SnippetStore;
use sheen_core::stash::StashKind;
use sheen_core::store::{self, KeptTimer};
use sheen_core::tiling::{scroll_to_reveal, solve_master_stack, solve_scroll_strip};
use sheen_core::tray_menu::{self, Foreground, MenuFocus};
use sheen_core::usage::{self, Turn};
use sheen_core::{rect, Rect};
use sheen_motion::{Motion, Speed, Style};
use sheen_platform as os;
use sheen_platform::live_ops::DownloadWatcher;
use sheen_platform::pip::{self, MoveEvent, MoveWatcher};
use sheen_platform::sound_fx::{self, Cue};
use sheen_platform::{audio, keys, media, net, notify, power, taskbar, tray, util, wins};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};
use windows::core::Result;
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Things that happen at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tick {
    Minute,
    Second,
    Stats,
    /// Something the pill shows has run out.
    Pill,
    Windows,
    /// Paint the pictures that have come.
    Icons,
    /// Is anything covering a screen?
    Look,
    Cover,
    Tip,
    /// Short grace window before dismissing an open tooltip across inter-icon gaps.
    TipHide,
    /// The pointer left a preview.
    Unhover,
    /// The pointer has rested on the preview of a window, or has left it.
    Peek,
    /// Nothing has come of what was started.
    Passing,
    /// Put what was chosen where the user was writing.
    Paste,
    /// The picture of a screenshot reaches the pill.
    Land,
    /// What is being dragged hangs straight again.
    Level,
    Reveal,
    /// Is the window on the pointer still wanted there?
    Haul,
    /// The Start menu of Windows has opened where ours should have.
    Instead,
    /// Icons of what is being started hop again.
    Hop,
    Switcher,
    Apps,
    Files,
    Towns,
    Rescan,
    Weather,
    Calendars,
    Github,
    Limits,
    Agents,
    /// Is there a new version?
    Update,
    /// A new version waits for a quiet moment.
    Install,
    /// What an update has left behind can go.
    Clean,
    Save,
    Restyle,
    Display,
    Trim,
    /// The second click of a double click on a tray icon did not come.
    TrayClick,
    /// Give a tray app time to take focus or finish exiting.
    TrayMenu,
    SleepTimer,
    Desktops,
    KeepAwake,
    DisplayRates,
    Revert,
    /// 1 Hz refresh for the smoked-glass Performance Micro-HUD (only active while HUD is open).
    Hud,
    /// Cursor tracking during Shift+drag window snapping.
    SnapDrag,
    /// Periodic runaway process guard & foreground balance sample.
    Guard,
    /// Debounced `.toml` extension search invocation.
    ExtSearch,
    /// Periodic `.toml` extension bar widget refresh.
    ExtWidgets,
    /// Lightweight passive probe for external AI coding agents (Claude Code / Codex / hooks).
    AgentsExt,
    /// Periodic liveness sweep for active/finished browser downloads (only armed while non-empty).
    LiveDlCheck,
}

struct TrayMenu {
    window: isize,
    pid: u32,
    input: isize,
    focus: MenuFocus,
}

/// After this many failures the taskbar comes back while we keep trying.
const GIVE_BACK: u32 = 3;
/// How long a login code is offered.
const CODE: Duration = Duration::from_secs(45);
/// How often to look for a new version, in milliseconds.
const LOOK: u64 = 2 * 3_600_000;

/// What must be written to disk.
#[derive(Default)]
pub struct Unsaved {
    pub config: bool,
    pub todos: bool,
    pub own: bool,
    pub stash: bool,
    pub screen: bool,
    pub snippets: bool,
    pub notify_history: bool,
    pub habits: bool,
}

/// Something is being started. Until its window comes, the keyboard stays where it was, and that may be
/// with us. Windows lets the new window have it only sometimes: not after the next key, and that is
/// already the release of Enter; and not if a program hands the work to a copy that is running, as browsers do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Instead {
    /// Window that had focus before Windows Start popped up.
    under: isize,
    /// Number of `Esc` dismissal attempts sent while Windows Start held foreground.
    tries: u8,
    /// True when Sheen's Start was already open and merely lost focus to Windows Start.
    reopen_only: bool,
}

/// The window that was in front when the Start menu of Windows opened. Ours is about to.
struct Passing {
    /// Who had the keyboard at the start, and who gets it back if nothing comes.
    holder: isize,
    before: isize,
    /// The windows that were open then.
    known: Vec<isize>,
}

pub struct Services {
    pub audio: Sender<audio::Cmd>,
    pub media: Sender<media::Cmd>,
    pub net: Sender<net::Cmd>,
    pub notes: Sender<notify::Cmd>,
    pub light: Sender<power::Cmd>,
    pub power: Sender<power::Pick>,
    pub stats: Sender<StatsAsk>,
    pub clips: Sender<()>,
    pub loader: Loader,
}

/// How it was started.
#[derive(Clone, Default)]
pub struct Run {
    /// Beside the Windows taskbar: no keys taken, nothing hidden.
    pub trial: bool,
    /// Never take the keyboard; for automatic checks.
    pub hands_off: bool,
    /// Only on these screens: the first is bit 0. None of them means whatever the settings say.
    pub screens: u32,
    /// Optional Win32 named event to signal once bar/host windows are created.
    pub ready_event: Option<String>,
}

/// Whether Windows keeps the place of its hidden taskbar free.
#[derive(PartialEq)]
enum Room {
    Fine,
    Kept,
    Said,
}

pub struct App {
    pub gfx: Rc<Gfx>,
    pub st: State,
    pub motion: Motion,
    pub run: Run,
    pub link: Link,
    rx: Receiver<Msg>,
    host: isize,
    pub to: Services,
    pub screens: Vec<Overlay>,
    pub shown: Shown,
    pub dirty: u64,
    pub timers: Vec<(Tick, Instant)>,
    pub unsaved: Unsaved,
    lister: wins::Lister,
    walls: HashMap<isize, Rc<Bitmap>>,
    /// How full each limit was at the last look: account, limit, length.
    used_up: HashMap<(String, String, i64), f32>,
    /// When T3 Code last wrote something.
    agents_at: Option<(u64, std::time::SystemTime)>,
    // The pointer and the keyboard.
    pub hover: Option<(isize, Slot, Option<Place>)>,
    /// Where it is, on which input window.
    pub pointer: Option<(isize, f32, f32)>,
    /// Where the last event had it, on the desktop.
    pub last: (i32, i32),
    /// Cursor position when the switcher opened; hover selection waits until it moves.
    pub switch_cursor: Option<(i32, i32)>,
    /// The window that is shown in full, and the one whose preview the pointer is on.
    pub peek: sheen_platform::peek::Peek,
    pub peek_to: Option<isize>,
    /// Parts of a wheel step not used yet.
    pub turned: i32,
    pub grab: crate::input::Grab,
    pub focus_tray: bool,
    pub focus: Option<(isize, Slot, Place)>,
    /// What the place with the focus is called.
    pub focus_name: String,
    /// The panel was opened by pointing, so it leaves with the pointer and never takes the keyboard.
    pub soft: bool,
    /// Whose keyboard it was before a panel took it.
    before: isize,
    active: bool,
    tray_menu: Option<TrayMenu>,
    passing: Option<Passing>,
    // The world outside.
    /// Screens covered by something that is full screen, and those where a window reaches the bar.
    pub covered: Vec<isize>,
    reached: Vec<isize>,
    /// The screen where the pointer called the bar back.
    pub revealed: Option<isize>,
    /// Grace deadline keeping `revealed` open after pressing the Windows key in bar-only mode.
    pub revealed_until: Option<Instant>,
    pub game: bool,
    /// The window that was in front when the Start menu of Windows opened. Ours is about to.
    instead: Option<Instead>,
    visible: bool,
    listening: bool,
    used: (String, i64),
    /// The last notification shown, and when.
    said: (String, Instant),
    /// How many times in a row the screens could not be set up.
    failed: u32,
    room: Room,
    /// The windows have been listed before, so one that is not known is new.
    pub tray_click: Option<(usize, Instant)>,
    /// Apps being started, how many windows each had before, and how many hops are left.
    starting: Vec<(String, usize, u32)>,
    pub switch_all: Vec<isize>,
    // What was copied; see `clips`.
    pub pasting: Option<crate::clips::Pasting>,
    pub flight: Option<crate::clips::Flight>,
    pub shots: sheen_core::stash::ShotOffers,
    /// The last version of a screenshot that is being drawn on.
    pub sketch: Option<u64>,
    /// What is being dragged into another program.
    pub taking: Option<crate::clips::Taking>,
    /// Bring what is selected into view after the next painting.
    pub reveal: bool,
    apps_at: Option<Instant>,
    /// How long to wait before each further look at them, the next one last.
    apps_again: Vec<u64>,
    /// About updates, from one run to the next.
    memory: Memory,
    /// Cancellation token for an in-flight quiet background auto-update (cancelled if the user interacts).
    pub(crate) auto_update_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// The pins the order of the apps was made for.
    pins_were: Vec<String>,
    /// RAII watcher handles stopped on clean shutdown.
    watchers: Vec<util::WatchGuard>,
    /// Cached per-monitor `wins::behind` state updated on window events.
    behind: HashMap<isize, bool>,
    behind_dirty: bool,
    pub drop_on_pill: bool,
    night_light_applied: bool,
    pub perf_hud: PerfHud,
    pub snap_overlay: SnapZoneOverlay,
    pub focus_dimmer: FocusDimmer,
    pub pip_card: PipCard,
    move_watcher: Option<MoveWatcher>,
    download_watcher: Option<DownloadWatcher>,
    pub runaway_tracker: RunawayTracker,
    pub balance_tracker: BalanceTracker,
    dragging_win: Option<isize>,
    guard_started: Instant,
    ext_widget_due: HashMap<String, Instant>,
    pub(crate) finished_dl_until: Option<Instant>,
    live_dl_progress: HashMap<String, (u64, Instant)>,
    pub(crate) last_ram_trim: Option<Instant>,
    pub hover_anchor: Option<(isize, f32, f32)>,
    /// Motion Lab QA mode: 0.25x time dilation toggled via `> motion slow`.
    pub slow_mo: bool,
    /// True while the Adaptive Motion Governor is stepping down GPU glass effects (games / Battery Saver).
    pub governor_throttled: bool,
    /// Tooltip warm-up group deadline scoped to `(monitor, Slot)` for 0 ms instant handoff.
    pub tip_warm_until: Option<(isize, Slot, Instant)>,
    /// Monitor and surface slot that own the currently visible tooltip (if any).
    pub tip_source: Option<(isize, Slot)>,
    /// 40 ms exponentially weighted pointer velocity tracker in physical px/sec.
    pub pointer_vel: crate::input::PointerVelocity,
    /// Kinetic momentum burst state for the Settings navigation sidebar wheel.
    pub(crate) nav_scroll_burst: Option<(Instant, f32, i32)>,
    /// Last reorder slot index crossed during bar app/island drag (prevents duplicate clicks).
    pub(crate) last_drag_slot: Option<usize>,
    /// Current slider drag boundary state (`Some(-1)` at 0.0, `Some(1)` at 1.0, `None` interior).
    pub(crate) slider_bound: Option<i8>,
    /// Last scroll rubber-band boundary click timestamp (debounces rapid wheel spins).
    pub(crate) last_bound_click: Option<Instant>,
    pub(crate) cue_played: std::cell::Cell<bool>,
    pub(crate) click_role: std::cell::Cell<Option<crate::ui::Role>>,
    #[cfg(test)]
    pub(crate) cues_triggered: std::cell::RefCell<Vec<Cue>>,
    quit: bool,
}

/// What an app had open last. A menu that grows under the pointer is worse than one without them, so they have to be there when it
/// opens: usually that takes a few milliseconds, and if the disk is still asleep they come the next time.
fn recents(id: &str) -> Vec<String> {
    let id = if id == crate::apps::files::ID { sheen_core::tasks::EXPLORER.to_string() } else { id.to_string() };
    let (tell, hear) = std::sync::mpsc::channel();
    util::thread("recent", move || {
        let _ = tell.send(sheen_platform::recent::of(&id, 6));
    });
    hear.recv_timeout(Duration::from_millis(60)).unwrap_or_default()
}

pub fn file(name: &str) -> PathBuf {
    util::data_dir().join(name)
}

impl App {
    pub fn new(run: Run) -> Result<App> {
        let _ = std::fs::create_dir_all(util::data_dir());
        let cfg = Config::load(&file("config.toml"));
        let look = util::system_look();
        win::register()?;
        let host = win::host()?;
        let (link, rx) = Link::new(host);
        let gfx = Gfx::new()?;
        gfx.shared.set_family(&cfg.look.font);
        let mut st = State::new(cfg, look);
        st.user = util::user_name();
        st.todos = store::load(&file("todos.json"));
        st.own = store::load(&file("events.json"));
        st.stash = store::load(&file("stash.json"));
        st.screen = store::load(&file("screen.json"));
        st.snippets = SnippetStore::load(&file("snippets.json"));
        st.notify_history = NotifyHistory::load(&file("notify_history.json"));
        st.notify_history.prune(util::now());
        st.habits = store::load(&file("habits.json"));
        st.process_rules = RuleStore::load(&file("process_rules.json"));
        st.hud_open = st.cfg.hud.enabled;
        st.focus_dim_active = st.cfg.general.focus_dim;
        st.battery = power::battery();
        st.claude_ready = crate::install::claude_ready();
        if !run.trial && !run.hands_off {
            crate::install::mend_autostart();
            let link = link.clone();
            // The Task Scheduler takes a moment to answer.
            util::thread("mend", move || {
                if crate::install::mend_elevated_task() {
                    link.send(Msg::ElevatedMode(crate::install::elevated_task()));
                }
            });
        }
        st.autostart = crate::install::autostart();
        if !run.trial {
            crate::install::forget_folders();
            sheen_platform::asking::rescue();
        }
        let to = Services {
            audio: audio::start(link.post(Msg::Sound)),
            media: media::start(link.post(Msg::Track), link.post(Msg::Players)),
            net: net::start(link.post(Msg::Net)),
            notes: notify::start(link.post(Msg::Notes)),
            light: power::brightness(link.post(Msg::Screens)),
            power: power::schemes(link.post(Msg::Schemes)),
            stats: jobs::stats(&link),
            clips: jobs::clips(&link),
            loader: Loader::new(&link),
        };
        let hands_off = run.hands_off;
        let perf_hud = PerfHud::new();
        let snap_overlay = SnapZoneOverlay::new(&gfx);
        let focus_dimmer = FocusDimmer::new();
        let pip_card = PipCard::new(&gfx);
        let mut a = App {
            gfx,
            st,
            motion: Motion::default(),
            run,
            link,
            rx,
            host,
            to,
            screens: vec![],
            shown: Shown::default(),
            dirty: topic::ALL,
            timers: vec![],
            unsaved: Unsaved::default(),
            lister: wins::Lister::default(),
            walls: HashMap::new(),
            used_up: HashMap::new(),
            agents_at: None,
            hover: None,
            pointer: None,
            last: (0, 0),
            switch_cursor: None,
            peek: Default::default(),
            peek_to: None,
            turned: 0,
            grab: crate::input::Grab::None,
            focus_tray: false,
            focus: None,
            focus_name: String::new(),
            soft: false,
            before: 0,
            passing: None,
            active: false,
            tray_menu: None,
            covered: vec![],
            reached: vec![],
            revealed: None,
            revealed_until: None,
            game: false,
            instead: None,
            visible: true,
            listening: false,
            used: (String::new(), util::now()),
            said: (String::new(), Instant::now()),
            failed: 0,
            room: Room::Fine,
            tray_click: None,
            starting: vec![],
            switch_all: vec![],
            pasting: None,
            flight: None,
            shots: Default::default(),
            sketch: None,
            taking: None,
            reveal: false,
            apps_at: None,
            apps_again: vec![],
            memory: store::load(&crate::update::memory_file()),
            auto_update_cancel: None,
            pins_were: vec![],
            watchers: vec![],
            behind: HashMap::new(),
            behind_dirty: true,
            drop_on_pill: false,
            night_light_applied: false,
            perf_hud,
            snap_overlay,
            focus_dimmer,
            pip_card,
            move_watcher: None,
            download_watcher: None,
            runaway_tracker: RunawayTracker::new(),
            balance_tracker: BalanceTracker::new(),
            dragging_win: None,
            guard_started: Instant::now(),
            ext_widget_due: HashMap::new(),
            finished_dl_until: None,
            live_dl_progress: HashMap::new(),
            last_ram_trim: None,
            hover_anchor: None,
            slow_mo: false,
            governor_throttled: false,
            tip_warm_until: None,
            tip_source: None,
            pointer_vel: crate::input::PointerVelocity::default(),
            nav_scroll_burst: None,
            last_drag_slot: None,
            slider_bound: None,
            last_bound_click: None,
            cue_played: std::cell::Cell::new(false),
            click_role: std::cell::Cell::new(None),
            #[cfg(test)]
            cues_triggered: std::cell::RefCell::new(Vec::new()),
            quit: false,
        };
        keys::set_hotkeys(&a.st.cfg.hotkeys);
        a.sync_snippet_hooks();
        if a.st.cfg.look.night_light {
            power::set_night_light(true, a.st.cfg.look.night_kelvin);
            a.night_light_applied = true;
        }
        a.tidy();
        a.look();
        a.windows();
        a.build()?;
        a.take_over();
        jobs::slow(a.st.cfg.trying.slow && !a.run.trial);
        // Everything else arrives while the bar is already there.
        a.watchers = vec![wins::watch_guarded(a.link.post(Msg::Windows)), os::privacy::watch_guarded(a.link.post(Msg::InUse)), os::apps::watch_guarded(a.link.post(|()| Msg::AppsChanged))];
        if !hands_off {
            if a.st.cfg.general.mft_search {
                jobs::start_mft(&a.link);
            }
            if !a.run.trial && a.st.cfg.general.drag_snap_zones {
                a.move_watcher = Some(MoveWatcher::start(a.link.post(Msg::Move)));
            }
            if a.st.cfg.general.live_downloads {
                let post = a.link.post(Msg::Download);
                a.download_watcher = DownloadWatcher::start(move |dl| post(dl)).ok();
            }
        }
        if a.st.cfg.general.extensions {
            a.reload_extensions();
        }
        a.refresh_apps();
        a.wallpaper();
        a.power();
        a.sync_hud();
        a.sync_focus_dim();
        jobs::virtual_desktops(&a.link);
        jobs::display_rates(&a.link);
        let now = Instant::now();
        for t in [Tick::Minute, Tick::Weather, Tick::Calendars, Tick::Github, Tick::Limits, Tick::Agents, Tick::Look] {
            a.at(t, now);
        }
        if !hands_off && (a.st.cfg.general.runaway_guard || a.st.cfg.general.foreground_balance) {
            a.after(Tick::Guard, 4000);
        }
        if !hands_off && a.st.cfg.alerts.agents != Agents::Off {
            a.after(Tick::AgentsExt, 3000);
        }
        a.arrived();
        if !a.st.cfg.general.welcomed && !hands_off {
            a.open(What::Welcome(0), None, None);
        }
        Ok(a)
    }

    // Time.

    /// Do this at `when`; an earlier appointment is kept.
    pub fn at(&mut self, t: Tick, when: Instant) {
        match self.timers.iter_mut().find(|x| x.0 == t) {
            Some(x) => x.1 = x.1.min(when),
            None => self.timers.push((t, when)),
        }
    }
    pub fn after(&mut self, t: Tick, ms: u64) {
        self.at(t, Instant::now() + Duration::from_millis(ms));
    }
    /// Do this `ms` from now, however often it was asked for before.
    pub fn later(&mut self, t: Tick, ms: u64) {
        self.cancel(t);
        self.after(t, ms);
    }
    pub fn cancel(&mut self, t: Tick) {
        self.timers.retain(|x| x.0 != t);
    }
    pub fn waiting(&self, t: Tick) -> bool {
        self.timers.iter().any(|x| x.0 == t)
    }
    fn suspended(&self) -> bool {
        !self.visible || self.game
    }

    pub fn main_loop(&mut self) {
        if !self.run.hands_off {
            sheen_platform::peek::clear();
        }
        while !self.quit {
            let next = self.settle();
            // The compositor sends what was changed from inside `GetMessageW`. Waiting in any
            // other way, however similar, leaves its changes lying around until something else happens.
            unsafe {
                let mut m = MSG::default();
                let due = next.is_some_and(|t| t <= Instant::now());
                if !due {
                    let ms = next.map_or(60_000, |t| t.saturating_duration_since(Instant::now()).as_millis().min(60_000) as u32 + 1);
                    SetTimer(Some(util::hwnd(self.host)), 1, ms, None);
                    let r = GetMessageW(&mut m, None, 0, 0).0;
                    let _ = KillTimer(Some(util::hwnd(self.host)), 1);
                    if r <= 0 {
                        self.quit = true;
                    } else {
                        // Without this the key that wakes us up types nothing.
                        let _ = TranslateMessage(&m);
                        DispatchMessageW(&m);
                    }
                } else {
                    let _ = KillTimer(Some(util::hwnd(self.host)), 1);
                }
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    if m.message == WM_QUIT {
                        self.quit = true;
                    }
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
            }
            while let Some(e) = win::next() {
                self.event(e);
            }
            self.sync_ime();
            self.link.awake();
            while let Ok(m) = self.rx.try_recv() {
                self.message(m);
            }
            let now = Instant::now();
            let due: Vec<Tick> = self.timers.iter().filter(|t| t.1 <= now).map(|t| t.0).collect();
            for t in due {
                self.cancel(t);
                self.tick(t);
            }
        }
        self.stop_peek();
        self.leave();
    }

    /// Repaint what changed and find out when something happens next.
    fn settle(&mut self) -> Option<Instant> {
        if self.gfx.needs_recover() && self.gfx.recover() {
            for s in &mut self.screens {
                let _ = s.recover(&self.st, self.motion);
            }
            self.restyle();
            self.dirty |= topic::ALL;
        }
        if self.dirty != 0 {
            self.aside();
            let dirty = std::mem::take(&mut self.dirty);
            self.refresh(dirty);
        }
        let now = Instant::now();
        let mut next = None::<Instant>;
        for s in &mut self.screens {
            if let Some(t) = s.tick(now) {
                next = Some(next.map_or(t, |n| n.min(t)));
            }
        }
        if let Some(t) = self.snap_overlay.tick(now) {
            next = Some(next.map_or(t, |n| n.min(t)));
        }
        self.timers.iter().map(|t| t.1).chain(next).min()
    }

    fn refresh(&mut self, dirty: u64) {
        let mut failed = false;
        for s in &mut self.screens {
            failed |= s.refresh(&self.st, self.motion, &self.shown, dirty).is_err();
        }
        if dirty & topic::ARRIVED != 0 {
            self.st.arrived.clear();
        }
        // The graphics device can be taken away at any time: a driver update, a crash, sleep.
        if (failed || self.gfx.needs_recover()) && self.gfx.recover() {
            for s in &mut self.screens {
                let _ = s.recover(&self.st, self.motion);
            }
            self.restyle();
            for s in &mut self.screens {
                let _ = s.refresh(&self.st, self.motion, &self.shown, topic::ALL);
            }
        }
        let wanted: Vec<String> = self.st.wanted.borrow_mut().drain().collect();
        self.take_off();
        if std::mem::take(&mut self.reveal) {
            if let Some((n, slot)) = self.front() {
                let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| {
                    let what = s.what.clone();
                    s.page.reveal(cx, &what)
                });
            }
        }
        if !wanted.is_empty() {
            self.thin_out();
        }
        for k in wanted {
            // Remember that it is on its way, or it would be asked for with every repaint.
            if self.st.icons.borrow_mut().insert(k.clone(), None).is_none() {
                self.to.loader.load(k);
            }
        }
        self.check_focus();
        self.demand();
        // Only visible app icons on the window's screen (or the sole main bar).
        let replace = !self.run.trial && self.st.cfg.general.replace_taskbar && self.visible && !self.game;
        win::minimize_targets(self.st.wins.iter().filter_map(|w| {
            if !replace {
                return None;
            }
            let screen = self.screen(if self.st.cfg.bar.all_screens { w.monitor } else { self.st.main })?;
            let id = self.st.owner.get(&w.hwnd)?;
            Some((w.hwnd, screen.minimize_rect(id)?))
        }));
        if !self.suspended() {
            crate::uia::publish(self);
        }
    }

    /// Start and stop whatever costs something, depending on what is on show.
    fn demand(&mut self) {
        let bar = !self.suspended() && self.screens.iter().any(|s| s.side == Side::Here);
        let widget = match self.shown.panel.as_ref().map(|p| &p.what) {
            Some(What::Widget(i)) => Some(*i),
            _ => None,
        };
        let measured = |i: &Island| matches!(i, Island::Memory | Island::Cpu | Island::Gpu | Island::Disk | Island::Network);
        let hud_live = self.st.hud_open && !self.suspended() && !self.run.hands_off;
        let visible_stats = hud_live || widget.is_some_and(|i| measured(&i)) || bar && self.st.cfg.bar.order.iter().any(measured);
        let auto_trim = self.st.cfg.general.auto_trim_ram && !self.run.hands_off;
        let stats = !self.suspended() && (visible_stats || auto_trim);
        if stats && !self.waiting(Tick::Stats) {
            // Real numbers as soon as possible: the processor's load needs two looks.
            self.after(
                Tick::Stats,
                if !visible_stats {
                    5000
                } else if self.st.cpu.len() < 2 {
                    250
                } else if widget.is_some() || hud_live {
                    1000
                } else {
                    2000
                },
            );
        } else if !stats {
            self.cancel(Tick::Stats);
        }
        if hud_live {
            if !self.waiting(Tick::Hud) {
                self.after(Tick::Hud, 1000);
            }
        } else {
            self.cancel(Tick::Hud);
            if self.perf_hud.is_visible() {
                self.perf_hud.set_visible(false);
            }
        }
        // The second hand: a running timer, or a song that is being looked at.
        let home = self.shown.panel.as_ref().is_some_and(|p| p.what == What::Home);
        let playing = self.st.track.as_ref().is_some_and(|t| t.playing);
        let running = self.st.timer.as_ref().filter(|t| t.paused.is_none()).map(|t| t.left());
        if let Some(left) = running {
            let ms = left.subsec_millis() as u64 + 2;
            self.after(Tick::Second, if ms > 990 || left.is_zero() { 1 } else { ms });
        } else if home && playing {
            self.after(Tick::Second, 1000);
        }
        // When does what the pill shows run out?
        let now = Instant::now();
        let secs = Duration::from_secs(self.st.cfg.alerts.seconds as u64);
        let code_at = self.st.code.as_ref().and_then(|c| code_pill_deadline(c, now, secs));
        let now_unix = util::now();
        let stash_exp = self.st.stash.items.iter().filter_map(|i| i.expires_at).min().map(|e| now + Duration::from_secs((e - now_unix).max(1) as u64));
        let snooze_at = self.st.notify_history.snoozed.first().map(|s| now + Duration::from_secs((s.wake_unix - now_unix).max(1) as u64));
        if self.finished_dl_until.is_some_and(|u| u <= now) {
            self.finished_dl_until = None;
            self.st.live_downloads.retain(|d| !d.finished);
            self.dirty |= topic::LIVE_OPS | topic::PILL;
        }
        let ends = [self.st.volume_until, self.st.toast.as_ref().map(|t| t.until), code_at, self.st.shot.map(|s| s.until), stash_exp, self.finished_dl_until, snooze_at];
        if let Some(t) = ends.into_iter().flatten().filter(|t| *t > now).min() {
            self.cancel(Tick::Pill);
            self.at(Tick::Pill, t);
        }
        let dance = self.visible && !self.game && playing && !self.motion.reduced && self.screens.iter().any(|s| s.has_wave());
        if dance != self.listening {
            self.listening = dance;
            if dance {
                audio::listen(self.link.post(Msg::Levels));
            } else {
                audio::stop_listening();
                self.st.levels = [0.0; os::audio::BANDS];
                let time = if self.motion.reduced { Duration::from_millis(1) } else { Duration::from_millis(250) };
                for s in &self.screens {
                    s.levels(&[0.0; 5], time);
                }
            }
        }
    }

    fn tick(&mut self, t: Tick) {
        match t {
            Tick::Minute => {
                self.st.now = util::local_now();
                self.dirty |= topic::CLOCK | topic::AGENDA;
                self.power();
                self.screen_time();
                self.sweep_stash_expired();
                self.fire_due_reminders();
                self.wake_snoozed_notes();
                self.st.notify_history.prune(util::now());
                self.after(Tick::Minute, (60 - self.st.now.rem_euclid(60)) as u64 * 1000 + 20);
            }
            Tick::Second => {
                if self.st.timer.as_ref().is_some_and(|t| t.paused.is_none() && t.left().is_zero()) {
                    self.timer_done();
                }
                self.dirty |= topic::TIMER | if self.shown.panel.as_ref().is_some_and(|p| p.what == What::Home) { topic::MEDIA } else { 0 };
            }
            Tick::Stats => {
                if self.suspended() {
                    return;
                }
                let widget = match self.shown.panel.as_ref().map(|p| &p.what) {
                    Some(What::Widget(i)) => Some(*i),
                    _ => None,
                };
                let bar = self.screens.iter().any(|s| s.side == Side::Here);
                let on_bar = |i: Island| bar && self.st.cfg.bar.order.contains(&i);
                let ask = StatsAsk {
                    disks: widget == Some(Island::Disk) || on_bar(Island::Disk),
                    disk_activity: widget == Some(Island::Disk) || on_bar(Island::Disk) && self.st.cfg.bar.disk == DiskShows::Activity,
                    gpu: (self.st.hud_open && self.st.cfg.hud.show_gpu) || widget == Some(Island::Gpu) || on_bar(Island::Gpu),
                    gpu_details: widget == Some(Island::Gpu) || (self.st.hud_open && self.st.cfg.hud.show_gpu),
                    top: match widget {
                        Some(Island::Memory) => Some(true),
                        Some(Island::Cpu) => Some(false),
                        _ => None,
                    },
                };
                let _ = self.to.stats.send(ask);
            }
            Tick::Pill => {
                let now = Instant::now();
                if self.st.toast.as_ref().is_some_and(|t| t.until <= now) {
                    self.st.toast = None;
                }
                if self.st.code.as_ref().is_some_and(|c| c.until <= now) {
                    self.st.code = None;
                    if self.soft && self.panel() == Some(&What::Code) {
                        self.close(false);
                    }
                }
                self.shot_expires();
                self.sweep_stash_expired();
                self.wake_snoozed_notes();
                if self.finished_dl_until.is_some_and(|u| u <= now) {
                    self.finished_dl_until = None;
                    self.st.live_downloads.retain(|d| !d.finished);
                    self.dirty |= topic::LIVE_OPS;
                }
                self.dirty |= topic::PILL | topic::NOTES;
            }
            Tick::Paste => self.go_on_pasting(),
            Tick::Land => {
                let had_flight = self.screens.iter().any(|s| s.has_shot_flight());
                self.land();
                if had_flight && !self.screens.iter().any(|s| s.has_shot_flight()) {
                    self.play_cue(Cue::Click);
                }
            }
            Tick::Level => self.level(),
            Tick::Windows => {
                self.windows();
                self.look_around();
            }
            Tick::Passing => {
                if let Some(p) = self.passing.take() {
                    let ours = self.screens.iter().any(|s| s.input == p.holder);
                    if ours && wins::foreground() == p.holder && self.shown.panel.is_none() && wins::exists(p.before) {
                        wins::activate(p.before);
                    }
                }
            }
            Tick::Haul => self.haul(),
            Tick::Instead => self.instead_of_start(),
            Tick::Icons => self.dirty |= topic::ARRIVED,
            Tick::Look => {
                let outcome = run_tick_look(
                    self.visible,
                    self,
                    |app| {
                        app.look_around();
                        app.game
                    },
                    |app| app.look_for_room(),
                );
                if let Some(ms) = outcome.reschedule_ms {
                    self.after(Tick::Look, ms);
                }
            }
            Tick::Cover => taskbar::cover(),
            Tick::Tip => self.show_tip(),
            Tick::TipHide => self.dismiss_tip(),
            Tick::Unhover => {
                if self.soft {
                    if matches!(self.grab, crate::input::Grab::None) {
                        self.close(false);
                    } else {
                        // Closing lets go of whatever is pressed, and the click would be lost.
                        self.after(Tick::Unhover, 120);
                    }
                }
            }
            Tick::Peek => self.peek_now(),
            Tick::Reveal => {
                if let Some(s) = self.screens.iter().find(|s| s.side != Side::Here && !self.covered.contains(&s.m.id) && self.at_edge(s)) {
                    self.revealed = Some(s.m.id);
                    self.look_around();
                }
            }
            Tick::Hop => self.hop(),
            Tick::Switcher => self.open_switcher(),
            Tick::Apps => {
                self.apps_at = None;
                self.refresh_apps();
                if let Some(ms) = self.apps_again.pop() {
                    self.after(Tick::Apps, ms);
                }
            }
            Tick::Files => {
                let q = self.st.draft(Field::Search).trim().to_string();
                if self.st.cfg.search.files && q.chars().count() >= 2 {
                    jobs::files(&self.link, q, self.st.cfg.general.mft_search);
                }
            }
            Tick::Towns => {
                let q = self.st.draft(Field::Town).trim().to_string();
                if q.chars().count() >= 2 {
                    jobs::towns(&self.link, &q);
                }
            }
            Tick::Rescan => {
                if matches!(self.panel(), Some(What::Quick(Quick::Wifi | Quick::Bluetooth))) {
                    let _ = self.to.net.send(net::Cmd::Scan);
                    self.after(Tick::Rescan, 10_000);
                }
            }
            Tick::Weather => {
                if let Some(t) = &self.st.cfg.weather.town {
                    jobs::weather(&self.link, t);
                    self.after(Tick::Weather, 30 * 60_000);
                }
            }
            Tick::Calendars => {
                let urls = self.st.cfg.feeds.calendars.clone();
                if !urls.is_empty() {
                    jobs::calendars(&self.link, urls);
                    self.after(Tick::Calendars, 30 * 60_000);
                }
            }
            Tick::Github => {
                if !self.st.cfg.feeds.github.is_empty() {
                    jobs::github(&self.link, &self.st.cfg.feeds.github);
                    self.after(Tick::Github, 60 * 60_000);
                }
            }
            Tick::Limits => {
                if self.suspended() {
                    return;
                }
                jobs::limits(&self.link, &self.st.cfg.ai);
                self.after(Tick::Limits, if self.st.cfg.bar.order.contains(&Island::Ai) { 60_000 } else { 600_000 });
            }
            Tick::Agents if self.st.cfg.alerts.agents != Agents::Off => {
                if self.suspended() {
                    return;
                }
                let now = sheen_platform::agents::root().and_then(|r| sheen_platform::agents::stamp(&r));
                if now != self.agents_at {
                    self.agents_at = now;
                    jobs::agents(&self.link);
                }
                self.after(Tick::Agents, 2000);
            }
            Tick::Agents => {
                (self.agents_at, self.st.agents) = (None, None);
                self.dirty |= topic::APPS | topic::PILL;
            }
            Tick::Update => {
                if self.st.cfg.general.updates && !self.st.update.busy() {
                    crate::update::look(&self.link);
                    self.after(Tick::Update, LOOK);
                }
            }
            Tick::Install => self.install_quietly(),
            Tick::Clean if self.st.update.busy() => {}
            Tick::Clean => crate::update::clean_temp(),
            Tick::Save => self.save(),
            Tick::Restyle => self.restyle(),
            Tick::Display => self.rebuild(),
            Tick::Trim => {
                if self.shown.panel.is_none() {
                    self.thin_out();
                    self.gfx.trim();
                    util::give_back();
                }
            }
            Tick::TrayClick => self.tray_click = None,
            Tick::TrayMenu => self.tray_foreground(true),
            Tick::SleepTimer => {
                if self.st.sleep_at.take().is_some() {
                    self.save();
                    util::session::sleep();
                }
            }
            Tick::Desktops => jobs::virtual_desktops(&self.link),
            Tick::KeepAwake => {
                self.st.keep_awake = None;
                power::set_keep_awake(false);
                self.dirty |= topic::POWER | topic::HEALTH;
            }
            Tick::DisplayRates => jobs::display_rates(&self.link),
            Tick::Revert => {
                if let Some(pr) = self.st.pending_revert.take() {
                    self.set_without_revert(pr.prev);
                }
            }
            Tick::Hud => {
                if self.st.hud_open && !self.suspended() && !self.run.hands_off {
                    self.paint_hud();
                    self.after(Tick::Hud, 1000);
                } else {
                    self.perf_hud.set_visible(false);
                }
            }
            Tick::SnapDrag => {
                if let Some(_hwnd) = self.dragging_win {
                    let shift = win::held(windows::Win32::UI::Input::KeyboardAndMouse::VK_SHIFT);
                    if self.st.cfg.general.drag_snap_zones && shift && !self.game {
                        let (cx, cy) = util::cursor();
                        let pt = (cx as f32, cy as f32);
                        let mon = util::monitor_at(cx, cy);
                        let work = self.monitor_work_rect(mon);
                        let scale = self.monitor_scale(mon);
                        if snap_overlay_needs_show(self.snap_overlay.is_visible(), self.snap_overlay.work(), self.snap_overlay.scale(), work, scale) {
                            self.snap_overlay.show_for_monitor_at(work, scale, self.st.pal, self.motion, Some(pt));
                        } else {
                            self.snap_overlay.update_cursor(pt);
                        }
                    } else if self.snap_overlay.is_visible() {
                        let _ = self.snap_overlay.hide();
                    }
                    self.later(Tick::SnapDrag, 16);
                } else if self.snap_overlay.is_visible() {
                    let _ = self.snap_overlay.hide();
                }
            }
            Tick::Guard => {
                if self.suspended() || self.run.hands_off || (!self.st.cfg.general.runaway_guard && !self.st.cfg.general.foreground_balance) {
                    return;
                }
                jobs::guard_sample(&self.link);
                self.after(Tick::Guard, 3000);
            }
            Tick::ExtSearch => {
                if !self.st.cfg.general.extensions || self.panel() != Some(&What::Start) {
                    return;
                }
                let q = self.st.draft(Field::Search).trim().to_string();
                if let Some((ext, arg)) = extensions::match_prefix(&self.st.ext_manifests, &q) {
                    jobs::ext_search(&self.link, q.clone(), ext.clone(), arg.to_string());
                }
            }
            Tick::ExtWidgets => {
                if self.suspended() || self.run.hands_off || !self.st.cfg.general.extensions {
                    return;
                }
                let now = Instant::now();
                let mut next_due: Option<Instant> = None;
                for ext in &self.st.ext_manifests {
                    if !ext.enabled || ext.widget_interval_secs == 0 {
                        continue;
                    }
                    let interval = Duration::from_secs(ext.widget_interval_secs.max(5));
                    let due = self.ext_widget_due.get(&ext.id).copied().unwrap_or(now);
                    if due <= now {
                        jobs::ext_widget(&self.link, ext.clone());
                        let next = now + interval;
                        self.ext_widget_due.insert(ext.id.clone(), next);
                        next_due = Some(next_due.map_or(next, |n| n.min(next)));
                    } else {
                        next_due = Some(next_due.map_or(due, |n| n.min(due)));
                    }
                }
                if let Some(t) = next_due {
                    self.at(Tick::ExtWidgets, t);
                }
            }
            Tick::AgentsExt => {
                if self.suspended() || self.run.hands_off || self.st.cfg.alerts.agents == Agents::Off {
                    return;
                }
                jobs::agents_ext(&self.link);
                self.after(Tick::AgentsExt, 4000);
            }
            Tick::LiveDlCheck => self.sweep_live_downloads(),
        }
    }

    // What the system says.

    fn event(&mut self, e: Ev) {
        match e {
            Ev::Active(h, on) => {
                if !self.screens.iter().any(|s| s.input == h) {
                    return;
                }
                self.active = on;
                if self.tray_menu.is_some() {
                    self.tray_foreground(false);
                    return;
                }
                // Clicking anywhere else closes what is open — unless Windows Start just popped up
                // on top of our Start menu, in which case dismiss Windows Start and reclaim focus.
                if !on && !self.soft && self.shown.panel.is_some() && !matches!(self.panel(), Some(What::Welcome(_))) {
                    if self.panel() == Some(&What::Switcher) {
                        if !keys::alt_held() {
                            self.end_switch();
                        }
                    } else if self.st.cfg.general.win_key && !self.run.trial && self.panel() == Some(&What::Start) && wins::is_start(wins::foreground()) {
                        if self.st.cfg.general.replace_taskbar {
                            taskbar::cover();
                        }
                        if self.instead.is_none() {
                            self.instead = Some(Instead { under: self.before, tries: 0, reopen_only: true });
                            self.after(Tick::Instead, 20);
                        }
                    } else {
                        self.close(false);
                    }
                } else if !on {
                    self.close_menu();
                }
            }
            Ev::Shell(code, h) => self.shell(code, h),
            Ev::Clipboard => {
                if self.st.cfg.feeds.clipboard {
                    let _ = self.to.clips.send(());
                }
            }
            Ev::Settings(what) => {
                // SPI_SETDESKWALLPAPER
                if what == 0x14 {
                    self.wallpaper();
                }
                let look = util::system_look();
                if look != self.st.look {
                    let grown = look.text != self.st.look.text;
                    self.st.look = look;
                    self.look();
                    if grown {
                        self.start_over();
                    }
                    self.restyle();
                    self.wallpaper();
                }
                // Only rebuild on display/workarea/DPI-related SPI broadcasts.
                if matches!(what, 0x002A | 0x002F | 0x009E) {
                    taskbar::invalidate_bars();
                    self.after(Tick::Display, 400);
                }
            }
            Ev::Display => {
                taskbar::invalidate_bars();
                self.behind_dirty = true;
                self.after(Tick::Display, 400);
                self.after(Tick::DisplayRates, 500);
            }
            Ev::Resumed => {
                self.behind_dirty = true;
                // Re-register the low-level keyboard hook after sleep/hibernate in case Windows
                // dropped or desynced the hook across power transitions.
                keys::stop();
                self.take_keys();
                self.after(Tick::Display, 800);
                self.after(Tick::Minute, 0);
                for t in [Tick::Weather, Tick::Calendars, Tick::Github] {
                    self.later(t, 8000);
                }
                let _ = self.to.net.send(net::Cmd::Refresh);
            }
            Ev::Visible(on) => {
                self.screen_time();
                let was = self.visible;
                self.visible = on;
                self.dirty |= topic::CLOCK;
                if on && !was {
                    self.behind_dirty = true;
                    // Always run `Tick::Look` on display/session resume — even while `self.game` is true —
                    // so unlocking after a fullscreen game closed cleanly clears `self.game` and un-throttles the governor.
                    if should_schedule_look_on_visible(on, was) {
                        self.after(Tick::Look, 0);
                    }
                    if !self.game {
                        if self.st.cfg.alerts.agents != Agents::Off {
                            self.after(Tick::Agents, 0);
                            if !self.run.hands_off {
                                self.after(Tick::AgentsExt, 1000);
                            }
                        }
                        if !self.run.hands_off && (self.st.cfg.general.runaway_guard || self.st.cfg.general.foreground_balance) {
                            self.after(Tick::Guard, 2000);
                        }
                        if !self.run.hands_off && self.st.cfg.general.extensions {
                            self.after(Tick::ExtWidgets, 500);
                        }
                        self.after(Tick::Limits, 0);
                        self.demand();
                    }
                } else if !on {
                    for t in [Tick::Look, Tick::Agents, Tick::AgentsExt, Tick::Guard, Tick::ExtWidgets, Tick::Hud, Tick::Limits, Tick::Stats] {
                        self.cancel(t);
                    }
                    self.perf_hud.set_visible(false);
                    self.demand();
                }
            }
            Ev::Power => self.power(),
            Ev::Explorer => {
                taskbar::invalidate_bars();
                // A new taskbar knows nothing about the old one, nor about our strips.
                if !self.run.trial {
                    taskbar::cover_again();
                }
                for s in &mut self.screens {
                    s.forget_strip();
                }
                self.reserve();
                self.after(Tick::Cover, 1500);
            }
            Ev::Ending => {
                self.screen_time();
                self.save();
            }
            Ev::Call(Call::Quit) => self.quit(),
            Ev::Call(Call::Show) => self.open(What::Settings(Page::Everyday), None, None),
            // The search over whole disks keeps each of them open. Windows formats none that is.
            Ev::Call(Call::Leave) => {
                jobs::stop_mft();
                self.st.mft_ready = false;
            }
            Ev::Call(Call::Back) if self.st.cfg.general.mft_search && !self.run.hands_off => jobs::start_mft(&self.link),
            Ev::Call(Call::Back) => {}
            Ev::Drop(h, files, text) => self.dropped(h, files, text),
            Ev::Drag(h, at) => self.dragged(h, at),
            Ev::Ask(h, n, a) => self.asked(h, n, a),
            e => self.input(e),
        }
    }

    fn shell(&mut self, code: u32, h: isize) {
        const ACTIVATED: [u32; 2] = [4, 0x8004];
        const FLASH: u32 = 0x8006;
        if code == FLASH && self.pass_to(h) {
            return;
        }
        if code == FLASH {
            if h != self.st.active && self.st.attention.insert(h) {
                self.dirty |= topic::APPS;
                if let Some(id) = self.st.owner.get(&h).cloned() {
                    self.poke(&id, Poke::Hop(LEAP));
                }
            }
            return;
        }
        if ACTIVATED.contains(&code) {
            self.behind_dirty = true;
            self.activated();
            for s in &self.screens {
                // A tray app's own popup must be free to appear over Quick settings.
                if !self.tray_menu.as_ref().is_some_and(|menu| menu.input == s.input) {
                    s.raise();
                }
            }
        }
        self.after(Tick::Windows, 40);
    }
    /// Something is about to be started: its window is to have the keyboard.
    pub fn expect(&mut self) {
        let known = self.st.wins.iter().filter(|w| !w.minimized).map(|w| w.hwnd).collect();
        let holder = wins::foreground();
        self.passing = Some(Passing { holder, before: self.before, known });
        // Started from the bar, the keyboard is with another program, where somebody may go on typing.
        let ours = self.screens.iter().any(|s| s.input == holder);
        self.later(Tick::Passing, if ours { 15_000 } else { 5000 });
        wins::let_forward();
    }
    /// This is the window that was started, or one that wants to come forward and may not.
    fn pass_to(&mut self, h: isize) -> bool {
        let Some(p) = self.passing.take() else { return false };
        self.cancel(Tick::Passing);
        // Somebody else has the keyboard by now, most likely the right one.
        let still = wins::foreground() == p.holder && h != p.holder;
        if still {
            wins::activate(h);
        }
        still
    }
    /// Let the icon of an app feel something, wherever it can be seen.
    pub fn poke(&mut self, id: &str, p: Poke) {
        for s in self.screens.iter_mut().filter(|s| s.side == Side::Here) {
            let _ = s.with(&self.st, self.motion, Slot::Bar(Island::Apps), |cx, s| s.page.poke(cx, id, p));
        }
    }
    /// The icon hops until the app has a new window, or it takes too long.
    pub fn starts(&mut self, id: &str) {
        let had = self.open_windows(id);
        self.starting.retain(|s| s.0 != id);
        // An app that is open already may only come to the front.
        self.starting.push((id.into(), had, if had > 0 { 2 } else { 8 }));
        self.later(Tick::Hop, 0);
    }
    fn open_windows(&self, id: &str) -> usize {
        self.st.tasks.iter().find(|t| t.id == id).map_or(0, |t| t.windows.len())
    }
    fn hop(&mut self) {
        let mut list = std::mem::take(&mut self.starting);
        list.retain_mut(|(id, had, left)| {
            let on = *left > 0 && self.open_windows(id) <= *had;
            if on {
                *left -= 1;
                self.poke(id, Poke::Hop(LEAP));
            }
            on
        });
        self.starting = list;
        let time = self.motion.hop();
        if !self.starting.is_empty() && !time.is_zero() {
            self.after(Tick::Hop, time.as_millis() as u64 + 40);
        }
    }
    /// Another window came to the front.
    fn activated(&mut self) {
        let h = wins::root_owner(wins::foreground());
        if self.screens.iter().any(|s| s.input == h) || h == 0 {
            return;
        }
        if self.st.active != h {
            self.screen_time();
            self.st.active = h;
            self.st.attention.remove(&h);
            self.dirty |= topic::APPS;
        }
        self.used.0 = self.st.owner.get(&h).cloned().unwrap_or_default();
        self.evaluate_profile_triggers();
        self.sync_focus_dim();
    }

    pub fn message(&mut self, m: Msg) {
        let st = &mut self.st;
        match m {
            Msg::Key(k) => self.key(k),
            Msg::Players(players) => {
                st.players = players;
                self.dirty |= topic::PLAYERS;
            }
            Msg::Track(t) => {
                let new = t.as_ref().and_then(|t| t.cover.clone());
                match new {
                    Some(p) => {
                        if !st.cover.as_ref().is_some_and(|c| std::sync::Arc::ptr_eq(&c.0, &p)) {
                            let tint = sheen_core::color::accent(&p.rgba());
                            st.cover = Some((p.clone(), Bitmap::new(p.w, p.h, p.bgra.clone()), tint));
                        }
                    }
                    None => st.cover = None,
                }
                st.track = t;
                self.dirty |= topic::MEDIA;
            }
            Msg::Levels(v) => {
                let playing = st.track.as_ref().is_some_and(|t| t.playing);
                let Some(v) = active_levels(self.listening, playing, v) else { return };
                st.levels = v;
                let flat = v == [0.0; os::audio::BANDS];
                for s in self.screens.iter().filter(|s| flat || s.has_wave()) {
                    s.levels(&v, Duration::from_millis(60));
                }
            }
            Msg::Sound(s) => {
                // While a slider is being dragged it knows better.
                let mine = matches!(&self.grab, crate::input::Grab::Slide(Slide::Volume | Slide::App(_), ..));
                if !mine && st.sound != s {
                    st.sound = s;
                    self.dirty |= topic::SOUND;
                }
            }
            Msg::Net(n) => {
                if st.net != n {
                    st.net = n;
                    self.dirty |= topic::NET;
                }
            }
            Msg::Screens(v) => {
                if !matches!(&self.grab, crate::input::Grab::Slide(Slide::Brightness(_), ..)) {
                    st.screens = v;
                    self.dirty |= topic::SOUND;
                }
            }
            Msg::Schemes((mode, plans)) => {
                if (st.mode, &st.plans) != (mode, &plans) {
                    (st.mode, st.plans) = (mode, plans);
                    self.dirty |= topic::POWER;
                }
            }
            Msg::InUse(v) => {
                st.in_use = v;
                self.dirty |= topic::PRIVACY;
            }
            Msg::Notes(e) => self.notes(e),
            Msg::Tray(e) => self.tray(e),
            Msg::Windows(wins::Change::List) => {
                self.behind_dirty = true;
                self.after(Tick::Windows, 40);
            }
            Msg::Windows(wins::Change::Foreground) => {
                self.behind_dirty = true;
                self.tray_foreground(false);
                self.sync_focus_dim();
                if self.mixed_glass() || self.game {
                    self.after(Tick::Look, 40);
                }
                // Hide Explorer's taskbar and dismiss Windows Start immediately when Windows opens
                // its own Start menu (e.g. while an elevated game had focus), avoiding a visible flash.
                let fg = wins::foreground();
                if self.st.cfg.general.win_key && !self.st.cfg.hotkeys.start.trim().is_empty() && !self.run.trial && wins::is_start(fg) {
                    if self.st.cfg.general.replace_taskbar {
                        taskbar::cover();
                    }
                    if self.instead.is_none() {
                        self.instead_of_start();
                    }
                } else if self.st.cfg.general.alt_tab
                    && !self.st.cfg.hotkeys.switcher.trim().is_empty()
                    && !self.run.trial
                    && !self.run.hands_off
                    && !keys::SWITCHING.load(Relaxed)
                    && keys::alt_held()
                    && wins::is_task_switcher(fg)
                {
                    // An elevated foreground window blocked WH_KEYBOARD_LL via UIPI so Windows opened
                    // its own Alt+Tab overlay. Explorer's overlay is Medium-IL, so dismiss it immediately
                    // and hand off cleanly to Sheen's switcher while Alt is still held.
                    keys::escape();
                    keys::SWITCHING.store(true, Relaxed);
                    self.key(keys::Key::Switch(keys::shift_held()));
                    self.open_switcher();
                    if !keys::alt_held() {
                        self.key(keys::Key::SwitchDone);
                    }
                }
            }
            Msg::Windows(wins::Change::Moved) => {
                self.behind_dirty = true;
                self.after(Tick::Look, 60);
            }
            Msg::Windows(wins::Change::Folder(h)) => self.catch_folder(h),
            Msg::Windows(wins::Change::Asked(h)) => self.choose_files(h),
            Msg::Windows(wins::Change::Taskbar) => {
                if !self.run.trial {
                    taskbar::cover();
                    self.after(Tick::Cover, 300);
                }
            }
            Msg::Stats(s, top) => {
                st.cpu.push_back(s.cpu);
                if let Some((_, load)) = s.gpu.first() {
                    st.gpu.push_back(*load);
                    if st.gpu.len() > 60 {
                        st.gpu.pop_front();
                    }
                } else {
                    st.gpu.clear();
                }
                st.traffic.push_back((s.down as f32, s.up as f32));
                while st.cpu.len() > 60 {
                    st.cpu.pop_front();
                }
                while st.traffic.len() > 60 {
                    st.traffic.pop_front();
                }
                st.stats = s;
                if let Some(t) = top {
                    st.top = t;
                }
                self.dirty |= topic::STATS;
                if !self.run.hands_off
                    && !self.game
                    && os::stats::should_auto_trim(
                        st.cfg.general.auto_trim_ram,
                        st.cfg.general.auto_trim_ram_pct,
                        st.stats.mem_used,
                        st.stats.mem_total,
                        self.last_ram_trim,
                        Instant::now(),
                        os::stats::AUTO_TRIM_COOLDOWN,
                    )
                {
                    self.last_ram_trim = Some(Instant::now());
                    jobs::trim_ram(&self.link, true);
                }
            }
            Msg::Copied(c) => self.copied(c),
            Msg::Dragged => {
                let pos = self.pointer();
                self.pointer_vel.sample(pos, Instant::now());
                self.drag_on();
            }
            Msg::Taken(yes) => {
                let (vx, vy) = self.pointer_vel.velocity(Instant::now());
                for s in &mut self.screens {
                    s.set_release_vel(vx, vy);
                }
                self.taken(yes);
            }
            Msg::Icon(k, p) => {
                // Whatever is still in use will be asked for again.
                if st.icons.borrow().len() > 500 {
                    st.icons.borrow_mut().retain(|k, _| k.starts_with("tray:"));
                    self.dirty |= topic::ICONS;
                }
                let was = st.icons.borrow_mut().insert(k.clone(), p.map(|p| Bitmap::new(p.w, p.h, p.bgra)));
                if was.flatten().is_some() {
                    self.dirty |= topic::ICONS;
                }
                // A list that opens asks for dozens, and they come one by one: whoever waits for them is painted once for
                // all that come within a moment.
                st.arrived.insert(k);
                self.after(Tick::Icons, 30);
            }
            Msg::Apps(mut v) => {
                // One Task Manager in the lists is enough.
                if st.cfg.general.tasks_app {
                    v.retain(|a| sheen_core::tasks::stand_in(&a.id, false, true).is_none() && sheen_core::tasks::stand_in(&a.target, false, true).is_none());
                }
                if st.apps == v {
                    return;
                }
                let gone: Vec<String> = st.apps.iter().map(|a| a.id.clone()).filter(|id| !v.iter().any(|a| a.id == *id)).collect();
                if !gone.is_empty() {
                    let mut icons = st.icons.borrow_mut();
                    for id in &gone {
                        icons.remove(id);
                    }
                    self.dirty |= topic::ICONS;
                }
                st.apps = v;
                self.mend_pins();
                self.windows();
                self.refresh_search();
                self.dirty |= topic::APPS | topic::SEARCH;
            }
            Msg::TasksEverywhere(on) => {
                st.tasks_everywhere = on;
                self.dirty |= topic::VIEW;
            }
            Msg::ElevatedMode(task) => {
                st.elevated_task = task;
                st.autostart = crate::install::autostart();
                self.dirty |= topic::VIEW;
            }
            Msg::AppsChanged => {
                self.apps_changed(1200);
            }
            Msg::Uninstalled(_, name, Err(e)) => self.say(&format!("{}: {name}", tr("That did not work")), &e),
            Msg::Uninstalled(id, name, Ok(())) => {
                st.apps.retain(|a| a.id != id);
                st.icons.borrow_mut().remove(&id);
                let start = st.cfg.bar.start_pins.clone().filter(|v| v.contains(&id));
                let bar = Some(st.pins().to_vec()).filter(|v| v.contains(&id));
                if start.is_some() || bar.is_some() {
                    let without = |v: Vec<String>| v.into_iter().filter(|p| *p != id).collect::<Vec<_>>();
                    let (start, bar) = (start.map(without), bar.map(without));
                    self.set(|c| {
                        c.bar.start_pins = start.or(c.bar.start_pins.take());
                        c.bar.pins = bar.or(c.bar.pins.take());
                    });
                }
                self.windows();
                self.refresh_search();
                self.dirty |= topic::APPS | topic::SEARCH | topic::ICONS;
                // Its shortcut may go a moment later, so rescan once it has settled.
                self.apps_changed(2000);
                self.say(&tr("{} is uninstalled").replace("{}", &name), "");
            }
            Msg::Pins(v) => {
                st.taskbar_pins = v.iter().map(|p| p.id.clone()).collect();
                st.shortcuts = v;
                self.mend_pins();
                self.windows();
            }
            Msg::Name(exe, name) => {
                st.insert_name(exe, name);
                self.dirty |= topic::APPS | topic::STATS;
            }
            Msg::Recent(v) => {
                st.recent = v;
                self.dirty |= topic::SEARCH;
            }
            Msg::Files(q, v) => {
                if st.draft(Field::Search).trim() == q {
                    st.results.retain(|h| !matches!(h.icon, IconRef::File(_)));
                    st.results.extend(v.iter().map(crate::search::file_hit));
                    crate::search::sort(&mut st.results);
                    self.dirty |= topic::SEARCH;
                }
            }
            Msg::Weather(w) => match w {
                Some(w) => {
                    st.weather = Some(w);
                    self.dirty |= topic::WEATHER;
                }
                // Perhaps there is no network yet.
                None => self.later(Tick::Weather, 60_000),
            },
            Msg::Towns(v) => {
                st.towns = v;
                self.dirty |= topic::VIEW;
            }
            Msg::Events(v, status) => {
                st.events = v;
                st.ics_status = status;
                self.dirty |= topic::AGENDA | topic::HEALTH;
            }
            Msg::Github(v) => {
                st.github = v;
                self.dirty |= topic::GITHUB;
            }
            Msg::Limits(accounts, found, ai_status) => {
                if st.accounts != accounts || st.found != found || st.ai_status != ai_status {
                    (st.accounts, st.found, st.ai_status) = (accounts, found, ai_status);
                    self.dirty |= topic::LIMITS | topic::HEALTH;
                }
                self.limits();
            }
            Msg::CityDetected(town) => {
                st.city_detecting = false;
                if let Some(t) = town {
                    self.set(|c| c.weather.town = Some(t));
                } else {
                    self.say(tr("That did not work"), "");
                }
                self.dirty |= topic::HEALTH | topic::WEATHER;
            }
            Msg::VirtualDesktops(v) => {
                st.desktops = v;
                self.dirty |= topic::DESKTOPS;
            }
            Msg::DisplayRates(v) => {
                st.display_rates = v;
                self.dirty |= topic::HEALTH;
            }
            Msg::ExportedBackup(res) => match res {
                Ok(p) => self.say(tr("Export backup"), &p),
                Err(e) => self.say(tr("That did not work"), &e),
            },
            Msg::ImportedConfig(res) => match *res {
                Ok(cfg) => {
                    self.set_without_revert(cfg);
                    self.say(tr("Import backup"), "");
                }
                Err(e) => self.say(tr("That did not work"), &e),
            },
            Msg::Release(a) => self.newest(a),
            Msg::Fetched(v) => {
                if st.update.busy() {
                    st.update.stage = Stage::Fetching(v);
                    self.dirty |= topic::UPDATE;
                }
            }
            Msg::Updated(Ok(true)) => {
                self.auto_update_cancel = None;
                st.update.stage = Stage::Ready;
                self.dirty |= topic::UPDATE;
                self.keep_timer();
                self.quit();
            }
            Msg::Updated(Ok(false)) => {
                // Quiet background update was cancelled because the user started interacting (e.g. reading release notes).
                self.auto_update_cancel = None;
                st.update.stage = Stage::Rest;
                self.dirty |= topic::UPDATE;
                if self.st.update.newer().is_some_and(|r| self.installs(r.version)) {
                    self.after(Tick::Install, 60_000);
                }
            }
            Msg::Updated(Err(e)) => {
                self.auto_update_cancel = None;
                if self.panel() != Some(&What::Update) {
                    self.say(tr("That did not work"), &e);
                }
                self.st.update.stage = Stage::Failed(e);
                self.dirty |= topic::UPDATE;
            }
            Msg::Agents(now) => {
                if now != st.agents {
                    self.agents(now);
                }
            }
            Msg::Wallpaper(small, accent, blurred) => {
                let small_bmp = Bitmap::new(small.w, small.h, small.bgra);
                let top_edge = st.cfg.bar.edge == Edge::Top;
                let fallback_luma = crate::overlay::sample_bitmap_luma(&small_bmp, top_edge);
                st.wallpaper = Some(small_bmp);
                let had = !self.walls.is_empty();
                self.walls = blurred.into_iter().map(|(id, p)| (id, Bitmap::new(p.w, p.h, p.bgra))).collect();
                st.backdrop_luma.clear();
                for s in &self.screens {
                    let luma = self.walls.get(&s.m.id).and_then(|b| crate::overlay::sample_bitmap_luma(b, top_edge)).or(fallback_luma);
                    if let Some(l) = luma {
                        st.backdrop_luma.insert(s.m.id, l);
                    }
                }
                let accent = accent.unwrap_or(sheen_core::color::rgb(0x7aa2f7));
                if accent != st.accent || had || !self.walls.is_empty() {
                    st.accent = accent;
                    self.look();
                    self.restyle();
                } else {
                    for s in &self.screens {
                        s.sync_scrim_boost(&self.st);
                    }
                }
                self.dirty |= topic::WALL;
            }
            Msg::Wallpapers(v) => {
                st.wallpapers = v;
                self.dirty |= topic::WALL;
            }
            Msg::ChosenIcon(id, path) => self.set(move |c| {
                c.bar.icons.insert(id.clone(), path.clone());
            }),
            Msg::Picked(p) => self.picked(p),
            Msg::MftStatus { ready, count } => {
                st.mft_ready = ready;
                st.mft_count = count;
                self.dirty |= topic::SEARCH | topic::VIEW;
            }
            Msg::CaptureDone(outcome) => match outcome {
                CaptureOutcome::OcrText(text) => {
                    let trimmed = text.trim().to_string();
                    if trimmed.is_empty() {
                        self.say(tr("Screen OCR"), tr("Nothing found"));
                    } else if self.copy(&trimmed) {
                        self.keep(StashKind::Text(trimmed.clone()));
                        let preview: String = trimmed.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect();
                        self.say(tr("Copied"), &preview);
                        self.play_cue(Cue::Done);
                    }
                }
                CaptureOutcome::Color(codes, oklch) => {
                    let picked = if oklch { codes.oklch } else { codes.hex };
                    if self.copy(&picked) {
                        self.keep(StashKind::Text(picked.clone()));
                        self.say(tr("Copied"), &picked);
                        self.play_cue(Cue::Done);
                    }
                }
                CaptureOutcome::Cancelled => {}
            },
            Msg::OcrDone(res) => match res {
                Ok(text) => {
                    let trimmed = text.trim().to_string();
                    if trimmed.is_empty() {
                        self.say(tr("OCR text"), tr("Nothing found"));
                    } else if self.copy(&trimmed) {
                        self.keep(StashKind::Text(trimmed.clone()));
                        let preview: String = trimmed.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect();
                        self.say(tr("Copied"), &preview);
                        self.play_cue(Cue::Done);
                    }
                }
                Err(e) => {
                    self.say(tr("That did not work"), &e);
                    self.play_cue(Cue::Alert);
                }
            },
            Msg::Download(dl) => {
                if !st.cfg.general.live_downloads {
                    return;
                }
                let now = Instant::now();
                if let Some(old) = dl.replaced_path.as_deref().filter(|s| !s.is_empty()) {
                    let old_key = old.to_ascii_lowercase();
                    let old_stem = std::path::Path::new(old).file_stem().and_then(|s| s.to_str()).unwrap_or("");
                    st.live_downloads.retain(|d| !d.path.eq_ignore_ascii_case(old) && (old_stem.is_empty() || d.finished || !d.name.eq_ignore_ascii_case(old_stem)));
                    self.live_dl_progress.remove(&old_key);
                }
                if dl.removed {
                    st.live_downloads.retain(|d| {
                        let same_path = !dl.path.is_empty() && d.path.eq_ignore_ascii_case(&dl.path);
                        let same_name = !d.finished && d.name.eq_ignore_ascii_case(&dl.name);
                        !(same_path || same_name)
                    });
                    if !dl.path.is_empty() {
                        self.live_dl_progress.remove(&dl.path.to_ascii_lowercase());
                    }
                    if !st.live_downloads.iter().any(|d| d.finished) {
                        self.finished_dl_until = None;
                    }
                    if st.live_downloads.is_empty() {
                        self.cancel(Tick::LiveDlCheck);
                    }
                    self.dirty |= topic::LIVE_OPS | topic::PILL;
                    return;
                }
                if let Some(pos) = st.live_downloads.iter().position(|d| (!dl.path.is_empty() && d.path.eq_ignore_ascii_case(&dl.path)) || d.name.eq_ignore_ascii_case(&dl.name)) {
                    st.live_downloads[pos] = dl.clone();
                } else {
                    st.live_downloads.insert(0, dl.clone());
                    st.live_downloads.truncate(6);
                }
                if dl.finished {
                    if !dl.path.is_empty() {
                        self.live_dl_progress.remove(&dl.path.to_ascii_lowercase());
                    }
                    self.finished_dl_until = Some(now + Duration::from_secs(10));
                    self.play_ambient_cue(Cue::Done);
                } else if !dl.path.is_empty() {
                    let k = dl.path.to_ascii_lowercase();
                    match self.live_dl_progress.get_mut(&k) {
                        Some((last_b, last_t)) => {
                            if dl.bytes != *last_b {
                                *last_b = dl.bytes;
                                *last_t = now;
                            }
                        }
                        None => {
                            self.live_dl_progress.insert(k, (dl.bytes, now));
                        }
                    }
                }
                if !self.st.live_downloads.is_empty() {
                    self.after(Tick::LiveDlCheck, 3000);
                }
                self.dirty |= topic::LIVE_OPS | topic::PILL;
            }
            Msg::AgentsExt(list) => {
                if st.live_agents_ext != list {
                    st.live_agents_ext = list;
                    self.dirty |= topic::LIVE_OPS | topic::PILL;
                }
            }
            Msg::ExtSearch(query, items) => {
                if st.draft(Field::Search).trim() == query {
                    st.ext_results = items;
                    st.results = crate::search::results(st, &query);
                    st.selected = st.selected.min(st.results.len().saturating_sub(1));
                    self.dirty |= topic::SEARCH | topic::EXT;
                }
            }
            Msg::ExtWidget(w) => {
                if let Some(existing) = st.ext_widgets.iter_mut().find(|x| x.id == w.id) {
                    *existing = w;
                } else {
                    st.ext_widgets.push(w);
                }
                self.dirty |= topic::EXT | topic::VIEW;
            }
            Msg::ShelfOpDone { title, body, reveal, copy } => {
                if let Some(text) = copy {
                    let _ = self.copy(&text);
                }
                self.say(&title, &body);
                if let Some(path) = reveal {
                    if let Some(t) = &mut self.st.toast {
                        t.note.link = Some(path);
                    }
                }
                self.play_cue(Cue::Done);
            }
            Msg::Move(ev) => match ev {
                MoveEvent::Start { hwnd } => {
                    if self.st.cfg.general.drag_snap_zones && !self.is_own_window(hwnd) && !self.game {
                        self.dragging_win = Some(hwnd);
                        self.later(Tick::SnapDrag, 16);
                    }
                }
                MoveEvent::End { hwnd } => {
                    self.dragging_win = None;
                    self.cancel(Tick::SnapDrag);
                    if let Some(target_rect) = self.snap_overlay.hide() {
                        if !self.is_own_window(hwnd) {
                            pip::apply_layout(&[(hwnd, target_rect)]);
                            self.play_cue(Cue::Snap);
                            self.after(Tick::Windows, 140);
                        }
                    }
                }
            },
            Msg::GuardSample { procs, fg_pid } => {
                let now_secs = self.guard_started.elapsed().as_secs();
                if self.st.cfg.general.runaway_guard {
                    let prev_pid = self.st.runaway.as_ref().map(|r| r.pid);
                    let next = self.runaway_tracker.update(&procs, fg_pid, now_secs, self.st.cfg.general.runaway_ram_gb, self.st.cfg.general.runaway_cpu_pct, 12);
                    if next != self.st.runaway {
                        let newly_raised = next.as_ref().is_some_and(|n| Some(n.pid) != prev_pid);
                        self.st.runaway = next;
                        self.dirty |= topic::GUARD | topic::PILL;
                        if newly_raised {
                            self.play_ambient_cue(Cue::Alert);
                        }
                    }
                } else if self.st.runaway.take().is_some() {
                    self.dirty |= topic::GUARD | topic::PILL;
                }
                if self.st.cfg.general.foreground_balance {
                    let plan = self.balance_tracker.update_with_rules(&procs, fg_pid, &self.st.process_rules);
                    jobs::apply_balance_plan(plan, self.st.process_rules.clone(), procs);
                }
            }
            Msg::RamTrimmed { result, auto } => self.on_ram_trimmed(result, auto),
        }
    }

    pub(crate) fn on_ram_trimmed(&mut self, result: os::stats::TrimResult, auto: bool) {
        self.last_ram_trim = Some(Instant::now());
        self.later(Tick::Stats, 0);
        if !auto {
            let detail = if result.freed_bytes >= 1024 * 1024 { tr("Freed {}").replace("{}", &crate::ui::bytes(result.freed_bytes)) } else { tr("Memory is already clean").into() };
            self.say(tr("RAM trimmed"), &detail);
            self.play_cue(Cue::Done);
        }
    }

    // The desktop around.

    /// Everything about how it looks: language, colours, motion.
    pub fn look(&mut self) {
        let (cfg, sys) = (&self.st.cfg, self.st.look);
        sheen_core::i18n::set_polish(match cfg.general.language {
            Lang::Auto => sys.polish,
            Lang::En => false,
            Lang::Pl => true,
        });
        let dark = match cfg.look.theme {
            Theme::Dark => true,
            Theme::Light => false,
            Theme::Auto => sys.dark,
        };
        let accent = match cfg.look.accent.as_str() {
            "windows" => sys.accent.map(|c| sheen_core::color::readable(sheen_core::color::rgb(c))),
            c => Color::parse(c),
        };
        let accent = accent.unwrap_or(self.st.accent);
        self.st.pal = match sys.contrast {
            Some(c) => Palette::of_contrast(c.map(sheen_core::color::rgb)),
            None => Palette::new(dark, accent, cfg.look.tint).lit(cfg.look.light),
        };
        self.apply_motion();
    }
    /// Recomputes `self.motion` and applies the Adaptive GPU/Battery Motion Governor to every overlay.
    /// Zero polling: evaluated only on look/config/restyle/power/game-mode/slow-mo transitions.
    pub fn apply_motion(&mut self) {
        self.apply_motion_inner(true);
    }
    fn apply_motion_inner(&mut self, sync_style: bool) {
        let cfg = &self.st.cfg;
        let dec = evaluate_governor(&cfg.look, self.game, battery_saving());
        self.governor_throttled = dec.throttled;
        self.motion = Motion {
            style: dec.style,
            speed: match cfg.look.speed {
                MotionSpeed::Relaxed => Speed::Relaxed,
                MotionSpeed::Normal => Speed::Normal,
                MotionSpeed::Snappy => Speed::Snappy,
            },
            reduced: !self.st.look.animations,
            instant_reduced: cfg.look.instant_reduced,
            slow_mo: self.slow_mo,
        };
        for s in &mut self.screens {
            let refract_changed = s.refraction_enabled() != dec.refraction;
            s.set_optical_effects(dec.refraction, dec.blur_bridge);
            if sync_style && refract_changed {
                s.sync_glass_style(&self.st);
            }
        }
        self.perf_hud.set_motion_full(cfg.look.odometer, self.motion);
        self.snap_overlay.set_motion(self.motion);
    }
    /// Whether windows are carried to their places. Not where movement is unwanted or a game needs the time.
    pub fn glides(&self) -> bool {
        self.st.cfg.trying.glide && self.st.look.animations && !self.governor_throttled
    }
    /// Without transparency in Windows there is nothing to blur.
    fn solid(&self) -> bool {
        self.st.pal.contrast || self.st.cfg.look.glass == Glass::Solid || !self.st.look.transparency && !self.clear_glass()
    }
    /// With its transparency switched off, Windows gives us nothing blurred. Who asks for live glass here still gets glass.
    fn clear_glass(&self) -> bool {
        !self.st.pal.contrast && !self.st.look.transparency && matches!(self.st.cfg.look.glass, Glass::Live | Glass::Mixed) && util::win11()
    }
    fn wallpaper_glass(&self) -> bool {
        self.st.cfg.look.glass == Glass::Wallpaper || (matches!(self.st.cfg.look.glass, Glass::Live | Glass::Mixed) && !util::win11())
    }
    fn mixed_glass(&self) -> bool {
        self.st.cfg.look.glass == Glass::Mixed && !self.wallpaper_glass() && !self.solid() && !self.clear_glass()
    }
    pub fn restyle(&mut self) {
        self.apply_motion_inner(false);
        let solid = self.solid();
        let mixed = self.mixed_glass();
        let clear = self.clear_glass();
        let use_wall = mixed || clear || self.wallpaper_glass();
        self.behind_dirty = true;
        for s in &mut self.screens {
            let wall = self.walls.get(&s.m.id).filter(|_| use_wall);
            if s.restyle(&self.st, self.motion, solid, wall, mixed, clear).is_err() && self.gfx.recover() {
                let _ = s.restyle(&self.st, self.motion, solid, wall, mixed, clear);
            }
        }
        self.dirty = topic::ALL;
        self.write_about();
    }
    /// What this copy found, for whoever has to find out why it looks the way it does. It stays on this computer.
    fn write_about(&self) {
        let l = &self.st.look;
        let glass = if self.solid() {
            "solid"
        } else if self.clear_glass() {
            "clear"
        } else if self.mixed_glass() {
            "mixed"
        } else if self.wallpaper_glass() {
            "wallpaper"
        } else {
            "live"
        };
        let curve = ["not used", "works", "not supported"][sheen_compose::glass::TAMED.load(std::sync::atomic::Ordering::Relaxed).min(2) as usize];
        let screens: Vec<String> =
            self.screens.iter().map(|s| format!("{}x{} at {:.2}, wallpaper {}", s.m.w, s.m.h, s.m.scale, if self.walls.contains_key(&s.m.id) { "read" } else { "not read" })).collect();
        let text = format!(
            "Windows transparency effects: {}\nWindows animation effects: {}\nglass: {glass}\ntone curve: {curve}\ntrial: {}\nscreens: {}\n",
            l.transparency,
            l.animations,
            self.run.trial,
            screens.join("; ")
        );
        let _ = std::fs::write(file("about.txt"), text);
    }
    pub fn wallpaper(&self) {
        let mixed = self.mixed_glass();
        let v = if mixed || self.clear_glass() || self.wallpaper_glass() { self.screens.iter().map(|s| (s.m.id, s.m.x, s.m.y, s.m.w, s.m.h)).collect() } else { vec![] };
        let main = self.screens.first().map_or((0, 0), |s| (s.m.x + s.m.w / 2, s.m.y + s.m.h / 2));
        jobs::wallpaper(&self.link, main, v, mixed);
    }

    fn monitors(&self) -> Vec<util::Monitor> {
        let all = util::monitors();
        match self.run.screens {
            0 if self.st.cfg.bar.all_screens => all,
            0 => all.into_iter().take(1).collect(),
            bits => all.into_iter().enumerate().filter(|(n, _)| bits >> n & 1 == 1).map(|m| m.1).collect(),
        }
    }
    fn build(&mut self) -> Result<()> {
        let monitors = self.monitors();
        if monitors.is_empty() {
            return Err(windows::core::Error::new(windows::Win32::Foundation::E_FAIL, "no monitors"));
        }
        let mut screens = Vec::with_capacity(monitors.len());
        for m in monitors {
            screens.push(Overlay::new(&self.gfx, &self.st, &m)?);
        }
        self.screens = screens;
        crate::input::set_ime_host(self.host);
        for s in &self.screens {
            crate::drop::accept(s.input);
            crate::input::attach_ime(s.input);
        }
        self.st.monitor = self.screens.first().map_or(0, |s| s.m.id);
        self.st.main = self.st.monitor;
        self.behind_dirty = true;
        let px = if self.screens.iter().any(|s| s.scale > 1.55) { 96 } else { 64 };
        if crate::icons::SIZE.swap(px, Relaxed) != px {
            self.st.icons.borrow_mut().retain(|k, _| k.starts_with("tray:"));
        }
        self.restyle();
        self.reserve();
        // Both take a while to answer, and the panel that shows them should open complete.
        let _ = self.to.light.send(power::Cmd::Refresh);
        let _ = self.to.power.send(power::Pick::Refresh);
        if let Some(name) = self.run.ready_event.take() {
            if let Ok(ev) = util::Event::open(&name) {
                let _ = ev.set();
            }
        }
        Ok(())
    }
    /// Screens came, went or changed size.
    fn rebuild(&mut self) {
        let same = {
            let now = self.monitors();
            now.len() == self.screens.len() && now.iter().zip(&self.screens).all(|(a, b)| *a == b.m)
        };
        if same {
            if self.gfx.recover() {
                self.restyle();
            }
            return;
        }
        self.start_over();
    }
    pub fn start_over(&mut self) {
        self.stop_peek();
        (self.shown, self.hover, self.pointer, self.focus, self.switch_cursor) = (Shown::default(), None, None, None, None);
        self.tip_warm_until = None;
        self.tip_source = None;
        self.cancel(Tick::TipHide);
        self.grab = crate::input::Grab::None;
        self.clear_tray_menu();
        self.taking = None;
        self.cancel(Tick::Level);
        self.pasting = None;
        self.cancel(Tick::Paste);
        win::capture(None);
        self.gfx.recover();
        if self.build().is_ok() {
            if self.failed >= GIVE_BACK {
                self.take_over();
            }
            self.failed = 0;
        } else {
            self.after(Tick::Display, 2000);
            self.failed += 1;
            if self.failed == GIVE_BACK && !self.run.trial {
                // Nothing to show, so nobody should have to do without the real one.
                keys::stop();
                tray::stop();
                taskbar::give_back(Duration::ZERO);
            }
        }
        self.wallpaper();
        self.look_around();
    }

    /// Hide the taskbar, take the keys: whatever the settings say.
    pub fn take_over(&mut self) {
        self.take_keys();
        let g = &self.st.cfg.general;
        let on = !self.run.trial;
        crate::guard::claim_taskbar(on && g.replace_taskbar);
        if on && g.replace_taskbar {
            taskbar::hide();
            self.after(Tick::Cover, 500);
            // Better before there is a tray host of ours in between, but not at any price.
            taskbar::finish(Duration::from_millis(300));
            tray::listen(self.st.cfg.bar.badges);
            tray::start(self.link.post(Msg::Tray));
        } else if on {
            tray::stop();
            taskbar::give_back(Duration::ZERO);
            self.st.tray.clear();
        }
        self.reserve();
        self.take_folders();
    }
    /// The keys that are ours. Keep Windows key and Alt+Tab intercepted even when a fullscreen
    /// app or game is active so pressing either switches cleanly via Sheen instead of leaking
    /// Windows' Start menu or Task Switcher.
    fn take_keys(&mut self) {
        let g = &self.st.cfg.general;
        let on = !self.run.trial;
        let calm = on && !self.game;
        keys::WIN.store(on && g.win_key, Relaxed);
        keys::ALT_TAB.store(on && g.alt_tab, Relaxed);
        keys::VOLUME.store(calm && g.media_keys, Relaxed);
        // The list of Windows does the job when ours has nothing to show.
        let clips = g.clips_key && self.st.cfg.feeds.clipboard;
        keys::CLIPS.store(on && clips, Relaxed);
        keys::FILES.store(on && g.files_app, Relaxed);
        keys::TASKS.store(on && g.tasks_app, Relaxed);
        let snippets_on = calm && g.snippets && self.st.snippets.items.iter().any(|s| s.enabled && !s.trigger.is_empty());
        self.sync_snippet_hooks();
        if on && (g.win_key || g.alt_tab) || calm && (g.media_keys || clips || g.files_app || g.tasks_app) || snippets_on {
            keys::start(self.link.post(Msg::Key));
        } else {
            keys::stop();
        }
    }
    /// Keep maximised windows off the bar, or keep an eye on whether they reach it.
    fn reserve(&mut self) {
        let c = &self.st.cfg;
        wins::FOLLOW.store(c.bar.hide == Hide::Covered || c.look.glass == Glass::Mixed, Relaxed);
        let on = c.bar.reserve_space && c.bar.hide == Hide::Never && c.general.replace_taskbar && !self.run.trial;
        for s in &mut self.screens {
            s.reserve(&self.st, on);
        }
    }

    /// Windows keeps the place of its taskbar free when that is not at the bottom, seen or not. Only its owner can
    /// change that, so say so, once.
    fn look_for_room(&mut self) {
        if self.run.trial || self.room == Room::Said || !self.st.cfg.general.replace_taskbar || self.game {
            return;
        }
        let kept = taskbar::kept_free(|m| self.screens.iter().find(|s| s.m.id == m).and_then(|s| s.reserves(&self.st)));
        match (kept, &self.room) {
            // Twice in a row: while Explorer starts, this can be so for a moment.
            (Some(_), Room::Fine) => self.room = Room::Kept,
            (Some(_), _) if self.st.toast.is_none() => {
                self.room = Room::Said;
                self.say(tr("Windows keeps space for its taskbar"), tr("Set the taskbar position to Bottom to get it back"));
                if let Some(t) = &mut self.st.toast {
                    t.to = To::Address("ms-settings:taskbar");
                    t.until += Duration::from_secs(12);
                }
            }
            (None, _) => self.room = Room::Fine,
            _ => {}
        }
    }

    /// Folders and file dialogs open in Files as long as the Files alternative is active.
    pub fn take_folders(&mut self) {
        let files_on = self.st.cfg.general.files_app && !self.run.trial;
        wins::CATCH.store(files_on && self.st.cfg.general.folders, Relaxed);
        wins::ASKED.store(files_on && self.st.cfg.general.uploads, Relaxed);
    }
    /// A program asks for a file. Files asks instead, and if anything goes wrong with that, the dialog is there again.
    fn choose_files(&mut self, h: isize) {
        util::thread("asked", move || {
            crate::apps::ask_files(h);
            if sheen_platform::asking::there(h) {
                sheen_platform::asking::give_back(h);
            }
        });
    }
    /// A program had Explorer show a folder, without asking what folders open in. Show it in Files instead.
    fn catch_folder(&mut self, h: isize) {
        util::thread("folder", move || {
            use sheen_platform::foldered;
            static LAST: std::sync::Mutex<Option<(foldered::Shown, Instant)>> = std::sync::Mutex::new(None);
            // Not a folder (the settings of a printer, a phone, or an unsupported archive): Explorer shows that itself.
            let Some(s) = foldered::shown(h) else { return foldered::give_back(h) };
            let clean = sheen_apps::raw::display_path(&s.folder);
            let is_unc_server = clean.strip_prefix("\\\\").is_some_and(|r| !r.trim_end_matches('\\').contains('\\'));
            let pc = sheen_core::tasks::is_pc(&s.folder);
            let supported = pc || is_unc_server || std::path::Path::new(&sheen_apps::raw::long_path(&clean)).is_dir() || sheen_apps::pack::split_any_archive_path(&clean).is_some();
            if !supported {
                return foldered::give_back(h);
            }
            foldered::close(h);
            let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
            // A second click because the first one took a moment.
            if last.as_ref().is_some_and(|(l, t)| *l == s && t.elapsed() < Duration::from_secs(3)) && crate::apps::bring_files() {
                return;
            }
            match &s.selected {
                _ if pc => crate::apps::open_files("pc"),
                Some(p) => crate::apps::show_in_files(p),
                None => crate::apps::open_files(&s.folder),
            }
            *last = Some((s, Instant::now()));
        });
    }

    pub fn refresh_apps(&mut self) {
        if self.apps_at.is_none_or(|t| t.elapsed().as_secs() > 600) {
            self.apps_at = Some(Instant::now());
            jobs::apps(&self.link);
        }
    }
    /// Look at the apps again in `ms`, and twice more: Windows takes some seconds to put a new shortcut into its own
    /// list, or to drop one, and does not say when it has.
    fn apps_changed(&mut self, ms: u64) {
        self.apps_at = None;
        self.apps_again = vec![10_000, 4000];
        self.later(Tick::Apps, ms);
    }
    fn refresh_search(&mut self) {
        if self.panel() != Some(&What::Start) {
            return;
        }
        let q = self.st.draft(Field::Search).to_string();
        if q.trim().is_empty() {
            return;
        }
        self.st.results = crate::search::refresh(&self.st, &q, &self.st.results);
        self.st.selected = self.st.selected.min(self.st.results.len().saturating_sub(1));
    }

    /// Exchange pins that cannot be started for the apps they stand for.
    fn mend_pins(&mut self) {
        let st = &mut self.st;
        let apps: Vec<(&str, &str)> = st.apps.iter().map(|a| (a.id.as_str(), a.target.as_str())).collect();
        let mend = |v: &[String]| sheen_core::tasks::mend(v, &st.shortcuts, &apps);
        let (files, manager) = (st.cfg.general.files_app && st.cfg.general.folders, st.cfg.general.tasks_app);
        let mend = |v: &[String]| sheen_core::tasks::with_ours(&mend(v), files, manager);
        let (bar, start) = (st.cfg.bar.pins.as_deref().map(mend), st.cfg.bar.start_pins.as_deref().map(mend));
        st.taskbar_pins = mend(&st.taskbar_pins);
        self.set(|c| (c.bar.pins, c.bar.start_pins) = (bar, start));
    }

    /// Read the list of windows and match them with apps.
    pub fn windows(&mut self) {
        let list = self.lister.list();
        let st = &mut self.st;
        let apps: Vec<(&str, &str)> = st.apps.iter().map(|a| (a.id.as_str(), a.target.as_str())).collect();
        let mut owner = HashMap::new();
        for w in &list {
            let own = sheen_core::tasks::own_shortcut(&w.aumid, &st.shortcuts, &apps).map(str::to_string);
            let app = || sheen_core::tasks::match_app(&w.aumid, &w.exe, &apps).map(|i| st.apps[i].id.clone());
            let id = own.or_else(app).unwrap_or_else(|| {
                // A pinned program that is not in the app list goes by its path.
                if !w.exe.is_empty() {
                    w.exe.clone()
                } else {
                    w.aumid.clone()
                }
            });
            owner.insert(w.hwnd, id);
        }
        let pairs: Vec<(isize, String)> = list.iter().map(|w| (w.hwnd, owner[&w.hwnd].clone())).collect();
        let pins = st.pins().to_vec();
        if st.cfg.bar.pins.is_none() && self.pins_were != pins {
            // The taskbar's pins arrive after the first look at the windows, and again with better ids. An arrangement
            // of one's own is in the settings.
            sheen_core::tasks::pins_first(&mut st.order, &pins);
            self.pins_were.clone_from(&pins);
        }
        let tasks = sheen_core::tasks::arrange(&mut st.order, &pins, &pairs, &st.cfg.bar.hidden_apps);
        for id in owner.values() {
            if id.contains(":\\") && !st.apps.iter().any(|a| a.id == *id) && !st.names.contains_key(id) {
                st.insert_name(id.clone(), util::file_stem(id));
                jobs::describe(&self.link, id.clone());
            }
        }
        if tasks != st.tasks || list != st.wins {
            self.dirty |= topic::APPS;
        }
        st.attention.retain(|h| owner.contains_key(h));
        st.marks.retain(|h| owner.contains_key(&h) || wins::exists(h));
        st.pinned_top.retain(|h| owner.contains_key(h));
        if let Some((pip_h, _)) = st.pip_win {
            if !wins::exists(pip_h) {
                self.pip_card.close();
                st.pip_win = None;
                self.dirty |= topic::TILING;
            }
        }
        (st.wins, st.owner, st.tasks) = (list, owner, tasks);
        self.activated();
        if self.peek.window().is_some_and(|h| !self.st.wins.iter().any(|w| w.hwnd == h)) {
            self.stop_peek();
        }
        // The last window of the app that is being looked at is gone, so there is nothing to look at.
        if matches!(self.panel(), Some(What::Windows(id)) if !self.st.owner.values().any(|o| o == id)) {
            self.close(!self.soft);
        }
        if let Some(p) = &self.passing {
            if let Some(h) = self.st.wins.iter().find(|w| !w.minimized && !p.known.contains(&w.hwnd)).map(|w| w.hwnd) {
                self.pass_to(h);
            }
        }
    }

    /// Step aside on screens where something covers everything; let go of the keys during games.
    pub fn look_around(&mut self) {
        let front = wins::foreground();
        let mut covered: Vec<isize> = vec![];
        self.reached.clear();
        for s in &self.screens {
            let reaches = |w: &wins::Win| !w.minimized && wins::reaches(w.hwnd, s.m.id, s.area(&self.st));
            if self.st.cfg.bar.hide == Hide::Covered && self.st.wins.iter().any(reaches) {
                self.reached.push(s.m.id);
            }
            // What is in front on that screen decides, not only what has the keyboard.
            let top = self.st.wins.iter().find(|w| w.monitor == s.m.id && !w.minimized).map(|w| w.hwnd);
            if [Some(front), top].into_iter().flatten().any(|h| wins::fullscreen(h) == Some(s.m.id)) {
                covered.push(s.m.id);
            }
        }
        let mixed = self.mixed_glass();
        if mixed {
            if self.behind_dirty || self.behind.len() != self.screens.len() {
                self.behind_dirty = false;
                self.behind.clear();
                for s in &self.screens {
                    let b = wins::behind(s.m.id, s.area(&self.st));
                    self.behind.insert(s.m.id, b);
                }
            }
            for s in &mut self.screens {
                let b = self.behind.get(&s.m.id).copied().unwrap_or(false);
                s.calm(!b, self.motion);
            }
        } else {
            self.behind.clear();
            for s in &mut self.screens {
                s.calm(false, self.motion);
            }
        }
        let hold_until = self.revealed_until.is_some_and(|u| u > Instant::now());
        if !hold_until {
            self.revealed_until = None;
        }
        // Whoever called the bar into a game has it until it is closed again.
        let called = !self.soft && self.panel().is_some_and(|w| !matches!(w, What::Welcome(_))) || self.shown.menu.is_some() || self.instead.is_some() || hold_until;
        let game = self.st.cfg.games.step_aside && !covered.is_empty() && !called && {
            let exe = self.st.wins.iter().find(|w| w.hwnd == front).map(|w| w.exe.to_lowercase()).unwrap_or_default();
            let known = exe.contains("\\steamapps\\common\\") || matches_game_exe(&exe, &self.st.cfg.games.exes) || wins::listed_game(&exe);
            wins::fullscreen(front).is_some() && known || wins::game_running()
        };
        if game != self.game {
            self.game = game;
            self.apply_motion();
            if game {
                self.close(false);
                self.take_keys();
                self.perf_hud.set_visible(false);
                let _ = self.snap_overlay.hide();
                self.focus_dimmer.hide();
                for t in [Tick::Look, Tick::Agents, Tick::AgentsExt, Tick::Guard, Tick::ExtWidgets, Tick::Hud, Tick::Limits, Tick::Stats] {
                    self.cancel(t);
                }
                for s in &self.screens {
                    s.vanish(true);
                }
                self.dirty |= topic::CLOCK;
            } else {
                self.leave_game();
            }
        }
        if let Some(m) = self.revealed {
            // Shown by the pointer at the edge or by pressing the Windows key in bar-only mode;
            // hidden again once the hold timer expires and the pointer is elsewhere.
            let near = (!covered.contains(&m) || hold_until) && self.screens.iter().any(|s| s.m.id == m && self.near(s));
            let busy = self.shown.panel.is_some() || self.shown.menu.is_some() || !matches!(self.grab, crate::input::Grab::None);
            if near && self.revealed_until.is_some() {
                self.revealed_until = Some(Instant::now() + Duration::from_secs(1));
            }
            if !near && !busy && !hold_until {
                self.revealed = None;
                self.revealed_until = None;
            } else {
                self.after(Tick::Look, 400);
            }
        }
        self.covered = covered;
        self.aside();
    }
    /// Resume keys, overlay visibility, and background ticks when leaving fullscreen game mode
    /// without blocking on `taskbar::finish` or churning AppBar reservations (`SPI_SETWORKAREA`).
    fn leave_game(&mut self) {
        self.take_keys();
        if !self.run.trial && self.st.cfg.general.replace_taskbar {
            taskbar::cover();
        }
        for s in &self.screens {
            s.vanish(false);
        }
        if self.visible {
            self.after(Tick::Look, 400);
            if self.st.cfg.alerts.agents != Agents::Off {
                self.after(Tick::Agents, 400);
                if !self.run.hands_off {
                    self.after(Tick::AgentsExt, 1000);
                }
            }
            if !self.run.hands_off && (self.st.cfg.general.runaway_guard || self.st.cfg.general.foreground_balance) {
                self.after(Tick::Guard, 2000);
            }
            if !self.run.hands_off && self.st.cfg.general.extensions {
                self.after(Tick::ExtWidgets, 1000);
            }
            self.sync_hud();
            self.sync_focus_dim();
            self.after(Tick::Limits, 1000);
        }
        self.dirty |= topic::CLOCK;
    }
    /// The Windows key was pressed in a game: be there again, before anything opens.
    pub fn step_in(&mut self) {
        if std::mem::take(&mut self.game) {
            self.apply_motion();
            self.leave_game();
        }
    }
    /// Show the bar on the active monitor without opening Start & Search, holding auto-hide
    /// open briefly even when the pointer is away from the screen edge.
    pub fn reveal_bar_only(&mut self, toggle: bool) {
        let mon = self.here();
        let holding = self.revealed == Some(mon) && self.revealed_until.is_some_and(|u| u > Instant::now());
        if toggle && holding {
            self.revealed = None;
            self.revealed_until = None;
            self.aside();
            return;
        }
        self.revealed = Some(mon);
        self.revealed_until = Some(Instant::now() + Duration::from_secs(4));
        self.aside();
        for s in &self.screens {
            if s.m.id == mon {
                s.raise();
            }
        }
        self.after(Tick::Look, 400);
    }
    /// Keys never reach us from a program that runs as administrator, and some games do. Windows then opens its own Start
    /// menu, so ours dismisses it immediately and takes its place without both overlapping.
    fn instead_of_start(&mut self) {
        const MAX_DISMISS_TRIES: u8 = 8;
        const POLL_MS: u64 = 20;
        if let Some(mut state) = self.instead.take() {
            if !self.run.trial && self.st.cfg.general.replace_taskbar {
                taskbar::cover();
            }
            if wins::is_start(wins::foreground()) && state.tries < MAX_DISMISS_TRIES {
                // Safe: Windows Start is confirmed to own foreground right now, so Esc never hits the game.
                keys::escape();
                state.tries += 1;
                self.instead = Some(state);
                self.after(Tick::Instead, POLL_MS);
                return;
            }
            self.step_in();
            if state.reopen_only && self.panel() == Some(&What::Start) {
                self.aside();
                if let Some(mon) = self.shown.panel.as_ref().map(|p| p.monitor) {
                    if let Some(s) = self.screen(mon) {
                        s.raise();
                        if !self.run.hands_off {
                            win::focus(s.input);
                        }
                    }
                }
            } else if self.st.cfg.general.win_key_bar_only {
                self.reveal_bar_only(false);
            } else {
                self.open(What::Start, None, None);
                if state.under != 0 && !wins::is_start(state.under) {
                    self.before = state.under;
                }
            }
            if !self.run.trial && self.st.cfg.general.replace_taskbar {
                self.after(Tick::Cover, 150);
            }
            return;
        }
        if self.run.hands_off || !wins::is_start(wins::foreground()) {
            return;
        }
        let under = if self.st.active != 0 && !wins::is_start(self.st.active) && wins::exists(self.st.active) {
            self.st.active
        } else {
            self.st.wins.iter().find(|w| !w.minimized && !wins::is_start(w.hwnd)).map(|w| w.hwnd).unwrap_or(0)
        };
        let under_pid = if under != 0 { wins::pid(util::hwnd(under)) } else { 0 };
        let replace = should_replace_windows_start(
            self.game,
            !self.covered.is_empty(),
            wins::game_running(),
            under != 0 && wins::fullscreen(under).is_some(),
            under_pid != 0 && wins::elevated(under_pid),
            self.st.cfg.general.replace_taskbar,
        );
        if replace {
            if !self.run.trial && self.st.cfg.general.replace_taskbar {
                taskbar::cover();
            }
            // Windows Start owns foreground right now; dismiss it immediately and confirm closure before opening ours.
            keys::escape();
            self.instead = Some(Instead { under, tries: 1, reopen_only: false });
            self.after(Tick::Instead, POLL_MS);
        }
    }
    /// Show as much of the bar on each screen as is wanted there.
    pub fn aside(&mut self) {
        for n in 0..self.screens.len() {
            let id = self.screens[n].m.id;
            let full = self.covered.contains(&id);
            self.screens[n].keep_off(&self.st, full);
            let s = &self.screens[n];
            let away = full || self.st.cfg.bar.hide == Hide::Always || self.reached.contains(&id);
            // It does not leave from under the pointer, except for something that is full screen.
            if away && !full && s.side == Side::Here && self.revealed.is_none() && self.near(s) {
                self.revealed = Some(id);
                self.after(Tick::Look, 400);
            }
            let s = &self.screens[n];
            let panel = self.shown.panel.as_ref().filter(|p| p.monitor == id).map(|p| in_the_middle(&p.what));
            let cargo = self.shown.cargo.as_ref().is_some_and(|c| s.concerns(c)) || self.taking.as_ref().is_some_and(|t| s.touches(t.size, t.at));
            let menu = self.shown.menu.as_ref().is_some_and(|p| p.monitor == id);
            // A screenshot preview can float above the pill while the other islands stay hidden.
            let shot = panel.is_some() && self.panel() == Some(&What::Shot);
            // Nor does the pill, while it is pointed at.
            let pointed = s.side == Side::Pill && matches!(self.hover, Some((w, Slot::Bar(Island::Pill), _)) if w == s.input);
            let side = Side::of(Scene {
                away,
                revealed: self.revealed == Some(id),
                used: panel == Some(false) && !shot || panel.is_none() && menu,
                middle: panel == Some(true) || cargo || self.shown.picker.as_ref().is_some_and(|p| p.monitor == id),
                news: pointed || shot || self.news(full),
            });
            if s.side != side {
                let from = self.along(&self.screens[n]);
                self.screens[n].step_aside(&self.st, self.motion, side, from);
                self.dirty |= topic::CLOCK;
            }
            if pointed {
                self.after(Tick::Look, 400);
            }
        }
    }
    /// Has the pill something to say that is worth coming out for? Over a video only the volume is.
    fn news(&self, full: bool) -> bool {
        let (st, now) = (&self.st, Instant::now());
        let secs = Duration::from_secs(st.cfg.alerts.seconds as u64);
        // A code is offered for longer than anyone wants the pill in the way.
        let code = st.code.as_ref().is_some_and(|c| c.until > now && (c.copied || c.until - now + secs > CODE));
        let shot = st.shot.is_some_and(|s| s.until > now);
        st.volume_until.is_some_and(|t| t > now) || !full && (shot || st.toast.as_ref().is_some_and(|t| t.until > now) || code)
    }
    /// Where the pointer is on the desktop. Automatic checks only pretend to have one.
    pub fn pointer(&self) -> (i32, i32) {
        if self.run.hands_off {
            self.last
        } else {
            util::cursor()
        }
    }
    /// How far the pointer is from the edge the bar is at, if it is on that screen.
    pub fn depth(&self, s: &Overlay) -> Option<i32> {
        let (x, y) = self.pointer();
        (util::monitor_at(x, y) == s.m.id).then_some(if self.st.cfg.bar.edge == Edge::Bottom { s.m.y + s.m.h - y } else { y - s.m.y })
    }
    /// Where along the bar the pointer is, if it is on that screen.
    fn along(&self, s: &Overlay) -> Option<f32> {
        let (x, y) = self.pointer();
        (util::monitor_at(x, y) == s.m.id).then(|| s.point(x - s.m.x, 0).0)
    }
    pub fn at_edge(&self, s: &Overlay) -> bool {
        self.depth(s).is_some_and(|d| (d as f32) <= (6.0 * s.scale).max(4.0))
    }
    fn near(&self, s: &Overlay) -> bool {
        self.depth(s).is_some_and(|d| (d as f32) < 80.0 * s.scale)
    }

    fn power(&mut self) {
        let b = power::battery();
        if b != self.st.battery {
            self.st.battery = b;
            self.dirty |= topic::POWER;
        }
        self.apply_motion();
        self.evaluate_profile_triggers();
    }
    fn fire_due_reminders(&mut self) {
        let now = self.st.now;
        let mut i = 0;
        while i < self.st.reminders.len() {
            if self.st.reminders[i].at <= now {
                let r = self.st.reminders.remove(i);
                let title = r.title.clone();
                self.st.fired_reminders.push(r);
                self.say(tr("Reminder"), &title);
                self.dirty |= topic::REMINDERS | topic::NOTES;
            } else {
                i += 1;
            }
        }
    }
    fn evaluate_profile_triggers(&mut self) {
        use sheen_core::config::ProfileTrigger;
        if self.st.cfg.profiles.is_empty() {
            return;
        }
        let active_exe = self.st.wins.iter().find(|w| w.hwnd == self.st.active).and_then(|w| std::path::Path::new(&w.exe).file_name().and_then(|n| n.to_str())).unwrap_or("").to_lowercase();
        let on_battery = self.st.battery.as_ref().is_some_and(|b| !b.plugged && !b.charging);
        let on_ac = self.st.battery.as_ref().is_some_and(|b| b.plugged || b.charging);
        let multi = self.screens.len() > 1;
        let matched = self.st.cfg.profiles.iter().find_map(|p| {
            let trig = p.trigger.as_ref()?;
            let ok = match trig {
                ProfileTrigger::OnBattery => on_battery,
                ProfileTrigger::OnAc => on_ac,
                ProfileTrigger::MultiMonitor => multi,
                ProfileTrigger::SingleMonitor => !multi && !self.screens.is_empty(),
                ProfileTrigger::App(exe) => !active_exe.is_empty() && active_exe.eq_ignore_ascii_case(exe.trim()),
            };
            ok.then(|| (format!("{trig:?}:{}", p.name), p.name.clone()))
        });
        if matched.as_ref().map(|m| &m.0) != self.st.last_auto_trigger.as_ref() {
            self.st.last_auto_trigger = matched.as_ref().map(|m| m.0.clone());
            self.st.manual_profile_override = false;
            if let Some((_, name)) = matched {
                self.set(|c| {
                    c.apply_profile(&name);
                });
            }
        }
    }
    /// Give the time since the last look to the app that was in front, unless nobody was there.
    fn screen_time(&mut self) {
        let now = util::now();
        let secs = now - self.used.1;
        self.used.1 = now;
        if self.visible && (1..=300).contains(&secs) && util::idle_seconds() < 180 && !self.used.0.is_empty() {
            let id = self.used.0.clone();
            self.st.screen.add(self.st.today(), &id, secs);
            self.unsaved.screen = true;
            self.after(Tick::Save, 60_000);
            self.dirty |= topic::SCREEN;
        }
    }

    // Panels.

    pub fn panel(&self) -> Option<&What> {
        self.shown.panel.as_ref().map(|p| &p.what)
    }
    /// The screen to open something on when nobody said which.
    pub fn here(&self) -> isize {
        let (x, y) = util::cursor();
        let m = util::monitor_at(x, y);
        if self.screens.iter().any(|s| s.m.id == m) {
            m
        } else {
            self.st.monitor
        }
    }
    pub fn screen(&self, id: isize) -> Option<&Overlay> {
        self.screens.iter().find(|s| s.m.id == id)
    }

    /// Open a panel. `from`: what it belongs to; found out when not given.
    pub fn open(&mut self, what: What, monitor: Option<isize>, from: Option<Rect>) {
        if let Some(cancel) = self.auto_update_cancel.take() {
            cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        self.clear_tray_menu();
        self.close_menu();
        self.cancel(Tick::Unhover);
        self.pasting = None;
        self.cancel(Tick::Paste);
        // A screen that has just lost its bar cannot show anything.
        let monitor = monitor.filter(|m| self.screen(*m).is_some()).unwrap_or_else(|| match &self.shown.panel {
            Some(p) => p.monitor,
            None => self.here(),
        });
        let island = match &what {
            What::Widget(i) => *i,
            What::Weather | What::Quick(_) => Island::Status,
            What::Start if self.st.cfg.bar.floating_panels => Island::Apps,
            What::Windows(_) => Island::Apps,
            _ => Island::Pill,
        };
        let from = from.or_else(|| {
            let s = self.screen(monitor)?;
            if !self.st.cfg.bar.floating_panels || crate::overlay::panel_owner(&what).is_none() {
                return s.island(island).or_else(|| s.island(Island::Pill));
            }
            // Keyboard shortcuts and deeper Quick settings pages use the same button as a click.
            let target = if matches!(what, What::Quick(_)) { &What::Quick(Quick::Main) } else { &what };
            let bar = s.surface(Slot::Bar(island)).or_else(|| s.surface(Slot::Bar(Island::Pill)))?;
            let button = bar.page.out.spots.iter().find(|b| matches!(&b.act, Act::Toggle(w) if w == target));
            Some(button.map_or(bar.rect, |b| b.r.offset(bar.rect.x, bar.rect.y)))
        });
        let fresh = self.panel() != Some(&what);
        let was = std::mem::take(&mut self.soft);
        self.shown.panel = Some(Panel { what: what.clone(), monitor, from: from.unwrap_or(rect(0.0, 0.0, 0.0, 0.0)) });
        self.passing = None;
        self.cancel(Tick::TipHide);
        self.shown.tip = None;
        self.tip_source = None;
        self.tip_warm_until = None;
        self.st.monitor = monitor;
        self.focus = None;
        self.set_field(None);
        if fresh {
            self.stop_peek();
            self.switch_cursor = matches!(what, What::Switcher).then(|| self.pointer());
        }
        if fresh || was {
            self.prepare(&what);
        }
        self.dirty |= topic::VIEW;
        self.aside();
        if !self.run.hands_off {
            if let Some(s) = self.screen(monitor) {
                if what == What::Switcher {
                    wins::release_cursor_clip();
                }
                s.raise();
                let h = s.input;
                let front = wins::foreground();
                if front != h {
                    if !self.screens.iter().any(|s| s.input == front) && !wins::is_start(front) {
                        self.before = front;
                    }
                    win::focus(h);
                }
            }
        }
    }
    /// Open by pointing: no keyboard, and it leaves with the pointer.
    pub fn open_soft(&mut self, what: What, monitor: isize, from: Rect) {
        self.shown.panel = Some(Panel { what, monitor, from });
        self.cancel(Tick::TipHide);
        self.shown.tip = None;
        self.tip_source = None;
        self.tip_warm_until = None;
        self.soft = true;
        self.dirty |= topic::VIEW;
    }
    /// Have ready what a panel is going to show.
    fn prepare(&mut self, w: &What) {
        self.st.mixer = false;
        let watch = matches!(w, What::Quick(Quick::Sound));
        let _ = self.to.audio.send(audio::Cmd::Watch(watch));
        match w {
            What::Start => {
                self.st.drafts.insert(Field::Search, TextBox::default());
                (self.st.results, self.st.selected) = (vec![], 0);
                self.set_field(Some(Field::Search));
                self.refresh_apps();
                if self.st.cfg.search.recent {
                    jobs::recent(&self.link);
                }
                self.st.maybe_show_tip("search_plugins", tr("Tip: try math, unit conversions, or '>' commands"));
            }
            What::Clips => self.open_clips(),
            What::Home => {
                self.st.day = self.st.today();
                self.st.now = util::local_now();
            }
            What::Quick(q) => {
                let _ = self.to.power.send(power::Pick::Refresh);
                let _ = self.to.light.send(power::Cmd::Refresh);
                match q {
                    Quick::Wifi | Quick::Bluetooth => {
                        self.forget_password();
                        self.after(Tick::Rescan, 0);
                    }
                    Quick::Main => {
                        let _ = self.to.net.send(net::Cmd::Refresh);
                    }
                    _ => {}
                }
            }
            What::Update if self.st.update.release.is_none() => self.look_for_update(),
            What::Widget(Island::Wallpaper) => jobs::wallpapers(&self.link),
            What::Widget(Island::Ai) => self.after(Tick::Limits, 0),
            What::Widget(Island::ScreenTime) => {
                self.st.screen_day = 0;
                self.screen_time();
            }
            What::Widget(Island::Memory | Island::Cpu | Island::Gpu | Island::Disk | Island::Network) => {
                self.st.top.clear();
                self.later(Tick::Stats, 0);
            }
            What::Settings(page) => {
                let c = &self.st.cfg;
                for (f, t) in [(Field::Name, &c.general.name), (Field::Font, &c.look.font), (Field::Github, &c.feeds.github)] {
                    self.st.drafts.insert(f, TextBox::new(t));
                }
                self.st.tasks_everywhere = crate::install::tasks_everywhere();
                self.st.autostart = crate::install::autostart();
                self.st.claude_ready = crate::install::claude_ready();
                let link = self.link.clone();
                util::thread("elevated-check", move || {
                    link.send(crate::jobs::Msg::ElevatedMode(crate::install::elevated_task()));
                });
                jobs::display_rates(&self.link);
                if *page == Page::Ai {
                    self.after(Tick::Limits, 0);
                }
                if *page == Page::Bar {
                    self.st.maybe_show_tip("customize_bar", tr("Tip: choose Customize Bar to drag or add islands"));
                }
            }
            What::Customize => {
                self.st.customize = true;
                self.dirty |= topic::CUSTOMIZE;
            }
            _ => {}
        }
    }
    /// Close what is open. `back`: return the keyboard to whoever had it.
    pub fn close(&mut self, back: bool) {
        self.cancel_grab();
        self.clear_tray_menu();
        self.close_menu();
        self.cancel(Tick::Instead);
        self.instead = None;
        self.cancel(Tick::TipHide);
        self.shown.tip = None;
        self.tip_source = None;
        self.tip_warm_until = None;
        self.stop_peek();
        let Some(p) = self.shown.panel.take() else { return };
        if matches!(p.what, What::Switcher) {
            crate::input::clear_switcher_state(&mut self.timers, &mut self.st, &mut self.switch_all);
            for s in &mut self.screens {
                s.clear_sheet_mask(&self.st, self.motion);
            }
        }
        if matches!(p.what, What::Customize) && self.st.customize {
            self.st.customize = false;
            self.dirty |= topic::CUSTOMIZE;
        }
        if self.st.action_palette.take().is_some() {
            self.st.drafts.remove(&Field::ActionFilter);
        }
        self.commit_field();
        self.set_field(None);
        self.forget_password();
        if matches!(p.what, What::Welcome(_)) && !self.st.cfg.general.welcomed {
            self.set(|c| c.general.welcomed = true);
        }
        let _ = self.to.audio.send(audio::Cmd::Watch(false));
        self.focus = None;
        self.soft = false;
        self.switch_cursor = None;
        self.dirty |= topic::VIEW;
        self.later(Tick::Trim, 5000);
        let mine = wins::foreground();
        if back && self.before != 0 && self.screens.iter().any(|s| s.input == mine) {
            // The window that was in front may be the one that was just closed; never re-focus Windows Start.
            let next = Some(self.before)
                .filter(|w| !wins::is_start(*w) && wins::exists(*w))
                .or_else(|| self.st.wins.iter().find(|w| !w.minimized && !wins::is_start(w.hwnd) && wins::exists(w.hwnd)).map(|w| w.hwnd));
            if let Some(w) = next {
                wins::activate(w);
            }
        }
        self.before = 0;
    }
    pub fn forget_password(&mut self) {
        self.st.wifi_ask = None;
        self.st.drafts.remove(&Field::WifiPassword);
    }
    pub fn close_menu(&mut self) {
        if self.shown.menu.take().is_some() {
            self.focus = None;
            self.dirty |= topic::VIEW;
        }
    }
    pub fn open_menu(&mut self, what: What, monitor: isize, x: f32, y: f32) {
        self.stop_peek();
        self.clear_tray_menu();
        self.cancel(Tick::TipHide);
        self.shown.tip = None;
        self.tip_source = None;
        self.tip_warm_until = None;
        self.cancel(Tick::Tip);
        self.focus = None;
        if matches!(what, What::Menu(Menu::Bar)) {
            self.st.maybe_show_tip("customize_bar", tr("Tip: choose Customize Bar to drag or add islands"));
        }
        self.st.recents = match &what {
            What::Menu(Menu::App(id) | Menu::StartApp(id)) if self.st.cfg.search.recent => recents(id),
            _ => vec![],
        };
        self.shown.menu = Some(Panel { what, monitor, from: rect(x, y, 0.0, 0.0) });
        self.dirty |= topic::VIEW;
        if !self.run.hands_off {
            if let Some(h) = self.screen(monitor).map(|s| s.input) {
                if wins::foreground() != h {
                    self.before = wins::foreground();
                    win::focus(h);
                }
            }
        }
    }
    /// Whether this is already open, in any of its variants.
    pub fn is_open(&self, w: &What, monitor: isize) -> bool {
        self.shown.panel.as_ref().is_some_and(|p| p.monitor == monitor && (p.what == *w || matches!((&p.what, w), (What::Quick(_), What::Quick(_)))))
    }

    // Things that happen to the user.

    fn notes(&mut self, e: notify::Event) {
        match e {
            notify::Event::Denied => self.st.notes_denied = true,
            notify::Event::All(v, new) => {
                self.st.notes_denied = false;
                self.st.notes = v;
                // Pictures of people go when their messages do.
                let notes = &self.st.notes;
                self.st.icons.borrow_mut().retain(|k, _| k.strip_prefix(FACE).is_none_or(|p| notes.iter().any(|n| n.face.as_ref().is_some_and(|f| f.path == p))));
                let fresh: Vec<_> = self.st.notes.iter().filter(|n| new.contains(&n.id) && !self.st.cfg.alerts.muted.contains(&n.aumid)).cloned().collect();
                for n in fresh.into_iter().rev() {
                    self.toast(n);
                }
            }
        }
        self.dirty |= topic::NOTES;
    }
    pub fn quiet(&self) -> bool {
        self.st.cfg.alerts.do_not_disturb || self.st.timer.as_ref().is_some_and(|t| t.focus && t.paused.is_none())
    }
    /// Let the pill say something.
    pub fn toast(&mut self, n: notify::Note) {
        // The same thing said twice: by a program and by the phone, or as a balloon that Windows
        // turns into a notification.
        let text = format!("{}\n{}", n.title, n.body);
        let again = self.said.0 == text && self.said.1.elapsed() < Duration::from_secs(4);
        self.said = (text, Instant::now());
        if again || self.told_by_shot(&n.aumid) {
            return;
        }
        // The agents of T3 Code are told about by `agents`, which knows the thread.
        if self.st.cfg.alerts.agents != Agents::Off && self.st.t3().is_some_and(|a| a.id == self.st.sender(&n)) {
            return;
        }
        let secs = Duration::from_secs(self.st.cfg.alerts.seconds as u64);
        let app_name = if n.app.is_empty() { tr("Notifications").to_string() } else { n.app.clone() };
        self.st.notify_history.push(NoteEntry { id: n.id, app: app_name.clone(), title: n.title.clone(), body: n.body.clone(), at_unix: if n.at != 0 { n.at } else { util::now() } });
        // The whole list is written each time, so many that come together are written once.
        self.unsaved.notify_history = true;
        self.after(Tick::Save, 60_000);

        let rule = notify_rules::evaluate_rules(&self.st.cfg.notify_rules, &app_name, &n.title, &n.body);
        if rule == RuleAction::Mute {
            self.dirty |= topic::NOTES;
            return;
        }
        if self.st.cfg.alerts.codes {
            if let Some(d) = sheen_core::codes::find(&format!("{}\n{}", n.title, n.body)) {
                let from = if n.title.is_empty() { n.app.clone() } else { n.title.clone() };
                self.keep(StashKind::Code { code: d.clone(), from: from.clone() });
                self.st.code = Some(Code { digits: d, from, copied: false, until: Instant::now() + CODE });
                self.dirty |= topic::PILL;
                return;
            }
        }
        let show = match rule {
            RuleAction::VipBreakDnd => true,
            RuleAction::Allow => self.st.cfg.alerts.in_pill && !self.quiet(),
            RuleAction::Mute => false,
        };
        if show {
            self.st.toast = Some(Toast { note: n, until: Instant::now() + secs, to: To::Sender });
            if rule == RuleAction::VipBreakDnd {
                self.play_cue(Cue::Alert);
            }
            self.dirty |= topic::NOTES;
        }
    }
    /// A message of our own.
    pub fn say(&mut self, title: &str, body: &str) {
        let n = notify::Note { id: 0, app: sheen_core::APP.into(), aumid: String::new(), title: title.into(), body: body.into(), at: util::now(), face: None, link: None };
        self.st.toast = Some(Toast { note: n, until: Instant::now() + Duration::from_secs(self.st.cfg.alerts.seconds as u64), to: To::Sender });
        crate::uia::announce(self, &format!("{title} {body}"));
        self.dirty |= topic::NOTES;
    }
    /// Whether the tray icons are shown in a panel, which has the keyboard. On the bar they leave it where it is.
    fn tray_in_panel(&self) -> bool {
        self.panel() == Some(&What::Quick(Quick::Main))
    }
    /// A tray app can only take focus for its menu if the foreground app grants it. Until the menu is gone the bar stays
    /// below it.
    pub fn begin_tray_menu(&mut self, input: isize, window: isize, pid: u32) {
        if pid == 0 || self.run.hands_off {
            return;
        }
        let panel = self.tray_in_panel();
        if panel && wins::foreground() != input {
            win::focus(input);
        }
        self.tray_menu = Some(TrayMenu { window, pid, input, focus: MenuFocus::Waiting });
        // On the bar nothing waits to be closed, so a slow program may take its time.
        self.later(Tick::TrayMenu, if panel { 500 } else { 3000 });
    }

    pub fn resume_tray_input(&mut self, input: isize) {
        if !self.run.hands_off && self.tray_in_panel() && self.tray_menu.as_ref().is_some_and(|menu| menu.input == input) && wins::foreground() != input {
            win::focus(input);
        }
    }

    fn clear_tray_menu(&mut self) {
        self.tray_menu = None;
        self.cancel(Tick::TrayMenu);
    }

    fn tray_foreground(&mut self, settled: bool) {
        let Some(menu) = &mut self.tray_menu else { return };
        let front = wins::foreground();
        let foreground = if front == menu.input {
            Foreground::Panel
        } else if wins::pid(util::hwnd(front)) == menu.pid {
            Foreground::Owner
        } else {
            Foreground::Elsewhere
        };
        match menu.focus.change(foreground, settled, wins::exists(menu.window)) {
            tray_menu::Action::KeepWaiting => {}
            tray_menu::Action::TrackOwner => {
                menu.focus = MenuFocus::App;
                self.cancel(Tick::TrayMenu);
            }
            tray_menu::Action::WaitForExit => self.later(Tick::TrayMenu, 120),
            tray_menu::Action::Clear => self.clear_tray_menu(),
            tray_menu::Action::Close => self.close(false),
            tray_menu::Action::Restore => {
                let input = menu.input;
                self.clear_tray_menu();
                if self.tray_in_panel() {
                    win::focus(input);
                }
            }
        }
    }

    fn tray(&mut self, e: tray::Event) {
        match e {
            tray::Event::Icons(v) => {
                let mut icons = self.st.icons.borrow_mut();
                icons.retain(|k, _| !k.starts_with("tray:"));
                for (i, t) in v.iter().enumerate() {
                    let b = t.image.as_ref().map(|p| Bitmap::new(p.w, p.h, p.bgra.clone()));
                    icons.insert(format!("tray:{i}"), b);
                }
                drop(icons);
                self.st.tray = v;
                self.dirty |= topic::TRAY;
            }
            tray::Event::Said(..) if !self.st.cfg.bar.badges => {}
            tray::Event::Said(h, said) => {
                use sheen_platform::band::Said;
                let marks = &mut self.st.marks;
                match said {
                    Said::Value(v) => marks.value(h, v),
                    Said::Stage(s) => marks.stage(h, s),
                    Said::Badge(p) => marks.badge(h, p.map(|p| Bitmap::new(p.w, p.h, p.bgra.clone()))),
                    Said::Label(t) => marks.label(h, &t),
                }
                self.dirty |= topic::APPS;
            }
            tray::Event::Balloon { hwnd, title, body } => {
                let exe = self.st.tray.iter().find(|i| i.hwnd == hwnd).and_then(|i| util::process_path(tray::owner_pid(i))).unwrap_or_default();
                let id = self.st.apps.iter().find(|a| a.target.eq_ignore_ascii_case(&exe)).map_or(exe, |a| a.id.clone());
                if !self.st.cfg.alerts.muted.contains(&id) {
                    let app = self.st.app_name(&id);
                    self.toast(notify::Note { id: 0, app, aumid: id, title, body, at: util::now(), face: None, link: None });
                }
            }
        }
    }
    /// Say when a limit is nearly used up, and when it is back.
    fn limits(&mut self) {
        let now = util::now();
        let seats = usage::seats(&self.st.cfg.ai, &self.st.accounts);
        let mut news = vec![];
        for (p, seat) in self.st.accounts.iter().zip(seats) {
            for w in &p.windows {
                let is = w.current(now);
                let was = self.used_up.insert((p.id.clone(), w.label.clone(), w.length), is.used);
                if let Some(t) = was.and_then(|was| usage::turn(was, is.used)).filter(|_| seat != Seat::Hidden) {
                    news.push((p.name.clone(), t, is));
                }
            }
        }
        if self.st.cfg.ai.warn && !self.quiet() {
            for (name, t, w) in news {
                let what = crate::views::widgets::window_name(&w);
                let limit = |used| crate::views::bar::limit(&self.st.cfg.ai, used);
                match t {
                    Turn::NearlyOut if w.resets_at > now => {
                        self.say(&format!("{name}: {}", tr("limit nearly used up")), &format!("{what}: {}, {} {}", limit(w.used), tr("resets in"), sheen_core::date::span(w.resets_at - now)))
                    }
                    Turn::NearlyOut => self.say(&format!("{name}: {}", tr("limit nearly used up")), &format!("{what}: {}", limit(w.used))),
                    Turn::Fresh => self.say(&format!("{name}: {}", tr("limit is back")), &what),
                }
            }
        }
    }
    /// Agents have moved on. What matters most is told, unless the user is looking at T3 Code anyway.
    fn agents(&mut self, now: Option<Vec<Agent>>) {
        let was = std::mem::replace(&mut self.st.agents, now);
        self.dirty |= topic::APPS | topic::PILL;
        let (Some(was), Some(now)) = (was, &self.st.agents) else { return };
        let mut news = sheen_core::agents::news(&was, now);
        news.retain(|a| a.phase.wanted(self.st.cfg.alerts.agents));
        let Some(a) = news.into_iter().max_by_key(|a| (a.phase.waits(), a.phase == Phase::Failed)).cloned() else { return };
        let app = self.st.t3().map_or(String::new(), |a| a.id.clone());
        let looking = !app.is_empty() && self.st.owner.get(&self.st.active) == Some(&app);
        if looking || self.quiet() {
            return;
        }
        let body = [crate::views::bar::doing(a.phase), a.project.as_str()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" · ");
        self.say(&a.title, &body);
        if let Some(t) = &mut self.st.toast {
            (t.note.app, t.note.aumid, t.to) = ("T3 Code".into(), app, To::Thread(a.id));
        }
    }
    // New versions.

    /// The first moments of this copy. If it is an update, or one that had to be taken back, that is worth a word.
    fn arrived(&mut self) {
        let kept = file("timer.json");
        if kept.exists() {
            let t: KeptTimer = store::load(&kept);
            let _ = std::fs::remove_file(kept);
            if let Some(ms) = t.now(util::now()) {
                let left = Duration::from_millis(ms as u64);
                self.st.timer = Some(Timer { total: t.total, ends: Instant::now() + left, paused: t.paused.then_some(left), focus: t.focus });
            }
        }
        let was = self.memory.clone();
        let own = Version::own();
        let news = self.memory.begin(own);
        if self.memory != was {
            crate::install::refresh();
            let _ = store::save(&crate::update::memory_file(), &self.memory);
        }
        // Whoever has just updated may ask at once what is new. Otherwise there is no hurry, and maybe no network yet.
        self.after(Tick::Update, if news == Some(News::Updated) { 1000 } else { 40_000 });
        // By then the old copy has seen that this one is well.
        self.after(Tick::Clean, 40_000);
        let own = own.to_string();
        match news {
            Some(News::Updated) => self.say_update(&tr("Sheen is now {}").replace("{}", &own), tr("Click to see what is new")),
            Some(News::Failed(v)) => self.say_update(&tr("Sheen {} did not start").replace("{}", &v), &tr("So this is {} again").replace("{}", &own)),
            None => {}
        }
    }
    /// A word about a version; a click on it shows more.
    fn say_update(&mut self, title: &str, body: &str) {
        self.say(title, body);
        if let Some(t) = &mut self.st.toast {
            t.to = To::Update;
            t.until += Duration::from_secs(6);
        }
    }
    pub fn look_for_update(&mut self) {
        if !self.st.update.busy() {
            self.st.update.stage = Stage::Looking;
            self.dirty |= topic::UPDATE;
            crate::update::look(&self.link);
        }
    }
    fn newest(&mut self, a: Answer) {
        let u = &mut self.st.update;
        if u.busy() {
            return;
        }
        let asked = u.stage == Stage::Looking;
        u.stage = Stage::Rest;
        match a {
            Answer::Newest(r) => (u.release, u.looked) = (Some(r), Some(util::local_now())),
            Answer::Nothing => u.looked = Some(util::local_now()),
            Answer::Silence => {
                if asked {
                    u.stage = Stage::Failed(tr("GitHub does not answer").into());
                }
                self.later(Tick::Update, 30 * 60_000);
            }
        }
        self.dirty |= topic::UPDATE;
        // Told once for each version, and not while somebody wants quiet. A later look tells it then.
        let Some(v) = self.st.update.newer().map(|r| r.version) else { return };
        let looking = asked || matches!(self.panel(), Some(What::Update));
        if !looking && self.installs(v) {
            return self.after(Tick::Install, 1000);
        }
        if (looking || !self.quiet() && !self.game) && self.memory.tell(v) {
            let _ = store::save(&crate::update::memory_file(), &self.memory);
            if looking {
                return;
            }
            self.say_update(&tr("Sheen {} is here").replace("{}", &v.to_string()), tr("Click to see what is new"));
        }
    }
    /// Whether this version is put in place without asking.
    fn installs(&self, v: Version) -> bool {
        let g = &self.st.cfg.general;
        g.updates && g.install_updates && !self.run.trial && self.memory.may_install(v)
    }
    /// The bar is gone for a second or two while a new version takes over, so that happens when nobody looks: nothing is
    /// open, no game or film fills a screen, and mouse and keyboard have been at rest for a while.
    fn install_quietly(&mut self) {
        let Some(r) = self.st.update.newer().cloned() else { return };
        if !self.installs(r.version) || self.st.update.busy() {
            return;
        }
        let free = !self.game
            && self.covered.is_empty()
            && self.panel().is_none()
            && self.shown.menu.is_none()
            && self.tray_menu.is_none()
            && self.taking.is_none()
            && self.pasting.is_none()
            && self.st.timer.is_none()
            && util::idle_seconds() >= 60;
        if !free {
            return self.after(Tick::Install, 20_000);
        }
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.auto_update_cancel = Some(cancel.clone());
        self.st.update.stage = Stage::Fetching(0.0);
        self.dirty |= topic::UPDATE;
        crate::update::fetch(&self.link, r, self.run.trial, Some(cancel));
    }
    /// A timer goes on in the next copy.
    fn keep_timer(&self) {
        if let Some(t) = &self.st.timer {
            let t = KeptTimer { total: t.total, left: t.left().as_millis() as i64, at: util::now(), paused: t.paused.is_some(), focus: t.focus };
            let _ = store::save(&file("timer.json"), &t);
        }
    }

    fn timer_done(&mut self) {
        let Some(t) = self.st.timer.take() else { return };
        unsafe {
            let _ = windows::Win32::System::Diagnostics::Debug::MessageBeep(MB_ICONASTERISK);
        }
        if t.focus {
            self.end_focus_dnd();
            let mins = (t.total / 60).max(1);
            let today = self.st.today();
            usage::record_focus(&mut self.st.screen, today, mins);
            self.unsaved.screen = true;
            self.after(Tick::Save, 500);
            self.dirty |= topic::SCREEN;
        }
        let len = sheen_core::date::exact(t.total);
        self.say(if t.focus { tr("Focus is over") } else { tr("Time is up") }, &len);
        self.dirty |= topic::TIMER;
    }

    // Settings and files.

    /// Change the settings and do whatever follows from the change.
    pub fn set(&mut self, f: impl FnOnce(&mut Config)) {
        let was = self.st.cfg.clone();
        f(&mut self.st.cfg);
        self.st.cfg.repair();
        let now = self.st.cfg.clone();
        if was == now {
            return;
        }
        if was.general.replace_taskbar != now.general.replace_taskbar || was.bar.edge != now.bar.edge || was.bar.all_screens != now.bar.all_screens {
            self.st.pending_revert = Some(PendingRevert { label: tr("Keep these changes?").into(), until: Instant::now() + Duration::from_secs(10), prev: was.clone() });
            self.later(Tick::Revert, 10_000);
        }
        self.apply_config_diff(&was, &now);
    }

    pub fn set_without_revert(&mut self, mut next: Config) {
        let was = self.st.cfg.clone();
        next.repair();
        self.st.cfg = next;
        let now = self.st.cfg.clone();
        if was != now {
            self.apply_config_diff(&was, &now);
        }
    }

    fn apply_config_diff(&mut self, was: &Config, now: &Config) {
        self.unsaved.config = true;
        self.after(Tick::Save, 400);
        if was.hotkeys != now.hotkeys {
            keys::set_hotkeys(&now.hotkeys);
        }
        if was.look.night_light != now.look.night_light || (now.look.night_light && was.look.night_kelvin != now.look.night_kelvin) {
            power::set_night_light(now.look.night_light, now.look.night_kelvin);
            self.night_light_applied = now.look.night_light;
        }
        if was.look != now.look || was.general.language != now.general.language {
            if was.look.font != now.look.font {
                self.gfx.shared.set_family(&now.look.font);
            }
            self.look();
            if was.look.glass != now.look.glass {
                self.wallpaper();
                self.reserve();
                self.after(Tick::Look, 60);
            }
            // Only rebuild surfaces (`Surface::redo`) when backdrop, palette, font, density, or
            // language actually changed. Pure motion/sound/odometer/refraction/blur/contrast toggles
            // apply live in `self.look()` / `sync_scrim_boost()` so animated toggles, sliding pills,
            // and sliders play to finish instead of being destroyed 25 ms mid-flight!
            if look_needs_restyle(was, now) {
                self.after(Tick::Restyle, 25);
            }
            if was.look.odometer != now.look.odometer && self.perf_hud.is_visible() {
                self.paint_hud();
            }
        }
        if was.general.size != now.general.size || was.bar.edge != now.bar.edge || was.bar.all_screens != now.bar.all_screens {
            let open = self.shown.panel.clone();
            self.start_over();
            // Stay in the settings while trying things out.
            if let Some(p) = open {
                self.open(p.what, Some(p.monitor), None);
            }
        }
        let bar_takeover = |c: &Config| (c.general.replace_taskbar, c.bar.reserve_space, c.bar.hide);
        let key_or_files = |c: &Config| {
            let g = &c.general;
            (g.win_key, g.alt_tab, g.media_keys, g.clips_key && c.feeds.clipboard, g.files_app, g.folders, g.uploads, g.tasks_app)
        };
        if bar_takeover(was) != bar_takeover(now) {
            self.take_over();
            self.look_around();
        } else if key_or_files(was) != key_or_files(now) {
            self.take_keys();
            self.take_folders();
        }
        if !now.alerts.shots || !now.feeds.clipboard {
            self.drop_shot();
        }
        if was.weather.town != now.weather.town {
            self.st.weather = None;
            self.st.towns.clear();
            self.later(Tick::Weather, 0);
        }
        if was.feeds.calendars != now.feeds.calendars {
            self.st.events.clear();
            self.later(Tick::Calendars, 0);
        }
        if was.alerts.agents != now.alerts.agents {
            self.after(Tick::Agents, 0);
        }
        if was.ai != now.ai {
            self.after(Tick::Limits, 0);
        }
        if now.general.updates && !was.general.updates {
            self.look_for_update();
        }
        if now.general.install_updates && !was.general.install_updates {
            self.after(Tick::Install, 1000);
        }
        if was.feeds.github != now.feeds.github {
            self.st.github.clear();
            self.later(Tick::Github, 0);
        }
        if was.bar.pins != now.bar.pins || was.bar.hidden_apps != now.bar.hidden_apps {
            self.windows();
        }
        if was.bar.pins != now.bar.pins {
            let was_pins = was.bar.pins.as_deref().unwrap_or(&self.st.taskbar_pins);
            let now_pins = now.bar.pins.as_deref().unwrap_or(&self.st.taskbar_pins);
            if now_pins.len() > was_pins.len() && now_pins.iter().any(|p| !was_pins.contains(p)) {
                for s in &self.screens {
                    s.land(Island::Apps, self.motion);
                }
            }
        }
        if was.bar.pins != now.bar.pins || was.bar.start_pins != now.bar.start_pins {
            crate::search::pins_changed(&mut self.st);
        }
        let shows = |b: &sheen_core::config::Bar| (b.order.contains(&Island::Disk), b.order.contains(&Island::Gpu), b.disk);
        if shows(&was.bar) != shows(&now.bar) || (now.general.auto_trim_ram && !was.general.auto_trim_ram) {
            self.later(Tick::Stats, 0);
        }
        if was.bar.icons != now.bar.icons || was.bar.magnify != now.bar.magnify || was.bar.icon_size != now.bar.icon_size {
            self.after(Tick::Restyle, 0);
        }
        if was.trying.slow != now.trying.slow {
            jobs::slow(now.trying.slow && !self.run.trial);
        }
        if was.bar.badges != now.bar.badges {
            tray::listen(now.bar.badges);
            self.st.marks.clear();
            self.dirty |= topic::APPS;
        }
        if was.look.adaptive_contrast != now.look.adaptive_contrast {
            for s in &self.screens {
                s.sync_scrim_boost(&self.st);
            }
        }
        if was.general.mft_search != now.general.mft_search {
            if now.general.mft_search && !self.run.hands_off {
                jobs::start_mft(&self.link);
            } else {
                jobs::stop_mft();
                self.st.mft_ready = false;
                self.st.mft_count = 0;
            }
        }
        if was.general.snippets != now.general.snippets {
            self.take_keys();
        }
        if was.look.sound_fx != now.look.sound_fx && now.look.sound_fx {
            self.play_cue_preview(Cue::ToggleOn);
        }
        if was.general.live_downloads != now.general.live_downloads {
            if now.general.live_downloads && !self.run.hands_off {
                let post = self.link.post(Msg::Download);
                self.download_watcher = DownloadWatcher::start(move |dl| post(dl)).ok();
            } else {
                self.download_watcher = None;
                self.st.live_downloads.clear();
                self.live_dl_progress.clear();
                self.finished_dl_until = None;
                self.cancel(Tick::LiveDlCheck);
            }
        }
        if was.general.drag_snap_zones != now.general.drag_snap_zones {
            if now.general.drag_snap_zones && !self.run.hands_off && !self.run.trial {
                self.move_watcher = Some(MoveWatcher::start(self.link.post(Msg::Move)));
            } else {
                self.move_watcher = None;
                self.dragging_win = None;
                self.cancel(Tick::SnapDrag);
                let _ = self.snap_overlay.hide();
            }
        }
        if was.general.extensions != now.general.extensions {
            if now.general.extensions {
                self.reload_extensions();
            } else {
                self.st.ext_manifests.clear();
                self.st.ext_results.clear();
                self.st.ext_widgets.clear();
                self.ext_widget_due.clear();
                self.cancel(Tick::ExtWidgets);
                self.cancel(Tick::ExtSearch);
            }
        }
        if was.general.runaway_guard != now.general.runaway_guard || was.general.foreground_balance != now.general.foreground_balance {
            if !now.general.runaway_guard {
                self.st.runaway = None;
            }
            if !now.general.foreground_balance {
                let restore = self.balance_tracker.clear();
                if !self.run.hands_off {
                    jobs::restore_balanced_pids(restore);
                }
            }
            if !self.run.hands_off && (now.general.runaway_guard || now.general.foreground_balance) {
                self.after(Tick::Guard, 1000);
            } else {
                self.cancel(Tick::Guard);
            }
        }
        if was.general.focus_dim != now.general.focus_dim {
            self.st.focus_dim_active = now.general.focus_dim;
            self.sync_focus_dim();
        }
        if was.hud != now.hud {
            self.st.hud_open = now.hud.enabled;
            self.sync_hud();
        }
        if was.tiling.mode != now.tiling.mode {
            let mon = self.st.monitor;
            self.st.tile_modes.insert(mon, now.tiling.mode);
            if now.tiling.mode != TileMode::Floating {
                self.apply_tiling(mon);
            }
        }
        self.dirty = topic::ALL;
    }

    pub fn save(&mut self) {
        let u = std::mem::take(&mut self.unsaved);
        let st = &self.st;
        let mut ok = true;
        if u.config {
            ok &= st.cfg.save(&file("config.toml")).is_ok();
        }
        if u.todos {
            ok &= store::save(&file("todos.json"), &st.todos).is_ok();
        }
        if u.own {
            ok &= store::save(&file("events.json"), &st.own).is_ok();
        }
        if u.stash {
            ok &= store::save(&file("stash.json"), &st.stash).is_ok();
        }
        if u.screen {
            ok &= store::save(&file("screen.json"), &st.screen).is_ok();
        }
        if u.snippets {
            ok &= st.snippets.save(&file("snippets.json")).is_ok();
        }
        if u.habits {
            ok &= store::save(&file("habits.json"), &st.habits).is_ok();
        }
        if u.notify_history {
            ok &= st.notify_history.save(&file("notify_history.json")).is_ok();
        }
        if !ok {
            // The disk may be full or busy; what is not written yet is not forgotten.
            self.unsaved = u;
            self.later(Tick::Save, 30_000);
        }
    }

    pub fn quit(&mut self) {
        self.quit = true;
    }
    fn leave(&mut self) {
        if self.st.focus_mode {
            self.end_focus_dnd();
        }
        if self.night_light_applied || self.st.cfg.look.night_light {
            power::set_night_light(false, 6500);
            self.night_light_applied = false;
        }
        if self.st.keep_awake.take().is_some() {
            power::set_keep_awake(false);
        }
        self.perf_hud.set_visible(false);
        let _ = self.snap_overlay.hide();
        self.focus_dimmer.hide();
        self.pip_card.close();
        self.move_watcher = None;
        self.download_watcher = None;
        let restore = self.balance_tracker.clear();
        if !self.run.hands_off {
            jobs::restore_balanced_pids(restore);
        }
        jobs::stop_mft();
        jobs::slow(false);
        self.screen_time();
        self.save();
        self.watchers.clear();
        wins::stop();
        os::privacy::stop();
        os::apps::stop();
        audio::stop();
        media::stop();
        net::stop();
        notify::stop();
        keys::stop();
        tray::stop();
        self.screens.clear();
        if !self.run.trial {
            taskbar::give_back(Duration::from_secs(2));
            wins::CATCH.store(false, Relaxed);
            crate::guard::claim_taskbar(false);
        }
    }

    // For the parts of the program that live in other files.

    pub fn link_host(&self) -> isize {
        self.host
    }
    /// Whose keyboard it was before a panel took it, or 0.
    pub fn before(&self) -> isize {
        self.before
    }
    pub fn is_own_window(&self, h: isize) -> bool {
        h != 0
            && (h == self.host
                || (self.focus_dimmer.hwnd() != 0 && h == self.focus_dimmer.hwnd())
                || (self.pip_card.hwnd() != 0 && h == self.pip_card.hwnd())
                || self.screens.iter().any(|s| s.input == h || s.show == h))
    }
    pub fn before_or_fg(&self) -> isize {
        if self.before != 0 && !self.is_own_window(self.before) && wins::exists(self.before) {
            return self.before;
        }
        let fg = wins::foreground();
        if fg != 0 && !self.is_own_window(fg) && wins::exists(fg) {
            return fg;
        }
        if self.st.active != 0 && !self.is_own_window(self.st.active) && wins::exists(self.st.active) {
            return self.st.active;
        }
        0
    }
    pub fn monitor_work_rect(&self, mon: isize) -> Rect {
        use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO};
        if mon != 0 {
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            if unsafe { GetMonitorInfoW(HMONITOR(mon as _), &mut info).as_bool() } {
                let r = info.rcWork;
                if r.right > r.left && r.bottom > r.top {
                    return rect(r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32);
                }
            }
        }
        if let Some(s) = self.screen(mon).or_else(|| self.screens.first()) {
            rect(s.m.x as f32, s.m.y as f32, s.m.w as f32, s.m.h as f32)
        } else {
            rect(0.0, 0.0, 1920.0, 1080.0)
        }
    }
    pub fn monitor_scale(&self, mon: isize) -> f32 {
        if let Some(s) = self.screen(mon) {
            return s.m.scale;
        }
        if mon != 0 {
            use windows::Win32::Graphics::Gdi::HMONITOR;
            use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
            let (mut dx, mut dy) = (0u32, 0u32);
            if unsafe { GetDpiForMonitor(HMONITOR(mon as _), MDT_EFFECTIVE_DPI, &mut dx, &mut dy) }.is_ok() && dx > 0 {
                return dx as f32 / 96.0;
            }
            if let Some(m) = util::monitors().into_iter().find(|m| m.id == mon) {
                return m.scale;
            }
        }
        self.screens.first().map_or(1.0, |s| s.m.scale)
    }
    /// Tactile sound for direct user interactions (clicks, toggles, buttons, snaps, menus).
    /// Only suppressed when tactile sound is disabled in Settings (never muted by playing media,
    /// Do Not Disturb, or background windows).
    pub fn play_cue(&self, cue: Cue) {
        if !self.st.cfg.look.sound_fx {
            return;
        }
        self.cue_played.set(true);
        #[cfg(test)]
        self.cues_triggered.borrow_mut().push(cue);
        sound_fx::play(cue, self.st.cfg.look.sound_volume, self.run.hands_off);
    }
    /// Tactile sound for unsolicited background alerts (finished downloads, runaway guard,
    /// snoozed reminders), suppressed during games, fullscreen windows, and Do Not Disturb.
    pub fn play_ambient_cue(&self, cue: Cue) {
        let active_covered = self.covered.contains(&self.st.monitor);
        if !self.st.cfg.look.sound_fx || self.game || active_covered || self.quiet() {
            return;
        }
        self.cue_played.set(true);
        #[cfg(test)]
        self.cues_triggered.borrow_mut().push(cue);
        sound_fx::play(cue, self.st.cfg.look.sound_volume, self.run.hands_off);
    }
    /// Immediate tactile preview used when enabling or adjusting sound volume in Settings.
    pub fn play_cue_preview(&self, cue: Cue) {
        self.play_cue(cue);
    }
    /// Returns `true` when `act` invokes the built-in `> motion slow` Motion Lab QA command.
    pub fn is_motion_slow_act(&self, act: &Act) -> bool {
        match act {
            Act::ExtRun(sheen_core::extensions::ExtAction::Run(cmd)) => cmd == crate::search::CMD_MOTION_SLOW,
            Act::Result(i) => self.st.results.get(*i).is_some_and(|h| matches!(&h.act, Act::ExtRun(sheen_core::extensions::ExtAction::Run(cmd)) if cmd == crate::search::CMD_MOTION_SLOW)),
            _ => false,
        }
    }
    /// Toggles Motion Lab 0.25x slow-motion QA mode (`> motion slow`).
    pub fn toggle_slow_mo(&mut self) {
        self.slow_mo = !self.slow_mo;
        self.apply_motion();
        self.close(true);
        self.say("Motion Lab Slow-Mo", if self.slow_mo { "0.25x ON" } else { "OFF" });
        self.play_cue(if self.slow_mo { Cue::ToggleOn } else { Cue::ToggleOff });
        self.dirty |= topic::VIEW;
    }
    /// Dispatch a user-initiated Spot click/activation and ensure it emits an appropriate
    /// tactile cue (`ToggleOn`/`ToggleOff` for toggles, `Click` for buttons/tabs/menus) if
    /// the action did not already play a specialized cue (`Snap`/`Done`/`Alert`).
    pub fn click_act(&mut self, role: crate::ui::Role, act: Act, at: crate::acts::At) {
        if self.is_motion_slow_act(&act) {
            self.toggle_slow_mo();
            return;
        }
        if matches!(act, Act::Slide(_)) || (matches!(act, Act::None) && at.slot != Slot::Menu) {
            return;
        }
        self.cue_played.set(false);
        self.click_role.set(Some(role));
        self.act(act, at);
        self.click_role.set(None);
        if !self.cue_played.get() {
            let cue = match role {
                crate::ui::Role::Toggle(was_on) => {
                    if was_on {
                        Cue::ToggleOff
                    } else {
                        Cue::ToggleOn
                    }
                }
                _ => Cue::Click,
            };
            self.play_cue(cue);
        }
    }
    pub fn dismiss_live_download(&mut self, key: &str) {
        let before = self.st.live_downloads.len();
        self.st.live_downloads.retain(|d| !(d.path.eq_ignore_ascii_case(key) || d.name.eq_ignore_ascii_case(key)));
        self.live_dl_progress.remove(&key.to_ascii_lowercase());
        if !self.st.live_downloads.iter().any(|d| d.finished) {
            self.finished_dl_until = None;
        }
        if self.st.live_downloads.is_empty() {
            self.cancel(Tick::LiveDlCheck);
        }
        if self.st.live_downloads.len() != before {
            self.dirty |= topic::LIVE_OPS | topic::PILL;
        }
    }
    /// Removes completed downloads after timeout and prunes vanished or permanently stalled partials.
    pub fn sweep_live_downloads(&mut self) {
        const STALLED_AFTER: Duration = Duration::from_secs(20);
        let now = Instant::now();
        let mut changed = false;

        if self.finished_dl_until.is_some_and(|u| u <= now) {
            let before = self.st.live_downloads.len();
            self.finished_dl_until = None;
            self.st.live_downloads.retain(|d| !d.finished);
            changed |= self.st.live_downloads.len() != before;
        }

        let live_fs = !self.run.hands_off;
        let progress = &mut self.live_dl_progress;
        let before = self.st.live_downloads.len();
        self.st.live_downloads.retain_mut(|d| {
            if d.finished {
                return true;
            }
            if d.path.is_empty() {
                return false;
            }
            let key = d.path.to_ascii_lowercase();
            if live_fs {
                match std::fs::metadata(&d.path) {
                    Ok(meta) if meta.is_file() => {
                        let len = meta.len();
                        let entry = progress.entry(key.clone()).or_insert((len, now));
                        if len != entry.0 {
                            entry.0 = len;
                            entry.1 = now;
                            if len != d.bytes {
                                d.bytes = len;
                                changed = true;
                            }
                            return true;
                        }
                        // Partial file stopped changing (paused/abandoned/browser orphaned).
                        if now.saturating_duration_since(entry.1) >= STALLED_AFTER {
                            progress.remove(&key);
                            return false;
                        }
                        true
                    }
                    _ => {
                        // Partial file disappeared from disk (renamed/completed/cancelled).
                        progress.remove(&key);
                        false
                    }
                }
            } else {
                true
            }
        });
        if self.st.live_downloads.len() != before {
            changed = true;
        }
        if changed {
            self.dirty |= topic::LIVE_OPS | topic::PILL;
        }
        if !self.st.live_downloads.is_empty() {
            self.after(Tick::LiveDlCheck, 3000);
        }
    }
    pub fn sync_snippet_hooks(&self) {
        let enabled = !self.run.trial && !self.game && self.st.cfg.general.snippets;
        let triggers: Vec<String> = self.st.snippets.items.iter().filter(|s| s.enabled && !s.trigger.is_empty()).map(|s| s.trigger.clone()).collect();
        keys::set_snippets(enabled && !triggers.is_empty(), triggers);
    }
    pub fn sync_focus_dim(&mut self) {
        let on = !self.run.hands_off && !self.game && (self.st.focus_dim_active || (self.st.focus_mode && self.st.cfg.general.focus_dim));
        if !on {
            self.focus_dimmer.hide();
            return;
        }
        let fg = self.before_or_fg();
        if fg == 0 || self.is_own_window(fg) {
            self.focus_dimmer.hide();
        } else {
            self.focus_dimmer.set_active(true, fg, self.st.cfg.general.focus_dim_alpha);
        }
    }
    pub fn sync_hud(&mut self) {
        if self.st.hud_open && !self.suspended() && !self.run.hands_off {
            self.perf_hud.set_visible(true);
            self.paint_hud();
            self.after(Tick::Hud, 1000);
        } else {
            self.cancel(Tick::Hud);
            self.perf_hud.set_visible(false);
        }
    }
    fn paint_hud(&mut self) {
        let mon = self.st.main;
        let work = self.monitor_work_rect(mon);
        let scale = self.monitor_scale(mon);
        let s = &self.st.stats;
        let snap = HudSnapshot {
            cpu: s.cpu,
            gpu: s.gpu.first().map(|(_, v)| *v),
            gpu_heat: s.gpu_details.temperature,
            mem_used: s.mem_used,
            mem_total: s.mem_total,
            net_down: s.down,
            net_up: s.up,
            mic_muted: self.st.sound.mic_muted,
            clock: self.st.clock(sheen_core::date::minutes(self.st.now)),
        };
        self.perf_hud.set_motion_full(self.st.cfg.look.odometer, self.motion);
        self.perf_hud.update(work, scale, self.st.pal, &self.st.cfg.hud, &snap);
    }
    fn tilable_windows_on(&self, mon: isize) -> Vec<isize> {
        self.st.wins.iter().filter(|w| w.monitor == mon && !w.minimized && !self.is_own_window(w.hwnd) && !wins::is_start(w.hwnd)).map(|w| w.hwnd).collect()
    }
    pub fn apply_tiling(&mut self, mon: isize) {
        let mode = self.st.tile_modes.get(&mon).copied().unwrap_or(self.st.cfg.tiling.mode);
        if mode == TileMode::Floating {
            return;
        }
        let hwnds = self.tilable_windows_on(mon);
        if hwnds.is_empty() {
            return;
        }
        let work = self.monitor_work_rect(mon);
        let gap = (self.st.cfg.tiling.gap * self.monitor_scale(mon)).round();
        let placements: Vec<(isize, Rect)> = match mode {
            TileMode::Floating => return,
            TileMode::MasterStack => {
                let rects = solve_master_stack(work, hwnds.len(), self.st.cfg.tiling.master_ratio, gap);
                hwnds.into_iter().zip(rects).collect()
            }
            TileMode::ScrollStrip => {
                let widths = vec![self.st.cfg.tiling.strip_width_pct; hwnds.len()];
                let scroll = self.st.tile_scroll.get(&mon).copied().unwrap_or(0.0);
                let slots = solve_scroll_strip(work, &widths, scroll, gap);
                hwnds.into_iter().zip(slots).map(|(h, sl)| (h, sl.rect)).collect()
            }
        };
        if !self.run.hands_off {
            pip::apply_layout(&placements);
            self.after(Tick::Windows, 140);
        }
    }
    pub fn scroll_tiling(&mut self, mon: isize, dir: i8) {
        let mode = self.st.tile_modes.get(&mon).copied().unwrap_or(self.st.cfg.tiling.mode);
        let hwnds = self.tilable_windows_on(mon);
        if hwnds.is_empty() {
            return;
        }
        if mode != TileMode::ScrollStrip {
            self.st.tile_modes.insert(mon, TileMode::ScrollStrip);
        }
        let cur_idx = hwnds.iter().position(|h| *h == self.st.active).unwrap_or(0);
        let next_idx = if dir < 0 { cur_idx.saturating_sub(1) } else { (cur_idx + 1).min(hwnds.len().saturating_sub(1)) };
        let work = self.monitor_work_rect(mon);
        let gap = (self.st.cfg.tiling.gap * self.monitor_scale(mon)).round();
        let widths = vec![self.st.cfg.tiling.strip_width_pct; hwnds.len()];
        let cur_scroll = self.st.tile_scroll.get(&mon).copied().unwrap_or(0.0);
        let next_scroll = scroll_to_reveal(work, &widths, cur_scroll, next_idx, gap);
        self.st.tile_scroll.insert(mon, next_scroll);
        self.apply_tiling(mon);
        if !self.run.hands_off {
            wins::activate(hwnds[next_idx]);
        }
        self.dirty |= topic::TILING;
    }
    pub fn reload_extensions(&mut self) {
        let dir = file("extensions");
        self.st.ext_manifests = extensions::load_manifests(&dir);
        self.st.ext_widgets.retain(|w| self.st.ext_manifests.iter().any(|m| m.enabled && m.id == w.id && m.widget_interval_secs > 0));
        self.ext_widget_due.clear();
        if !self.run.hands_off && self.st.cfg.general.extensions && self.st.ext_manifests.iter().any(|m| m.enabled && m.widget_interval_secs > 0) {
            self.after(Tick::ExtWidgets, 200);
        } else {
            self.cancel(Tick::ExtWidgets);
        }
        self.dirty |= topic::EXT | topic::SEARCH | topic::VIEW;
    }
    pub fn wake_snoozed_notes(&mut self) {
        let due = self.st.notify_history.take_due(util::now());
        if due.is_empty() {
            return;
        }
        self.unsaved.notify_history = true;
        self.after(Tick::Save, 400);
        for entry in due {
            let n = notify::Note { id: entry.id, app: entry.app, aumid: String::new(), title: entry.title, body: entry.body, at: util::now(), face: None, link: None };
            self.st.toast = Some(Toast { note: n, until: Instant::now() + Duration::from_secs(self.st.cfg.alerts.seconds as u64), to: To::Sender });
            self.play_ambient_cue(Cue::Alert);
        }
        self.dirty |= topic::NOTES | topic::PILL;
    }
}

/// Start the interface and stay in it until the end.
pub fn start(run: Run) -> Result<()> {
    unsafe { RoInitialize(RO_INIT_SINGLETHREADED)? };
    // Animations need it for as long as the thread runs.
    let _queue =
        unsafe { CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA })? };
    // For dragging things onto the bar.
    unsafe { windows::Win32::System::Ole::OleInitialize(None)? };
    App::new(run)?.main_loop();
    Ok(())
}

/// Pure check for Windows Battery Saver (`SystemStatusFlag == 1`) or low battery on DC power (`<= 20%`).
pub(crate) fn battery_saving_from(status: &windows::Win32::System::Power::SYSTEM_POWER_STATUS) -> bool {
    if status.SystemStatusFlag == 1 {
        return true;
    }
    // ACLineStatus == 0: on battery; BatteryFlag & 128 == 0: battery present; BatteryLifePercent <= 20 excludes 255 (unknown).
    status.ACLineStatus == 0 && (status.BatteryFlag & 128) == 0 && status.BatteryLifePercent <= 20
}

/// Zero-polling power state query evaluated only on power/game/look/restyle transitions.
pub(crate) fn battery_saving() -> bool {
    let mut status = windows::Win32::System::Power::SYSTEM_POWER_STATUS::default();
    unsafe {
        if windows::Win32::System::Power::GetSystemPowerStatus(&mut status).is_err() {
            return false;
        }
    }
    battery_saving_from(&status)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LookTickOutcome {
    pub ran_look_around: bool,
    pub ran_look_for_room: bool,
    pub reschedule_ms: Option<u64>,
}

/// Runs the `Tick::Look` gate: skips only when the session/display is hidden (`!visible`),
/// ALWAYS runs `look_around` when `visible` (even while `game` is true so fullscreen game
/// exit can never deadlock), and only runs `look_for_room` + periodic 2 s polling when `!game`.
pub(crate) fn run_tick_look<C>(visible: bool, ctx: &mut C, look_around: impl FnOnce(&mut C) -> bool, look_for_room: impl FnOnce(&mut C)) -> LookTickOutcome {
    if !visible {
        return LookTickOutcome { ran_look_around: false, ran_look_for_room: false, reschedule_ms: None };
    }
    let game_now = look_around(ctx);
    if !game_now {
        look_for_room(ctx);
        LookTickOutcome { ran_look_around: true, ran_look_for_room: true, reschedule_ms: Some(2000) }
    } else {
        LookTickOutcome { ran_look_around: true, ran_look_for_room: false, reschedule_ms: None }
    }
}

pub(crate) fn should_schedule_look_on_visible(on: bool, was: bool) -> bool {
    on && !was
}

pub(crate) fn snap_overlay_needs_show(visible: bool, cur_work: Rect, cur_scale: f32, want_work: Rect, want_scale: f32) -> bool {
    !visible || cur_work != want_work || (cur_scale - want_scale).abs() > 1e-3
}

pub(crate) fn look_needs_restyle(was: &Config, now: &Config) -> bool {
    was.general.language != now.general.language
        || was.look.theme != now.look.theme
        || was.look.glass != now.look.glass
        || (was.look.tint - now.look.tint).abs() > 1e-4
        || (was.look.light - now.look.light).abs() > 1e-4
        || was.look.accent != now.look.accent
        || was.look.font != now.look.font
        || was.look.density != now.look.density
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GovernorDecision {
    pub throttled: bool,
    pub style: Style,
    pub refraction: bool,
    pub blur_bridge: bool,
}

/// Computes the effective motion style and GPU optical flags under the Adaptive Motion Governor.
pub(crate) fn evaluate_governor(look: &sheen_core::config::Look, game: bool, battery_saver: bool) -> GovernorDecision {
    let base_style = match look.style {
        MotionStyle::Springy => Style::Springy,
        MotionStyle::Calm => Style::Calm,
        MotionStyle::Crisp => Style::Crisp,
        MotionStyle::Expressive => Style::Expressive,
    };
    let throttled = look.adaptive_motion && (game || battery_saver);
    let style = if throttled && game && matches!(base_style, Style::Springy | Style::Expressive) { Style::Calm } else { base_style };
    let (refraction, blur_bridge) = if throttled { (false, false) } else { (look.liquid_refraction, look.blur_bridge) };
    GovernorDecision { throttled, style, refraction, blur_bridge }
}

fn active_levels(listening: bool, playing: bool, incoming: [f32; os::audio::BANDS]) -> Option<[f32; os::audio::BANDS]> {
    (listening && playing).then_some(incoming)
}

fn code_pill_deadline(c: &Code, now: Instant, secs: Duration) -> Option<Instant> {
    if c.until <= now {
        return None;
    }
    if !c.copied && secs < CODE {
        if let Some(retract) = c.until.checked_sub(CODE).and_then(|t| t.checked_add(secs)) {
            if retract > now {
                return Some(retract);
            }
        }
    }
    Some(c.until)
}

fn should_replace_windows_start(game: bool, covered: bool, quns_game: bool, under_fullscreen: bool, under_elevated: bool, replace_taskbar: bool) -> bool {
    game || covered || quns_game || under_fullscreen || under_elevated || replace_taskbar
}

fn matches_game_exe(exe: &str, exes: &[String]) -> bool {
    let exe_low = exe.to_lowercase();
    if exe_low.is_empty() {
        return false;
    }
    let exe_name = std::path::Path::new(&exe_low).file_name().and_then(|s| s.to_str()).unwrap_or("");
    exes.iter().any(|e| {
        let e_low = e.trim().to_lowercase();
        !e_low.is_empty() && (exe_low == e_low || exe_name == e_low || exe_low.ends_with(&format!("\\{e_low}")))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_levels_after_pause_are_ignored() {
        let live = [0.7, 0.5, 0.9, 0.4, 0.6];
        assert_eq!(active_levels(true, true, live), Some(live));
        assert_eq!(active_levels(false, false, live), None);
        assert_eq!(active_levels(true, false, live), None);
        assert_eq!(active_levels(false, true, live), None);
    }

    #[test]
    fn two_fa_pill_retract_deadline() {
        let now = Instant::now();
        let secs = Duration::from_secs(6);
        let c = Code { digits: "123456".into(), from: "Auth".into(), copied: false, until: now + CODE };
        assert_eq!(code_pill_deadline(&c, now, secs), Some(now + secs));
        // After the retract window passes, the next deadline is full code expiry.
        assert_eq!(code_pill_deadline(&c, now + secs, secs), Some(c.until));
        // Once copied, the short confirmation expires at `c.until`.
        let copied = Code { copied: true, ..c.clone() };
        assert_eq!(code_pill_deadline(&copied, now, secs), Some(copied.until));
        // Expired codes return None.
        assert_eq!(code_pill_deadline(&c, c.until, secs), None);
    }

    #[test]
    fn games_exes_boundary_matching() {
        let exes = vec!["".to_string(), "a.exe".to_string(), "Game.exe".to_string(), r"Binaries\Win64\Client.exe".to_string()];
        assert!(!matches_game_exe(r"C:\Program Files\Opera\opera.exe", &exes));
        assert!(!matches_game_exe("", &exes));
        assert!(matches_game_exe(r"D:\Games\game.exe", &exes));
        assert!(matches_game_exe(r"D:\Epic\Foo\Binaries\Win64\client.exe", &exes));
        assert!(!matches_game_exe(r"D:\Epic\Foo\other_client.exe", &exes));
    }

    #[test]
    fn windows_start_replacement_triggers_in_fullscreen_and_elevated_contexts() {
        assert!(!should_replace_windows_start(false, false, false, false, false, false));
        assert!(should_replace_windows_start(true, false, false, false, false, false));
        assert!(should_replace_windows_start(false, true, false, false, false, false));
        assert!(should_replace_windows_start(false, false, true, false, false, false));
        assert!(should_replace_windows_start(false, false, false, true, false, false));
        assert!(should_replace_windows_start(false, false, false, false, true, false));
        assert!(should_replace_windows_start(false, false, false, false, false, true));
    }

    #[test]
    fn battery_saving_detects_saver_flag_and_low_battery_only() {
        use windows::Win32::System::Power::SYSTEM_POWER_STATUS;
        let ac_full = SYSTEM_POWER_STATUS { ACLineStatus: 1, BatteryFlag: 1, BatteryLifePercent: 100, SystemStatusFlag: 0, ..Default::default() };
        assert!(!battery_saving_from(&ac_full));

        let ac_low = SYSTEM_POWER_STATUS { ACLineStatus: 1, BatteryFlag: 2, BatteryLifePercent: 12, SystemStatusFlag: 0, ..Default::default() };
        assert!(!battery_saving_from(&ac_low), "plugged in at 12% is not battery saving");

        let saver_on = SYSTEM_POWER_STATUS { ACLineStatus: 0, BatteryFlag: 1, BatteryLifePercent: 80, SystemStatusFlag: 1, ..Default::default() };
        assert!(battery_saving_from(&saver_on));

        let dc_low = SYSTEM_POWER_STATUS { ACLineStatus: 0, BatteryFlag: 2, BatteryLifePercent: 20, SystemStatusFlag: 0, ..Default::default() };
        assert!(battery_saving_from(&dc_low));

        let dc_ok = SYSTEM_POWER_STATUS { ACLineStatus: 0, BatteryFlag: 1, BatteryLifePercent: 21, SystemStatusFlag: 0, ..Default::default() };
        assert!(!battery_saving_from(&dc_ok));

        let desktop_no_battery = SYSTEM_POWER_STATUS { ACLineStatus: 0, BatteryFlag: 128, BatteryLifePercent: 0, SystemStatusFlag: 0, ..Default::default() };
        assert!(!battery_saving_from(&desktop_no_battery));

        let unknown_pct = SYSTEM_POWER_STATUS { ACLineStatus: 0, BatteryFlag: 1, BatteryLifePercent: 255, SystemStatusFlag: 0, ..Default::default() };
        assert!(!battery_saving_from(&unknown_pct));
    }

    #[test]
    fn adaptive_motion_governor_respects_opt_in_and_throttles_in_games_and_battery_saver() {
        let mut look = sheen_core::config::Look::default();
        // Defaults stay opt-in false.
        let def = evaluate_governor(&look, false, false);
        assert!(!def.throttled && !def.refraction && !def.blur_bridge && def.style == Style::Springy);

        // User opts in to both GPU effects on Expressive.
        look.liquid_refraction = true;
        look.blur_bridge = true;
        look.style = MotionStyle::Expressive;
        let normal = evaluate_governor(&look, false, false);
        assert!(!normal.throttled && normal.refraction && normal.blur_bridge && normal.style == Style::Expressive);

        // Battery Saver forces optical GPU effects off while preserving motion style.
        let saver = evaluate_governor(&look, false, true);
        assert!(saver.throttled && !saver.refraction && !saver.blur_bridge && saver.style == Style::Expressive);

        // Fullscreen game forces optical GPU effects off AND steps Expressive/Springy down to Calm.
        let game_exp = evaluate_governor(&look, true, false);
        assert!(game_exp.throttled && !game_exp.refraction && !game_exp.blur_bridge && game_exp.style == Style::Calm);

        look.style = MotionStyle::Springy;
        let game_spr = evaluate_governor(&look, true, false);
        assert!(game_spr.throttled && !game_spr.refraction && !game_spr.blur_bridge && game_spr.style == Style::Calm);

        look.style = MotionStyle::Crisp;
        let game_crisp = evaluate_governor(&look, true, false);
        assert!(game_crisp.throttled && !game_crisp.refraction && !game_crisp.blur_bridge && game_crisp.style == Style::Crisp);

        // Disabling adaptive_motion honors opt-in flags even during games/Battery Saver.
        look.adaptive_motion = false;
        look.style = MotionStyle::Expressive;
        let unthrottled = evaluate_governor(&look, true, true);
        assert!(!unthrottled.throttled && unthrottled.refraction && unthrottled.blur_bridge && unthrottled.style == Style::Expressive);
    }

    #[test]
    fn tick_look_runs_look_around_when_game_is_active_and_unthrottles_governor_on_exit() {
        let look = sheen_core::config::Look { liquid_refraction: true, blur_bridge: true, style: MotionStyle::Expressive, ..Default::default() };

        // 1. Session hidden/locked: Tick::Look must stay idle.
        struct Sim {
            game: bool,
            governor: GovernorDecision,
            looked: u32,
            roomed: u32,
        }
        let mut sim = Sim { game: true, governor: evaluate_governor(&look, true, false), looked: 0, roomed: 0 };
        assert!(sim.governor.throttled && !sim.governor.refraction && sim.governor.style == Style::Calm);
        let hidden = run_tick_look(
            false,
            &mut sim,
            |s| {
                s.looked += 1;
                s.game
            },
            |s| s.roomed += 1,
        );
        assert_eq!(hidden, LookTickOutcome { ran_look_around: false, ran_look_for_room: false, reschedule_ms: None });
        assert_eq!((sim.looked, sim.roomed), (0, 0));

        // 2. Visible + fullscreen game still running: look_around MUST run, but no room check or 2 s poll.
        let still_in_game = run_tick_look(
            true,
            &mut sim,
            |s| {
                s.looked += 1;
                s.game
            },
            |s| s.roomed += 1,
        );
        assert_eq!(still_in_game, LookTickOutcome { ran_look_around: true, ran_look_for_room: false, reschedule_ms: None });
        assert_eq!((sim.looked, sim.roomed), (1, 0));

        // 3. Fullscreen game exits (borderless/windowed or focus shift): Tick::Look MUST run look_around,
        // clear `game`, un-throttle the governor, check room, and resume 2 s Tick::Look.
        let exited = run_tick_look(
            true,
            &mut sim,
            |s| {
                s.looked += 1;
                s.game = false;
                s.governor = evaluate_governor(&look, s.game, false);
                s.game
            },
            |s| s.roomed += 1,
        );
        assert_eq!(exited, LookTickOutcome { ran_look_around: true, ran_look_for_room: true, reschedule_ms: Some(2000) });
        assert!(!sim.game);
        assert!(!sim.governor.throttled && sim.governor.refraction && sim.governor.blur_bridge && sim.governor.style == Style::Expressive);
        assert_eq!((sim.looked, sim.roomed), (2, 1));

        // 4. Unlocking / display wake schedules Tick::Look regardless of whether `game` was true.
        assert!(should_schedule_look_on_visible(true, false));
        assert!(!should_schedule_look_on_visible(true, true));
        assert!(!should_schedule_look_on_visible(false, true));
    }

    #[test]
    fn restyle_skips_adaptive_contrast_and_snap_overlay_relocates_across_monitors() {
        let was = Config::default();
        let mut now = was.clone();
        now.look.adaptive_contrast = !was.look.adaptive_contrast;
        assert!(!look_needs_restyle(&was, &now), "adaptive_contrast applies live via sync_scrim_boost without tearing down ToggleVisual");
        now.look.odometer = !was.look.odometer;
        assert!(!look_needs_restyle(&was, &now));
        now.look.theme = Theme::Light;
        assert!(look_needs_restyle(&was, &now));

        let mon_a = rect(0.0, 0.0, 1920.0, 1040.0);
        let mon_b = rect(1920.0, 0.0, 2560.0, 1400.0);
        assert!(snap_overlay_needs_show(false, mon_a, 1.0, mon_a, 1.0), "initial show");
        assert!(!snap_overlay_needs_show(true, mon_a, 1.0, mon_a, 1.0), "same monitor & DPI skips re-show");
        assert!(snap_overlay_needs_show(true, mon_a, 1.0, mon_b, 1.0), "moving to monitor B relocates overlay");
        assert!(snap_overlay_needs_show(true, mon_a, 1.0, mon_a, 1.5), "DPI scale change rebuilds overlay");
    }
}
