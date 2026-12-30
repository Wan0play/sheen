//! The bar: the islands and the pill at rest.
use super::topic;
use crate::state::*;
use crate::ui::*;
use sheen_compose::painter::{Shared, TextOpts};
use sheen_compose::parts::Odometer;
use sheen_compose::Align;
use sheen_core::agents::Phase;
use sheen_core::color::{Color, Palette};
use sheen_core::config::{Ai, Count, Detail, DiskShows, Island};
use sheen_core::date::{countdown, minutes, span, Date};
use sheen_core::feeds::Sky;
use sheen_core::i18n::{plural, tr, weekday_short};
use sheen_core::marks::{Shown, Stage};
use sheen_core::rules::RunawayAlert;
use sheen_core::{rect, Rect};

pub const H: f32 = 40.0;
pub const PILL_H: f32 = 46.0;
pub const SLOT: f32 = 42.0;

#[inline]
fn slot_w(st: &State) -> f32 {
    (SLOT * density_scale(st)).round()
}
/// The sprite of the mark, among those of the apps.
const START: &str = "start:";
/// The picture of a screenshot in the pill.
const SHOT_H: f32 = 34.0;
const SHOT_GAP: f32 = 6.0;
pub const SHOT_ROUND: f32 = 10.0;
pub const CODE_SIZE: (f32, f32) = (400.0, 196.0);

/// Lays things out from left to right. Without a painter it only measures.
struct Flow<'u, 'a, 'p> {
    ui: Option<&'u mut Ui<'a, 'p>>,
    sh: &'u Shared,
    c: Palette,
    x: f32,
    h: f32,
}
impl<'a, 'p> Flow<'_, 'a, 'p> {
    fn add(&mut self, w: f32, f: impl FnOnce(&mut Ui<'a, 'p>, Rect)) {
        let r = rect(self.x, 0.0, w, self.h);
        if let Some(ui) = &mut self.ui {
            f(ui, r);
        }
        self.x += w;
    }
    fn gap(&mut self, w: f32) {
        self.x += w;
    }
    fn text(&mut self, s: &str, size: f32, weight: u16, col: Color) {
        self.sized(s, s, size, weight, col);
    }
    /// Text in the space `like` would take, with explicit tabular figures so islands never jitter.
    fn sized(&mut self, s: &str, like: &str, size: f32, weight: u16, col: Color) {
        let w = self.sh.measure_styled(s, size, weight, None, TextOpts::TABULAR).0.max(self.sh.measure_styled(like, size, weight, None, TextOpts::TABULAR).0).ceil() + 1.0;
        self.add(w, |ui, r| ui.p.text_styled(s, r, Ui::style(size, weight, col, Align::Left), TextOpts::TABULAR));
    }
    /// Ticking numeric readout using rolling tabular odometer digits when composited and enabled.
    fn odometer_sized(&mut self, key: &str, s: &str, like: &str, size: f32, weight: u16, col: Color) {
        let style = Ui::style(size, weight, col, Align::Left);
        let static_w = self.sh.measure_styled(s, size, weight, None, TextOpts::TABULAR).0.max(self.sh.measure_styled(like, size, weight, None, TextOpts::TABULAR).0);
        let odo_w = Odometer::measure_shared(self.sh, s, style).max(Odometer::measure_shared(self.sh, like, style));
        let w = static_w.max(odo_w).ceil() + 2.0;
        self.add(w, |ui, r| ui.odometer(key, s, r, style));
    }
    /// Single tabular numeric readout measured and painted with `TextOpts::TABULAR`.
    fn tabular(&mut self, s: &str, size: f32, weight: u16, col: Color) {
        self.sized(s, s, size, weight, col);
    }
    fn icon(&mut self, glyph: char, size: f32, col: Color) {
        self.add(size + 2.0, |ui, r| ui.p.icon(glyph, r, size, col));
    }
}

pub fn size(st: &State, sh: &Shared, ctx: Ctx, i: Island) -> (f32, f32) {
    let h = if i == Island::Pill { pill_height(st) } else { H };
    let mut f = Flow { ui: None, sh, c: st.pal, x: 0.0, h };
    island(&mut f, st, ctx, i);
    (f.x.ceil(), h)
}
pub fn pill_height(st: &State) -> f32 {
    match st.pill() {
        Pill::Toast => 62.0,
        _ => PILL_H,
    }
}
pub fn draw(ui: &mut Ui, i: Island) {
    ui.read(match i {
        Island::Pill => {
            topic::PILL
                | topic::MEDIA
                | topic::TIMER
                | topic::NOTES
                | topic::ICONS
                | topic::AGENDA
                | topic::CLOCK
                | topic::SOUND
                | topic::LISTS
                | topic::VIEW
                | topic::REMINDERS
                | topic::SHELF
                | topic::CUSTOMIZE
                | topic::POWER
                | topic::HEALTH
                | topic::LIVE_OPS
                | topic::GUARD
                | topic::EXT
        }
        Island::Status => topic::CLOCK | topic::NET | topic::SOUND | topic::POWER | topic::WEATHER | topic::PRIVACY | topic::VIEW | topic::CUSTOMIZE | topic::HEALTH | topic::EXT,
        Island::Tray => topic::TRAY | topic::ICONS | topic::VIEW | topic::CUSTOMIZE,
        Island::Apps => topic::APPS | topic::ICONS | topic::VIEW | topic::CUSTOMIZE,
        Island::Memory | Island::Cpu | Island::Gpu | Island::Disk | Island::Network => topic::STATS | topic::VIEW | topic::CUSTOMIZE,
        Island::Ai => topic::LIMITS | topic::CLOCK | topic::VIEW | topic::CUSTOMIZE,
        Island::Github => topic::GITHUB | topic::CLOCK | topic::VIEW | topic::CUSTOMIZE,
        Island::ScreenTime => topic::SCREEN | topic::ICONS | topic::VIEW | topic::CLOCK | topic::APPS | topic::CUSTOMIZE,
        Island::Wallpaper => topic::WALL | topic::ICONS | topic::VIEW | topic::CUSTOMIZE,
    });
    let (st, ctx, c, h) = (ui.st, ui.ctx, ui.c, ui.p.area().h);
    let sh = ui.p.shared();
    if let Some(whole) = whole(st, i) {
        let a = ui.p.area();
        let s = ui.spot(a, &whole.0, a.h / 2.0, whole.1);
        s.alt = Act::Open(What::Menu(if i == Island::Memory { Menu::Memory } else { Menu::Bar }));
        s.detail = detail(st, i);
        s.take = st.shot.map(|s| s.id).filter(|_| i == Island::Pill && st.pill() == Pill::Shot);
        // Without words on it, it says them when pointed at.
        s.tip = (i == Island::Ai && st.cfg.ai.detail == Detail::Rings && !s.detail.is_empty()).then(|| s.detail.clone());
    }
    island(&mut Flow { ui: Some(ui), sh, c, x: 0.0, h }, st, ctx, i);
    if st.customize && !i.fixed() {
        let a = ui.p.area();
        let rm = rect((a.right() - 24.0).max(a.x), a.cy() - 11.0, 22.0, 22.0);
        ui.p.fill(rm, 11.0, c.track);
        ui.p.icon(g::CLOSE, rm, 11.0, c.text);
        ui.spot(rm, tr("Remove"), 11.0, Act::BarRemoveIsland(i));
    }
}

/// What an island says, in words.
fn detail(st: &State, i: Island) -> String {
    let s = &st.stats;
    match i {
        Island::Memory if s.mem_total > 0 => format!("{}, {}", percent(s.mem_used as f32 / s.mem_total as f32), bytes(s.mem_used)),
        Island::Cpu => percent(s.cpu),
        Island::Gpu => s.gpu.first().map_or_else(|| tr("Not available").into(), |x| percent(x.1)),
        Island::Disk => s.disks.first().map_or(String::new(), |d| match st.cfg.bar.disk {
            DiskShows::Free => format!("{}: {} {}", d.letter, bytes(d.free), tr("free")),
            DiskShows::Activity => format!("{}: {} {}", d.letter, percent(d.busy), tr("active")),
        }),
        Island::Network => format!("{} {}, {} {}", tr("Download"), speed(s.down), tr("Upload"), speed(s.up)),
        Island::Ai => {
            let all: Vec<_> = on_bar(st).map(|(p, w)| format!("{} {}", p.name, percent(st.cfg.ai.shown(w.used / 100.0)))).collect();
            let what = if st.cfg.ai.count == Count::Left && !all.is_empty() { format!("{} ", tr("Left:")) } else { String::new() };
            what + &all.join(", ")
        }
        Island::ScreenTime => span(st.screen.total(Date::of(st.now))),
        _ => String::new(),
    }
}

