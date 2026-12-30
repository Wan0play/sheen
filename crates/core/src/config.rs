//! Settings. One TOML file; anything missing or wrong falls back to its default.
use crate::color::Color;
use crate::feeds::Town;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

macro_rules! choice {
    ($(#[$m:meta])* $n:ident { $($v:ident),+ }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "kebab-case")]
        pub enum $n { #[default] $($v),+ }
        impl $n { pub const ALL: &'static [$n] = &[$($n::$v),+]; }
    };
}

choice!(Edge { Bottom, Top });
choice!(
    /// Which open apps the bar of a screen shows, when there is one on every screen. `MainAndOwn`: all of them on the
    /// main one, elsewhere those with a window there. `Own`: on each those with a window there; pins stay on the main one.
    AppsOn { Everywhere, MainAndOwn, Own }
);
choice!(
    /// When the bar leaves by itself.
    Hide { Never, Covered, Always }
);
choice!(
    /// Which limit of an account stands for all of them.
    Number { Fullest, Session, Week }
);
choice!(
    /// What the numbers and rings of the AI limits stand for.
    Count { Left, Used }
);
choice!(
    /// How much of the AI limits the bar shows: only rings, one inside the other, or also words.
    Detail { Rings, Numbers, Names }
);
choice!(
    /// Which news of the agents in T3 Code the pill tells: none, only when one cannot go on alone, or also when one is done.
    Agents { Off, Needed, All }
);
choice!(
    /// Where an AI account is shown.
    Seat { Bar, Panel, Hidden }
);
choice!(
    /// What the disk island tells: the space that is left, or how busy the drive is.
    DiskShows { Free, Activity }
);
choice!(
    /// Mixed: live where a window is behind the bar, the wallpaper where none is.
    Glass { Live, Mixed, Wallpaper, Solid }
);
choice!(Theme { Dark, Light, Auto });
choice!(MotionStyle { Springy, Calm, Crisp, Expressive });
choice!(MotionSpeed { Normal, Relaxed, Snappy });
choice!(Clock { Auto, H24, H12 });
choice!(Units { Celsius, Fahrenheit });
choice!(Lang { Auto, En, Pl });
choice!(Size { Normal, Small, Large, Larger });
choice!(Engine { Google, DuckDuckGo, Bing, Brave });
choice!(Density { Balanced, Compact, Spacious });
choice!(TileMode { Floating, MasterStack, ScrollStrip });
choice!(HudCorner { TopRight, TopLeft, BottomRight, BottomLeft });

impl Size {
    pub fn factor(self) -> f32 {
        match self {
            Size::Small => 0.88,
            Size::Normal => 1.0,
            Size::Large => 1.14,
            Size::Larger => 1.3,
        }
    }
}

impl Engine {
    pub fn url(self, q: &str) -> String {
        let base = match self {
            Engine::Google => "https://www.google.com/search?q=",
            Engine::DuckDuckGo => "https://duckduckgo.com/?q=",
            Engine::Bing => "https://www.bing.com/search?q=",
            Engine::Brave => "https://search.brave.com/search?q=",
        };
        format!("{base}{}", crate::search::encode(q))
    }
    pub fn name(self) -> &'static str {
        match self {
            Engine::Google => "Google",
            Engine::DuckDuckGo => "DuckDuckGo",
            Engine::Bing => "Bing",
            Engine::Brave => "Brave",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Island {
    Status,
    Pill,
    Apps,
    Memory,
    Cpu,
    Gpu,
    Disk,
    Network,
    Ai,
    Github,
    ScreenTime,
    Wallpaper,
    Tray,
}

impl Island {
    pub const ALL: &'static [Island] = &[
        Island::Status,
        Island::Pill,
        Island::Apps,
        Island::Memory,
        Island::Cpu,
        Island::Gpu,
        Island::Disk,
        Island::Network,
        Island::Ai,
        Island::Github,
        Island::ScreenTime,
        Island::Wallpaper,
        Island::Tray,
    ];
    /// The pill and the apps are the bar itself; the rest can be switched off.
    pub fn fixed(self) -> bool {
        matches!(self, Island::Pill | Island::Apps | Island::Status)
    }
}

const fn yes() -> bool {
    true
}
const fn default_night_kelvin() -> u16 {
    3400
}
const fn default_sound_volume() -> f32 {
    0.25
}
const fn default_focus_dim_alpha() -> f32 {
    0.28
}
const fn default_runaway_ram_gb() -> f32 {
    6.0
}
const fn default_runaway_cpu_pct() -> f32 {
    85.0
}
const fn default_auto_trim_ram_pct() -> u8 {
    85
}
const fn default_master_ratio() -> f32 {
    0.55
}
const fn default_tile_gap() -> f32 {
    8.0
}
const fn default_strip_width_pct() -> f32 {
    0.52
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProfileTrigger {
    OnBattery,
    OnAc,
    MultiMonitor,
    SingleMonitor,
    App(String),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<Vec<Island>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge: Option<Edge>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hide: Option<Hide>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glass: Option<Glass>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub do_not_disturb: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger: Option<ProfileTrigger>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hotkeys {
    pub start: String,
    pub switcher: String,
    pub clipboard: String,
    pub files: String,
    pub tasks: String,
    pub quick: String,
    pub home: String,
    pub search: String,
    pub shortcuts: String,
    pub mic_mute: String,
    pub snap_left: String,
    pub snap_right: String,
    pub snap_up: String,
    pub snap_down: String,
    pub ocr: String,
    pub eyedropper: String,
    pub paste_plain: String,
    pub pin_top: String,
    pub pip: String,
    pub hud: String,
    pub tile_toggle: String,
    pub tile_scroll_left: String,
    pub tile_scroll_right: String,
}

impl Default for Hotkeys {
    fn default() -> Self {
        Self {
            start: "Win".into(),
            switcher: "Alt+Tab".into(),
            clipboard: "Win+V".into(),
            files: "Win+E".into(),
            tasks: "Ctrl+Shift+Esc".into(),
            quick: "Win+A".into(),
            home: "Win+B".into(),
            search: "Win+S".into(),
            shortcuts: "Win+/".into(),
            mic_mute: "Win+Shift+M".into(),
            snap_left: "Win+Left".into(),
            snap_right: "Win+Right".into(),
            snap_up: "Win+Up".into(),
            snap_down: "Win+Down".into(),
            ocr: "Win+Shift+T".into(),
            eyedropper: "Win+Shift+C".into(),
            paste_plain: "Ctrl+Shift+V".into(),
            pin_top: "Win+Ctrl+T".into(),
            pip: "Win+Shift+P".into(),
            hud: "Win+Shift+O".into(),
            tile_toggle: "Win+Alt+T".into(),
            tile_scroll_left: "Win+Alt+Left".into(),
            tile_scroll_right: "Win+Alt+Right".into(),
        }
    }
}

impl Hotkeys {
    pub fn entries(&self) -> [(&'static str, &str); 23] {
        [
            ("start", &self.start),
            ("switcher", &self.switcher),
            ("clipboard", &self.clipboard),
            ("files", &self.files),
            ("tasks", &self.tasks),
            ("quick", &self.quick),
            ("home", &self.home),
            ("search", &self.search),
            ("shortcuts", &self.shortcuts),
            ("mic_mute", &self.mic_mute),
            ("snap_left", &self.snap_left),
            ("snap_right", &self.snap_right),
            ("snap_up", &self.snap_up),
            ("snap_down", &self.snap_down),
            ("ocr", &self.ocr),
            ("eyedropper", &self.eyedropper),
            ("paste_plain", &self.paste_plain),
            ("pin_top", &self.pin_top),
            ("pip", &self.pip),
            ("hud", &self.hud),
            ("tile_toggle", &self.tile_toggle),
            ("tile_scroll_left", &self.tile_scroll_left),
            ("tile_scroll_right", &self.tile_scroll_right),
        ]
    }

    pub fn conflicts(&self) -> Vec<(&'static str, &'static str, String)> {
        let items = self.entries();
        let norm = |s: &str| s.split('+').map(|p| p.trim().to_ascii_lowercase()).filter(|p| !p.is_empty()).collect::<Vec<_>>().join("+");
        let mut out = Vec::new();
        for i in 0..items.len() {
            let a = norm(items[i].1);
            if a.is_empty() {
                continue;
            }
            for j in (i + 1)..items.len() {
                let b = norm(items[j].1);
                if a == b {
                    out.push((items[i].0, items[j].0, items[i].1.to_string()));
                }
            }
        }
        out
    }

    pub fn set_slot(&mut self, slot: &str, value: String) -> bool {
        match slot {
            "start" => self.start = value,
            "switcher" => self.switcher = value,
            "clipboard" => self.clipboard = value,
            "files" => self.files = value,
            "tasks" => self.tasks = value,
            "quick" => self.quick = value,
            "home" => self.home = value,
            "search" => self.search = value,
            "shortcuts" => self.shortcuts = value,
            "mic_mute" => self.mic_mute = value,
            "snap_left" => self.snap_left = value,
            "snap_right" => self.snap_right = value,
            "snap_up" => self.snap_up = value,
            "snap_down" => self.snap_down = value,
            "ocr" => self.ocr = value,
            "eyedropper" => self.eyedropper = value,
            "paste_plain" => self.paste_plain = value,
            "pin_top" => self.pin_top = value,
            "pip" => self.pip = value,
            "hud" => self.hud = value,
            "tile_toggle" => self.tile_toggle = value,
            "tile_scroll_left" => self.tile_scroll_left = value,
            "tile_scroll_right" => self.tile_scroll_right = value,
            _ => return false,
        }
        true
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TilingCfg {
    #[serde(default)]
    pub mode: TileMode,
    #[serde(default = "default_master_ratio")]
    pub master_ratio: f32,
    #[serde(default = "default_tile_gap")]
    pub gap: f32,
    #[serde(default = "default_strip_width_pct")]
    pub strip_width_pct: f32,
}

impl Default for TilingCfg {
    fn default() -> Self {
        Self { mode: TileMode::Floating, master_ratio: 0.55, gap: 8.0, strip_width_pct: 0.52 }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HudCfg {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub corner: HudCorner,
    #[serde(default = "yes")]
    pub show_cpu: bool,
    #[serde(default = "yes")]
    pub show_gpu: bool,
    #[serde(default = "yes")]
    pub show_ram: bool,
    #[serde(default = "yes")]
    pub show_net: bool,
    #[serde(default = "yes")]
    pub show_clock: bool,
}

impl Default for HudCfg {
    fn default() -> Self {
        Self { enabled: false, corner: HudCorner::TopRight, show_cpu: true, show_gpu: true, show_ram: true, show_net: true, show_clock: true }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotifyRuleCfg {
    #[serde(default)]
    pub app: String,
    #[serde(default)]
    pub keyword: String,
    #[serde(default)]
    pub vip: bool,
    #[serde(default)]
    pub mute: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedWindowCfg {
    #[serde(default)]
    pub exe: String,
    #[serde(default)]
    pub aumid: String,
    #[serde(default)]
    pub monitor: usize,
    #[serde(default)]
    pub x: f32,
    #[serde(default)]
    pub y: f32,
    #[serde(default)]
    pub w: f32,
    #[serde(default)]
    pub h: f32,
    #[serde(default)]
    pub maximized: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkspaceSessionCfg {
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub windows: Vec<SavedWindowCfg>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files_tabs: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_profile: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden_audio: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub favorite_audio: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seen_tips: Vec<String>,
    pub general: General,
    pub look: Look,
    pub bar: Bar,
    pub home: Home,
    pub weather: WeatherCfg,
    pub search: SearchCfg,
    pub alerts: Alerts,
    pub games: Games,
    pub feeds: Feeds,
    pub ai: Ai,
    #[serde(default)]
    pub hotkeys: Hotkeys,
    #[serde(default)]
    pub tiling: TilingCfg,
    #[serde(default)]
    pub hud: HudCfg,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notify_rules: Vec<NotifyRuleCfg>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub workspaces: Vec<WorkspaceSessionCfg>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profiles: Vec<Profile>,
    #[serde(default)]
    pub trying: Trying,
}

/// Not finished, and off until somebody wants to try it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Trying {
    /// Windows are carried to where they are snapped.
    pub glide: bool,
    /// Remember when something was full, and which programs were behind it.
    pub slow: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct General {
    pub language: Lang,
    pub name: String,
    pub size: Size,
    pub replace_taskbar: bool,
    pub win_key: bool,
    /// When true, pressing the Windows key only reveals the bar instead of opening Start & Search.
    #[serde(default)]
    pub win_key_bar_only: bool,
    pub alt_tab: bool,
    pub media_keys: bool,
    /// Win+V opens our list of copied things.
    pub clips_key: bool,
    /// Win+E and folders open in Files.
    pub files_app: bool,
    /// While this runs, every program that opens a folder gets Files.
    pub folders: bool,
    /// Files is where files are chosen for other programs.
    pub uploads: bool,
    /// Ctrl+Shift+Esc opens our Task Manager.
    pub tasks_app: bool,
    pub clock: Clock,
    pub week_starts_monday: bool,
    pub welcomed: bool,
    /// Ask GitHub for new versions.
    pub updates: bool,
    /// Put them in place without asking, while nobody uses the computer. On, unless somebody turned it off: a choice that
    /// is already written down is kept, since a file does not say whether it was made or was the default of its day.
    pub install_updates: bool,
    #[serde(default = "yes")]
    pub tips_enabled: bool,
    #[serde(default = "yes")]
    pub mft_search: bool,
    #[serde(default = "yes")]
    pub snippets: bool,
    #[serde(default = "yes")]
    pub drag_snap_zones: bool,
    #[serde(default)]
    pub focus_dim: bool,
    #[serde(default = "default_focus_dim_alpha")]
    pub focus_dim_alpha: f32,
    #[serde(default = "yes")]
    pub runaway_guard: bool,
    #[serde(default = "default_runaway_ram_gb")]
    pub runaway_ram_gb: f32,
    #[serde(default = "default_runaway_cpu_pct")]
    pub runaway_cpu_pct: f32,
    #[serde(default)]
    pub foreground_balance: bool,
    #[serde(default)]
    pub auto_trim_ram: bool,
    #[serde(default = "default_auto_trim_ram_pct")]
    pub auto_trim_ram_pct: u8,
    #[serde(default = "yes")]
    pub live_downloads: bool,
    #[serde(default = "yes")]
    pub extensions: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub theme: Theme,
    pub glass: Glass,
    /// 0.05 (clear) – 0.95 (nearly solid).
    pub tint: f32,
    /// 0 (none) – 1: how strongly light plays on the glass.
    pub light: f32,
    /// `#rrggbb`; empty follows the wallpaper.
    pub accent: String,
    pub font: String,
    pub style: MotionStyle,
    pub speed: MotionSpeed,
    pub marquee: bool,
    pub album_colour: bool,
    #[serde(default)]
    pub night_light: bool,
    #[serde(default = "default_night_kelvin")]
    pub night_kelvin: u16,
    #[serde(default)]
    pub link_brightness: bool,
    #[serde(default)]
    pub density: Density,
    #[serde(default = "yes")]
    pub adaptive_contrast: bool,
    #[serde(default)]
    pub sound_fx: bool,
    #[serde(default = "default_sound_volume")]
    pub sound_volume: f32,
    /// A brighter, faintly tinted rim. Bending what is behind would need a displacement map, which the compositor of
    /// Windows does not take in its effects.
    #[serde(default)]
    pub liquid_refraction: bool,
    /// Soft micro-blur when panels crossfade (opt-in; uses extra GPU).
    #[serde(default)]
    pub blur_bridge: bool,
    /// Animate changing digits in the clock, stats and HUD (zero idle CPU).
    #[serde(default = "yes")]
    pub odometer: bool,
    /// Step down heavy glass effects during games or Battery Saver.
    #[serde(default = "yes")]
    pub adaptive_motion: bool,
    /// Skip opacity crossfades when Windows animations are off (default false = WCAG 2.3.3 crossfade).
    #[serde(default)]
    pub instant_reduced: bool,
    /// Files and Task Manager blur what is behind them, all the time. Without it they lie on a still picture of the wallpaper.
    pub live_windows: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bar {
    pub edge: Edge,
    pub order: Vec<Island>,
    pub all_screens: bool,
    /// Only with a bar on every screen.
    pub apps_on: AppsOn,
    /// Open panels beside the bar without moving its islands.
    pub floating_panels: bool,
    pub hide: Hide,
    /// Only while the bar never hides.
    pub reserve_space: bool,
    /// App icon size in device-independent pixels.
    pub icon_size: f32,
    pub magnify: bool,
    pub middle_click_closes: bool,
    pub labels: bool,
    /// Progress and unread counts on the icons of apps, as the apps report them.
    pub badges: bool,
    /// Resting on the preview of a window shows the window itself, in its place.
    pub peek: bool,
    pub disk: DiskShows,
    /// App ids. `None` until the first change: then the taskbar's own pins are used.
    pub pins: Option<Vec<String>>,
    pub hidden_apps: Vec<String>,
    pub icons: BTreeMap<String, String>,
    pub start_pins: Option<Vec<String>>,
    /// Persistent notification icon identities, in the order they were pinned.
    pub tray_pins: Vec<String>,
    #[serde(default = "yes")]
    pub bar_gestures: bool,
}

impl Bar {
    pub fn toggle_tray_pin(&mut self, key: &str) {
        if self.tray_pins.iter().any(|k| k == key) {
            self.tray_pins.retain(|k| k != key);
        } else {
            self.tray_pins.push(key.to_owned());
            if !self.order.contains(&Island::Tray) {
                let at = self.order.iter().position(|i| *i == Island::Status).unwrap_or(0);
                self.order.insert(at, Island::Tray);
            }
        }
    }
}

impl Bar {
    pub const ICON_SIZE_MIN: f32 = 16.0;
    pub const ICON_SIZE_MAX: f32 = 32.0;
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Home {
    pub media: bool,
    pub timer: bool,
    pub stash: bool,
    pub todo: bool,
    pub notifications: bool,
    pub calendar: bool,
    pub focus_minutes: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WeatherCfg {
    pub town: Option<Town>,
    pub units: Units,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchCfg {
    pub engine: Engine,
    pub files: bool,
    pub recent: bool,
    /// Every app below the pins in Start; without it the search still finds them.
    pub all_apps: bool,
    /// What is opened, and for which letters, moves up in the search.
    pub learn: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Alerts {
    pub do_not_disturb: bool,
    pub in_pill: bool,
    pub codes: bool,
    pub seconds: u32,
    pub agents: Agents,
    /// Screenshots wait in the pill for a moment, to be dragged somewhere.
    pub shots: bool,
    pub muted: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Games {
    pub step_aside: bool,
    pub exes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Feeds {
    pub github: String,
    pub calendars: Vec<String>,
    pub clipboard: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ai {
    /// Read what T3 Code knows.
    pub t3: bool,
    pub codex: bool,
    /// Ask the command line tool of Antigravity, which knows the limits of Gemini and of the other models there.
    pub antigravity: bool,
    /// Files and https addresses with numbers of one's own.
    pub sources: Vec<String>,
    pub number: Number,
    pub count: Count,
    pub detail: Detail,
    pub warn: bool,
    /// By account. For the others see `usage::seats`.
    pub accounts: BTreeMap<String, Seat>,
}

impl General {
    /// Everything that takes the place of a part of Windows, except the taskbar itself: the keys, Files and Task Manager.
    pub fn take_keys(&mut self, on: bool) {
        for k in [&mut self.win_key, &mut self.alt_tab, &mut self.media_keys, &mut self.clips_key, &mut self.files_app, &mut self.folders, &mut self.uploads, &mut self.tasks_app] {
            *k = on;
        }
    }
    pub fn takes_keys(&self) -> bool {
        self.win_key && self.alt_tab
    }
}
impl Default for General {
    fn default() -> Self {
        Self {
            language: Lang::Auto,
            name: String::new(),
            size: Size::Normal,
            replace_taskbar: true,
            win_key: true,
            win_key_bar_only: false,
            alt_tab: true,
            media_keys: true,
            clips_key: true,
            files_app: true,
            folders: true,
            uploads: true,
            tasks_app: true,
            clock: Clock::Auto,
            week_starts_monday: true,
            welcomed: false,
            updates: true,
            install_updates: true,
            tips_enabled: true,
            mft_search: true,
            snippets: true,
            drag_snap_zones: true,
            focus_dim: false,
            focus_dim_alpha: 0.28,
            runaway_guard: true,
            runaway_ram_gb: 6.0,
            runaway_cpu_pct: 85.0,
            foreground_balance: false,
            auto_trim_ram: false,
            auto_trim_ram_pct: default_auto_trim_ram_pct(),
            live_downloads: true,
            extensions: true,
        }
    }
}
impl Default for Look {
    fn default() -> Self {
        Self {
            theme: Theme::Auto,
            glass: Glass::Live,
            tint: 0.2,
            light: 0.8,
            accent: String::new(),
            font: String::new(),
            style: MotionStyle::Springy,
            speed: MotionSpeed::Normal,
            marquee: true,
            album_colour: true,
            night_light: false,
            night_kelvin: 3400,
            link_brightness: false,
            density: Density::Balanced,
            adaptive_contrast: true,
            sound_fx: false,
            sound_volume: 0.25,
            liquid_refraction: false,
            blur_bridge: false,
            odometer: true,
            adaptive_motion: true,
            instant_reduced: false,
            live_windows: false,
        }
    }
}
impl Default for Bar {
    fn default() -> Self {
        use Island::*;
        Self {
            edge: Edge::Bottom,
            order: vec![Disk, Memory, Cpu, Status, Pill, Apps, Ai],
            all_screens: true,
            apps_on: AppsOn::Everywhere,
            floating_panels: false,
            hide: Hide::Never,
            reserve_space: true,
            icon_size: 26.0,
            magnify: true,
            middle_click_closes: false,
            labels: true,
            badges: true,
            peek: true,
            disk: DiskShows::Free,
            pins: None,
            hidden_apps: vec![],
            icons: BTreeMap::new(),
            start_pins: None,
            tray_pins: vec![],
            bar_gestures: true,
        }
    }
}
impl Default for Home {
    fn default() -> Self {
        Self { media: true, timer: true, stash: true, todo: true, notifications: true, calendar: true, focus_minutes: 25 }
    }
}
impl Default for WeatherCfg {
    fn default() -> Self {
        Self { town: None, units: Units::Celsius }
    }
}
impl Default for SearchCfg {
    fn default() -> Self {
        Self { engine: Engine::Google, files: true, recent: true, all_apps: true, learn: true }
    }
}
impl Default for Alerts {
    fn default() -> Self {
        Self { do_not_disturb: false, in_pill: true, codes: true, seconds: 6, agents: Agents::Off, shots: true, muted: vec![] }
    }
}
impl Default for Games {
    fn default() -> Self {
        Self { step_aside: true, exes: vec![] }
    }
}
impl Default for Feeds {
    fn default() -> Self {
        Self { github: String::new(), calendars: vec![], clipboard: true }
    }
}

impl Default for Ai {
    fn default() -> Self {
        Self { t3: true, codex: false, antigravity: true, sources: vec![], number: Number::Fullest, count: Count::Left, detail: Detail::Rings, warn: true, accounts: BTreeMap::new() }
    }
}
impl Ai {
    /// What to show for a limit of which this share, 0–1, is used.
    pub fn shown(&self, used: f32) -> f32 {
        match self.count {
            Count::Left => 1.0 - used,
            Count::Used => used,
        }
    }
}
impl Config {
    /// One bad value must not throw away the whole file, so each section (and map entry) is read on its own.
    pub fn parse(text: &str) -> Config {
        Self::parse_with_warnings(text).0
    }

    pub fn parse_with_warnings(text: &str) -> (Config, Vec<String>) {
        let mut warnings = Vec::new();
        let t = match text.parse::<toml::Table>() {
            Ok(t) => t,
            Err(e) => {
                if !text.trim().is_empty() {
                    warnings.push(format!("TOML syntax error: {e}"));
                }
                return (Config::default(), warnings);
            }
        };
        fn section<T: for<'a> Deserialize<'a> + Default + Serialize>(t: &toml::Table, k: &str, warnings: &mut Vec<String>) -> T {
            let Some(v) = t.get(k) else { return T::default() };
            if let Ok(x) = v.clone().try_into() {
                return x;
            }
            let Some(tbl) = v.as_table() else {
                warnings.push(format!("[{k}] is not a table; using defaults"));
                return T::default();
            };
            // Drop the keys (and nested map entries like [bar.icons] / [ai.accounts]) that do not parse, keep the rest.
            let mut good = toml::Table::new();
            for (key, val) in tbl {
                let mut one = toml::Table::new();
                one.insert(key.clone(), val.clone());
                match toml::Value::Table(one).try_into::<T>() {
                    Ok(_) => {
                        good.insert(key.clone(), val.clone());
                    }
                    Err(e) => {
                        if let Some(sub_tbl) = val.as_table() {
                            let mut good_sub = toml::Table::new();
                            for (sub_k, sub_v) in sub_tbl {
                                let mut sub_one = toml::Table::new();
                                sub_one.insert(sub_k.clone(), sub_v.clone());
                                let mut wrap = toml::Table::new();
                                wrap.insert(key.clone(), toml::Value::Table(sub_one));
                                match toml::Value::Table(wrap).try_into::<T>() {
                                    Ok(_) => {
                                        good_sub.insert(sub_k.clone(), sub_v.clone());
                                    }
                                    Err(sub_e) => {
                                        warnings.push(format!("[{k}.{key}.{sub_k}] ignored: {sub_e}"));
                                    }
                                }
                            }
                            if !good_sub.is_empty() {
                                good.insert(key.clone(), toml::Value::Table(good_sub));
                            }
                        } else {
                            warnings.push(format!("[{k}.{key}] ignored: {e}"));
                        }
                    }
                }
            }
            toml::Value::Table(good).try_into().unwrap_or_default()
        }
        fn top<T: for<'a> Deserialize<'a> + Default>(t: &toml::Table, k: &str, warnings: &mut Vec<String>) -> T {
            let Some(v) = t.get(k) else { return T::default() };
            match v.clone().try_into() {
                Ok(x) => x,
                Err(e) => {
                    warnings.push(format!("{k} ignored: {e}"));
                    T::default()
                }
            }
        }
        fn array<T: for<'a> Deserialize<'a>>(t: &toml::Table, k: &str, warnings: &mut Vec<String>) -> Vec<T> {
            match t.get(k) {
                None => Vec::new(),
                Some(v) => match v.as_array() {
                    Some(arr) => arr
                        .iter()
                        .enumerate()
                        .filter_map(|(idx, item)| match item.clone().try_into::<T>() {
                            Ok(x) => Some(x),
                            Err(e) => {
                                warnings.push(format!("{k}[{idx}] ignored: {e}"));
                                None
                            }
                        })
                        .collect(),
                    None => {
                        warnings.push(format!("{k} is not an array; ignored"));
                        Vec::new()
                    }
                },
            }
        }
        let mut c = Config {
            active_profile: top(&t, "active_profile", &mut warnings),
            hidden_audio: top(&t, "hidden_audio", &mut warnings),
            favorite_audio: top(&t, "favorite_audio", &mut warnings),
            seen_tips: top(&t, "seen_tips", &mut warnings),
            general: section(&t, "general", &mut warnings),
            look: section(&t, "look", &mut warnings),
            bar: section(&t, "bar", &mut warnings),
            home: section(&t, "home", &mut warnings),
            weather: section(&t, "weather", &mut warnings),
            search: section(&t, "search", &mut warnings),
            alerts: section(&t, "alerts", &mut warnings),
            games: section(&t, "games", &mut warnings),
            feeds: section(&t, "feeds", &mut warnings),
            ai: section(&t, "ai", &mut warnings),
            hotkeys: section(&t, "hotkeys", &mut warnings),
            tiling: section(&t, "tiling", &mut warnings),
            hud: section(&t, "hud", &mut warnings),
            notify_rules: array(&t, "notify_rules", &mut warnings),
            workspaces: array(&t, "workspaces", &mut warnings),
            profiles: array(&t, "profiles", &mut warnings),
            trying: section(&t, "trying", &mut warnings),
        };
        c.repair();
        (c, warnings)
    }
    pub fn has_seen_tip(&self, id: &str) -> bool {
        !self.general.tips_enabled || self.seen_tips.iter().any(|t| t == id)
    }
    pub fn mark_tip_seen(&mut self, id: &str) {
        if !self.seen_tips.iter().any(|t| t == id) {
            self.seen_tips.push(id.to_string());
        }
    }
    pub fn disable_tips(&mut self) {
        self.general.tips_enabled = false;
    }
    pub fn apply_profile(&mut self, name: &str) -> bool {
        let Some(p) = self.profiles.iter().find(|p| p.name.eq_ignore_ascii_case(name)).cloned() else {
            return false;
        };
        if let Some(order) = p.order {
            self.bar.order = order;
        }
        if let Some(edge) = p.edge {
            self.bar.edge = edge;
        }
        if let Some(hide) = p.hide {
            self.bar.hide = hide;
        }
        if let Some(glass) = p.glass {
            self.look.glass = glass;
        }
        if let Some(tint) = p.tint {
            self.look.tint = tint;
        }
        if let Some(dnd) = p.do_not_disturb {
            self.alerts.do_not_disturb = dnd;
        }
        self.active_profile = Some(p.name);
        self.repair();
        true
    }
    pub fn repair(&mut self) {
        let mut seen = std::collections::HashSet::new();
        self.bar.order.retain(|i| seen.insert(*i));
        for (must, at) in [(Island::Pill, self.bar.order.len() / 2), (Island::Status, 0), (Island::Apps, usize::MAX)] {
            if !self.bar.order.contains(&must) {
                self.bar.order.insert(at.min(self.bar.order.len()), must);
            }
        }
        self.look.tint = if self.look.tint.is_finite() { self.look.tint.clamp(0.05, 0.95) } else { 0.2 };
        self.look.light = if self.look.light.is_finite() { self.look.light.clamp(0.0, 1.0) } else { 0.8 };
        self.look.night_kelvin = self.look.night_kelvin.clamp(2700, 6500);
        self.look.sound_volume = if self.look.sound_volume.is_finite() { self.look.sound_volume.clamp(0.0, 1.0) } else { 0.25 };
        self.general.focus_dim_alpha = if self.general.focus_dim_alpha.is_finite() { self.general.focus_dim_alpha.clamp(0.0, 0.85) } else { 0.28 };
        self.general.runaway_ram_gb = if self.general.runaway_ram_gb.is_finite() { self.general.runaway_ram_gb.clamp(0.5, 256.0) } else { 6.0 };
        self.general.runaway_cpu_pct = if self.general.runaway_cpu_pct.is_finite() { self.general.runaway_cpu_pct.clamp(10.0, 100.0) } else { 85.0 };
        self.general.auto_trim_ram_pct = self.general.auto_trim_ram_pct.clamp(50, 95);
        self.tiling.master_ratio = if self.tiling.master_ratio.is_finite() { self.tiling.master_ratio.clamp(0.2, 0.8) } else { 0.55 };
        self.tiling.gap = if self.tiling.gap.is_finite() { self.tiling.gap.clamp(0.0, 48.0) } else { 8.0 };
        self.tiling.strip_width_pct = if self.tiling.strip_width_pct.is_finite() { self.tiling.strip_width_pct.clamp(0.2, 1.0) } else { 0.52 };
        self.bar.icon_size = if self.bar.icon_size.is_finite() { self.bar.icon_size.clamp(Bar::ICON_SIZE_MIN, Bar::ICON_SIZE_MAX).round() } else { 26.0 };
        if !matches!(self.look.accent.as_str(), "" | "windows") && Color::parse(&self.look.accent).is_none() {
            self.look.accent.clear();
        }
        self.alerts.seconds = self.alerts.seconds.clamp(2, 60);
        self.home.focus_minutes = self.home.focus_minutes.clamp(1, 240);
        self.profiles.retain(|p| !p.name.trim().is_empty());
        for p in &mut self.profiles {
            if let Some(t) = p.tint.as_mut() {
                *t = if t.is_finite() { t.clamp(0.05, 0.95) } else { 0.2 };
            }
        }
    }
    pub fn load(path: &Path) -> Config {
        let Some(t) = crate::store::read(path) else { return Config::default() };
        if t.parse::<toml::Table>().is_err() {
            // A slip made by hand would otherwise be lost for good with the next change.
            let _ = std::fs::copy(path, path.with_extension("broken.toml"));
        }
        Config::parse(&t)
    }
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let text = toml::to_string_pretty(self).map_err(std::io::Error::other)?;
        crate::store::write_atomic(path, text.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn middle_click_keeps_the_old_default_and_remembers_the_choice() {
        let mut c = Config::parse("[bar]\nmagnify = false");
        assert!(!c.bar.middle_click_closes);
        c.bar.middle_click_closes = true;
        let saved = Config::parse(&toml::to_string_pretty(&c).unwrap());
        assert!(saved.bar.middle_click_closes);
        assert!(!saved.bar.magnify);
    }

    #[test]
    fn round_trip() {
        let mut c = Config::default();
        c.bar.icons.insert("app".into(), "C:\\x.png".into());
        c.weather.town = Some(Town { name: "Łódź".into(), region: "PL".into(), lat: 51.7, lon: 19.4 });
        c.bar.pins = Some(vec!["a".into()]);
        assert!(!Config::parse("[bar]\nall_screens = false").bar.floating_panels);
        c.bar.floating_panels = true;
        assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
    }

    #[test]
    fn tray_pins_keep_their_order_and_their_place_on_the_bar() {
        let mut c = Config::parse("[bar]\norder = [\"status\", \"pill\", \"apps\"]");
        assert!(c.bar.tray_pins.is_empty() && !c.bar.order.contains(&Island::Tray));
        c.bar.toggle_tray_pin("app:chat:1");
        c.bar.toggle_tray_pin("guid:2222");
        assert_eq!(c.bar.tray_pins, ["app:chat:1", "guid:2222"]);
        assert!(c.bar.order.windows(2).any(|pair| pair == [Island::Tray, Island::Status]));
        assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
        c.bar.toggle_tray_pin("app:chat:1");
        assert_eq!(c.bar.tray_pins, ["guid:2222"]);
        c.bar.order.rotate_left(1);
        c.bar.toggle_tray_pin("guid:2222");
        c.bar.toggle_tray_pin("app:chat:1");
        assert_eq!(c.bar.order.last(), Some(&Island::Tray));
        assert_eq!(c.bar.order.iter().filter(|i| **i == Island::Tray).count(), 1);
    }
    #[test]
    fn one_bad_value_costs_one_value() {
        let c = Config::parse("[look]\ntint = \"lots\"\nglass = \"solid\"\n[general]\nname = \"Ola\"\nsize = \"gigantic\"\n[bar]\norder = [\"cpu\", \"cpu\"]\n");
        assert_eq!((c.look.glass, c.look.tint, c.general.name.as_str(), c.general.size), (Glass::Solid, 0.2, "Ola", Size::Normal));
        for must in [Island::Pill, Island::Apps, Island::Status] {
            assert_eq!(c.bar.order.iter().filter(|i| **i == must).count(), 1);
        }
        assert_eq!(Config::parse("not toml ["), Config::default());
    }
    #[test]
    fn limits_count_down_unless_told_otherwise() {
        let ai = |s: &str| Config::parse(s).ai;
        assert_eq!((ai("").shown(0.25), ai("[ai]\ncount = \"used\"\n").shown(0.25)), (0.75, 0.25));
    }
    #[test]
    fn a_broken_file_is_kept() {
        let p = std::env::temp_dir().join(format!("sheen-{}.toml", std::process::id()));
        std::fs::write(&p, "[look\ntint = 0.5").unwrap();
        assert_eq!(Config::load(&p), Config::default());
        let copy = p.with_extension("broken.toml");
        assert_eq!(std::fs::read_to_string(&copy).unwrap(), "[look\ntint = 0.5");
        let _ = (std::fs::remove_file(p), std::fs::remove_file(copy));
    }
    #[test]
    fn values_are_clamped() {
        let c = Config::parse("[look]\ntint = 9.0\naccent = \"red\"\n[alerts]\nseconds = 0\n");
        assert_eq!((c.look.tint, c.look.accent.as_str(), c.alerts.seconds), (0.95, "", 2));
        assert_eq!(Config::parse("[look]\naccent = \"windows\"\n").look.accent, "windows");
    }

    #[test]
    fn recovers_bar_icons_and_ai_accounts_per_key_with_warnings() {
        let toml = r#"
[bar]
magnify = false
[bar.icons]
good_app = "C:\\Icons\\app.png"
broken_app = 12345
other_app = "C:\\Icons\\other.png"

[ai]
codex = true
[ai.accounts]
claude = "bar"
bad_acct = "nowhere"
codex = "hidden"
"#;
        let (c, warnings) = Config::parse_with_warnings(toml);
        assert!(!c.bar.magnify);
        assert_eq!(c.bar.icons.get("good_app").map(String::as_str), Some("C:\\Icons\\app.png"));
        assert_eq!(c.bar.icons.get("other_app").map(String::as_str), Some("C:\\Icons\\other.png"));
        assert!(!c.bar.icons.contains_key("broken_app"));

        assert!(c.ai.codex);
        assert_eq!(c.ai.accounts.get("claude").copied(), Some(Seat::Bar));
        assert_eq!(c.ai.accounts.get("codex").copied(), Some(Seat::Hidden));
        assert!(!c.ai.accounts.contains_key("bad_acct"));

        assert_eq!(warnings.len(), 2);
        assert!(warnings.iter().any(|w| w.contains("bar.icons.broken_app")));
        assert!(warnings.iter().any(|w| w.contains("ai.accounts.bad_acct")));
    }

    #[test]
    fn v12_config_fields_round_trip_clamp_and_detect_hotkey_conflicts() {
        // Legacy config without new fields keeps defaults.
        let legacy = Config::parse("[general]\nname = \"Alex\"\n[look]\ntint = 0.3\n[bar]\nmagnify = false\n");
        assert!(legacy.bar.bar_gestures);
        assert!(legacy.general.tips_enabled);
        assert_eq!(legacy.look.night_kelvin, 3400);
        assert_eq!(legacy.hotkeys, Hotkeys::default());
        assert!(legacy.profiles.is_empty());

        let mut c = Config { hidden_audio: vec!["dev1".into()], favorite_audio: vec!["dev2".into()], ..Default::default() };
        c.look.night_light = true;
        c.look.night_kelvin = 1200; // clamped to 2700
        c.look.link_brightness = true;
        c.bar.bar_gestures = false;
        c.mark_tip_seen("shot_drag");
        c.hotkeys.mic_mute = "Ctrl+Shift+M".into();
        c.profiles.push(Profile {
            name: "Focus".into(),
            edge: Some(Edge::Top),
            glass: Some(Glass::Solid),
            tint: Some(2.0), // clamped to 0.95
            do_not_disturb: Some(true),
            trigger: Some(ProfileTrigger::App("Code.exe".into())),
            ..Default::default()
        });
        c.repair();
        assert_eq!(c.look.night_kelvin, 2700);
        assert_eq!(c.profiles[0].tint, Some(0.95));

        assert!(c.apply_profile("Focus"));
        assert_eq!(c.active_profile.as_deref(), Some("Focus"));
        assert_eq!(c.bar.edge, Edge::Top);
        assert_eq!(c.look.glass, Glass::Solid);
        assert!(c.alerts.do_not_disturb);

        let saved = toml::to_string_pretty(&c).unwrap();
        let loaded = Config::parse(&saved);
        assert_eq!(loaded, c);
        assert!(loaded.has_seen_tip("shot_drag"));
        assert!(!loaded.has_seen_tip("media_gestures"));

        let hk = Hotkeys { mic_mute: "win+v".into(), ..Default::default() };
        let conflicts = hk.conflicts();
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].0, "clipboard");
        assert_eq!(conflicts[0].1, "mic_mute");
    }

    #[test]
    fn legacy_v121_toml_deserializes_with_all_v20_defaults_intact() {
        let legacy_v121 = r#"
[general]
language = "en"
name = "Ada"
size = "normal"
replace_taskbar = true
win_key = true
alt_tab = true
media_keys = true
clips_key = true
files_app = true
folders = true
uploads = true
tasks_app = true
clock = "h24"
week_starts_monday = true
welcomed = true
updates = true
install_updates = false
tips_enabled = true

[look]
theme = "dark"
glass = "live"
tint = 0.22
light = 0.75
accent = ""
font = ""
style = "springy"
speed = "normal"
marquee = true
album_colour = true
night_light = false
night_kelvin = 3400
link_brightness = false

[bar]
edge = "bottom"
order = ["disk", "memory", "cpu", "status", "pill", "apps", "ai"]
all_screens = true
apps_on = "everywhere"
floating_panels = false
hide = "never"
reserve_space = true
icon_size = 26.0
magnify = true
middle_click_closes = false
labels = true
disk = "free"
hidden_apps = []
tray_pins = []
bar_gestures = true

[hotkeys]
start = "Win"
switcher = "Alt+Tab"
clipboard = "Win+V"
files = "Win+E"
tasks = "Ctrl+Shift+Esc"
quick = "Win+A"
home = "Win+B"
search = "Win+S"
shortcuts = "Win+/"
mic_mute = "Win+Shift+M"
snap_left = "Win+Left"
snap_right = "Win+Right"
snap_up = "Win+Up"
snap_down = "Win+Down"
"#;
        let (c, warnings) = Config::parse_with_warnings(legacy_v121);
        assert!(warnings.is_empty(), "legacy v1.2.1 config produced warnings: {warnings:?}");

        // Existing v1.2.1 values are preserved
        assert_eq!(c.general.name, "Ada");
        assert!(!c.general.install_updates, "what is written down stays");
        assert!(Config::default().general.install_updates && Config::parse("[general]\nupdates = true").general.install_updates);
        assert_eq!(c.look.theme, Theme::Dark);
        assert!((c.look.tint - 0.22).abs() < 1e-6);

        // New Look defaults
        assert_eq!(c.look.density, Density::Balanced);
        assert!(c.look.adaptive_contrast);
        assert!(!c.look.sound_fx);
        assert!((c.look.sound_volume - 0.25).abs() < 1e-6);
        assert!(!c.look.liquid_refraction);
        assert!(!c.look.blur_bridge);
        assert!(c.look.odometer);
        assert!(c.look.adaptive_motion);
        assert!(!c.look.instant_reduced);

        // New Hotkeys defaults & 23 entries with zero conflicts
        assert_eq!(c.hotkeys.entries().len(), 23);
        assert!(c.hotkeys.conflicts().is_empty());
        assert_eq!(c.hotkeys.ocr, "Win+Shift+T");
        assert_eq!(c.hotkeys.eyedropper, "Win+Shift+C");
        assert_eq!(c.hotkeys.paste_plain, "Ctrl+Shift+V");
        assert_eq!(c.hotkeys.pin_top, "Win+Ctrl+T");
        assert_eq!(c.hotkeys.pip, "Win+Shift+P");
        assert_eq!(c.hotkeys.hud, "Win+Shift+O");
        assert_eq!(c.hotkeys.tile_toggle, "Win+Alt+T");
        assert_eq!(c.hotkeys.tile_scroll_left, "Win+Alt+Left");
        assert_eq!(c.hotkeys.tile_scroll_right, "Win+Alt+Right");

        // New General defaults
        assert!(c.general.mft_search);
        assert!(c.general.snippets);
        assert!(c.general.drag_snap_zones);
        assert!(!c.general.focus_dim);
        assert!((c.general.focus_dim_alpha - 0.28).abs() < 1e-6);
        assert!(c.general.runaway_guard);
        assert!((c.general.runaway_ram_gb - 6.0).abs() < 1e-6);
        assert!((c.general.runaway_cpu_pct - 85.0).abs() < 1e-6);
        assert!(!c.general.foreground_balance);
        assert!(c.general.live_downloads);
        assert!(c.general.extensions);

        // New Config sub-structs defaults
        assert_eq!(c.tiling, TilingCfg { mode: TileMode::Floating, master_ratio: 0.55, gap: 8.0, strip_width_pct: 0.52 });
        assert_eq!(c.hud, HudCfg { enabled: false, corner: HudCorner::TopRight, show_cpu: true, show_gpu: true, show_ram: true, show_net: true, show_clock: true });
        assert!(c.notify_rules.is_empty());
        assert!(c.workspaces.is_empty());

        // Round-trip populated v2.0 config sections
        let mut v2 = c;
        v2.look.density = Density::Compact;
        v2.look.sound_fx = true;
        v2.look.sound_volume = 0.4;
        v2.tiling = TilingCfg { mode: TileMode::ScrollStrip, master_ratio: 0.6, gap: 12.0, strip_width_pct: 0.55 };
        v2.hud = HudCfg { enabled: true, corner: HudCorner::BottomLeft, show_cpu: true, show_gpu: false, show_ram: true, show_net: false, show_clock: true };
        v2.notify_rules.push(NotifyRuleCfg { app: "Discord".into(), keyword: "urgent".into(), vip: true, mute: false });
        v2.workspaces.push(WorkspaceSessionCfg {
            name: "Coding".into(),
            profile: Some("Focus".into()),
            windows: vec![SavedWindowCfg { exe: "code.exe".into(), aumid: String::new(), monitor: 0, x: 0.0, y: 0.0, w: 0.5, h: 1.0, maximized: false }],
            files_tabs: vec![r"E:\apps\Sheen".into()],
        });
        let saved = toml::to_string_pretty(&v2).unwrap();
        let (reloaded, w2) = Config::parse_with_warnings(&saved);
        assert!(w2.is_empty(), "v2.0 round-trip warnings: {w2:?}");
        assert_eq!(reloaded, v2);
    }

    #[test]
    fn motion_styles_and_efficiency_look_flags_round_trip() {
        assert_eq!(MotionStyle::default(), MotionStyle::Springy);
        assert_eq!(MotionStyle::ALL, &[MotionStyle::Springy, MotionStyle::Calm, MotionStyle::Crisp, MotionStyle::Expressive]);

        let def = Look::default();
        assert!(!def.liquid_refraction);
        assert!(!def.blur_bridge);
        assert!(def.odometer);
        assert!(def.adaptive_motion);
        assert!(!def.instant_reduced);

        for (raw, expected) in [("springy", MotionStyle::Springy), ("calm", MotionStyle::Calm), ("crisp", MotionStyle::Crisp), ("expressive", MotionStyle::Expressive)] {
            let (cfg, warnings) = Config::parse_with_warnings(&format!("[look]\nstyle = \"{raw}\"\n"));
            assert!(warnings.is_empty(), "{raw}: {warnings:?}");
            assert_eq!(cfg.look.style, expected);
            assert!(!cfg.look.liquid_refraction);
            assert!(!cfg.look.blur_bridge);
            assert!(cfg.look.odometer);
            assert!(cfg.look.adaptive_motion);
            assert!(!cfg.look.instant_reduced);
        }

        let mut c = Config::default();
        c.look.style = MotionStyle::Expressive;
        c.look.liquid_refraction = true;
        c.look.blur_bridge = true;
        c.look.odometer = false;
        c.look.adaptive_motion = false;
        c.look.instant_reduced = true;
        let saved = toml::to_string_pretty(&c).unwrap();
        assert!(saved.contains("style = \"expressive\""));
        let (reloaded, warnings) = Config::parse_with_warnings(&saved);
        assert!(warnings.is_empty(), "round-trip warnings: {warnings:?}");
        assert_eq!(reloaded, c);
    }
}
