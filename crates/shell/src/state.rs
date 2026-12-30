//! Everything the interface can show, and everything it can ask for.
use sheen_compose::Bitmap;
use sheen_core::agents::{Agent, Phase};
use sheen_core::color::{Color, Palette};
use sheen_core::config::{Agents, AppsOn, Config, Island};
use sheen_core::date::Date;
use sheen_core::edit::TextBox;
use sheen_core::feeds::{Town, Weather};
use sheen_core::ics::Event;
use sheen_core::release::{Release, Version};
use sheen_core::stash::{Sort, Stash};
use sheen_core::store::{OwnEvent, ScreenTime, Todo};
use sheen_core::tasks::Task;
use sheen_core::usage::Plan;
use sheen_platform as os;
use sheen_platform::image::Pixels;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

const MAX_NAMES: usize = 512;

/// Something that can be shown in a piece of glass.
#[derive(Clone, Debug, PartialEq)]
#[allow(dead_code)] // Variants constructed by M5 views
pub enum What {
    Island(Island),
    Home,
    Start,
    Code,
    /// What was copied, to choose from.
    Clips,
    /// The screenshot that was just taken.
    Shot,
    /// A new version, and what is new in it.
    Update,
    Switcher,
    Quick(Quick),
    Widget(Island),
    Weather,
    /// The windows of one app.
    Windows(String),
    /// One of them, taken from there by the pointer.
    Carried(isize),
    Menu(Menu),
    Tip(String),
    Settings(Page),
    Welcome(u8),
    Customize,
    Shortcuts,
    Shelf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quick {
    Main,
    Tray,
    Wifi,
    Bluetooth,
    Sound,
    Power,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Menu {
    App(String),
    StartApp(String),
    /// Asks first: many uninstallers do not.
    Uninstall(String),
    File(String),
    Bar,
    Memory,
    Power,
    Stash(u64),
    /// A program that may have nothing but its icon in the notification area.
    Tray(Option<u32>, String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// What most people ever change. All of it is also on the page it belongs to.
    Everyday,
    General,
    Look,
    Bar,
    Home,
    Search,
    Alerts,
    Keys,
    Ai,
    Feeds,
    Privacy,
    About,
}
impl Page {
    pub const ALL: [Page; 12] = [Page::Everyday, Page::General, Page::Look, Page::Bar, Page::Home, Page::Search, Page::Alerts, Page::Keys, Page::Ai, Page::Feeds, Page::Privacy, Page::About];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Stash,
    Todo,
    Notes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[allow(dead_code)] // Variants constructed by M5 views
pub enum Field {
    Search,
    Todo,
    Agenda,
    Timer,
    WifiPassword,
    Town,
    Github,
    Calendar,
    /// A file or address with limits.
    Limits,
    Name,
    Font,
    Filter,
    /// The search in what was copied.
    Clips,
    SettingsSearch,
    ProfileName,
    Reminder,
    // Stage 2–3 v2.0 fields
    SnippetTrigger,
    SnippetBody,
    NotifyRuleApp,
    NotifyRuleKw,
    WorkspaceName,
    NotifySearch,
    ActionFilter,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Slide {
    Volume,
    Brightness(isize),
    App(String),
    Seek,
    Tint,
    Light,
    IconSize,
    SoundVolume,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Session {
    Lock,
    Sleep,
    SignOut,
    Restart,
    ShutDown,
}

/// A change to the settings.
pub type Change = Rc<dyn Fn(&mut Config)>;

/// What happens when something is clicked.
#[derive(Clone)]
#[allow(dead_code)] // Variants constructed by M5 views
pub enum Act {
    None,
    Open(What),
    Toggle(What),
    Close,
    App(String),
    Windows(String),
    Launch(String),
    Admin(String),
    NewWindow(String),
    Pin(String),
    Unpin(String),
    StartPin(String, bool),
    Uninstall(String),
    HideApp(String),
    ChooseIcon(String),
    ResetIcon(String),
    CloseApp(String),
    EndTask(String),
    EndProcess(u32),
    Window(isize),
    CloseWindow(isize),
    Media(os::media::Cmd),
    Timer(i64),
    Focus,
    TimerPause,
    TimerStop,
    Tab(Tab),
    /// Copy it and put it where the user was writing.
    Paste(u64),
    StashCopy(u64),
    StashPin(u64),
    StashDelete(u64),
    StashClear,
    Sort(Sort),
    /// Draw on a picture.
    Edit(String),
    TodoDone(usize),
    TodoDelete(usize),
    NoteOpen(u32),
    /// Show a thread of T3 Code.
    Agent(String),
    NoteDismiss(u32),
    NotesClear,
    CopyCode,
    Day(Date),
    Month,
    EventDelete(usize),
    Field(Field),
    Submit(Field),
    Slide(Slide),
    Result(usize),
    Session(Session),
    Wifi(bool),
    Bluetooth(bool),
    Connect(String, bool),
    Disconnect,
    Output(String),
    Mixer,
    Mute,
    MuteApp(String, bool),
    Mode(os::power::Mode),
    Plan(u128),
    Tray(usize),
    TrayMenu(usize),
    Wallpaper(String),
    ScreenDay(i64),
    Url(String),
    Reveal(String),
    Copy(String),
    Town(Town),
    Set(Change),
    Autostart(bool),
    /// Whether folders open in Files wherever they are opened from.
    TasksEverywhere(bool),
    /// Run elevated (`HighestAvailable`) so global keys work in admin games with zero Start flash.
    ElevatedMode(bool),
    ClaudeSetup,
    /// Ask for a new version now.
    LookForUpdate,
    Update,
    ColorPicker,
    Quit,
    RestartExplorer,
    // F1: Command palette & system commands
    RestoreTaskbar,
    TrimRam,
    ToggleHdr,
    ToggleDnd,
    EmptyRecycleBin,
    SleepIn(i64),
    // F2: Window snapping & virtual desktops
    Snap(isize, sheen_core::layout::SnapZone),
    SwitchDesktop(usize),
    NewDesktop,
    CloseDesktop,
    MoveToDesktop(isize, String),
    // F4: Per-app audio routing, mic mute & hidden/favorite devices
    RouteApp {
        pid: u32,
        device_id: String,
    },
    ToggleMicMute,
    HideAudio(String),
    FavoriteAudio(String),
    // F5: Clipboard transforms, reveal & folders
    PasteTransform(u64, sheen_core::stash::Transform),
    StashReveal(u64),
    StashFolder(u64, Option<String>),
    ClipFolder(Option<String>),
    // F7: Keep Awake, refresh rate & display topology
    KeepAwake(KeepAwakeMode),
    SetRefreshRate(u32),
    SetDisplayTopology(os::power::DisplayTopology),
    // F8: Focus session
    FocusSession(i64),
    // F9: Media player selection & pinning
    PinPlayer(Option<String>),
    SelectPlayer(String),
    // F10: Profiles
    ApplyProfile(String),
    SaveProfile(String),
    DeleteProfile(String),
    // E1: Bar customization
    CustomizeToggle,
    BarAddIsland(Island),
    BarRemoveIsland(Island),
    BarReorderIsland(usize, usize),
    BarResetLayout,
    // E2: Settings search & reset
    ResetSettingsPage(Page),
    ForgetHabits,
    /// A file, in the app that had it open last.
    OpenIn(String, String),
    JumpSetting(Page, String),
    // E3: Look presets
    ApplyLookPreset(usize),
    // E4: Hotkey recording & reset
    RecordHotkey(Option<String>),
    ResetHotkeys,
    // E5: Revert countdown & shell health/backup
    ConfirmChange,
    RevertChange,
    ExportBackup,
    ImportBackup,
    ClearIconCache,
    RerunTour,
    // E7: Drop shelf
    ShelfRemove(u64),
    ShelfClear,
    // E8: Reminders & scheduled sleep
    AddReminder(String, i64),
    SnoozeReminder(u64, u32),
    DismissReminder(u64),
    CancelSleep,
    // E9: City detect
    DetectCity,
    // E10: Contextual tips
    DismissTip(String),
    DisableAllTips,
    // Stage 2–3 v2.0 actions
    OcrCapture,
    Eyedropper,
    OcrClip(u64),
    PastePlain,
    ActionPaletteOpen(sheen_core::actions::ActionTarget),
    ActionPaletteClose,
    ActionPaletteRun(sheen_core::actions::ActionKind),
    ShelfZip,
    ShelfConvert(&'static str),
    ShelfResize,
    ShelfStripExif,
    ShelfCopyPaths,
    SnippetAdd,
    SnippetDelete(String),
    SnippetToggle(String),
    TileSetMode(isize, sheen_core::config::TileMode),
    TileScroll(isize, i8),
    WorkspaceSave,
    WorkspaceRestore(String),
    WorkspaceDelete(String),
    PinTopToggle(isize),
    PipToggle(isize),
    PipClose,
    FocusDimToggle,
    HudToggle,
    RunawayDismiss(u32),
    RunawayEco(u32),
    RunawayInspect(u32),
    RunawayEnd(u32),
    NoteStackToggle(String),
    NoteSnooze(u32, i64),
    NoteHistoryToggle,
    NotifyRuleAdd,
    NotifyRuleDelete(usize),
    ExtReload,
    ExtOpenFolder,
    ExtRun(sheen_core::extensions::ExtAction),
    LiveDownloadDismiss(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum IconRef {
    Glyph(char),
    App(String),
    File(String),
    Swatch(Color),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)] // Variants constructed by M5 views
pub enum KeepAwakeMode {
    Off,
    Mins(u32),
    Indefinite,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeepAwake {
    pub mode: KeepAwakeMode,
    pub until: Option<Instant>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ShelfKind {
    Files(Vec<String>),
    Image(String, Option<Arc<Pixels>>),
    Text(String),
}

#[derive(Clone, Debug)]
#[allow(dead_code)] // Fields read by M5 views
pub struct ShelfItem {
    pub id: u64,
    pub label: String,
    pub kind: ShelfKind,
    pub added: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reminder {
    pub id: u64,
    pub title: String,
    pub at: i64,
}

#[derive(Clone)]
#[allow(dead_code)] // Fields read by M5 views
pub struct PendingRevert {
    pub label: String,
    pub until: Instant,
    pub prev: Config,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(dead_code)] // Variants read/constructed by M5 views
pub enum AiProviderStatus {
    Connected,
    Waiting,
    NeedsSignIn,
    #[default]
    NotInstalled,
    Offline,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AiStatus {
    pub claude: AiProviderStatus,
    pub codex: AiProviderStatus,
    pub antigravity: AiProviderStatus,
    pub t3: AiProviderStatus,
}

#[derive(Clone)]
pub struct Hit {
    pub title: String,
    pub sub: String,
    pub icon: IconRef,
    pub act: Act,
    pub kind: &'static str,
    /// Further things to do: glyph, name, action.
    pub more: Vec<(char, &'static str, Act)>,
    pub score: i32,
    /// What it is remembered by when it is picked; empty for answers, and for what must not move up by itself.
    pub habit: String,
}

#[derive(Clone, Debug)]
pub struct Timer {
    pub total: i64,
    pub ends: Instant,
    pub paused: Option<Duration>,
    pub focus: bool,
}
impl Timer {
    pub fn left(&self) -> Duration {
        self.paused.unwrap_or_else(|| self.ends.saturating_duration_since(Instant::now()))
    }
}

/// Something the pill says for a few seconds.
#[derive(Clone, Debug)]
pub struct Toast {
    pub note: os::notify::Note,
    pub until: Instant,
    /// Where a click leads.
    pub to: To,
}
#[derive(Clone, Debug, PartialEq)]
pub enum To {
    /// Whoever sent it.
    Sender,
    /// A thread of T3 Code.
    Thread(String),
    Update,
    /// Something Windows can open, a page of its settings for example.
    Address(&'static str),
}

/// What is known about new versions.
#[derive(Clone, Debug, Default)]
pub struct Update {
    /// The newest one, which may be the one that is running.
    pub release: Option<Release>,
    pub stage: Stage,
    /// When GitHub answered last, in local time.
    pub looked: Option<i64>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Stage {
    #[default]
    Rest,
    Looking,
    Fetching(f32),
    /// In place; this copy is about to end.
    Ready,
    Failed(String),
}
impl Update {
    /// A version newer than this one.
    pub fn newer(&self) -> Option<&Release> {
        self.release.as_ref().filter(|r| r.version > Version::own())
    }
    pub fn busy(&self) -> bool {
        matches!(self.stage, Stage::Fetching(_) | Stage::Ready)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Code {
    pub digits: String,
    pub from: String,
    pub copied: bool,
    pub until: Instant,
}

/// A screenshot the pill has on offer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    pub id: u64,
    pub until: Instant,
    /// Its picture is still on the way there.
    pub away: bool,
}

/// What the pill is showing while closed; the first that applies.
#[derive(Clone, Debug, PartialEq)]
pub enum Pill {
    /// Agents that wait or work, when there is nothing else to tell.
    Agents,
    Volume,
    Toast,
    Shot,
    Code,
    Runaway,
    Timer,
    LiveOp,
    Media,
    Next(usize),
    Idle,
}

pub struct State {
    pub cfg: Config,
    pub look: os::util::SystemLook,
    pub pal: Palette,
    /// Taken from the wallpaper.
    pub accent: Color,
    /// Local time in seconds.
    pub now: i64,
    pub user: String,

    pub apps: Vec<os::apps::App>,
    pub wins: Vec<os::wins::Win>,
    /// Window → app id.
    pub owner: HashMap<isize, String>,
    pub names: HashMap<String, String>,
    names_order: VecDeque<String>,
    pub active: isize,
    pub attention: HashSet<isize>,
    /// Progress and badges the apps want on their icons.
    pub marks: sheen_core::marks::Marks<Rc<Bitmap>>,
    pub tasks: Vec<Task>,
    pub order: Vec<String>,
    pub taskbar_pins: Vec<String>,
    /// The same pins as Windows keeps them.
    pub shortcuts: Vec<sheen_core::tasks::Shortcut>,
    pub icons: RefCell<HashMap<String, Option<Rc<Bitmap>>>>,
    pub wanted: RefCell<HashSet<String>>,
    /// Pictures that were not there when something was painted with them. Whoever paints takes them out.
    pub missing: RefCell<HashSet<String>>,
    /// Pictures that have come since.
    pub arrived: HashSet<String>,

    pub track: Option<os::media::Track>,
    pub players: Vec<os::media::Player>,
    pub cover: Option<(Arc<Pixels>, Rc<Bitmap>, Option<Color>)>,
    pub levels: [f32; os::audio::BANDS],
    pub sound: os::audio::Sound,
    pub mixer: bool,
    pub net: os::net::Net,
    pub battery: Option<os::power::Battery>,
    pub screens: Vec<os::power::Screen>,
    pub mode: Option<os::power::Mode>,
    pub plans: Vec<os::power::Plan>,
    pub in_use: os::privacy::InUse,

    pub stats: os::stats::Stats,
    pub cpu: VecDeque<f32>,
    pub gpu: VecDeque<f32>,
    pub traffic: VecDeque<(f32, f32)>,
    pub top: Vec<os::stats::Process>,

    pub notes: Vec<os::notify::Note>,
    pub notes_denied: bool,
    pub toast: Option<Toast>,
    /// The threads of T3 Code, once they are known.
    pub agents: Option<Vec<Agent>>,
    pub code: Option<Code>,
    pub shot: Option<Shot>,
    pub volume_until: Option<Instant>,
    pub tray: Vec<os::tray::Icon>,

    pub weather: Option<Weather>,
    pub towns: Vec<Town>,
    pub events: Vec<Event>,
    pub own: Vec<OwnEvent>,
    pub todos: Vec<Todo>,
    pub stash: Stash,
    pub screen: ScreenTime,
    pub accounts: Vec<Plan>,
    pub found: crate::jobs::Found,
    pub github: Vec<(Date, u8, u32)>,
    pub update: Update,
    pub wallpaper: Option<Rc<Bitmap>>,
    pub wallpapers: Vec<String>,
    pub recent: Vec<(String, String)>,
    pub timer: Option<Timer>,

    // The interface itself.
    pub tab: Tab,
    pub day: Date,
    pub month: bool,
    pub drafts: BTreeMap<Field, TextBox>,
    pub field: Option<Field>,
    pub ime: Option<(Field, String, usize)>,
    pub results: Vec<Hit>,
    /// What the list of copied things shows, and which part of them.
    pub clips: Vec<u64>,
    pub sort: Sort,
    /// Which of them, in search, in that list and in the switcher.
    pub selected: usize,
    pub screen_day: i64,
    pub wifi_ask: Option<String>,
    pub switch: Vec<isize>,
    pub monitor: isize,
    /// The main one of the screens with a bar.
    pub main: isize,
    pub claude_ready: bool,
    pub autostart: bool,
    /// Our Task Manager opens wherever that of Windows would.
    pub tasks_everywhere: bool,
    /// Whether this process itself is running elevated (administrator).
    pub elevated_running: bool,
    /// Whether the elevated logon scheduled task is registered.
    pub elevated_task: bool,
    /// Topic bits read during the current surface paint pass.
    pub read_topics: Cell<u64>,
    /// Preserved scroll offset for the Settings navigation sidebar when overflowing.
    pub nav_scroll: Cell<f32>,

    // V1.2 state extensions (F2, F5, F7, F8, F9, F10, E1, E4, E5, E7, E8, E9, E10)
    pub desktops: Vec<os::wins::VirtualDesktop>,
    pub keep_awake: Option<KeepAwake>,
    pub display_rates: Vec<os::power::DisplayMode>,
    pub focus_mode: bool,
    pub prev_dnd: Option<bool>,
    pub pinned_player: Option<String>,
    pub media_hover_secs: Option<f64>,
    pub pill_hover: bool,
    pub manual_profile_override: bool,
    pub last_auto_trigger: Option<String>,
    pub clip_folder: Option<String>,
    pub stash_revealed: HashSet<u64>,
    pub customize: bool,
    pub recording_hotkey: Option<String>,
    pub pending_revert: Option<PendingRevert>,
    pub shelf: Vec<ShelfItem>,
    pub next_shelf_id: u64,
    pub reminders: Vec<Reminder>,
    pub fired_reminders: Vec<Reminder>,
    pub next_reminder_id: u64,
    pub sleep_at: Option<Instant>,
    pub city_detecting: bool,
    pub ics_status: Vec<(String, Result<usize, String>)>,
    pub ai_status: AiStatus,
    pub active_tip: Option<(String, String)>,

    // V2.0 Stage 2–3 state contracts
    pub snippets: sheen_core::snippets::SnippetStore,
    pub habits: sheen_core::habits::Habits,
    /// What the app whose menu is open had open last.
    pub recents: Vec<String>,
    pub ext_manifests: Vec<sheen_core::extensions::ExtensionManifest>,
    pub ext_widgets: Vec<sheen_core::extensions::ExtWidget>,
    pub ext_results: Vec<sheen_core::extensions::ExtItem>,
    pub process_rules: sheen_core::rules::RuleStore,
    pub runaway: Option<sheen_core::rules::RunawayAlert>,
    pub live_downloads: Vec<sheen_platform::live_ops::DownloadActivity>,
    pub live_agents_ext: Vec<sheen_platform::live_ops::AgentActivity>,
    pub notify_history: sheen_core::notify_rules::NotifyHistory,
    pub collapsed_stacks: HashSet<String>,
    pub notify_log_open: bool,
    pub action_palette: Option<(sheen_core::actions::ActionTarget, Vec<sheen_core::actions::ContextAction>, usize)>,
    pub tile_modes: HashMap<isize, sheen_core::config::TileMode>,
    pub tile_scroll: HashMap<isize, f32>,
    pub pinned_top: HashSet<isize>,
    #[allow(clippy::type_complexity)]
    pub pip_win: Option<(isize, Option<(i32, i32, i32, i32)>)>,
    pub hud_open: bool,
    pub focus_dim_active: bool,
    pub backdrop_luma: HashMap<isize, f32>,
    pub mft_ready: bool,
    pub mft_count: usize,
}

impl State {
    pub fn new(cfg: Config, look: os::util::SystemLook) -> State {
        let accent = sheen_core::color::rgb(0x7aa2f7);
        let now = os::util::local_now();
        State {
            pal: Palette::new(true, accent, cfg.look.tint).lit(cfg.look.light),
            cfg,
            look,
            accent,
            now,
            user: String::new(),
            apps: vec![],
            wins: vec![],
            owner: Default::default(),
            names: Default::default(),
            names_order: Default::default(),
            active: 0,
            attention: Default::default(),
            marks: Default::default(),
            agents: None,
            tasks: vec![],
            order: vec![],
            taskbar_pins: vec![],
            shortcuts: vec![],
            icons: Default::default(),
            wanted: Default::default(),
            missing: Default::default(),
            arrived: Default::default(),
            track: None,
            players: vec![],
            cover: None,
            levels: Default::default(),
            sound: Default::default(),
            mixer: false,
            net: Default::default(),
            battery: None,
            screens: vec![],
            mode: None,
            plans: vec![],
            in_use: Default::default(),
            stats: Default::default(),
            cpu: Default::default(),
            gpu: Default::default(),
            traffic: Default::default(),
            top: vec![],
            notes: vec![],
            notes_denied: false,
            toast: None,
            code: None,
            shot: None,
            volume_until: None,
            tray: vec![],
            weather: None,
            towns: vec![],
            events: vec![],
            own: vec![],
            todos: vec![],
            stash: Default::default(),
            screen: Default::default(),
            accounts: vec![],
            found: Default::default(),
            github: vec![],
            update: Update::default(),
            wallpaper: None,
            wallpapers: vec![],
            recent: vec![],
            timer: None,
            tab: Tab::Stash,
            day: Date::of(now),
            month: false,
            drafts: Default::default(),
            field: None,
            ime: None,
            results: vec![],
            clips: vec![],
            sort: Sort::All,
            selected: 0,
            screen_day: 0,
            wifi_ask: None,
            switch: vec![],
            monitor: 0,
            main: 0,
            claude_ready: false,
            autostart: false,
            tasks_everywhere: false,
            elevated_running: os::wins::self_elevated(),
            elevated_task: false,
            read_topics: Cell::new(0),
            nav_scroll: Cell::new(0.0),
            desktops: vec![],
            keep_awake: None,
            display_rates: vec![],
            focus_mode: false,
            prev_dnd: None,
            pinned_player: None,
            media_hover_secs: None,
            pill_hover: false,
            manual_profile_override: false,
            last_auto_trigger: None,
            clip_folder: None,
            stash_revealed: Default::default(),
            customize: false,
            recording_hotkey: None,
            pending_revert: None,
            shelf: vec![],
            next_shelf_id: 1,
            reminders: vec![],
            fired_reminders: vec![],
            next_reminder_id: 1,
            sleep_at: None,
            city_detecting: false,
            ics_status: vec![],
            ai_status: AiStatus::default(),
            active_tip: None,
            snippets: Default::default(),
            habits: Default::default(),
            recents: vec![],
            ext_manifests: vec![],
            ext_widgets: vec![],
            ext_results: vec![],
            process_rules: Default::default(),
            runaway: None,
            live_downloads: vec![],
            live_agents_ext: vec![],
            notify_history: Default::default(),
            collapsed_stacks: Default::default(),
            notify_log_open: false,
            action_palette: None,
            tile_modes: Default::default(),
            tile_scroll: Default::default(),
            pinned_top: Default::default(),
            pip_win: None,
            hud_open: false,
            focus_dim_active: false,
            backdrop_luma: Default::default(),
            mft_ready: false,
            mft_count: 0,
        }
    }

    pub fn maybe_show_tip(&mut self, id: &str, text: &str) {
        if self.cfg.general.tips_enabled && !self.cfg.has_seen_tip(id) && self.active_tip.is_none() {
            self.active_tip = Some((id.into(), text.into()));
        }
    }

    #[inline]
    pub fn track(&self, mask: u64) {
        self.read_topics.set(self.read_topics.get() | mask);
    }
    #[inline]
    pub fn begin_track(&self) {
        self.read_topics.set(0);
    }
    #[inline]
    pub fn take_track(&self) -> u64 {
        self.read_topics.replace(0)
    }

    pub fn insert_name(&mut self, key: String, val: String) {
        if let Some(pos) = self.names_order.iter().position(|k| k == &key) {
            self.names_order.remove(pos);
        }
        self.names_order.push_back(key.clone());
        self.names.insert(key, val);
        while self.names.len() > MAX_NAMES {
            if let Some(old) = self.names_order.pop_front() {
                self.names.remove(&old);
            } else {
                break;
            }
        }
    }

    pub fn today(&self) -> Date {
        self.track(crate::views::topic::CLOCK);
        Date::of(self.now)
    }
    pub fn h24(&self) -> bool {
        self.track(crate::views::topic::CLOCK);
        use sheen_core::config::Clock;
        match self.cfg.general.clock {
            Clock::Auto => self.look.h24,
            Clock::H24 => true,
            Clock::H12 => false,
        }
    }
    pub fn clock(&self, minutes: i64) -> String {
        sheen_core::date::clock(minutes, self.h24())
    }
    pub fn draft(&self, f: Field) -> &str {
        self.track(crate::views::topic::EDIT);
        self.drafts.get(&f).map_or("", |t| t.text.as_str())
    }
    /// Which of the listed clips to begin with: the one copied last. Those kept for good stand above
    /// it. In a search the best is always the first.
    pub fn newest(&self) -> usize {
        self.track(crate::views::topic::LISTS);
        let kept = |id: &u64| self.stash.get(*id).is_some_and(|i| i.pinned);
        self.clips.iter().position(|id| !kept(id)).filter(|_| self.draft(Field::Clips).trim().is_empty()).unwrap_or(0)
    }
    /// The picture for an app or file, or nothing yet; a missing one is asked for.
    pub fn icon(&self, key: &str) -> Option<Rc<Bitmap>> {
        self.track(crate::views::topic::ICONS);
        let icons = self.icons.borrow();
        let there = icons.get(key);
        if there.is_none() {
            self.wanted.borrow_mut().insert(key.to_string());
        }
        let there = there.cloned().flatten();
        if there.is_none() {
            self.missing.borrow_mut().insert(key.to_string());
        }
        there
    }
    /// The app behind a notification. Some programs send theirs under a name of their own.
    pub fn sender(&self, n: &os::notify::Note) -> String {
        self.track(crate::views::topic::APPS);
        let (id, name) = (&n.aumid, &n.app);
        let under = |a: &str| id.strip_prefix(a).is_some_and(|r| r.starts_with('.'));
        let app = self.apps.iter().find(|a| a.id == *id).or_else(|| self.apps.iter().filter(|a| under(&a.id)).max_by_key(|a| a.id.len()));
        app.or_else(|| self.apps.iter().find(|a| !name.is_empty() && a.name == *name)).map_or(id, |a| &a.id).clone()
    }
    pub fn app_name(&self, id: &str) -> String {
        self.track(crate::views::topic::APPS);
        if let Some(a) = self.app(id) {
            return a.name.clone();
        }
        self.names.get(id).cloned().unwrap_or_else(|| os::util::file_stem(id))
    }
    pub fn app(&self, id: &str) -> Option<&os::apps::App> {
        self.track(crate::views::topic::APPS);
        self.apps.iter().find(|a| a.id == id)
    }
    pub fn pins(&self) -> &[String] {
        self.track(crate::views::topic::APPS);
        self.cfg.bar.pins.as_deref().unwrap_or(&self.taskbar_pins)
    }
    /// Whether the bar of a screen leaves out what is on the others.
    fn own_only(&self, monitor: isize) -> bool {
        let b = &self.cfg.bar;
        b.all_screens && (b.apps_on == AppsOn::Own || b.apps_on == AppsOn::MainAndOwn && monitor != self.main)
    }
    /// The app buttons of one screen.
    pub fn tasks_on(&self, monitor: isize) -> Vec<Task> {
        self.track(crate::views::topic::APPS);
        if !self.own_only(monitor) {
            return self.tasks.clone();
        }
        sheen_core::tasks::only(&self.tasks, monitor == self.main, |h| self.wins.iter().any(|w| w.hwnd == h && w.monitor == monitor))
    }
    /// The windows an app button of that screen stands for, front to back. If they are all elsewhere, those.
    pub fn windows_on(&self, id: &str, monitor: isize) -> Vec<&os::wins::Win> {
        self.track(crate::views::topic::APPS);
        let all: Vec<_> = self.wins.iter().filter(|w| self.owner.get(&w.hwnd).is_some_and(|o| o == id)).collect();
        let own: Vec<_> = all.iter().copied().filter(|w| w.monitor == monitor).collect();
        if own.is_empty() || !self.own_only(monitor) {
            all
        } else {
            own
        }
    }
    pub fn pill(&self) -> Pill {
        use crate::views::topic::*;
        self.track(PILL | NOTES | TIMER | MEDIA | AGENDA | SOUND | APPS | CLOCK | LIVE_OPS | GUARD);
        let now = Instant::now();
        let toast = self.toast.as_ref().map(|t| t.until).filter(|t| *t > now);
        let shot = self.shot.map(|s| s.until).filter(|t| *t > now);
        if self.volume_until.is_some_and(|t| t > now) {
            Pill::Volume
        } else if shot.is_some() && shot > toast {
            // Of these two whichever came last.
            Pill::Shot
        } else if toast.is_some() {
            Pill::Toast
        } else if self.code.as_ref().is_some_and(|c| c.until > now) {
            Pill::Code
        } else if self.runaway.is_some() {
            Pill::Runaway
        } else if self.timer.is_some() {
            Pill::Timer
        } else if self.live_downloads.iter().any(|d| !d.finished) {
            Pill::LiveOp
        } else if self.track.as_ref().is_some_and(|t| t.playing) {
            Pill::Media
        } else if let Some(i) = self.next_event() {
            Pill::Next(i)
        } else if !self.busy_agents().is_empty() {
            Pill::Agents
        } else if self.track.is_some() {
            Pill::Media
        } else {
            Pill::Idle
        }
    }
    /// T3 Code, if it is installed.
    pub fn t3(&self) -> Option<&os::apps::App> {
        self.track(crate::views::topic::APPS);
        self.apps.iter().find(|a| a.name.starts_with("T3 Code"))
    }
    /// The agents that wait for the user, or else those at work, if that is of interest.
    pub fn busy_agents(&self) -> Vec<&Agent> {
        self.track(crate::views::topic::APPS | crate::views::topic::PILL);
        let all = || self.agents.iter().flatten();
        let waiting: Vec<_> = all().filter(|a| a.phase.waits()).collect();
        if waiting.is_empty() && self.cfg.alerts.agents == Agents::All {
            all().filter(|a| a.phase == Phase::Working).collect()
        } else {
            waiting
        }
    }
    /// Does a program want the user?
    pub fn alert(&self, t: &Task) -> bool {
        self.track(crate::views::topic::APPS);
        t.windows.iter().any(|w| self.attention.contains(w)) || !t.windows.is_empty() && self.t3().is_some_and(|a| a.id == t.id) && self.agents.iter().flatten().any(|a| a.phase.waits())
    }
    /// An event starting within the hour.
    fn next_event(&self) -> Option<usize> {
        self.track(crate::views::topic::AGENDA | crate::views::topic::CLOCK);
        self.events.iter().position(|e| !e.all_day && e.start >= self.now - 300 && e.start <= self.now + 3600)
    }
    /// Events of one day, own ones included, in order: start, end, title, place, index of an own event.
    pub fn agenda(&self, day: Date) -> Vec<(i64, i64, String, String, Option<usize>)> {
        self.track(crate::views::topic::AGENDA);
        let (a, b) = (day.at(0), day.add(1).at(0));
        let mut v: Vec<_> = self
            .events
            .iter()
            .filter(|e| e.start < b && e.end.max(e.start + 1) > a)
            .map(|e| (if e.all_day { a } else { e.start }, if e.all_day { b } else { e.end }, e.title.clone(), e.place.clone(), None))
            .collect();
        v.extend(self.own.iter().enumerate().filter(|(_, e)| e.start >= a && e.start < b).map(|(i, e)| (e.start, e.start, e.title.clone(), String::new(), Some(i))));
        v.sort_by(|a, b| a.0.cmp(&b.0).then(a.2.cmp(&b.2)));
        v
    }
    pub fn unread(&self) -> usize {
        self.track(crate::views::topic::NOTES);
        self.notes.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_cache_evicts_lru_at_cap() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false, accent: None, text: 1.0, contrast: None });
        for i in 0..=MAX_NAMES {
            st.insert_name(format!("k{i}"), format!("v{i}"));
        }
        assert_eq!(st.names.len(), MAX_NAMES);
        assert!(!st.names.contains_key("k0"));
        assert!(st.names.contains_key(&format!("k{MAX_NAMES}")));
    }
    #[test]
    fn a_second_screen_shows_what_is_on_it() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false, accent: None, text: 1.0, contrast: None });
        st.main = 1;
        for (hwnd, id, monitor) in [(10, "a", 1), (11, "a", 2), (12, "b", 1)] {
            st.wins.push(os::wins::Win { hwnd, title: "x".into(), aumid: id.into(), exe: String::new(), pid: 1, minimized: false, monitor });
            st.owner.insert(hwnd, id.into());
        }
        let task = |id: &str, windows: &[isize], pinned| Task { id: id.into(), windows: windows.to_vec(), pinned };
        st.tasks = vec![task("pin", &[], true), task("a", &[10, 11], false), task("b", &[12], false)];
        let shown = |st: &State, m| st.tasks_on(m).iter().map(|t| format!("{}{}", t.id, t.windows.len())).collect::<Vec<_>>().join(" ");
        let windows = |st: &State, id, m| st.windows_on(id, m).iter().map(|w| w.hwnd).collect::<Vec<_>>();
        assert_eq!((shown(&st, 1), shown(&st, 2)), ("pin0 a2 b1".into(), "pin0 a2 b1".into()));
        st.cfg.bar.apps_on = AppsOn::MainAndOwn;
        assert_eq!((shown(&st, 1), shown(&st, 2)), ("pin0 a2 b1".into(), "a1".into()));
        assert_eq!((windows(&st, "a", 1), windows(&st, "a", 2)), (vec![10, 11], vec![11]));
        assert_eq!(windows(&st, "b", 2), [12], "better the one elsewhere than a second one");
        st.cfg.bar.apps_on = AppsOn::Own;
        assert_eq!((shown(&st, 1), shown(&st, 2)), ("pin0 a1 b1".into(), "a1".into()));
        // With a single bar nothing may go missing.
        st.cfg.bar.all_screens = false;
        assert_eq!(shown(&st, 1), "pin0 a2 b1");
    }
    #[test]
    fn a_holiday_lasts_all_day() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false, accent: None, text: 1.0, contrast: None });
        let d = Date::new(2026, 12, 24);
        st.events = vec![Event { title: "Holiday".into(), place: String::new(), start: d.at(0), end: d.add(2).at(0), all_day: true, join_url: None }];
        for day in [d, d.add(1)] {
            let v = st.agenda(day);
            assert_eq!((v.len(), v[0].0, v[0].1), (1, day.at(0), day.add(1).at(0)));
        }
        assert!(st.agenda(d.add(2)).is_empty());
    }
}