/// Islands that are one big button: what they are called and what they open.
fn whole(st: &State, i: Island) -> Option<(String, Act)> {
    let w = |s: &'static str| Some((tr(s).to_string(), Act::Toggle(What::Widget(i))));
    match i {
        Island::Pill => Some(match st.pill() {
            Pill::Toast => {
                let t = st.toast.as_ref()?;
                (
                    format!("{}: {}. {}", t.note.app, t.note.title, t.note.body),
                    match &t.to {
                        To::Sender => Act::NoteOpen(t.note.id),
                        To::Thread(id) => Act::Agent(id.clone()),
                        To::Update => Act::Open(What::Update),
                        To::Address(a) => Act::Url(a.to_string()),
                    },
                )
            }
            Pill::Agents => match st.busy_agents()[..] {
                [a] => (format!("{}: {}", a.title, doing(a.phase)), Act::Agent(a.id.clone())),
                _ => ("T3 Code".into(), st.t3().map_or(Act::Toggle(What::Home), |a| Act::App(a.id.clone()))),
            },
            Pill::Shot => (tr("Screenshot").into(), Act::Open(What::Shot)),
            Pill::Code => (format!("{}: {}", tr("Copy"), st.code.as_ref()?.digits), Act::CopyCode),
            Pill::Runaway => {
                let ra = st.runaway.as_ref()?;
                (format!("{} · {}", ra.name, runaway_metrics(ra)), Act::RunawayInspect(ra.pid))
            }
            Pill::LiveOp => {
                let dl = st.live_downloads.iter().find(|d| !d.finished).or_else(|| st.live_downloads.first())?;
                let act = if dl.finished && !dl.path.is_empty() { Act::Reveal(dl.path.clone()) } else { Act::Toggle(What::Home) };
                (dl.name.clone(), act)
            }
            Pill::Media => (st.track.as_ref().map(|t| format!("{} – {}", t.title, t.artist))?, Act::Toggle(What::Home)),
            _ => (tr("Home").to_string(), Act::Toggle(What::Home)),
        }),
        Island::Memory => w("Memory"),
        Island::Cpu => w("Processor"),
        Island::Gpu => w("Graphics processor"),
        Island::Disk => w("Disks"),
        Island::Network => w("Network"),
        Island::Ai => w("AI limits"),
        Island::Github => w("GitHub"),
        Island::ScreenTime => w("Screen time"),
        Island::Wallpaper => w("Wallpaper"),
        Island::Status | Island::Apps | Island::Tray => None,
    }
}

/// The AI accounts on the bar, each with the limit that stands for it.
fn on_bar(st: &State) -> impl Iterator<Item = (&sheen_core::usage::Plan, sheen_core::usage::Window)> {
    let seats = sheen_core::usage::seats(&st.cfg.ai, &st.accounts);
    st.accounts.iter().zip(seats).filter(|x| x.1 == sheen_core::config::Seat::Bar).filter_map(|(p, _)| Some((p, p.main(st.cfg.ai.number, utc(st))?)))
}

pub fn percent(v: f32) -> String {
    format!("{}%", (v.clamp(0.0, 1.0) * 100.0).round() as u32)
}
pub fn load_color(c: &Palette, v: f32) -> Color {
    if v > 0.92 {
        c.bad
    } else if v > 0.8 {
        c.warn
    } else {
        c.accent
    }
}
/// The empty part next to it. That is all there is to see of a limit with nothing left, so it has to say so.
pub fn load_track(c: &Palette, v: f32) -> Color {
    if v > 0.8 {
        load_color(c, v).alpha(0.3)
    } else {
        c.track
    }
}
/// How far a limit is used, in words.
pub fn limit(ai: &Ai, used: f32) -> String {
    let p = percent(ai.shown(used / 100.0));
    match ai.count {
        Count::Left => tr("{} left").replace("{}", &p),
        Count::Used => p,
    }
}
pub fn speed(v: f64) -> String {
    format!("{}/s", bytes(v as u64))
}

fn gauge(f: &mut Flow, v: f32, glyph: char) {
    let c = f.c;
    f.add(24.0, |ui, r| {
        ui.p.ring(r.cx(), r.cy(), 11.0, 2.4, v, load_color(&c, v), c.track);
        ui.p.icon(glyph, r, 10.0, c.dim);
    });
}

pub fn sky_glyph(s: Sky, day: bool) -> &'static str {
    match s {
        Sky::Clear if day => "☀️",
        Sky::Clear => "🌙",
        Sky::Partly if day => "⛅",
        Sky::Partly | Sky::Cloudy => "☁️",
        Sky::Fog => "🌫️",
        Sky::Rain => "🌧️",
        Sky::Snow => "🌨️",
        Sky::Storm => "⛈️",
    }
}
pub fn degrees(st: &State, t: f32) -> String {
    let t = if st.cfg.weather.units == sheen_core::config::Units::Fahrenheit { t * 1.8 + 32.0 } else { t };
    format!("{}°", t.round() as i32)
}
pub fn net_glyph(st: &State) -> char {
    let n = &st.net;
    if n.name.is_empty() {
        g::OFFLINE
    } else if n.wireless {
        g::WIFI[n.bars.min(4) as usize]
    } else {
        g::ETHERNET
    }
}
pub fn volume_glyph(st: &State) -> char {
    let s = &st.sound;
    match (s.volume * 100.0) as u32 {
        _ if s.muted => g::MUTE,
        0 => g::VOLUME[0],
        1..=33 => g::VOLUME[1],
        34..=66 => g::VOLUME[2],
        _ => g::VOLUME[3],
    }
}
pub fn battery_glyph(b: &sheen_platform::power::Battery) -> char {
    let i = (b.percent as usize + 5) / 10;
    if b.plugged {
        g::CHARGING[i.min(10)]
    } else {
        g::BATTERY[i.min(10)]
    }
}

fn pinned_tray(st: &State) -> impl Iterator<Item = usize> + '_ {
    st.cfg.bar.tray_pins.iter().filter_map(|key| st.tray.iter().position(|t| t.available() && t.pin_key == *key))
}

fn tray(f: &mut Flow, st: &State, ctx: Ctx) {
    let pins: Vec<_> = pinned_tray(st).collect();
    if pins.is_empty() {
        return;
    }
    let slots = ((ctx.w * 0.18 / 32.0) as usize).max(2);
    let visible = if pins.len() > slots { slots - 1 } else { pins.len() };
    f.gap(5.0);
    for &i in &pins[..visible] {
        f.add(32.0, |ui, r| super::quick::tray_icon(ui, i, r.center(32.0, 32.0)));
    }
    if visible < pins.len() {
        f.add(36.0, |ui, r| {
            let q = r.center(36.0, 32.0);
            ui.center(&format!("+{}", pins.len() - visible), q, 12.0, 600, ui.c.dim);
            ui.spot(q, tr("In the background"), 11.0, Act::Open(What::Quick(Quick::Main)));
        });
    }
    f.gap(5.0);
}

