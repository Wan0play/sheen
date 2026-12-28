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
choice!(MotionStyle { Springy, Calm });
choice!(MotionSpeed { Normal, Relaxed, Snappy });
choice!(Clock { Auto, H24, H12 });
choice!(Units { Celsius, Fahrenheit });
choice!(Lang { Auto, En, Pl });
choice!(Size { Normal, Small, Large, Larger });
choice!(Engine { Google, DuckDuckGo, Bing, Brave });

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
        }
    }
}

impl Hotkeys {
    pub fn entries(&self) -> [(&'static str, &str); 14] {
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

    pub fn reset(&mut self) {
        *self = Self::default();
    }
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profiles: Vec<Profile>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct General {
    pub language: Lang,
    pub name: String,
    pub size: Size,
    pub replace_taskbar: bool,
    pub win_key: bool,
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
    /// Put them in place without asking, while nobody uses the computer.
    pub install_updates: bool,
    #[serde(default = "yes")]
    pub tips_enabled: bool,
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

impl Default for General {
    fn default() -> Self {
        Self {
            language: Lang::Auto,
            name: String::new(),
            size: Size::Normal,
            replace_taskbar: true,
            win_key: true,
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
        Self { engine: Engine::Google, files: true, recent: true, all_apps: true }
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
        let profiles = match t.get("profiles") {
            None => Vec::new(),
            Some(v) => match v.as_array() {
                Some(arr) => arr
                    .iter()
                    .enumerate()
                    .filter_map(|(idx, item)| match item.clone().try_into::<Profile>() {
                        Ok(p) => Some(p),
                        Err(e) => {
                            warnings.push(format!("profiles[{idx}] ignored: {e}"));
                            None
                        }
                    })
                    .collect(),
                None => {
                    warnings.push("profiles is not an array; ignored".into());
                    Vec::new()
                }
            },
        };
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
            profiles,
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
}