fn island(f: &mut Flow, st: &State, ctx: Ctx, i: Island) {
    let c = f.c;
    let day = Date::of(st.now);
    if st.customize && i != Island::Pill {
        f.gap(6.0);
        f.icon(g::MORE, 12.0, c.faint);
    }
    match i {
        Island::Pill => return pill(f, st),
        Island::Apps => {
            apps(f, st, ctx);
            if st.customize && !i.fixed() {
                f.gap(22.0);
            }
            return;
        }
        Island::Tray => {
            tray(f, st, ctx);
            if st.customize {
                f.gap(22.0);
            }
            return;
        }
        Island::Status => {
            f.gap(6.0);
            let chunk = |f: &mut Flow, label: &str, detail: String, act: Act, draw: &mut dyn FnMut(&mut Flow)| {
                let from = f.x;
                // The clickable area goes under what is drawn, so reserve it first.
                f.gap(9.0);
                draw(f);
                f.gap(9.0);
                let r = rect(from, 4.0, f.x - from, f.h - 8.0);
                if let Some(ui) = &mut f.ui {
                    let s = ui.spot(r, label, 16.0, act);
                    s.alt = Act::Open(What::Menu(Menu::Bar));
                    s.detail = detail;
                }
            };
            for ext_w in st.ext_widgets.iter().filter(|w| !w.label.is_empty()).take(3) {
                let label = ext_w.label.clone();
                let detail = ext_w.detail.clone();
                chunk(f, &label, detail.clone(), Act::ExtReload, &mut |f| {
                    f.icon(g::CODE, 12.5, c.accent);
                    f.gap(5.0);
                    let w = f.sh.measure_styled(&label, 12.5, 600, None, TextOpts::TABULAR).0.min(140.0).ceil() + 1.0;
                    f.add(w, |ui, r| ui.p.text_styled(&label, r, Ui::style(12.5, 600, c.text, Align::Left), TextOpts::TABULAR));
                });
                if !detail.is_empty() {
                    if let Some(ui) = &mut f.ui {
                        if let Some(s) = ui.out.spots.last_mut() {
                            s.tip = Some(detail);
                        }
                    }
                }
            }
            if let Some(w) = &st.weather {
                chunk(f, tr("Weather"), degrees(st, w.temp), Act::Toggle(What::Weather), &mut |f| {
                    f.text(sky_glyph(w.sky, w.day), 14.0, 400, c.text);
                    f.gap(5.0);
                    f.tabular(&degrees(st, w.temp), 13.0, 600, c.text);
                });
            }
            let now = format!("{}, {}", if st.net.name.is_empty() { tr("Not connected") } else { &st.net.name }, percent(st.sound.volume));
            chunk(f, tr("Quick settings"), now, Act::Toggle(What::Quick(Quick::Main)), &mut |f| {
                if st.sound.mic_muted {
                    f.add(20.0, |ui, r| {
                        let b = r.center(18.0, 18.0);
                        ui.p.fill(b, 9.0, c.bad.alpha(0.22));
                        ui.p.icon(g::MIC, b, 11.5, c.bad);
                        ui.p.fill(rect(b.x + 3.0, b.cy() - 0.8, b.w - 6.0, 1.6), 0.8, c.bad);
                        if let Some(s) = ui.out.spots.last_mut() {
                            s.tip = Some(tr("Mic muted").into());
                        }
                    });
                    f.gap(7.0);
                } else if !st.in_use.microphone.is_empty() {
                    f.icon(g::MIC, 13.0, c.warn);
                    f.gap(7.0);
                }
                if !st.in_use.camera.is_empty() {
                    f.icon(g::CAMERA, 13.0, c.good);
                    f.gap(7.0);
                }
                if let Some(ka) = &st.keep_awake {
                    let txt = match ka.until {
                        Some(u) => {
                            let mins = u.saturating_duration_since(std::time::Instant::now()).as_secs().div_ceil(60).max(1);
                            format!("{mins}m")
                        }
                        None => "∞".into(),
                    };
                    f.icon(g::SUN, 13.0, c.warn);
                    f.gap(3.0);
                    f.tabular(&txt, 11.5, 600, c.warn);
                    f.gap(7.0);
                }
                f.icon(net_glyph(st), 15.0, if st.net.online { c.text } else { c.dim });
                f.gap(8.0);
                f.icon(volume_glyph(st), 15.0, if st.sound.muted { c.dim } else { c.text });
                if let Some(b) = &st.battery {
                    f.gap(8.0);
                    f.icon(battery_glyph(b), 17.0, if b.percent <= 10 && !b.plugged { c.bad } else { c.text });
                    f.gap(3.0);
                    f.odometer_sized("bar:battery", &format!("{}%", b.percent), "88%", 12.5, 400, c.dim);
                }
            });
            let now = sheen_core::i18n::long_date(day) + ", " + &st.clock(minutes(st.now));
            chunk(f, tr("Home"), now, Act::Toggle(What::Home), &mut |f| {
                f.text(&format!("{} {}", weekday_short(day.weekday()), day.d), 13.0, 400, c.dim);
                f.gap(7.0);
                f.odometer_sized("bar:clock", &st.clock(minutes(st.now)), &st.clock(20 * 60), 13.5, 600, c.text);
            });
            f.gap(6.0);
            return;
        }
        _ => {}
    }
    let d = density_scale(st);
    f.gap((10.0 * d).round());
    match i {
        Island::Memory => {
            let s = &st.stats;
            let v = if s.mem_total > 0 { s.mem_used as f32 / s.mem_total as f32 } else { 0.0 };
            gauge(f, v, g::MEMORY);
            f.gap(8.0);
            f.odometer_sized("bar:mem_pct", &percent(v), "88%", 13.0, 600, c.text);
            f.gap(6.0);
            f.odometer_sized("bar:mem_used", &bytes(s.mem_used), &bytes(s.mem_total), 12.5, 400, c.dim);
        }
        Island::Cpu | Island::Gpu => {
            let gpu = i == Island::Gpu;
            let load = if gpu { st.stats.gpu.first().map(|x| x.1) } else { Some(st.stats.cpu) };
            let v = load.unwrap_or_default();
            f.icon(if gpu { g::SCREEN } else { g::CPU }, 15.0, c.dim);
            f.gap(7.0);
            f.odometer_sized(if gpu { "bar:gpu_pct" } else { "bar:cpu_pct" }, &load.map_or_else(|| "—".into(), percent), "88%", 13.0, 600, c.text);
            f.gap(8.0);
            f.add(52.0, |ui, r| {
                if load.is_none() {
                    return;
                }
                let mut h: Vec<f32> = (if gpu { &st.gpu } else { &st.cpu }).iter().copied().collect();
                while h.len() < 30 {
                    h.insert(0, 0.0);
                }
                ui.p.chart(rect(r.x, 11.0, r.w, r.h - 22.0), &h[h.len() - 30..], 1.6, load_color(&c, v), true);
            });
        }
        Island::Disk => {
            let d = st.stats.disks.first().cloned().unwrap_or_default();
            match st.cfg.bar.disk {
                DiskShows::Free => {
                    let v = if d.total > 0 { 1.0 - d.free as f32 / d.total as f32 } else { 0.0 };
                    gauge(f, v, g::DISK);
                    f.gap(8.0);
                    let free_str = bytes(d.free);
                    f.odometer_sized("bar:disk_free", &free_str, &free_str, 13.0, 600, c.text);
                    f.gap(5.0);
                    f.text(tr("free"), 12.5, 400, c.dim);
                }
                DiskShows::Activity => {
                    gauge(f, d.busy, g::DISK);
                    f.gap(8.0);
                    f.odometer_sized("bar:disk_busy", &percent(d.busy), "88%", 13.0, 600, c.text);
                }
            }
        }
        Island::Network => {
            for (key, glyph, v) in [("bar:net_down", '↓', st.stats.down), ("bar:net_up", '↑', st.stats.up)] {
                f.text(&glyph.to_string(), 13.0, 600, c.accent);
                f.gap(4.0);
                f.odometer_sized(key, &speed(v), "88.8 MB/s", 12.5, 400, c.text);
                f.gap(if glyph == '↓' { 8.0 } else { 0.0 });
            }
        }
        Island::Ai => {
            let mut any = false;
            let cfg = &st.cfg.ai;
            if cfg.detail == Detail::Rings && on_bar(st).next().is_some() {
                // One small thing, quiet until a limit is nearly used up. The rest is a click away.
                f.x = (f.h - 24.0) / 2.0;
                f.add(24.0, |ui, r| {
                    for (i, (_, w)) in on_bar(st).take(3).enumerate() {
                        let v = w.used / 100.0;
                        ui.p.ring(r.cx(), r.cy(), 10.6 - 3.7 * i as f32, 2.3, cfg.shown(v), if v > 0.8 { load_color(&c, v) } else { c.dim }, load_track(&c, v));
                    }
                });
                f.x += (f.h - 24.0) / 2.0;
                return;
            }
            for (p, w) in on_bar(st) {
                let v = w.used / 100.0;
                let shown = cfg.shown(v);
                f.gap(if any { 12.0 } else { 0.0 });
                any = true;
                f.add(20.0, |ui, r| ui.p.ring(r.cx(), r.cy(), 8.5, 3.0, shown, load_color(&c, v), load_track(&c, v)));
                f.gap(7.0);
                if cfg.detail == Detail::Names {
                    f.text(&p.name, 12.5, 400, c.dim);
                    f.gap(5.0);
                }
                f.sized(&percent(shown), "88%", 13.0, 600, c.text);
            }
            if !any {
                f.icon(g::BOLT, 14.0, c.dim);
                f.gap(7.0);
                f.text(tr("AI limits"), 12.5, 400, c.dim);
            }
        }
        Island::Github => {
            let today = st.github.iter().find(|d| d.0 == day).map_or(0, |d| d.2);
            f.icon(g::CODE, 14.0, c.dim);
            f.gap(8.0);
            f.tabular(&today.to_string(), 13.0, 600, c.text);
            f.gap(5.0);
            f.text(tr("today"), 12.5, 400, c.dim);
            f.gap(9.0);
            for i in (0..7).rev() {
                let level = st.github.iter().find(|d| d.0 == day.add(-i)).map_or(0, |d| d.1);
                f.add(10.0, |ui, r| ui.p.fill(r.center(10.0, 10.0), 3.0, level_color(&c, level)));
                f.gap(if i > 0 { 3.0 } else { 0.0 });
            }
        }
        Island::ScreenTime => {
            for (id, _) in st.screen.top(day, 3) {
                f.add(20.0, |ui, r| ui.picture(&IconRef::App(id), r.center(20.0, 20.0)));
                f.gap(3.0);
            }
            f.gap(5.0);
            f.tabular(&span(st.screen.total(day)), 13.0, 600, c.text);
        }
        Island::Wallpaper => {
            f.x = 5.0;
            f.add(74.0, |ui, r| {
                let r = r.inset(0.0, 5.0);
                match &st.wallpaper {
                    Some(b) => ui.p.image(b, r, r.h / 2.0, 1.0),
                    None => ui.p.fill(r, r.h / 2.0, c.track),
                }
            });
            f.gap(if st.customize { 26.0 } else { 5.0 });
            return;
        }
        _ => {}
    }
    let d = density_scale(st);
    f.gap(if st.customize && !i.fixed() { 26.0 } else { (14.0 * d).round() });
}

/// Seconds since 1970 in UTC; the state keeps local time.
pub fn utc(_: &State) -> i64 {
    sheen_platform::util::now()
}
pub fn level_color(c: &Palette, level: u8) -> Color {
    match level {
        0 => c.track,
        n => c.accent.alpha([0.35, 0.55, 0.78, 1.0][(n as usize - 1).min(3)]),
    }
}

const PROGRESS_W: f32 = 24.0;
const PROGRESS_H: f32 = 3.6;
/// What the badge and the progress of an app look like, in words, to come after its name.
fn says<B>(m: &Shown<B>) -> String {
    let label = if m.label.is_empty() { String::new() } else { format!(", {}", m.label) };
    let progress = match m.progress {
        Some((Stage::Busy, _)) => format!(", {}", tr("At work")),
        Some((Stage::Going, v)) => format!(", {}%", (v * 100.0).round()),
        Some((Stage::Paused, _)) => format!(", {}", tr("Paused")),
        Some((Stage::Failed, _)) => format!(", {}", tr("Stopped by an error")),
        None => String::new(),
    };
    label + &progress
}

fn apps(f: &mut Flow, st: &State, ctx: Ctx) {
    let c = f.c;
    let icon = st.cfg.bar.icon_size;
    let slot = slot_w(st);
    f.gap(5.0);
    f.add(slot, |ui, r| {
        let a = r.center((slot - 6.0).max(32.0), 32.0);
        ui.out.sprites.push(Sprite { key: START.into(), r: a.center(icon, icon), draw: Drawn::Mark, magnify: true });
        let s = ui.spot(a, tr("Start"), 11.0, Act::Toggle(What::Start));
        s.alt = Act::Open(What::Menu(Menu::Power));
        s.pic = Some(START.into());
    });
    let tasks = st.tasks_on(ctx.monitor);
    let n = tasks.len().min(ctx.apps);
    for t in &tasks[..n] {
        f.add(slot, |ui, r| {
            let name = st.app_name(&t.id);
            let on = t.windows.contains(&st.active);
            let alert = st.alert(t);
            let open = if t.windows.is_empty() { String::new() } else { format!(", {}", plural(t.windows.len() as u64, "window", "windows", ["okno", "okna", "okien"])) };
            let mark = st.marks.shown(&t.windows);
            let says = says(&mark);
            let s = ui.spot(r.center((slot - 4.0).max(34.0), 34.0), &format!("{name}{open}{says}"), 11.0, Act::App(t.id.clone()));
            s.alt = Act::Open(What::Menu(Menu::App(t.id.clone())));
            s.tip = Some(format!("{name}{says}"));
            s.drag = Some(t.id.clone());
            s.pic = s.drag.clone();
            let icon = rect(r.cx() - icon / 2.0, r.cy() - icon / 2.0 - 1.0, icon, icon);
            let key = st.cfg.bar.icons.get(&t.id).unwrap_or(&t.id);
            let draw = match ui.st.icon(key) {
                Some(b) => Drawn::Icon(b, 1.0),
                None => Drawn::Letter(name),
            };
            let draw = match mark.badge {
                Some(b) => Drawn::Badged(draw.into(), b),
                None => draw,
            };
            ui.out.sprites.push(Sprite { key: t.id.clone(), r: icon, draw, magnify: true });
            if let Some((stage, done)) = mark.progress {
                let col = match stage {
                    Stage::Failed => c.bad,
                    Stage::Paused => c.warn,
                    Stage::Going | Stage::Busy => c.accent,
                };
                // Nobody knows how long it takes: the whole length, and faint. Something that keeps moving would never let the screen rest.
                let (done, col) = if stage == Stage::Busy { (1.0, col.alpha(0.55)) } else { (done, col) };
                let all = rect(r.cx() - PROGRESS_W / 2.0, r.bottom() - 6.0, PROGRESS_W, PROGRESS_H);
                // The dot grows into it.
                ui.out.sprites.push(Sprite { key: format!("dot:{}", t.id), r: rect(all.x, all.y, (all.w * done).max(PROGRESS_H), all.h), draw: Drawn::Dot(col), magnify: false });
                ui.out.sprites.push(Sprite { key: format!("way:{}", t.id), r: all, draw: Drawn::Dot(c.track), magnify: false });
            } else if !t.windows.is_empty() {
                let (w, h) = if on {
                    (18.0, 3.6)
                } else if t.windows.len() > 1 {
                    (9.0, 3.4)
                } else {
                    (4.0, 4.0)
                };
                let col = if alert {
                    c.warn
                } else if on {
                    c.accent
                } else {
                    c.faint
                };
                ui.out.sprites.push(Sprite { key: format!("dot:{}", t.id), r: rect(r.cx() - w / 2.0, r.bottom() - 6.0, w, h), draw: Drawn::Dot(col), magnify: false });
            }
        });
    }
    if n < tasks.len() {
        f.add(slot, |ui, r| {
            let alert = tasks[n..].iter().any(|t| st.alert(t));
            ui.p.icon(g::MORE, r, 16.0, if alert { c.warn } else { c.dim });
            ui.spot(r.center((slot - 6.0).max(32.0), 32.0), tr("More apps"), 11.0, Act::Toggle(What::Widget(Island::Apps)));
        });
    }
    f.gap(5.0);
}

/// What an agent is up to.
pub fn doing(p: Phase) -> &'static str {
    match p {
        Phase::Question => tr("Waiting for your answer"),
        Phase::Approval => tr("Waiting for your permission"),
        Phase::Failed => tr("Stopped by an error"),
        Phase::Done => tr("Finished"),
        Phase::Working | Phase::Idle => tr("At work"),
    }
}
pub fn greeting(st: &State) -> String {
    let hello = match minutes(st.now) / 60 {
        5..=11 => tr("Good morning"),
        12..=17 => tr("Good afternoon"),
        18..=22 => tr("Good evening"),
        _ => tr("Good night"),
    };
    let name = if st.cfg.general.name.is_empty() { st.user.split(' ').next().unwrap_or("") } else { &st.cfg.general.name };
    if name.is_empty() {
        hello.into()
    } else {
        format!("{hello}, {name}")
    }
}
/// The colour of the album cover, if that is wanted and there is one.
pub fn music_color(st: &State) -> Color {
    st.cover.as_ref().and_then(|c| c.2).filter(|_| st.cfg.look.album_colour).unwrap_or(st.pal.accent)
}

/// Where the picture of a screenshot sits in the pill.
pub fn shot_place(st: &State) -> Option<Rect> {
    let item = st.stash.get(st.shot?.id)?;
    let w = item.picture.map_or(SHOT_H, |p| (SHOT_H * p.w as f32 / p.h.max(1) as f32).clamp(SHOT_H, 64.0).round());
    Some(rect(SHOT_GAP, (PILL_H - SHOT_H) / 2.0, w, SHOT_H))
}

fn pill(f: &mut Flow, st: &State) {
    let c = f.c;
    if let Some(pr) = &st.pending_revert {
        let secs = pr.until.saturating_duration_since(std::time::Instant::now()).as_secs().max(1);
        f.gap(14.0);
        f.icon(g::INFO, 14.0, c.warn);
        f.gap(8.0);
        f.tabular(&format!("{} ({secs}s)", tr("Keep these changes?")), 12.5, 600, c.text);
        f.gap(10.0);
        let kw = (f.sh.measure(tr("Keep"), 12.0, 600, None).0 + 20.0).max(56.0);
        f.add(kw, |ui, r| {
            ui.button(r.center(kw, 28.0), None, tr("Keep"), Kind::Primary, Act::ConfirmChange);
        });
        f.gap(6.0);
        let rw = (f.sh.measure(tr("Revert"), 12.0, 600, None).0 + 20.0).max(60.0);
        f.add(rw, |ui, r| {
            ui.button(r.center(rw, 28.0), None, tr("Revert"), Kind::Normal, Act::RevertChange);
        });
        f.gap(12.0);
        return;
    }
    if let Some(rem) = st.fired_reminders.first().filter(|_| st.pill() != Pill::Volume) {
        f.gap(14.0);
        f.icon(g::BELL, 15.0, c.accent);
        f.gap(8.0);
        let tw = f.sh.measure(&rem.title, 13.0, 600, None).0.clamp(40.0, 180.0).ceil() + 2.0;
        f.add(tw, |ui, r| ui.text(&rem.title, r, 13.0, 600, c.text));
        f.gap(8.0);
        let s5 = tr("Snooze +5m");
        let w5 = (f.sh.measure(s5, 11.5, 600, None).0 + 16.0).max(68.0);
        f.add(w5, |ui, r| {
            ui.button(r.center(w5, 26.0), None, s5, Kind::Normal, Act::SnoozeReminder(rem.id, 5));
        });
        f.gap(4.0);
        let s10 = tr("Snooze +10m");
        let w10 = (f.sh.measure(s10, 11.5, 600, None).0 + 16.0).max(74.0);
        f.add(w10, |ui, r| {
            ui.button(r.center(w10, 26.0), None, s10, Kind::Normal, Act::SnoozeReminder(rem.id, 10));
        });
        f.gap(4.0);
        f.add(28.0, |ui, r| {
            ui.icon_button(r.center(26.0, 26.0), g::CLOSE, tr("Dismiss"), Act::DismissReminder(rem.id));
        });
        f.gap(10.0);
        return;
    }
    match st.pill() {
        Pill::Idle => {
            if let Some((tip_id, tip_text)) = st.active_tip.as_ref().filter(|(id, _)| matches!(id.as_str(), "shot_drag" | "media_gestures" | "customize_bar")) {
                pill_tip(f, tip_id, tip_text);
            } else {
                f.gap(18.0);
                f.add(8.0, |ui, r| ui.p.circle(r.cx(), r.cy(), 3.5, c.accent));
                f.gap(9.0);
                f.text(&greeting(st), 13.5, 600, c.text);
                f.gap(if st.shelf.is_empty() { 20.0 } else { 10.0 });
            }
        }
        Pill::Agents => {
            let list = st.busy_agents();
            let Some(a) = list.first() else { return };
            let waits = list.iter().any(|a| a.phase.waits());
            f.gap(11.0);
            f.add(26.0, |ui, r| match st.t3() {
                Some(a) => ui.picture(&IconRef::App(a.id.clone()), r.center(26.0, 26.0)),
                None => ui.p.icon(g::CODE, r, 16.0, c.dim),
            });
            f.gap(10.0);
            let n = list.len() as u64;
            let title = match n {
                1 => a.title.clone(),
                _ if waits => plural(n, "agent waits for you", "agents wait for you", ["agent czeka na Ciebie", "agenci czekają na Ciebie", "agentów czeka na Ciebie"]),
                _ => plural(n, "agent at work", "agents at work", ["agent pracuje", "agenci pracują", "agentów pracuje"]),
            };
            let w = f.sh.measure(&title, 13.0, 600, None).0.ceil() + 2.0;
            f.add(w.clamp(60.0, 230.0), |ui, r| {
                if n > 1 {
                    return ui.text(&title, r, 13.0, 600, if waits { c.warn } else { c.text });
                }
                ui.text(&title, rect(r.x, 6.0, r.w, 18.0), 13.0, 600, c.text);
                ui.text(doing(a.phase), rect(r.x, 23.0, r.w, 16.0), 11.5, 400, if waits { c.warn } else { c.dim });
            });
            f.gap(18.0);
        }
        Pill::Media => {
            let Some(t) = &st.track else { return };
            f.gap(8.0);
            f.add(30.0, |ui, r| {
                let r = r.center(30.0, 30.0);
                match &st.cover {
                    Some(k) => ui.p.image(&k.1, r, 9.0, 1.0),
                    None => ui.picture(&IconRef::App(t.app.clone()), r),
                }
            });
            f.gap(10.0);
            let w = f.sh.measure(&t.title, 13.0, 600, None).0.max(f.sh.measure(&t.artist, 11.5, 400, None).0).ceil() + 2.0;
            let shown = w.clamp(60.0, 210.0);
            f.add(shown, |ui, r| {
                let full = ui.p.measure(&t.title, 13.0, 600);
                let (title, artist) = if t.artist.is_empty() { (r, None) } else { (rect(r.x, 6.0, r.w, 18.0), Some(rect(r.x, 23.0, r.w, 16.0))) };
                let style = Ui::style(13.0, 600, c.text, Align::Left);
                if full > r.w && st.cfg.look.marquee && st.look.animations {
                    ui.out.marquee = Some((title, t.title.clone(), style));
                } else {
                    ui.p.text(&t.title, title, style);
                }
                if let Some(a) = artist {
                    ui.text(&t.artist, a, 11.5, 400, c.dim);
                }
            });
            if st.pill_hover {
                use sheen_platform::media::Cmd;
                f.gap(8.0);
                if t.can_prev {
                    f.add(24.0, |ui, r| {
                        ui.icon_button(r.center(24.0, 24.0), g::PREV, tr("Previous"), Act::Media(Cmd::Prev));
                    });
                }
                f.add(26.0, |ui, r| {
                    let (gl, lbl) = if t.playing { (g::PAUSE, tr("Pause")) } else { (g::PLAY, tr("Play")) };
                    ui.icon_button(r.center(26.0, 26.0), gl, lbl, Act::Media(Cmd::Toggle));
                });
                if t.can_next {
                    f.add(24.0, |ui, r| {
                        ui.icon_button(r.center(24.0, 24.0), g::NEXT, tr("Next"), Act::Media(Cmd::Next));
                    });
                }
            }
            f.gap(12.0);
            f.add(26.0, |ui, r| ui.out.wave = Some((r.center(26.0, 20.0), music_color(st))));
            f.gap(14.0);
            if let Some((tip_id, tip_text)) = st.active_tip.as_ref().filter(|(id, _)| id == "media_gestures") {
                pill_tip(f, tip_id, tip_text);
            }
        }
        Pill::Timer => {
            let Some(t) = &st.timer else { return };
            let left = t.left().as_secs_f32();
            f.gap(10.0);
            f.add(28.0, |ui, r| {
                ui.p.ring(r.cx(), r.cy(), 12.0, 3.0, left / t.total.max(1) as f32, c.accent, c.track);
                ui.p.icon(if t.focus { g::FOCUS } else { g::TIMER }, r, 11.0, c.dim);
            });
            f.gap(10.0);
            f.odometer_sized("pill:timer", &countdown(left.ceil() as i64), &countdown(t.total), 15.0, 600, c.text);
            f.gap(8.0);
            f.text(
                if t.paused.is_some() {
                    tr("Paused")
                } else if t.focus {
                    tr("Focus")
                } else {
                    tr("Timer")
                },
                12.5,
                400,
                c.dim,
            );
            f.gap(10.0);
            f.add(30.0, |ui, r| {
                let r = r.center(30.0, 30.0);
                let (gl, l) = if t.paused.is_some() { (g::PLAY, tr("Resume")) } else { (g::PAUSE, tr("Pause")) };
                ui.icon_button(r, gl, l, Act::TimerPause);
            });
            f.gap(8.0);
        }
        Pill::Toast => {
            let Some(Toast { note: n, .. }) = &st.toast else { return };
            f.gap(16.0);
            f.add(32.0, |ui, r| match sheen_core::color::Color::parse(&n.body) {
                _ if !n.aumid.is_empty() || n.face.is_some() => ui.sender(n, r.center(34.0, 34.0)),
                Some(picked) => ui.p.fill(r.center(30.0, 30.0), 9.0, picked),
                None if n.app == sheen_core::APP => super::welcome::mark(ui, r.center(26.0, 26.0)),
                None => ui.p.icon(g::BELL, r, 20.0, c.dim),
            });
            f.gap(13.0);
            let body = n.body.replace('\n', " · ");
            let title = if n.title.is_empty() { &n.app } else { &n.title };
            let sub = if body.is_empty() { &n.app } else { &body };
            let w = f.sh.measure(title, 13.5, 600, None).0.max(f.sh.measure(sub, 12.5, 400, None).0).clamp(150.0, 330.0).ceil() + 2.0;
            f.add(w, |ui, r| {
                ui.text(title, rect(r.x, 11.0, r.w, 20.0), 13.5, 600, c.text);
                ui.text(sub, rect(r.x, 31.0, r.w, 18.0), 12.5, 400, c.dim);
            });
            f.gap(8.0);
            f.add(30.0, |ui, r| {
                ui.icon_button(r.center(28.0, 28.0), g::CLOSE, tr("Dismiss"), Act::NoteDismiss(n.id));
            });
            f.gap(12.0);
        }
        Pill::Shot => {
            let Some(shot) = st.shot else { return };
            let item = st.stash.get(shot.id);
            let place = shot_place(st).unwrap_or_else(|| rect(SHOT_GAP, (PILL_H - SHOT_H) / 2.0, SHOT_H, SHOT_H));
            f.gap(SHOT_GAP);
            f.add(place.w, |ui, r| {
                let r = r.center(place.w, place.h);
                match item.and_then(|i| i.face()).and_then(|p| st.icon(&format!("{}{p}", crate::icons::BIG))) {
                    Some(b) if !shot.away => {
                        ui.p.image(&b, r, SHOT_ROUND, 1.0);
                        ui.p.stroke(r, SHOT_ROUND, 1.0, c.line);
                    }
                    // Its place, until it is there.
                    _ => ui.p.fill(r, SHOT_ROUND, c.track),
                }
            });
            f.gap(11.0);
            let (title, sub) = (tr("Screenshot"), tr("Drag it anywhere"));
            let w = f.sh.measure(title, 13.0, 600, None).0.max(f.sh.measure(sub, 11.5, 400, None).0).ceil() + 2.0;
            f.add(w, |ui, r| {
                ui.text(title, rect(r.x, 6.0, r.w, 18.0), 13.0, 600, c.text);
                ui.text(sub, rect(r.x, 23.0, r.w, 16.0), 11.5, 400, c.dim);
            });
            if let Some((tip_id, tip_text)) = st.active_tip.as_ref().filter(|(id, _)| id == "shot_drag") {
                f.gap(8.0);
                pill_tip(f, tip_id, tip_text);
            } else {
                f.gap(20.0);
            }
        }
        Pill::Code => {
            let Some(k) = &st.code else { return };
            f.gap(18.0);
            f.icon(g::KEY, 14.0, c.dim);
            f.gap(9.0);
            f.text(&spaced(&k.digits), 16.0, 600, c.text);
            f.gap(10.0);
            f.icon(if k.copied { g::CHECK } else { g::COPY }, 14.0, if k.copied { c.good } else { c.dim });
            f.gap(18.0);
        }
        Pill::Volume => {
            let v = if st.sound.muted { 0.0 } else { st.sound.volume };
            f.gap(16.0);
            f.icon(volume_glyph(st), 16.0, c.text);
            f.gap(12.0);
            f.add(130.0, |ui, r| {
                let b = rect(r.x, r.cy() - 3.0, r.w, 6.0);
                ui.p.fill(b, 3.0, c.track);
                ui.p.fill(rect(b.x, b.y, (b.w * v).max(if v > 0.0 { 6.0 } else { 0.0 }), b.h), 3.0, c.accent);
            });
            f.gap(12.0);
            f.odometer_sized("pill:volume", &percent(v), "100%", 13.0, 600, c.text);
            f.gap(16.0);
        }
        Pill::LiveOp => {
            let Some(dl) = st.live_downloads.iter().find(|d| !d.finished).or_else(|| st.live_downloads.first()) else { return };
            let dismiss_key = if dl.path.is_empty() { dl.name.clone() } else { dl.path.clone() };
            f.gap(12.0);
            if dl.finished {
                f.icon(g::CHECK, 15.0, c.good);
                f.gap(8.0);
                let name_w = f.sh.measure(&dl.name, 13.0, 600, None).0.clamp(60.0, 170.0).ceil() + 2.0;
                let sub = format!("{} · {}", tr("Finished"), bytes(dl.bytes));
                let sub_w = f.sh.measure_styled(&sub, 11.0, 400, None, TextOpts::TABULAR).0.ceil() + 2.0;
                let col_w = name_w.max(sub_w).clamp(80.0, 190.0);
                f.add(col_w, |ui, r| {
                    ui.text(&dl.name, rect(r.x, 6.0, r.w, 18.0), 13.0, 600, c.text);
                    ui.p.text_styled(&sub, rect(r.x, 23.0, r.w, 16.0), Ui::style(11.0, 400, c.good, Align::Left), TextOpts::TABULAR);
                });
                if !dl.path.is_empty() {
                    f.gap(6.0);
                    let path = dl.path.clone();
                    f.add(28.0, |ui, r| {
                        ui.icon_button(r.center(26.0, 26.0), g::FOLDER, tr("Show in folder"), Act::Reveal(path)).tip = Some(tr("Show in folder").into());
                    });
                }
                f.gap(2.0);
                f.add(26.0, |ui, r| {
                    ui.icon_button(r.center(24.0, 24.0), g::CLOSE, tr("Dismiss"), Act::LiveDownloadDismiss(dismiss_key)).tip = Some(tr("Dismiss").into());
                });
                f.gap(8.0);
            } else {
                f.icon(g::DOWNLOAD, 15.0, c.accent);
                f.gap(8.0);
                let name_w = f.sh.measure(&dl.name, 12.5, 600, None).0.clamp(72.0, 165.0).ceil() + 2.0;
                let progress = download_progress_fraction(dl.bytes, dl.bytes_per_sec);
                let size_str = bytes(dl.bytes);
                f.add(name_w, |ui, r| {
                    ui.text(&dl.name, rect(r.x, 5.0, r.w, 17.0), 12.5, 600, c.text);
                    ui.p.text_styled(&size_str, rect(r.x, 21.0, r.w, 14.0), Ui::style(10.5, 400, c.dim, Align::Left), TextOpts::TABULAR);
                    let bar = rect(r.x, r.bottom() - 6.0, r.w, 2.5);
                    ui.p.fill(bar, 1.25, c.track);
                    ui.p.fill(rect(bar.x, bar.y, (bar.w * progress).max(6.0), bar.h), 1.25, c.accent);
                });
                f.gap(8.0);
                let rate = if dl.bytes_per_sec.is_finite() && dl.bytes_per_sec >= 1.0 { speed(dl.bytes_per_sec) } else { "…".into() };
                f.sized(&rate, "88.8 MB/s", 12.0, 600, c.accent);
                f.gap(4.0);
                f.add(26.0, |ui, r| {
                    ui.icon_button(r.center(24.0, 24.0), g::CLOSE, tr("Dismiss"), Act::LiveDownloadDismiss(dismiss_key)).tip = Some(tr("Dismiss").into());
                });
                f.gap(8.0);
            }
        }
        Pill::Runaway => {
            let Some(ra) = &st.runaway else { return };
            if let Some(ui) = &mut f.ui {
                let a = ui.p.area();
                ui.p.fill(a, a.h / 2.0, c.warn.alpha(0.14));
                ui.p.stroke(a, a.h / 2.0, 1.0, c.warn.alpha(0.35));
            }
            let pid = ra.pid;
            let metrics = runaway_metrics(ra);
            f.gap(12.0);
            f.icon(g::BOLT, 15.0, c.warn);
            f.gap(8.0);
            let nw = f.sh.measure(&ra.name, 12.5, 600, None).0;
            let mw = f.sh.measure_styled(&metrics, 11.0, 600, None, TextOpts::TABULAR).0;
            let col_w = nw.max(mw).clamp(84.0, 185.0).ceil() + 2.0;
            f.add(col_w, |ui, r| {
                ui.text(&ra.name, rect(r.x, 6.0, r.w, 18.0), 12.5, 600, c.text);
                ui.p.text_styled(&metrics, rect(r.x, 23.0, r.w, 16.0), Ui::style(11.0, 600, c.warn, Align::Left), TextOpts::TABULAR);
            });
            f.gap(8.0);
            let eco_lbl = tr("Eco");
            let eco_w = (f.sh.measure(eco_lbl, 11.5, 600, None).0 + 30.0).max(58.0);
            f.add(eco_w, |ui, r| {
                ui.button(r.center(eco_w, 26.0), Some(g::LEAF), eco_lbl, Kind::Normal, Act::RunawayEco(pid));
            });
            f.gap(4.0);
            f.add(26.0, |ui, r| {
                ui.icon_button(r.center(26.0, 26.0), g::SPEED, tr("Inspect"), Act::RunawayInspect(pid)).tip = Some(tr("Inspect").into());
            });
            f.gap(2.0);
            f.add(26.0, |ui, r| {
                ui.icon_button(r.center(26.0, 26.0), g::CLOSE, tr("Dismiss"), Act::RunawayDismiss(pid)).tip = Some(tr("Dismiss").into());
            });
            f.gap(10.0);
        }
        Pill::Next(i) => {
            let e = &st.events[i];
            let min = (e.start - st.now + 59) / 60;
            f.gap(16.0);
            f.icon(g::CALENDAR, 15.0, c.accent);
            f.gap(10.0);
            let w = f.sh.measure(&e.title, 13.0, 600, None).0.min(210.0).ceil() + 1.0;
            f.add(w, |ui, r| ui.text(&e.title, r, 13.0, 600, c.text));
            f.gap(8.0);
            f.text(&if min > 0 { format!("{} {min} min", tr("in")) } else { tr("now").to_string() }, 12.5, 400, c.dim);
            if let Some(url) = e.join_url.as_ref().filter(|_| !e.all_day && st.now >= e.start - 600 && st.now <= e.end.max(e.start)) {
                let join_lbl = tr("Join");
                let jw = (f.sh.measure(join_lbl, 12.0, 600, None).0 + 22.0).max(54.0);
                let url = url.clone();
                f.gap(8.0);
                f.add(jw, |ui, r| {
                    ui.button(r.center(jw, 26.0), None, join_lbl, Kind::Primary, Act::Url(url));
                });
            }
            f.gap(16.0);
        }
    }
    if st.pill() != Pill::LiveOp {
        if let Some(done) = st.live_downloads.iter().find(|d| d.finished && !d.path.is_empty()) {
            let chip_txt = done.name.clone();
            let path = done.path.clone();
            let dismiss_path = path.clone();
            let cw = (f.sh.measure(&chip_txt, 11.5, 600, None).0 + 50.0).clamp(80.0, 166.0);
            f.add(cw, |ui, r| {
                let b = r.center(cw, 26.0);
                ui.p.fill(b, 13.0, c.good.alpha(0.18));
                let mut q = b.inset(7.0, 0.0);
                let xr = q.cut_right(16.0).center(16.0, 16.0);
                q.cut_right(4.0);
                ui.p.icon(g::CHECK, q.cut_left(13.0), 11.5, c.good);
                q.cut_left(4.0);
                ui.text(&chip_txt, q, 11.5, 600, c.good);
                let s = ui.spot(b, &format!("{}: {chip_txt}", tr("Show in folder")), 13.0, Act::Reveal(path));
                s.tip = Some(tr("Show in folder").into());
                ui.p.icon(g::CLOSE, xr, 9.5, c.good);
                ui.spot(xr, tr("Dismiss"), 8.0, Act::LiveDownloadDismiss(dismiss_path)).tip = Some(tr("Dismiss").into());
            });
            f.gap(8.0);
        }
    }
    if !st.shelf.is_empty() {
        let label = format!("{}", st.shelf.len());
        let bw = (f.sh.measure(&label, 11.5, 600, None).0 + 26.0).max(38.0);
        f.add(bw, |ui, r| {
            let b = r.center(bw, 26.0);
            ui.p.fill(b, 13.0, c.accent.alpha(0.22));
            let mut q = b.inset(7.0, 0.0);
            ui.p.icon(g::STASH, q.cut_left(13.0), 12.0, c.accent);
            ui.right(&label, q, 11.5, 600, c.accent);
            ui.spot(b, tr("Drop shelf"), 13.0, Act::Open(What::Shelf));
        });
        f.gap(10.0);
    }
}

fn pill_tip(f: &mut Flow, id: &str, text: &str) {
    let c = f.c;
    f.gap(14.0);
    f.icon(g::INFO, 14.0, c.accent);
    f.gap(8.0);
    let tw = f.sh.measure(text, 12.0, 500, None).0.clamp(80.0, 260.0).ceil() + 2.0;
    f.add(tw, |ui, r| ui.text(text, r, 12.0, 500, c.text));
    f.gap(8.0);
    let no_tips = tr("Don't show tips");
    let ntw = (f.sh.measure(no_tips, 11.0, 600, None).0 + 16.0).max(86.0);
    f.add(ntw, |ui, r| {
        ui.button(r.center(ntw, 24.0), None, no_tips, Kind::Normal, Act::DisableAllTips);
    });
    f.gap(4.0);
    let tip_id = id.to_string();
    f.add(26.0, |ui, r| {
        ui.icon_button(r.center(24.0, 24.0), g::CLOSE, tr("Dismiss"), Act::DismissTip(tip_id));
    });
    f.gap(12.0);
}

fn runaway_metrics(ra: &RunawayAlert) -> String {
    let gb = ra.ram_bytes as f64 / 1_073_741_824.0;
    let cpu = if ra.cpu_pct.is_finite() { ra.cpu_pct.max(0.0) } else { 0.0 };
    format!("{gb:.1} GB · {cpu:.0}% CPU")
}

fn download_progress_fraction(bytes: u64, bytes_per_sec: f64) -> f32 {
    if bytes_per_sec.is_finite() && bytes_per_sec > 0.0 {
        let rate_mb = bytes_per_sec / 1_048_576.0;
        // Logarithmic throughput feel (smoothly fills 22%..92% across 0.1..100 MB/s).
        (0.22 + ((rate_mb + 1.0).log10() as f32 / 2.2) * 0.70).clamp(0.18, 0.94)
    } else if bytes > 0 {
        0.35
    } else {
        0.18
    }
}

/// `482913` → `482 913`.
pub fn spaced(d: &str) -> String {
    let n = d.chars().count();
    if n < 5 || d.contains(['-', ' ']) {
        return d.into();
    }
    d.chars().take(n / 2).chain([' ']).chain(d.chars().skip(n / 2)).collect()
}

/// A one-time code from a notification.
pub fn code(ui: &mut Ui) {
    ui.read(topic::PILL | topic::VIEW);
    let Some(k) = &ui.st.code else { return };
    let c = ui.c;
    let mut a = ui.p.area().inset(22.0, 20.0);
    let mut head = a.cut_top(22.0);
    ui.icon_button(head.cut_right(24.0), g::CLOSE, tr("Close"), Act::Close);
    ui.p.icon(g::KEY, head.cut_left(18.0), 14.0, c.dim);
    head.cut_left(8.0);
    ui.text(&format!("{} {}", tr("Code from"), k.from), head, 13.0, 400, c.dim);
    a.cut_top(16.0);
    let row = a.cut_top(60.0);
    let n = k.digits.chars().count();
    let half = if n >= 5 { n / 2 } else { n };
    let (w, gap, mid) = (((row.w - 16.0) / n as f32 - 6.0).min(48.0), 6.0, 14.0);
    let total = n as f32 * w + (n as f32 - 1.0) * gap + if half < n { mid - gap } else { 0.0 };
    let mut x = row.cx() - total / 2.0;
    for (i, ch) in k.digits.chars().enumerate() {
        let r = rect(x, row.y, w, row.h);
        ui.p.fill(r, 13.0, if k.copied { c.good.alpha(0.22) } else { c.card });
        ui.center(&ch.to_string(), r, 28.0, 600, if k.copied { c.good } else { c.text });
        x += w + if i + 1 == half { mid } else { gap };
    }
    let b = a.cut_bottom(38.0);
    let (gl, l) = if k.copied { (g::CHECK, tr("Copied")) } else { (g::COPY, tr("Copy")) };
    ui.button(b, Some(gl), l, if k.copied { Kind::Normal } else { Kind::Primary }, Act::CopyCode);
}

#[cfg(test)]
mod tests {
    use super::*;
    use sheen_core::extensions::ExtWidget;
    use sheen_core::rules::{RunawayAlert, RunawayReason};
    use sheen_platform::live_ops::DownloadActivity;
    use sheen_platform::util::SystemLook;

    fn render_island<R: Send + 'static>(island: Island, st_fn: impl FnOnce(&mut State) + Send + 'static, check: impl FnOnce(f32, f32, &[Spot]) -> R + Send + 'static) -> R {
        std::thread::spawn(move || {
            use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT};
            let opts = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
            let _dq = unsafe { CreateDispatcherQueueController(opts) }.expect("dq");
            let gfx = sheen_compose::Gfx::new().expect("gfx");
            let look = SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false, accent: None, text: 1.0, contrast: None };
            let mut st = State::new(Default::default(), look);
            st_fn(&mut st);
            let ctx = Ctx { apps: 4, monitor: 1, w: 1280.0, h: 900.0 };
            let mut out = None;
            gfx.offscreen(ctx.w as u32, ctx.h as u32, 1.0, |p| {
                let sz = size(&st, p.shared(), ctx, island);
                p.inner(rect(0.0, 0.0, sz.0.max(1.0), sz.1.max(1.0)), |ip| {
                    let mut ui = Ui::new(ip, &st, ctx);
                    draw(&mut ui, island);
                    out = Some(check(sz.0, sz.1, &ui.out.spots));
                });
            })
            .expect("offscreen");
            out.unwrap()
        })
        .join()
        .expect("bar test panicked")
    }

    #[test]
    fn marks_are_also_said_in_words() {
        let mark = |progress, label: &str| Shown::<()> { progress, badge: None, label: label.into() };
        assert_eq!(says(&mark(None, "")), "");
        assert_eq!(says(&mark(Some((Stage::Going, 0.404)), "3 new")), ", 3 new, 40%");
        assert_eq!(says(&mark(Some((Stage::Paused, 0.4)), "")), format!(", {}", tr("Paused")));
    }
    #[test]
    fn codes_are_split_in_half() {
        assert_eq!(super::spaced("482913"), "482 913");
        assert_eq!(super::spaced("1234"), "1234");
        assert_eq!(super::spaced("AB-12-CD"), "AB-12-CD");
    }

    #[test]
    fn runaway_metrics_and_download_progress_stay_bounded() {
        let ra = RunawayAlert { pid: 99, exe: "hog.exe".into(), name: "Hog".into(), ram_bytes: 7 * 1_073_741_824, cpu_pct: 88.4, sustained_secs: 40, reason: RunawayReason::Both };
        assert_eq!(super::runaway_metrics(&ra), "7.0 GB · 88% CPU");
        let p0 = super::download_progress_fraction(0, 0.0);
        let p1 = super::download_progress_fraction(5_000_000, 12.0 * 1_048_576.0);
        assert!((0.1..=1.0).contains(&p0));
        assert!((0.1..=1.0).contains(&p1) && p1 > p0);
    }

    #[test]
    fn pill_renders_live_op_runaway_and_status_renders_ext_widgets() {
        render_island(
            Island::Pill,
            |st| {
                st.live_downloads.push(DownloadActivity {
                    name: "ubuntu.iso".into(),
                    path: r"C:\Downloads\ubuntu.iso".into(),
                    bytes: 50_000_000,
                    bytes_per_sec: 14_500_000.0,
                    finished: false,
                    ..Default::default()
                });
            },
            |lw, lh, lspots| {
                assert!(lw > 120.0 && lh == PILL_H);
                assert!(lspots.iter().any(|s| matches!(&s.act, Act::LiveDownloadDismiss(p) if p.ends_with("ubuntu.iso"))));
            },
        );

        render_island(
            Island::Pill,
            |st| {
                st.live_downloads.push(DownloadActivity {
                    name: "report.pdf".into(),
                    path: r"C:\Downloads\report.pdf".into(),
                    bytes: 1_200_000,
                    bytes_per_sec: 0.0,
                    finished: true,
                    ..Default::default()
                });
            },
            |_, _, done_spots| {
                assert!(done_spots.iter().any(|s| matches!(&s.act, Act::Reveal(p) if p.ends_with("report.pdf"))));
                assert!(done_spots.iter().any(|s| matches!(&s.act, Act::LiveDownloadDismiss(p) if p.ends_with("report.pdf"))));
            },
        );

        render_island(
            Island::Pill,
            |st| {
                st.runaway = Some(RunawayAlert { pid: 777, exe: "leak.exe".into(), name: "Leak".into(), ram_bytes: 8 * 1_073_741_824, cpu_pct: 91.0, sustained_secs: 35, reason: RunawayReason::Both });
            },
            |_, _, rspots| {
                assert!(rspots.iter().any(|s| matches!(s.act, Act::RunawayInspect(777))));
                assert!(rspots.iter().any(|s| matches!(s.act, Act::RunawayEco(777))));
                assert!(rspots.iter().any(|s| matches!(s.act, Act::RunawayDismiss(777))));
            },
        );

        let base_w = render_island(Island::Status, |_| {}, |w, _, _| w);
        let ext_w = render_island(
            Island::Status,
            |st| {
                st.ext_widgets.push(ExtWidget { id: "dk".into(), label: "3 up".into(), detail: "Docker containers".into() });
            },
            |w, _, ext_spots| {
                assert!(ext_spots.iter().any(|s| matches!(s.act, Act::ExtReload)));
                w
            },
        );
        assert!(ext_w > base_w);
    }

    #[test]
    fn bar_odometers_declare_when_composited_and_stay_static_otherwise() {
        std::thread::spawn(|| {
            use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT};
            let opts = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
            let _dq = unsafe { CreateDispatcherQueueController(opts) }.expect("dq");
            let gfx = sheen_compose::Gfx::new().expect("gfx");
            let look = SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false, accent: None, text: 1.0, contrast: None };
            let mut st = State::new(Default::default(), look);
            st.stats.cpu = 0.42;
            st.stats.mem_used = 8 << 30;
            st.stats.mem_total = 16 << 30;
            st.stats.disks.push(sheen_platform::stats::Disk { letter: 'C', label: String::new(), free: 100 << 30, total: 500 << 30, busy: 0.15 });
            st.timer = Some(Timer { total: 600, ends: std::time::Instant::now() + std::time::Duration::from_secs(300), paused: None, focus: false });
            let ctx = Ctx { apps: 4, monitor: 1, w: 1280.0, h: 900.0 };

            gfx.offscreen(640, 120, 1.0, |p| {
                for (island, expect_key) in [
                    (Island::Status, "bar:clock"),
                    (Island::Pill, "pill:timer"),
                    (Island::Cpu, "bar:cpu_pct"),
                    (Island::Memory, "bar:mem_pct"),
                    (Island::Disk, "bar:disk_free"),
                    (Island::Network, "bar:net_down"),
                ] {
                    let sz = size(&st, p.shared(), ctx, island);
                    p.inner(rect(0.0, 0.0, sz.0.max(1.0), sz.1.max(1.0)), |ip| {
                        let mut static_ui = Ui::new(ip, &st, ctx);
                        draw(&mut static_ui, island);
                        assert!(static_ui.out.odometers.is_empty(), "{island:?} must not emit odometers when !composited");

                        let mut comp_ui = Ui::new(ip, &st, ctx);
                        comp_ui.composited = true;
                        draw(&mut comp_ui, island);
                        assert!(comp_ui.out.odometers.iter().any(|o| o.key == expect_key), "{island:?} missing odometer {expect_key}");
                    });
                }
            })
            .expect("offscreen");
        })
        .join()
        .expect("bar odometer test panicked");
    }

    #[test]
    fn bar_odometers_fit_exact_measure_shared_width_across_dpi_scales() {
        std::thread::spawn(|| {
            use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT};
            let opts = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
            let _dq = unsafe { CreateDispatcherQueueController(opts) }.expect("dq");
            let gfx = sheen_compose::Gfx::new().expect("gfx");
            let look = SystemLook { dark: true, transparency: true, animations: true, h24: false, polish: false, accent: None, text: 1.0, contrast: None };
            let mut st = State::new(Default::default(), look);
            st.stats.cpu = 0.98;
            st.stats.mem_used = 128 << 30;
            st.stats.mem_total = 128 << 30;
            st.stats.down = 125.4 * 1024.0 * 1024.0;
            st.stats.up = 98.7 * 1024.0 * 1024.0;
            st.stats.disks.push(sheen_platform::stats::Disk { letter: 'C', label: String::new(), free: (128.4 * 1073741824.0) as u64, total: 500 << 30, busy: 0.95 });
            st.battery = Some(sheen_platform::power::Battery { percent: 100, plugged: false, charging: false, saver: false, minutes: Some(120) });
            st.timer = Some(Timer { total: 5100, ends: std::time::Instant::now() + std::time::Duration::from_secs(5100), paused: None, focus: true });
            let ctx = Ctx { apps: 4, monitor: 1, w: 1280.0, h: 900.0 };

            gfx.offscreen(640, 120, 1.0, |p| {
                for island in [Island::Status, Island::Pill, Island::Cpu, Island::Memory, Island::Disk, Island::Network] {
                    let sz = size(&st, p.shared(), ctx, island);
                    p.inner(rect(0.0, 0.0, sz.0.max(1.0), sz.1.max(1.0)), |ip| {
                        let mut ui = Ui::new(ip, &st, ctx);
                        ui.composited = true;
                        draw(&mut ui, island);
                        assert!(!ui.out.odometers.is_empty(), "{island:?} should emit odometer decls");
                        for d in &ui.out.odometers {
                            let need_dip = Odometer::measure_shared(ui.p.shared(), &d.text, d.style);
                            assert!(d.r.w >= need_dip, "{island:?} {} rect width {} < Odometer::measure_shared {} for {:?}", d.key, d.r.w, need_dip, d.text);
                            assert!(d.r.right() <= sz.0 + 0.5, "{island:?} {} right {} overflows island width {}", d.key, d.r.right(), sz.0);
                            for scale in [1.0f32, 1.25, 1.5, 2.0, 2.5] {
                                let pr = crate::surface::px(d.r, scale);
                                let total_px = (need_dip * scale).round();
                                assert!(total_px <= pr.w, "{island:?} {} rendered {total_px}px > allocated {}px at scale {scale} ({:?})", d.key, pr.w, d.text);
                            }
                        }
                    });
                }
            })
            .expect("offscreen");
        })
        .join()
        .expect("bar odometer width fit test panicked");
    }
}
