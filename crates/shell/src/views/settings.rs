//! Settings. Each page is a list of rows; every change applies at once.
use super::bar::{limit, utc};
use super::topic;
use super::welcome::mark;
use crate::state::*;
use crate::ui::*;
use sheen_core::config::*;
use sheen_core::date::minutes;
use sheen_core::i18n::{plural, tr, tr_ctx};
use sheen_core::looks;
use sheen_core::release::Version;
use sheen_core::search;
use sheen_core::usage::seats;
use sheen_core::{rect, Rect};
use std::rc::Rc;

pub const W: f32 = 880.0;
pub const H: f32 = 620.0;
pub const NAV: f32 = 216.0;
const ROW_PAD: f32 = 16.0;
const ROW_RADIUS: f32 = 14.0;
const NAV_SEARCH_H: f32 = 40.0;

fn page(p: Page) -> (char, &'static str) {
    match p {
        Page::Everyday => (g::STAR, tr("Everyday")),
        Page::General => (g::SETTINGS, tr("General")),
        Page::Look => (g::BRUSH, tr("Appearance")),
        Page::Bar => (g::APPS, tr("Bar")),
        Page::Home => (g::HOME, tr("Home panel")),
        Page::Search => (g::SEARCH, tr("Start and search")),
        Page::Alerts => (g::BELL, tr("Notifications")),
        Page::Keys => (g::KEYBOARD, tr("Shortcuts")),
        Page::Ai => (g::BOLT, tr("AI limits")),
        Page::Feeds => (g::GLOBE, tr("Weather and accounts")),
        Page::Privacy => (g::SHIELD, tr("Privacy")),
        Page::About => (g::INFO, tr("About")),
    }
}

/// The line between the page for every day and the rest.
const MORE_H: f32 = 26.0;

/// How high a page is in the list, the room for "More", and how far the list scrolls.
fn nav_metrics(avail_h: f32) -> (f32, f32, f32) {
    let n = Page::ALL.len() as f32;
    // On a small screen all of them in sight are worth more than the word between them.
    let more = if avail_h >= 6.0 + MORE_H + n * 29.0 { MORE_H } else { 8.0 };
    let row_h = ((avail_h - 6.0 - more) / n).clamp(26.0, 38.0);
    (row_h, more, (n * row_h + more - avail_h).max(0.0))
}

pub fn nav_max_scroll(panel_h: f32) -> f32 {
    let avail_h = (panel_h - 28.0 - 46.0 - NAV_SEARCH_H - 6.0).max(0.0);
    nav_metrics(avail_h).2
}

pub fn draw(ui: &mut Ui, p: Page) {
    ui.read(topic::VIEW | topic::UPDATE | topic::EDIT | topic::CUSTOMIZE | topic::HEALTH);
    let c = ui.c;
    let mut a = ui.p.area();
    let mut nav = a.cut_left(NAV).inset(12.0, 14.0);
    let mut top = nav.cut_top(46.0);
    top.cut_left(8.0);
    mark(ui, top.cut_left(22.0).center(20.0, 20.0));
    top.cut_left(10.0);
    ui.text(sheen_core::APP, top, 15.0, 600, c.text);

    let search_r = nav.cut_top(34.0);
    nav.cut_top(NAV_SEARCH_H - 34.0);
    ui.field(search_r, Field::SettingsSearch, tr("Search settings..."), Some(g::SEARCH), 12.5);

    nav.cut_top(6.0);
    let (row_h, more, max_nav_scroll) = nav_metrics(nav.h);
    let scroll = ui.st.nav_scroll.get().clamp(0.0, max_nav_scroll);
    ui.st.nav_scroll.set(scroll);
    ui.p.clip(nav);
    for (idx, x) in Page::ALL.iter().copied().enumerate() {
        let down = if idx == 0 { 0.0 } else { more };
        let r = rect(nav.x, nav.y + idx as f32 * row_h + down - scroll, nav.w, row_h).inset(0.0, 1.5);
        if idx == 1 && more == MORE_H {
            ui.text(tr("More"), rect(r.x + 11.0, r.y - MORE_H + 4.0, r.w - 22.0, MORE_H - 6.0), 12.0, 600, c.dim);
        }
        let on = x == p;
        let (gl, name) = page(x);
        if r.bottom() > nav.y && r.y < nav.bottom() {
            if on {
                ui.out.ring = Some((r, 12.0));
            }
            let hit_y = r.y.max(nav.y);
            let hit_b = r.bottom().min(nav.bottom());
            if hit_b - hit_y >= 4.0 {
                ui.spot(rect(r.x, hit_y, r.w, hit_b - hit_y), name, 12.0, Act::Open(What::Settings(x))).role = Role::Radio(on);
            }
            let mut q = r.inset(11.0, 0.0);
            ui.p.icon(gl, q.cut_left(18.0), 15.0, if on { c.accent } else { c.dim });
            q.cut_left(11.0);
            ui.text(name, q, 13.0, if on { 600 } else { 400 }, c.text);
            if x == Page::About && ui.st.update.newer().is_some() {
                ui.p.circle(r.right() - 14.0, r.cy(), 3.5, c.accent);
            }
        }
    }
    if max_nav_scroll > 0.0 && nav.h > 8.0 {
        let total = Page::ALL.len() as f32 * row_h + more;
        let thumb_h = (nav.h * nav.h / total).max(20.0).min(nav.h);
        let thumb_y = nav.y + (scroll / max_nav_scroll) * (nav.h - thumb_h);
        ui.p.fill(rect(nav.right() - 3.0, thumb_y, 3.0, thumb_h), 1.5, c.faint);
    }
    ui.p.unclip();
    ui.p.fill(rect(a.x, a.y + 16.0, 1.0, a.h - 32.0), 0.0, c.line);
    let mut a = a.inset(26.0, 16.0);
    let mut head = a.cut_top(42.0);
    ui.icon_button(head.cut_right(34.0).center(32.0, 32.0), g::CLOSE, tr("Close"), Act::Close);
    head.cut_right(6.0);
    let q_r = head.cut_right(32.0).center(30.0, 30.0);
    ui.p.fill(q_r, 10.0, c.card);
    ui.center("?", q_r, 14.0, 600, c.dim);
    ui.spot(q_r, tr("Shortcuts"), 10.0, Act::Open(What::Shortcuts)).tip = Some(tr("Shortcuts").into());

    let q_search = ui.st.draft(Field::SettingsSearch).trim().to_string();
    ui.text(if q_search.is_empty() { page(p).1 } else { tr("Search settings...") }, head, 20.0, 600, c.text);
    a.cut_top(8.0);

    if let Some(pr) = &ui.st.pending_revert {
        let secs = pr.until.saturating_duration_since(std::time::Instant::now()).as_secs().max(1);
        let mut br = a.cut_top(42.0);
        a.cut_top(8.0);
        ui.p.fill(br, 12.0, c.warn.alpha(0.16));
        ui.p.stroke(br, 12.0, 1.0, c.warn.alpha(0.45));
        br = br.inset(12.0, 0.0);
        ui.p.icon(g::INFO, br.cut_left(18.0), 15.0, c.warn);
        br.cut_left(8.0);
        let rw = (ui.p.measure(tr("Revert"), 12.0, 600) + 20.0).max(64.0);
        ui.button(br.cut_right(rw).center(rw, 28.0), None, tr("Revert"), Kind::Normal, Act::RevertChange);
        br.cut_right(6.0);
        let kw = (ui.p.measure(tr("Keep"), 12.0, 600) + 20.0).max(64.0);
        ui.button(br.cut_right(kw).center(kw, 28.0), None, tr("Keep"), Kind::Primary, Act::ConfirmChange);
        br.cut_right(8.0);
        ui.text(&format!("{} ({secs}s)", tr("Keep these changes?")), br, 13.0, 600, c.text);
    }

    if let Some((tip_id, tip_text)) = ui.st.active_tip.as_ref().filter(|(id, _)| id == "customize_bar") {
        let mut tr_r = a.cut_top(34.0);
        a.cut_top(8.0);
        ui.p.fill(tr_r, 10.0, c.accent.alpha(0.14));
        tr_r = tr_r.inset(10.0, 0.0);
        ui.p.icon(g::INFO, tr_r.cut_left(16.0), 14.0, c.accent);
        tr_r.cut_left(8.0);
        ui.icon_button(tr_r.cut_right(26.0).center(24.0, 24.0), g::CLOSE, tr("Dismiss"), Act::DismissTip(tip_id.clone()));
        tr_r.cut_right(6.0);
        let no_tips = tr("Don't show tips");
        let ntw = (ui.p.measure(no_tips, 11.5, 600) + 18.0).max(90.0);
        ui.button(tr_r.cut_right(ntw).center(ntw, 24.0), None, no_tips, Kind::Normal, Act::DisableAllTips);
        tr_r.cut_right(8.0);
        ui.text(tip_text, tr_r, 12.0, 500, c.text);
    }

    if !q_search.is_empty() {
        let hits = search_settings(&q_search);
        ui.out.body = Some((a, hits.len().max(1) as f32 * 60.0 + 12.0));
        return;
    }

    // Compute total body height in a single lightweight pass without building row widgets.
    let mut sizer = Sizer { ui, w: a.w, h: 0.0 };
    rows(&mut sizer, p);
    ui.out.body = Some((a, sizer.h + 12.0));
}

pub fn body(ui: &mut Ui, p: Page) {
    ui.read(topic::VIEW | topic::EDIT | topic::CUSTOMIZE | topic::HEALTH);
    let q_search = ui.st.draft(Field::SettingsSearch).trim().to_string();
    let a = ui.p.area();
    if !q_search.is_empty() {
        draw_search_results(ui, a, &q_search);
        return;
    }
    rows(&mut List { ui, a }, p);
}

fn search_index() -> Vec<(Page, &'static str, &'static str, &'static str)> {
    vec![
        (Page::General, tr("Language"), "", "language polski english auto"),
        (Page::General, tr("What to call you"), "", "name user greeting"),
        (Page::General, tr("Size"), "", "scale dpi size small normal large"),
        (Page::General, tr("Clock"), "", "clock 24h 12h time"),
        (Page::General, tr("Week starts on Monday"), "", "week monday sunday calendar"),
        (Page::General, tr("Start with Windows"), "", "autostart boot login startup"),
        (Page::General, tr("Replace the taskbar"), "", "taskbar windows shell"),
        (Page::General, tr("Use Files instead of File Explorer"), "", "files explorer alternative deactivate disable win+e"),
        (Page::General, tr("Open all folders in Files"), "", "files explorer folders"),
        (Page::General, tr("Choose files in Files"), "", "files dialog upload picker"),
        (Page::General, tr("Step aside for games"), "", "games fullscreen"),
        (Page::General, tr("Profiles"), "", "profile auto-switch battery ac monitor"),
        (Page::General, tr("Shell Health & Recovery"), "", "backup export import restore taskbar explorer icon cache tour"),
        (Page::Look, tr("Looks gallery"), "", "preset theme smoked frosted oled liquid"),
        (Page::Look, tr("Theme"), "", "dark light auto theme"),
        (Page::Look, tr("Background"), "", "glass live mixed wallpaper solid"),
        (Page::Look, tr("See through Files and Task Manager"), "", "live glass transparent windows calm still blur gpu"),
        (Page::Look, tr("Tint"), "", "tint opacity glass color"),
        (Page::Look, tr_ctx("Light|glass", "Light"), "", "light reflection sheen"),
        (Page::Look, tr("Accent"), "", "accent color swatch"),
        (Page::Look, tr("Typeface"), "", "font typeface segoe"),
        (Page::Look, tr("UI density"), "", "density compact balanced spacious spacing"),
        (Page::Look, tr("Adaptive contrast guard"), "", "apca contrast scrim luminance readability"),
        (Page::Look, tr("Tactile sound effects"), "", "sound fx audio click tactile volume"),
        (Page::Look, tr("Character"), "", "motion springy calm crisp expressive animation spokojny precyzyjny sprężysty ekspresyjny"),
        (Page::Look, tr("Speed"), "", "motion speed relaxed snappy"),
        (Page::Look, tr("Rolling telemetry numbers"), "", "odometer digits clock stats hud telemetry rolling numbers"),
        (Page::Look, tr("Adaptive battery & game motion"), "", "adaptive battery game motion saver gpu power"),
        (Page::Look, tr("Liquid Glass edges"), "", "liquid glass edge refraction lens gpu"),
        (Page::Look, tr("Optical blur transitions"), "", "optical blur bridge transitions crossfade gpu"),
        (Page::Look, tr("Instant reduced motion"), "", "instant reduced motion accessibility crossfade animations"),
        (Page::Look, tr("Colour from the album cover"), "", "album cover music tint"),
        (Page::Bar, tr("Customize Bar"), "", "customize drag add remove islands layout"),
        (Page::Bar, tr("Place on the screen"), "", "edge top bottom position"),
        (Page::Bar, tr("On every screen"), "", "monitors screens multi-monitor"),
        (Page::Bar, tr("Floating panels"), "", "floating panels popover"),
        (Page::Bar, tr("Hide by itself"), "", "autohide hide bar edge"),
        (Page::Bar, tr("Keep space for the bar"), "", "reserve space workarea"),
        (Page::Bar, tr("Tray icons"), "", "tray icons notification area"),
        (Page::Bar, tr("Middle-click to close an app"), "", "middle click close app"),
        (Page::Bar, tr("Scroll & middle-click gestures on the bar"), "", "scroll wheel middle click gestures volume brightness"),
        (Page::Bar, tr("App icon size"), "", "icon size pixels"),
        (Page::Bar, tr("Magnify icons"), "", "magnify zoom dock"),
        (Page::Bar, tr("Full-size previews"), "", "peek preview thumbnail window alt tab hover podgląd okna"),
        (Page::Bar, tr("Drag-to-snap glass zones"), "", "snap drag zones glass tiling"),
        (Page::Bar, tr("Default tiling mode"), "", "tiling floating master stack scroll strip"),
        (Page::Bar, tr("Focus spotlight dim"), "", "focus dim spotlight backdrop"),
        (Page::Bar, tr("Performance HUD"), "", "hud fps cpu gpu stats overlay corner"),
        (Page::Bar, tr("Workspace sessions"), "", "workspace session save restore layout"),
        (Page::Home, tr("Music"), "", "media player home"),
        (Page::Home, tr("Timer and focus"), "", "timer focus countdown"),
        (Page::Home, tr("Stash"), "", "clipboard stash home"),
        (Page::Home, tr("To do"), "", "todo tasks home"),
        (Page::Home, tr("Notifications"), "", "notifications home"),
        (Page::Home, tr("Calendar"), "", "calendar agenda home"),
        (Page::Home, tr("Length"), "", "focus minutes duration"),
        (Page::Search, tr("Search the web with"), "", "search engine google duckduckgo bing brave"),
        (Page::Search, tr("Learn what I open"), "", "learn habits order ranking frequent"),
        (Page::Search, tr("Find files"), "", "search files index"),
        (Page::Search, tr("Instant NTFS search"), "", "ntfs mft instant file index"),
        (Page::Search, tr("Global text snippets"), "", "snippets trigger text expansion template"),
        (Page::Search, tr("TOML extensions"), "", "extensions scripts plugins toml"),
        (Page::Search, tr("Show recent files"), "", "recent files start"),
        (Page::Search, tr("Show all apps"), "", "all apps start"),
        (Page::Alerts, tr("Do not disturb"), "", "dnd quiet alerts notifications"),
        (Page::Alerts, tr("Show in the pill"), "", "pill toast alerts"),
        (Page::Alerts, tr("Live downloads in the pill"), "", "downloads browser progress pill"),
        (Page::Alerts, tr("Offer login codes"), "", "2fa otp codes"),
        (Page::Alerts, tr("Screenshots"), "", "screenshot pill drag"),
        (Page::Alerts, tr("Runaway process guard"), "", "runaway cpu ram guard alert eco"),
        (Page::Alerts, tr("Foreground balance"), "", "foreground balance priority trim"),
        (Page::Alerts, tr("Auto-trim RAM"), "", "ram memory trim clean optimize working set threshold"),
        (Page::Alerts, tr("VIP and mute rules"), "", "notification rules vip mute keyword"),
        (Page::Alerts, tr("Agents"), "", "t3 code agents"),
        (Page::Keys, tr("Windows key"), "", "win key start shortcut"),
        (Page::Keys, tr("Windows key shows taskbar only"), "", "win key start search disable bar only taskbar reveal"),
        (Page::Keys, "Alt+Tab", "", "alt tab switcher"),
        (Page::Keys, tr("Volume keys"), "", "volume media keys"),
        (Page::Keys, "Win+V", "", "clipboard shortcut"),
        (Page::Keys, "Win+E", "", "files shortcut"),
        (Page::Keys, "Ctrl+Shift+Esc", "", "task manager shortcut"),
        (Page::Keys, tr("Run as administrator"), "", "admin elevated game win key start flash"),
        (Page::Keys, tr("Shortcuts"), "", "rebind hotkey record reset"),
        (Page::Ai, tr("Where the numbers come from"), "", "claude codex gemini antigravity t3"),
        (Page::Ai, tr("How much to show"), "", "ai rings numbers names"),
        (Page::Ai, tr("Tell me about my limits"), "", "ai warn notifications"),
        (Page::Feeds, tr("Town"), "", "weather city town detect open-meteo"),
        (Page::Feeds, tr("Detect my city"), "", "geolocation city weather"),
        (Page::Feeds, tr("Units"), "", "celsius fahrenheit units"),
        (Page::Feeds, tr("Calendars"), "", "ics calendar url feed"),
        (Page::Feeds, "GitHub", "", "github contributions username"),
        (Page::Privacy, tr("Remember what I copy"), "", "clipboard privacy history"),
        (Page::General, tr("Windows glide into place"), "", "snap animation glide motion experiment"),
        (Page::General, tr("Remember what slowed my PC"), "", "slow lag cpu memory disk history experiment"),
        (Page::Privacy, tr("Your data"), "", "data folder local"),
        (Page::About, tr("Look for new versions"), "", "updates github version"),
        (Page::About, tr("Install updates by itself"), "", "automatic auto update install version"),
        (Page::About, tr("Quit"), "", "quit exit taskbar"),
    ]
}

fn not_in_store() -> [&'static str; 4] {
    [tr("Instant NTFS search"), tr("Run as administrator"), tr("Look for new versions"), tr("Install updates by itself")]
}
fn search_settings(q: &str) -> Vec<(Page, &'static str, &'static str, i32)> {
    let mut hits: Vec<_> = search_index()
        .into_iter()
        .filter(|(_, title, ..)| !sheen_core::in_store() || !not_in_store().contains(title))
        .filter_map(|(pg, title, sub, kw)| {
            let p_name = page(pg).1;
            let s = search::score(q, title).into_iter().chain(search::score(q, p_name)).chain(search::score(q, kw)).max()?;
            Some((pg, title, sub, s))
        })
        .collect();
    hits.sort_by_key(|a| std::cmp::Reverse(a.3));
    hits
}

/// What Start offers of these pages. Few, and below what is named the same: people look there for their apps.
pub fn for_start(q: &str) -> Vec<Hit> {
    if q.chars().count() < 3 {
        return vec![];
    }
    let pages = Page::ALL.into_iter().map(|p| (p, page(p).1, ""));
    let mut hits: Vec<_> = pages
        .chain(search_index().into_iter().map(|(p, title, _, words)| (p, title, words)))
        .filter_map(|(p, title, words)| {
            let by_word = search::score(q, words).filter(|s| *s >= 600).map(|_| 220);
            let s = search::score(q, title).filter(|s| *s >= 500).map(|s| s - 60).max(by_word)?;
            Some(Hit {
                title: title.into(),
                sub: format!("{} · {}", sheen_core::APP, page(p).1),
                icon: IconRef::Glyph(page(p).0),
                act: Act::JumpSetting(p, title.into()),
                kind: tr("Settings"),
                more: vec![],
                score: s,
                // The words are the same in every language.
                habit: format!("set:{p:?}:{words}"),
            })
        })
        .collect();
    hits.sort_by_key(|h| std::cmp::Reverse(h.score));
    hits.truncate(3);
    hits
}

fn draw_search_results(ui: &mut Ui, mut a: Rect, q: &str) {
    let c = ui.c;
    let hits = search_settings(q);
    if hits.is_empty() {
        ui.empty(a, g::SEARCH, tr("Nothing found"), q);
        return;
    }
    for (pg, title, _sub, _) in hits {
        let r = a.cut_top(58.0).inset(0.0, 3.0);
        if ui.p.sees(r) {
            ui.p.fill(r, ROW_RADIUS, c.card);
            let mut q = r.inset(ROW_PAD, 0.0);
            let badge = page(pg).1;
            let bw = (ui.p.measure(badge, 11.5, 600) + 18.0).min(160.0);
            let br = q.cut_right(bw).center(bw, 26.0);
            ui.p.fill(br, 9.0, c.track);
            ui.center(badge, br.inset(6.0, 0.0), 11.5, 600, c.dim);
            q.cut_right(10.0);
            ui.text(title, q, 13.5, 500, c.text);
        }
        ui.spot(r, title, ROW_RADIUS, Act::JumpSetting(pg, title.to_string())).detail = page(pg).1.into();
    }
}

fn card_h(st: &State, sub: &str) -> f32 {
    let base = if sub.is_empty() { 50.0 } else { 62.0 };
    (base * density_scale(st)).round()
}

fn row_pad(st: &State) -> f32 {
    (ROW_PAD * density_scale(st)).round()
}

fn sec_gap(st: &State) -> f32 {
    (8.0 * density_scale(st)).round()
}

fn sec_h(st: &State) -> f32 {
    (28.0 * density_scale(st)).round()
}

trait Sink<'a, 'p: 'a> {
    fn ui(&mut self) -> &mut Ui<'a, 'p>;
    fn st(&self) -> &State;
    fn w(&self) -> f32;
    fn section(&mut self, s: &str);
    fn block(&mut self, h: f32, paint: impl FnOnce(&mut Ui, Rect));
    fn row(&mut self, title: &str, sub: &str, ctl: f32, paint: impl FnOnce(&mut Ui, Rect));
    fn toggle(&mut self, title: &str, sub: &str, on: bool, f: fn(&mut Config));
    fn switch(&mut self, title: &str, sub: &str, on: bool, act: impl FnOnce() -> Act);
    fn pick(&mut self, title: &str, sub: &str, items: impl FnOnce() -> Vec<(String, bool, Change)>);
    fn button(&mut self, title: &str, sub: &str, label: &str, act: impl FnOnce() -> Act);
    fn field(&mut self, title: &str, sub: &str, f: Field, hint: &str);
    fn note(&mut self, s: &str);
}

struct Sizer<'u, 'a, 'p> {
    ui: &'u mut Ui<'a, 'p>,
    w: f32,
    h: f32,
}

impl<'a, 'p: 'a> Sink<'a, 'p> for Sizer<'_, 'a, 'p> {
    fn ui(&mut self) -> &mut Ui<'a, 'p> {
        self.ui
    }
    fn st(&self) -> &State {
        self.ui.st
    }
    fn w(&self) -> f32 {
        self.w
    }
    fn section(&mut self, _: &str) {
        self.h += sec_gap(self.ui.st) + sec_h(self.ui.st);
    }
    fn block(&mut self, h: f32, _: impl FnOnce(&mut Ui, Rect)) {
        self.h += h;
    }
    fn row(&mut self, _: &str, sub: &str, _: f32, _: impl FnOnce(&mut Ui, Rect)) {
        self.h += card_h(self.ui.st, sub);
    }
    fn toggle(&mut self, _: &str, sub: &str, _: bool, _: fn(&mut Config)) {
        self.h += card_h(self.ui.st, sub);
    }
    fn switch(&mut self, _: &str, sub: &str, _: bool, _: impl FnOnce() -> Act) {
        self.h += card_h(self.ui.st, sub);
    }
    fn pick(&mut self, _: &str, sub: &str, _: impl FnOnce() -> Vec<(String, bool, Change)>) {
        self.h += card_h(self.ui.st, sub);
    }
    fn button(&mut self, _: &str, sub: &str, _: &str, _: impl FnOnce() -> Act) {
        self.h += card_h(self.ui.st, sub);
    }
    fn field(&mut self, _: &str, sub: &str, _: Field, _: &str) {
        self.h += card_h(self.ui.st, sub);
    }
    fn note(&mut self, s: &str) {
        let w = self.w - 8.0;
        let h = self.ui.p.shared().measure(s, 12.5, 400, Some(w)).1;
        self.h += h + 12.0;
    }
}

struct List<'u, 'a, 'p> {
    ui: &'u mut Ui<'a, 'p>,
    a: Rect,
}

impl List<'_, '_, '_> {
    fn card(&mut self, title: &str, sub: &str, ctl: f32) -> Rect {
        let pad = row_pad(self.ui.st);
        let r = self.a.cut_top(card_h(self.ui.st, sub)).inset(0.0, 3.0);
        if self.ui.p.sees(r) {
            let c = self.ui.c;
            self.ui.p.fill(r, ROW_RADIUS, c.card);
            let q = r.inset(pad, 0.0);
            let w = if ctl > 0.0 { (q.w - ctl - 14.0).max(0.0) } else { q.w };
            if sub.is_empty() {
                self.ui.text(title, rect(q.x, q.y, w, q.h), 13.5, 400, c.text);
            } else {
                let top_y = (q.cy() - 19.0).max(q.y + 4.0);
                self.ui.text(title, rect(q.x, top_y, w, 20.0), 13.5, 400, c.text);
                self.ui.text(sub, rect(q.x, top_y + 20.0, w, 18.0), 12.0, 400, c.faint);
            }
        }
        r
    }
}

impl<'a, 'p: 'a> Sink<'a, 'p> for List<'_, 'a, 'p> {
    fn ui(&mut self) -> &mut Ui<'a, 'p> {
        self.ui
    }
    fn st(&self) -> &State {
        self.ui.st
    }
    fn w(&self) -> f32 {
        self.a.w
    }
    fn section(&mut self, s: &str) {
        let gap = sec_gap(self.ui.st);
        let h = sec_h(self.ui.st);
        self.a.cut_top(gap);
        let r = self.a.cut_top(h);
        if self.ui.p.sees(r) {
            self.ui.micro_cap(s, r.inset(4.0, 0.0), 12.5, 600, self.ui.c.dim);
        }
    }
    fn block(&mut self, h: f32, paint: impl FnOnce(&mut Ui, Rect)) {
        let r = self.a.cut_top(h);
        paint(self.ui, r);
    }
    fn row(&mut self, title: &str, sub: &str, ctl: f32, paint: impl FnOnce(&mut Ui, Rect)) {
        let pad = row_pad(self.ui.st);
        let r = self.card(title, sub, ctl);
        // Always emit interactive spots/edits across every vertical strip; Painter skips off-strip drawing.
        paint(self.ui, r.inset(pad, 0.0));
    }
    fn toggle(&mut self, title: &str, sub: &str, on: bool, f: fn(&mut Config)) {
        let pad = row_pad(self.ui.st);
        let r = self.card(title, sub, 44.0);
        self.ui.toggle(r, pad, ROW_RADIUS, on, title, Act::Set(Rc::new(f)));
    }
    fn switch(&mut self, title: &str, sub: &str, on: bool, act: impl FnOnce() -> Act) {
        let pad = row_pad(self.ui.st);
        let r = self.card(title, sub, 44.0);
        self.ui.toggle(r, pad, ROW_RADIUS, on, title, act());
    }
    fn pick(&mut self, title: &str, sub: &str, items: impl FnOnce() -> Vec<(String, bool, Change)>) {
        let pad = row_pad(self.ui.st);
        let items = items();
        let inner_w = (self.a.w - 2.0 * pad).max(0.0);
        let labels: Vec<&str> = items.iter().map(|i| i.0.as_str()).collect();
        let max_w = if sub.is_empty() {
            let title_w = self.ui.p.measure(title, 13.5, 400);
            (inner_w - title_w - 20.0).max(inner_w * 0.60).min(inner_w)
        } else {
            inner_w * 0.60
        };
        let w = self.ui.segments_fit_width(&labels, max_w);
        let r = self.card(title, sub, w);
        let q = r.inset(pad, 0.0);
        let box_h = (34.0f32).min((q.h - 4.0).max(26.0));
        let box_r = rect(q.right() - w, q.cy() - box_h * 0.5, w, box_h);
        let v: Vec<_> = items.into_iter().map(|(l, on, f)| (l, on, Act::Set(f))).collect();
        let from = self.ui.out.spots.len();
        self.ui.segments(box_r, &v);
        // Whoever cannot see the row hears which one it is.
        self.ui.out.spots[from..].iter_mut().for_each(|s| s.detail = title.into());
    }
    fn button(&mut self, title: &str, sub: &str, label: &str, act: impl FnOnce() -> Act) {
        let pad = row_pad(self.ui.st);
        let inner_w = (self.a.w - 2.0 * pad).max(0.0);
        let w = (self.ui.p.measure(label, 13.0, 600) + 32.0).min((inner_w * 0.52).max(80.0));
        let r = self.card(title, sub, w);
        let q = r.inset(pad, 0.0);
        let bh = (32.0f32).min((q.h - 6.0).max(26.0));
        self.ui.button(rect(q.right() - w, q.cy() - bh * 0.5, w, bh), None, label, Kind::Normal, act()).detail =
            [title, sub].iter().filter(|s| !s.is_empty()).map(|s| s.to_string()).collect::<Vec<_>>().join(", ");
    }
    fn field(&mut self, title: &str, sub: &str, f: Field, hint: &str) {
        let pad = row_pad(self.ui.st);
        let w = (self.a.w - 2.0 * pad) * 0.36;
        let r = self.card(title, sub, w);
        let q = r.inset(pad, 0.0);
        let fh = (34.0f32).min((q.h - 4.0).max(26.0));
        self.ui.field(rect(q.right() - w, q.cy() - fh * 0.5, w, fh), f, hint, None, 13.0);
        if let Some(s) = self.ui.out.spots.last_mut() {
            s.detail = title.into();
        }
    }
    fn note(&mut self, s: &str) {
        let w = self.a.w - 8.0;
        let h = self.ui.p.shared().measure(s, 12.5, 400, Some(w)).1;
        let r = self.a.cut_top(h + 12.0);
        if self.ui.p.sees(r) {
            self.ui.para(s, rect(r.x + 4.0, r.y + 4.0, w, h), 12.5, self.ui.c.dim);
        }
    }
}

macro_rules! picks {
    ($cur:expr, $a:ident . $b:ident; $($label:expr => $val:expr),+ $(,)?) => {{
        let cur = $cur;
        move || vec![$(($label.to_string(), cur == $val, Rc::new(|c: &mut Config| c.$a.$b = $val) as Change)),+]
    }};
}

pub fn island_name(i: Island) -> &'static str {
    match i {
        Island::Status => tr("Clock and status"),
        Island::Tray => tr("Tray icons"),
        Island::Pill => tr("Pill"),
        Island::Apps => tr("Apps"),
        Island::Memory => tr("Memory"),
        Island::Cpu => tr("Processor"),
        Island::Gpu => tr("Graphics processor"),
        Island::Disk => tr("Disks"),
        Island::Network => tr("Network"),
        Island::Ai => tr("AI limits"),
        Island::Github => "GitHub",
        Island::ScreenTime => tr("Screen time"),
        Island::Wallpaper => tr("Wallpaper"),
    }
}

fn next_trigger(t: Option<&ProfileTrigger>) -> Option<ProfileTrigger> {
    match t {
        None => Some(ProfileTrigger::OnBattery),
        Some(ProfileTrigger::OnBattery) => Some(ProfileTrigger::OnAc),
        Some(ProfileTrigger::OnAc) => Some(ProfileTrigger::MultiMonitor),
        Some(ProfileTrigger::MultiMonitor) => Some(ProfileTrigger::SingleMonitor),
        Some(ProfileTrigger::SingleMonitor) | Some(ProfileTrigger::App(_)) => None,
    }
}

fn trigger_label(t: Option<&ProfileTrigger>) -> String {
    match t {
        None => tr("Off").into(),
        Some(ProfileTrigger::OnBattery) => tr("On battery").into(),
        Some(ProfileTrigger::OnAc) => tr("Plugged in").into(),
        Some(ProfileTrigger::MultiMonitor) => "Multi-monitor".into(),
        Some(ProfileTrigger::SingleMonitor) => "Single-monitor".into(),
        Some(ProfileTrigger::App(a)) => a.clone(),
    }
}

fn ai_badge(s: AiProviderStatus) -> (&'static str, bool) {
    match s {
        AiProviderStatus::Connected => (tr("Connected"), true),
        AiProviderStatus::Waiting => (tr("Waiting for data"), false),
        AiProviderStatus::NeedsSignIn => (tr("Needs sign-in"), false),
        AiProviderStatus::NotInstalled => (tr("Not installed"), false),
        AiProviderStatus::Offline => (tr("Off"), false),
    }
}

fn rows<'a, 'p: 'a>(l: &mut impl Sink<'a, 'p>, p: Page) {
    l.ui().read(topic::VIEW);
    let cfg = l.st().cfg.clone();
    let inner_w = (l.w() - 2.0 * row_pad(l.st())).max(0.0);
    match p {
        Page::Everyday => {
            let autostart = l.st().autostart || l.st().elevated_task;
            l.section(tr("How it looks"));
            l.pick(tr("Theme"), "", picks!(cfg.look.theme, look.theme; tr("Dark") => Theme::Dark, tr("Light") => Theme::Light, tr("Like Windows") => Theme::Auto));
            l.pick(tr("Size"), "", picks!(cfg.general.size, general.size; tr("Small") => Size::Small, tr("Normal") => Size::Normal, tr("Large") => Size::Large, tr("Larger") => Size::Larger));
            l.pick(tr("Language"), "", picks!(cfg.general.language, general.language; tr("Automatic") => Lang::Auto, "English" => Lang::En, "Polski" => Lang::Pl));
            l.section(tr("The bar"));
            l.pick(tr("Place on the screen"), "", picks!(cfg.bar.edge, bar.edge; tr("Bottom") => Edge::Bottom, tr("Top") => Edge::Top));
            l.pick(
                tr("Hide by itself"),
                tr("Touch the edge of the screen to bring it back"),
                picks!(cfg.bar.hide, bar.hide; tr("Never") => Hide::Never, tr("When in the way") => Hide::Covered, tr("Always") => Hide::Always),
            );
            l.toggle(tr("On every screen"), "", cfg.bar.all_screens, |c| c.bar.all_screens ^= true);
            l.toggle(tr("Badges and progress"), tr("What apps report: unread messages, how far a download is"), cfg.bar.badges, |c| c.bar.badges ^= true);
            l.section(tr("Every day"));
            l.toggle(tr("Windows key opens Start"), tr("Off gives the key back to Windows"), cfg.general.win_key, |c| c.general.win_key ^= true);
            l.toggle(tr("Use Files instead of File Explorer"), "", cfg.general.files_app, |c| c.general.files_app ^= true);
            l.toggle(tr("Do not disturb"), tr("New ones wait quietly in the home panel"), cfg.alerts.do_not_disturb, |c| c.alerts.do_not_disturb ^= true);
            l.toggle(tr("Step aside for games"), "", cfg.games.step_aside, |c| c.games.step_aside ^= true);
            l.toggle(tr("Remember what I copy"), tr("Passwords from password managers are always skipped"), cfg.feeds.clipboard, |c| c.feeds.clipboard ^= true);
            l.button(tr("Weather for my town"), &cfg.weather.town.as_ref().map(|t| t.name.clone()).unwrap_or_default(), tr("Choose"), || Act::Open(What::Settings(Page::Feeds)));
            l.section(tr("In the background"));
            l.switch(tr("Start with Windows"), "", autostart, || Act::Autostart(!autostart));
            if !sheen_core::in_store() {
                l.toggle(tr("Install updates by itself"), tr("Waits until you have left mouse and keyboard alone for a minute"), cfg.general.install_updates, |c| c.general.install_updates ^= true);
            }
        }
        Page::General => {
            l.ui().read(topic::EDIT);
            l.section(tr("Basics"));
            l.pick(tr("Language"), "", picks!(cfg.general.language, general.language; tr("Automatic") => Lang::Auto, "English" => Lang::En, "Polski" => Lang::Pl));
            let user_hint = l.st().user.split(' ').next().unwrap_or("").to_string();
            l.field(tr("What to call you"), "", Field::Name, &user_hint);
            l.pick(tr("Size"), "", picks!(cfg.general.size, general.size; tr("Small") => Size::Small, tr("Normal") => Size::Normal, tr("Large") => Size::Large, tr("Larger") => Size::Larger));
            l.pick(tr("Clock"), "", picks!(cfg.general.clock, general.clock; tr("Automatic") => Clock::Auto, "24 h" => Clock::H24, "12 h" => Clock::H12));
            l.toggle(tr("Week starts on Monday"), "", cfg.general.week_starts_monday, |c| c.general.week_starts_monday ^= true);
            l.section("Windows");
            let autostart = l.st().autostart || l.st().elevated_task;
            l.switch(tr("Start with Windows"), "", autostart, || Act::Autostart(!autostart));
            l.toggle(tr("Replace the taskbar"), tr("The Windows taskbar hides while this runs"), cfg.general.replace_taskbar, |c| c.general.replace_taskbar ^= true);
            l.toggle(tr("Use Files instead of File Explorer"), tr("Replaces File Explorer (Win+E, folders, and file dialogs)"), cfg.general.files_app, |c| c.general.files_app ^= true);
            l.toggle(tr("Open all folders in Files"), tr("Also from other programs, as long as this runs"), cfg.general.folders, |c| c.general.folders ^= true);
            l.toggle(tr("Choose files in Files"), tr("When a browser or another program asks for a file"), cfg.general.uploads, |c| c.general.uploads ^= true);
            l.toggle(tr("Step aside for games"), tr("Hides everything while a game is full screen; the Windows key brings it back"), cfg.games.step_aside, |c| c.games.step_aside ^= true);

            l.section(tr("Still being tried out"));
            l.toggle(tr("Windows glide into place"), tr("When you snap them with keys or a menu, or drag them out of the bar"), cfg.trying.glide, |c| c.trying.glide ^= true);
            l.toggle(tr("Remember what slowed my PC"), tr("Looks every 30 seconds and keeps 3 days on this PC. Task Manager shows it"), cfg.trying.slow, |c| c.trying.slow ^= true);

            l.section(tr("Profiles"));
            let prof_ctl = 280.0f32.min((inner_w * 0.58).max(176.0)).min(inner_w);
            l.row(tr("Save profile"), "", prof_ctl, move |ui, q| {
                let ctl_w = prof_ctl.min(q.w);
                let mut r = rect(q.right() - ctl_w, q.cy() - 16.0, ctl_w, 32.0);
                let save_w = (ui.p.measure(tr("Save profile"), 12.5, 600) + 22.0).clamp(84.0, 132.0).min((ctl_w * 0.55).max(60.0));
                ui.button(r.cut_right(save_w), None, tr("Save profile"), Kind::Primary, Act::Submit(Field::ProfileName));
                r.cut_right(6.0);
                ui.field(r, Field::ProfileName, tr("Profiles"), None, 12.5);
            });
            for (idx, prof) in cfg.profiles.iter().enumerate() {
                let name_row = prof.name.clone();
                let name = prof.name.clone();
                let active = cfg.active_profile.as_deref().is_some_and(|a| a.eq_ignore_ascii_case(&name));
                let trig_lbl = format!("{}: {}", tr("Auto-switch"), trigger_label(prof.trigger.as_ref()));
                let next_trig = next_trigger(prof.trigger.as_ref());
                let del_w = (l.ui().p.measure(tr("Delete profile"), 12.0, 600) + 20.0).clamp(64.0, 118.0);
                let trig_w = (l.ui().p.measure(tr("Auto-switch"), 12.0, 600) + 18.0).clamp(76.0, 112.0);
                let app_w = (l.ui().p.measure(tr("Apply"), 12.0, 600) + 18.0).clamp(56.0, 88.0);
                let prof_row_ctl = (del_w + 6.0 + trig_w + 6.0 + app_w).min(inner_w);
                l.row(&name_row, &trig_lbl, prof_row_ctl, move |ui, q| {
                    let mut r = rect(q.right() - prof_row_ctl.min(q.w), q.cy() - 15.0, prof_row_ctl.min(q.w), 30.0);
                    ui.button(r.cut_right(del_w.min(r.w)), None, tr("Delete profile"), Kind::Normal, Act::DeleteProfile(name.clone()));
                    r.cut_right(6.0);
                    ui.button(
                        r.cut_right(trig_w.min(r.w)),
                        None,
                        tr("Auto-switch"),
                        Kind::Normal,
                        Act::Set(Rc::new(move |c| {
                            if let Some(p) = c.profiles.get_mut(idx) {
                                p.trigger = next_trig.clone();
                            }
                        })),
                    );
                    r.cut_right(6.0);
                    ui.button(r.cut_right(app_w.min(r.w)), None, tr("Apply"), if active { Kind::Primary } else { Kind::Normal }, Act::ApplyProfile(name));
                });
            }

            l.section(tr("Shell Health & Recovery"));
            l.button(tr("Export backup"), "", tr("Export backup"), || Act::ExportBackup);
            l.button(tr("Import backup"), "", tr("Import backup"), || Act::ImportBackup);
            l.button(tr("Restore taskbar"), tr("The Windows taskbar comes back at once"), tr("Restore taskbar"), || Act::RestoreTaskbar);
            l.button(tr("Restart Explorer"), "", tr("Restart Explorer"), || Act::RestartExplorer);
            l.button(tr("Clear icon cache"), "", tr("Clear icon cache"), || Act::ClearIconCache);
            l.button(tr("Re-run welcome tour"), "", tr("Re-run welcome tour"), || Act::RerunTour);
        }
        Page::Look => {
            l.ui().read(topic::EDIT);
            l.section(tr("Looks gallery"));
            let cur_look = cfg.look.clone();
            let fallback_accent = l.st().accent;
            l.block(176.0, move |ui, mut area| {
                let c = ui.c;
                for (row_idx, chunk) in looks::PRESETS.chunks(3).enumerate() {
                    let row_r = area.cut_top(82.0);
                    if row_idx == 0 {
                        area.cut_top(10.0);
                    }
                    for (col_idx, (preset, card)) in chunk.iter().zip(row_r.columns(3, 10.0)).enumerate() {
                        let idx = row_idx * 3 + col_idx;
                        let mut expected = cur_look.clone();
                        looks::apply_preset(&mut expected, preset);
                        let active = expected == cur_look;
                        if ui.p.sees(card) {
                            ui.p.fill(card, 13.0, c.card);
                            if active {
                                ui.p.stroke(card, 13.0, 1.8, c.accent);
                            }
                            let mut inner = card.inset(10.0, 9.0);
                            let preview = inner.cut_top(38.0);
                            let dark_p = preset.theme != Theme::Light;
                            let acc = sheen_core::color::Color::parse(preset.accent).unwrap_or(fallback_accent);
                            let pal = sheen_core::color::Palette::new(dark_p, acc, preset.tint).lit(preset.light);
                            ui.p.fill_gradient(preview, 8.0, &[(0.0, pal.tint.0), (1.0, pal.tint.1)], false);
                            ui.p.stroke(preview, 8.0, 1.0, pal.rim);
                            let mini_pill = preview.center(46.0, 14.0);
                            ui.p.fill(mini_pill, 7.0, pal.card);
                            ui.p.circle(mini_pill.x + 8.0, mini_pill.cy(), 3.0, pal.accent);
                            ui.p.fill(rect(mini_pill.x + 15.0, mini_pill.cy() - 1.5, 22.0, 3.0), 1.5, pal.text.alpha(0.7));
                            inner.cut_top(6.0);
                            ui.center(tr(preset.name), inner, 12.0, if active { 600 } else { 400 }, if active { c.text } else { c.dim });
                        }
                        ui.spot(card, tr(preset.name), 13.0, Act::ApplyLookPreset(idx)).role = Role::Radio(active);
                    }
                }
            });

            l.section(tr("Glass"));
            l.pick(tr("Theme"), "", picks!(cfg.look.theme, look.theme; tr("Dark") => Theme::Dark, tr("Light") => Theme::Light, tr("Like Windows") => Theme::Auto));
            l.pick(
                tr("Background"),
                tr("Mixed is live only over windows"),
                picks!(cfg.look.glass, look.glass; tr("Live") => Glass::Live, tr("Mixed") => Glass::Mixed, tr("Wallpaper") => Glass::Wallpaper, tr("Solid") => Glass::Solid),
            );
            if matches!(cfg.look.glass, Glass::Live | Glass::Mixed) {
                l.toggle(
                    tr("See through Files and Task Manager"),
                    tr("Windows behind them shimmer through. A still picture is calmer and asks less of the graphics card"),
                    cfg.look.live_windows,
                    |c| c.look.live_windows ^= true,
                );
            }
            let tint = (cfg.look.tint - 0.05) / 0.9;
            let slider_ctl = 220.0f32.min((inner_w * 0.50).max(120.0)).min(inner_w);
            l.row(tr("Tint"), tr("How strongly the glass is coloured"), slider_ctl, move |ui, q| {
                let sw = slider_ctl.min(q.w);
                let r = rect(q.right() - sw, q.cy() - 15.0, sw, 30.0);
                ui.slider(r, tint, None, tr("Tint"), Slide::Tint);
            });
            let light = cfg.look.light;
            l.row(tr_ctx("Light|glass", "Light"), tr("Reflections follow the pointer"), slider_ctl, move |ui, q| {
                let sw = slider_ctl.min(q.w);
                let r = rect(q.right() - sw, q.cy() - 15.0, sw, 30.0);
                ui.slider(r, light, None, tr_ctx("Light|glass", "Light"), Slide::Light);
            });
            accent(l);
            l.field(tr("Typeface"), tr("Name of an installed font; empty for the system one"), Field::Font, "Segoe UI");
            l.pick(tr("UI density"), "", picks!(cfg.look.density, look.density; tr("Compact") => Density::Compact, tr("Balanced") => Density::Balanced, tr("Spacious") => Density::Spacious));
            l.toggle(tr("Adaptive contrast guard"), tr("Boosts glass contrast automatically over bright or dark backdrops"), cfg.look.adaptive_contrast, |c| c.look.adaptive_contrast ^= true);
            l.section(tr("Motion"));
            l.pick(
                tr("Character"),
                "",
                picks!(cfg.look.style, look.style;
                    tr("Calm") => MotionStyle::Calm,
                    tr("Crisp") => MotionStyle::Crisp,
                    tr("Springy") => MotionStyle::Springy,
                    tr("Expressive") => MotionStyle::Expressive
                ),
            );
            l.pick(tr("Speed"), "", picks!(cfg.look.speed, look.speed; tr("Relaxed") => MotionSpeed::Relaxed, tr("Normal") => MotionSpeed::Normal, tr("Snappy") => MotionSpeed::Snappy));
            l.toggle(tr("Rolling telemetry numbers"), tr("Animate changing digits in the clock, stats and HUD"), cfg.look.odometer, |c| c.look.odometer ^= true);
            l.toggle(tr("Adaptive battery & game motion"), tr("Steps down heavy glass effects during games or Battery Saver"), cfg.look.adaptive_motion, |c| c.look.adaptive_motion ^= true);
            l.toggle(tr("Liquid Glass edges"), tr("Adds a brighter, faintly tinted rim to the glass"), cfg.look.liquid_refraction, |c| c.look.liquid_refraction ^= true);
            l.toggle(tr("Optical blur transitions"), tr("Soft micro-blur when panels crossfade (uses extra GPU)"), cfg.look.blur_bridge, |c| c.look.blur_bridge ^= true);
            l.toggle(tr("Instant reduced motion"), tr("Skip opacity crossfades when Windows animations are off"), cfg.look.instant_reduced, |c| c.look.instant_reduced ^= true);
            l.toggle(tr("Scroll long titles"), "", cfg.look.marquee, |c| c.look.marquee ^= true);
            l.toggle(tr("Colour from the album cover"), "", cfg.look.album_colour, |c| c.look.album_colour ^= true);
            if !l.st().look.animations {
                l.note(tr("Animation effects are switched off in Windows, so everything appears at once here too."));
            }
            l.section(tr("Sound effects"));
            l.toggle(tr("Tactile sound effects"), tr("Subtle clicks on toggles, snaps and alerts"), cfg.look.sound_fx, |c| c.look.sound_fx ^= true);
            let sound_vol = cfg.look.sound_volume.clamp(0.0, 1.0);
            let sound_on = cfg.look.sound_fx;
            let sv_pct_w = 46.0;
            let sv_slider_w = (inner_w - sv_pct_w - 116.0).clamp(110.0, 196.0).min((inner_w - sv_pct_w - 8.0).max(40.0));
            let sv_ctl = (sv_slider_w + 8.0 + sv_pct_w).min(inner_w);
            l.row(tr("Sound volume"), "", sv_ctl, move |ui, q| {
                let sw = sv_slider_w.min((q.w - sv_pct_w - 8.0).max(40.0));
                let slider_r = rect(q.right() - sv_pct_w - 8.0 - sw, q.cy() - 14.0, sw, 28.0);
                ui.slider(slider_r, sound_vol, None, tr("Sound volume"), Slide::SoundVolume);
                let pct = format!("{}%", (sound_vol * 100.0).round() as u32);
                let col = if sound_on { ui.c.text } else { ui.c.dim };
                ui.tabular(&pct, rect(q.right() - sv_pct_w, q.y, sv_pct_w, q.h), 12.5, 500, col);
            });
        }
        Page::Bar => {
            l.ui().read(topic::ICONS | topic::CUSTOMIZE | topic::TILING | topic::HUD | topic::EDIT);
            l.section(tr("Position"));
            l.pick(tr("Place on the screen"), "", picks!(cfg.bar.edge, bar.edge; tr("Bottom") => Edge::Bottom, tr("Top") => Edge::Top));
            l.toggle(tr("On every screen"), "", cfg.bar.all_screens, |c| c.bar.all_screens ^= true);
            if cfg.bar.all_screens {
                l.pick(
                    tr("Open apps"),
                    tr("On the bar of each screen"),
                    picks!(cfg.bar.apps_on, bar.apps_on; tr("All") => AppsOn::Everywhere, tr("All on main") => AppsOn::MainAndOwn, tr("Only its own") => AppsOn::Own),
                );
            }
            l.toggle(tr("Floating panels"), tr("Open panels without moving the icons on the bar"), cfg.bar.floating_panels, |c| c.bar.floating_panels ^= true);
            l.pick(
                tr("Hide by itself"),
                tr("Touch the edge of the screen to bring it back"),
                picks!(cfg.bar.hide, bar.hide; tr("Never") => Hide::Never, tr("When in the way") => Hide::Covered, tr("Always") => Hide::Always),
            );
            match cfg.bar.hide {
                Hide::Never => l.toggle(tr("Keep space for the bar"), tr("Maximised windows end above it"), cfg.bar.reserve_space, |c| c.bar.reserve_space ^= true),
                Hide::Covered => l.note(tr("The bar leaves while a window reaches it. The pill still comes out for notifications, codes and the volume.")),
                Hide::Always => l.note(tr("The pill still comes out for notifications, codes and the volume.")),
            }
            l.section(tr("Islands"));
            l.button(tr("Customize Bar"), tr("Drag islands along the bar to arrange them."), tr("Customize Bar"), || Act::Open(What::Customize));
            l.button(tr("Tray icons"), "", tr("Choose"), || Act::Open(What::Quick(Quick::Tray)));
            for i in Island::ALL.iter().copied().filter(|i| !i.fixed() && *i != Island::Tray) {
                let on = cfg.bar.order.contains(&i);
                l.switch(island_name(i), "", on, move || Act::Set(Rc::new(move |c| if on { c.bar.order.retain(|x| *x != i) } else { c.bar.order.push(i) })));
            }
            if cfg.bar.order.contains(&Island::Disk) {
                l.pick(tr("On the disk island"), "", picks!(cfg.bar.disk, bar.disk; tr("Free space") => DiskShows::Free, tr("Activity") => DiskShows::Activity));
            }
            l.section(tr("Apps"));
            l.toggle(tr("Middle-click to close an app"), tr("Closes all its windows instead of opening a new one"), cfg.bar.middle_click_closes, |c| c.bar.middle_click_closes ^= true);
            l.toggle(tr("Scroll & middle-click gestures on the bar"), "", cfg.bar.bar_gestures, |c| c.bar.bar_gestures ^= true);
            let icon_size = cfg.bar.icon_size;
            let icon_slider_w = 132.0f32.min((inner_w * 0.35).max(96.0));
            let icon_ctl = (icon_slider_w + 8.0 + 58.0).min(inner_w);
            l.row(tr("App icon size"), "", icon_ctl, move |ui, q| {
                let sw = icon_slider_w.min((q.w - 66.0).max(40.0));
                let slider = rect(q.right() - 58.0 - 8.0 - sw, q.cy() - 14.0, sw, 28.0);
                let range = Bar::ICON_SIZE_MAX - Bar::ICON_SIZE_MIN;
                ui.slider(slider, (icon_size - Bar::ICON_SIZE_MIN) / range, None, tr("App icon size"), Slide::IconSize);
                let color = ui.c.text;
                ui.right(&format!("{} px", icon_size as u32), rect(q.right() - 58.0, q.y, 58.0, q.h), 12.5, 400, color);
            });
            l.toggle(tr("Magnify icons"), "", cfg.bar.magnify, |c| c.bar.magnify ^= true);
            l.toggle(tr("Show names while pointing"), "", cfg.bar.labels, |c| c.bar.labels ^= true);
            let peek = if cfg.bar.peek && !sheen_platform::peek::allowed() {
                tr("Switched off in Windows: turn on Enable Peek in its performance options")
            } else {
                tr("Rest on the preview of a window to see it in its place, also in Alt+Tab")
            };
            l.toggle(tr("Full-size previews"), peek, cfg.bar.peek, |c| c.bar.peek ^= true);
            l.toggle(tr("Badges and progress"), tr("What apps report: unread messages, how far a download is"), cfg.bar.badges, |c| c.bar.badges ^= true);
            for id in &cfg.bar.hidden_apps {
                let name = l.st().app_name(id);
                let k = id.clone();
                l.button(&name, tr("Hidden from the bar"), tr("Show again"), move || Act::Set(Rc::new(move |c| c.bar.hidden_apps.retain(|x| *x != k))));
            }
            l.section(tr("Window management"));
            l.toggle(tr("Drag-to-snap glass zones"), tr("Show translucent snap zones while dragging a window"), cfg.general.drag_snap_zones, |c| c.general.drag_snap_zones ^= true);
            l.pick(
                tr("Default tiling mode"),
                "",
                picks!(cfg.tiling.mode, tiling.mode; tr("Floating") => TileMode::Floating, tr("Master-Stack") => TileMode::MasterStack, tr("Scroll Strip") => TileMode::ScrollStrip),
            );
            let focus_dim_on = cfg.general.focus_dim || l.st().focus_dim_active;
            l.switch(tr("Focus spotlight dim"), tr("Softly dims inactive monitors and background windows"), focus_dim_on, || Act::FocusDimToggle);
            let hud_on = cfg.hud.enabled || l.st().hud_open;
            l.switch(tr("Performance HUD"), tr("Click-through glass stats overlay on screen"), hud_on, || Act::HudToggle);
            l.pick(
                tr("HUD corner"),
                "",
                picks!(cfg.hud.corner, hud.corner; tr("Top left") => HudCorner::TopLeft, tr("Top right") => HudCorner::TopRight, tr("Bottom left") => HudCorner::BottomLeft, tr("Bottom right") => HudCorner::BottomRight),
            );
            l.section(tr("Workspace sessions"));
            let ws_ctl = 280.0f32.min((inner_w * 0.58).max(176.0)).min(inner_w);
            l.row(tr("Save session"), tr("Snapshot open windows and positions"), ws_ctl, move |ui, q| {
                let ctl_w = ws_ctl.min(q.w);
                let mut r = rect(q.right() - ctl_w, q.cy() - 16.0, ctl_w, 32.0);
                let save_w = (ui.p.measure(tr("Save session"), 12.5, 600) + 22.0).clamp(84.0, 128.0).min((ctl_w * 0.55).max(60.0));
                ui.button(r.cut_right(save_w), None, tr("Save session"), Kind::Primary, Act::WorkspaceSave);
                r.cut_right(6.0);
                ui.field(r, Field::WorkspaceName, tr("Session name"), None, 12.5);
            });
            for ws in &cfg.workspaces {
                let name = ws.name.clone();
                let sub = plural(ws.windows.len() as u64, "window", "windows", ["okno", "okna", "okien"]);
                let name_restore = name.clone();
                let name_del = name.clone();
                let del_w = (l.ui().p.measure(tr("Delete"), 12.0, 600) + 20.0).clamp(64.0, 102.0);
                let rest_w = (l.ui().p.measure(tr("Restore"), 12.0, 600) + 20.0).clamp(68.0, 108.0);
                let row_ctl = (del_w + 6.0 + rest_w).min(inner_w);
                l.row(&name, &sub, row_ctl, move |ui, q| {
                    let mut r = rect(q.right() - row_ctl.min(q.w), q.cy() - 15.0, row_ctl.min(q.w), 30.0);
                    ui.button(r.cut_right(del_w.min(r.w)), None, tr("Delete"), Kind::Normal, Act::WorkspaceDelete(name_del.clone()));
                    r.cut_right(6.0);
                    ui.button(r.cut_right(rest_w.min(r.w)), None, tr("Restore"), Kind::Primary, Act::WorkspaceRestore(name_restore.clone()));
                });
            }
        }
        Page::Home => {
            l.section(tr("What the pill opens"));
            l.toggle(tr("Music"), "", cfg.home.media, |c| c.home.media ^= true);
            l.toggle(tr("Timer and focus"), "", cfg.home.timer, |c| c.home.timer ^= true);
            l.toggle(tr("Stash"), tr("Remembers what you copied"), cfg.home.stash, |c| c.home.stash ^= true);
            l.toggle(tr("To do"), "", cfg.home.todo, |c| c.home.todo ^= true);
            l.toggle(tr("Notifications"), "", cfg.home.notifications, |c| c.home.notifications ^= true);
            l.toggle(tr("Calendar"), "", cfg.home.calendar, |c| c.home.calendar ^= true);
            l.section(tr("Focus"));
            l.pick(tr("Length"), "", picks!(cfg.home.focus_minutes, home.focus_minutes; "15" => 15, "25" => 25, "45" => 45, "60" => 60, "90" => 90));
        }
        Page::Search => {
            l.ui().read(topic::EDIT | topic::SNIPPETS | topic::EXT | topic::SEARCH);
            l.section(tr("Search"));
            l.pick(
                tr("Search the web with"),
                "",
                picks!(cfg.search.engine, search.engine; "Google" => Engine::Google, "DuckDuckGo" => Engine::DuckDuckGo, "Bing" => Engine::Bing, "Brave" => Engine::Brave),
            );
            l.toggle(tr("Learn what I open"), tr("What you pick for a few letters comes first the next time"), cfg.search.learn, |c| c.search.learn ^= true);
            l.toggle(tr("Find files"), tr("Uses the index Windows already keeps"), cfg.search.files, |c| c.search.files ^= true);
            let mft_on = cfg.general.mft_search;
            let mft_ready = l.st().mft_ready;
            let mft_count = l.st().mft_count;
            let mft_badge = if mft_on && mft_ready { format!("{mft_count} {}", tr("indexed")) } else { tr("Uses Windows Search").to_string() };
            let mft_ok = mft_on && mft_ready;
            let mft_bw = (l.ui().p.measure(&mft_badge, 11.5, 600) + 16.0).clamp(76.0, 168.0);
            // It reads the disk itself, which takes an administrator.
            if !sheen_core::in_store() {
                l.row(tr("Instant NTFS search"), tr("Direct MFT file index when running as administrator"), (52.0 + mft_bw).min(inner_w), move |ui, q| {
                    let pad = row_pad(ui.st);
                    let full_card = q.inset(-pad, 0.0);
                    let bw = mft_bw.min((q.w - 52.0).max(0.0));
                    let br = rect(q.right() - 52.0 - bw, q.cy() - 12.0, bw, 24.0);
                    ui.p.fill(br, 8.0, if mft_ok { ui.c.good.alpha(0.2) } else { ui.c.track });
                    ui.center(&mft_badge, br.inset(6.0, 0.0), 11.5, 600, if mft_ok { ui.c.good } else { ui.c.dim });
                    ui.toggle(full_card, pad, ROW_RADIUS, mft_on, tr("Instant NTFS search"), Act::Set(Rc::new(|c| c.general.mft_search ^= true)));
                });
            }
            l.section(tr("Snippets"));
            l.toggle(tr("Global text snippets"), tr("Type triggers like ;email anywhere to expand"), cfg.general.snippets, |c| c.general.snippets ^= true);
            let snip_ctl = 340.0f32.min((inner_w * 0.64).max(196.0)).min(inner_w);
            l.row(tr("Add snippet"), tr("Trigger and expansion text"), snip_ctl, move |ui, q| {
                let ctl_w = snip_ctl.min(q.w);
                let mut r = rect(q.right() - ctl_w, q.cy() - 16.0, ctl_w, 32.0);
                let add_w = (ui.p.measure(tr("Add"), 12.5, 600) + 20.0).clamp(52.0, 76.0);
                ui.button(r.cut_right(add_w), None, tr("Add"), Kind::Primary, Act::SnippetAdd);
                r.cut_right(6.0);
                let trig_w = (r.w * 0.36).clamp(62.0, 108.0);
                let trig_r = r.cut_left(trig_w);
                r.cut_left(6.0);
                ui.field(trig_r, Field::SnippetTrigger, ";sig", None, 12.5);
                ui.field(r, Field::SnippetBody, tr("Expansion text"), None, 12.5);
            });
            let snippets = l.st().snippets.items.clone();
            for snip in snippets {
                let trig = snip.trigger.clone();
                let preview = snip.body.replace(['\r', '\n'], " ");
                let enabled = snip.enabled;
                let trig_tog = trig.clone();
                let trig_del = trig.clone();
                let del_w = (l.ui().p.measure(tr("Delete"), 12.0, 600) + 18.0).clamp(60.0, 96.0);
                let row_ctl = (del_w + 50.0).min(inner_w);
                l.row(&trig, &preview, row_ctl, move |ui, q| {
                    let dw = del_w.min(q.w);
                    ui.button(rect(q.right() - dw, q.cy() - 15.0, dw, 30.0), None, tr("Delete"), Kind::Normal, Act::SnippetDelete(trig_del.clone()));
                    let tog_r = rect(q.right() - dw - 50.0, q.y, 44.0, q.h);
                    ui.toggle(tog_r, 0.0, 12.0, enabled, &trig_tog, Act::SnippetToggle(trig_tog.clone()));
                });
            }
            l.section(tr("Extensions"));
            let ext_sub = plural(l.st().ext_manifests.len() as u64, "extension loaded", "extensions loaded", ["rozszerzenie załadowane", "rozszerzenia załadowane", "rozszerzeń załadowanych"]);
            l.toggle(tr("TOML extensions"), &ext_sub, cfg.general.extensions, |c| c.general.extensions ^= true);
            let ext_open_w = (l.ui().p.measure(tr("Open folder"), 12.5, 600) + 22.0).clamp(90.0, 144.0);
            let ext_rel_w = (l.ui().p.measure(tr("Reload"), 12.5, 600) + 22.0).clamp(68.0, 112.0);
            let ext_ctl = (ext_open_w + 6.0 + ext_rel_w).min(inner_w);
            l.row(tr("Extension scripts"), tr("Reload manifests or open the extensions folder"), ext_ctl, move |ui, q| {
                let mut r = rect(q.right() - ext_ctl.min(q.w), q.cy() - 15.0, ext_ctl.min(q.w), 30.0);
                ui.button(r.cut_right(ext_open_w.min(r.w)), None, tr("Open folder"), Kind::Normal, Act::ExtOpenFolder);
                r.cut_right(6.0);
                ui.button(r.cut_right(ext_rel_w.min(r.w)), None, tr("Reload"), Kind::Normal, Act::ExtReload);
            });
            l.section(tr("Start"));
            l.toggle(tr("Show recent files"), tr("In Start, and with a right-click on an app"), cfg.search.recent, |c| c.search.recent ^= true);
            l.toggle(tr("Show all apps"), tr("Without them only the pinned ones; search still finds everything"), cfg.search.all_apps, |c| c.search.all_apps ^= true);
            l.section(tr("Good to know"));
            l.note(tr("Type a sum to calculate it, “timer 10” to start a timer, “yt”, “gh”, “wiki” or “maps” and a few words to search there."));
        }
        Page::Alerts => {
            l.ui().read(topic::LIMITS | topic::NOTES | topic::ICONS | topic::EDIT | topic::LIVE_OPS | topic::GUARD);
            l.section(tr("Notifications"));
            l.toggle(tr("Do not disturb"), tr("New ones wait quietly in the home panel"), cfg.alerts.do_not_disturb, |c| c.alerts.do_not_disturb ^= true);
            l.toggle(tr("Show in the pill"), "", cfg.alerts.in_pill, |c| c.alerts.in_pill ^= true);
            l.toggle(tr("Live downloads in the pill"), tr("Shows active browser download progress in the pill"), cfg.general.live_downloads, |c| c.general.live_downloads ^= true);
            l.pick(tr("For how long"), "", picks!(cfg.alerts.seconds, alerts.seconds; "4 s" => 4, "6 s" => 6, "10 s" => 10, "20 s" => 20));
            l.toggle(tr("Offer login codes"), tr("A code from a message is one click from the clipboard"), cfg.alerts.codes, |c| c.alerts.codes ^= true);
            l.toggle(tr("Screenshots"), tr("They wait in the pill for a moment, to be dragged where you need them"), cfg.alerts.shots, |c| c.alerts.shots ^= true);
            l.section(tr("System guard"));
            l.toggle(tr("Runaway process guard"), tr("Alerts when a background app spikes CPU or RAM"), cfg.general.runaway_guard, |c| c.general.runaway_guard ^= true);
            let cur_ram = cfg.general.runaway_ram_gb;
            l.pick(tr("RAM threshold"), "", move || {
                [4.0f32, 6.0, 8.0, 12.0, 16.0]
                    .into_iter()
                    .map(|gb| (format!("{} GB", gb as u32), (cur_ram - gb).abs() < 0.25, Rc::new(move |c: &mut Config| c.general.runaway_ram_gb = gb) as Change))
                    .collect()
            });
            let cur_cpu = cfg.general.runaway_cpu_pct;
            l.pick(tr("CPU threshold"), "", move || {
                [70.0f32, 80.0, 85.0, 90.0, 95.0]
                    .into_iter()
                    .map(|pct| (format!("{}%", pct as u32), (cur_cpu - pct).abs() < 1.0, Rc::new(move |c: &mut Config| c.general.runaway_cpu_pct = pct) as Change))
                    .collect()
            });
            l.toggle(tr("Foreground balance"), tr("Gently trims noisy background processes while you work"), cfg.general.foreground_balance, |c| c.general.foreground_balance ^= true);
            l.toggle(tr("Auto-trim RAM"), tr("Automatically free standby working-set memory when RAM usage gets high"), cfg.general.auto_trim_ram, |c| c.general.auto_trim_ram ^= true);
            let cur_trim = cfg.general.auto_trim_ram_pct;
            l.pick(tr("Auto-trim threshold"), "", move || {
                [75u8, 80, 85, 90].into_iter().map(|pct| (format!("{pct}%"), cur_trim == pct, Rc::new(move |c: &mut Config| c.general.auto_trim_ram_pct = pct) as Change)).collect()
            });
            l.section(tr("VIP and mute rules"));
            let rule_add_ctl = 340.0f32.min((inner_w * 0.64).max(196.0)).min(inner_w);
            l.row(tr("Add notification rule"), tr("Filter by app name or keyword"), rule_add_ctl, move |ui, q| {
                let ctl_w = rule_add_ctl.min(q.w);
                let mut r = rect(q.right() - ctl_w, q.cy() - 16.0, ctl_w, 32.0);
                let add_w = (ui.p.measure(tr("Add"), 12.5, 600) + 20.0).clamp(52.0, 76.0);
                ui.button(r.cut_right(add_w), None, tr("Add"), Kind::Primary, Act::NotifyRuleAdd);
                r.cut_right(6.0);
                let app_w = (r.w * 0.44).clamp(70.0, 124.0);
                let app_r = r.cut_left(app_w);
                r.cut_left(6.0);
                ui.field(app_r, Field::NotifyRuleApp, tr("App"), None, 12.5);
                ui.field(r, Field::NotifyRuleKw, tr("Keyword"), None, 12.5);
            });
            for (idx, rule) in cfg.notify_rules.iter().enumerate() {
                let title = match (rule.app.trim(), rule.keyword.trim()) {
                    ("", "") => tr("Rule").to_string(),
                    (a, "") => a.to_string(),
                    ("", k) => k.to_string(),
                    (a, k) => format!("{a} · {k}"),
                };
                let sub = if rule.vip {
                    tr("VIP (breaks Do not disturb)")
                } else if rule.mute {
                    tr("Muted")
                } else {
                    tr("Allow")
                };
                let is_vip = rule.vip;
                let mode_lbl = if is_vip { tr("VIP") } else { tr("Mute") };
                let del_w = (l.ui().p.measure(tr("Delete"), 12.0, 600) + 18.0).clamp(60.0, 96.0);
                let mode_w = (l.ui().p.measure(mode_lbl, 12.0, 600) + 20.0).clamp(56.0, 96.0);
                let row_ctl = (del_w + 6.0 + mode_w).min(inner_w);
                l.row(&title, sub, row_ctl, move |ui, q| {
                    let mut r = rect(q.right() - row_ctl.min(q.w), q.cy() - 15.0, row_ctl.min(q.w), 30.0);
                    ui.button(r.cut_right(del_w.min(r.w)), None, tr("Delete"), Kind::Normal, Act::NotifyRuleDelete(idx));
                    r.cut_right(6.0);
                    ui.button(
                        r.cut_right(mode_w.min(r.w)),
                        None,
                        mode_lbl,
                        if is_vip { Kind::Primary } else { Kind::Normal },
                        Act::Set(Rc::new(move |c| {
                            if let Some(r) = c.notify_rules.get_mut(idx) {
                                r.vip = !is_vip;
                                r.mute = is_vip;
                            }
                        })),
                    );
                });
            }
            l.section("T3 Code");
            let t3_sub = if l.st().found.t3.is_some() { tr("The pill tells, a click opens the thread") } else { tr("T3 Code is not on this computer") };
            l.pick(tr("Agents"), t3_sub, picks!(cfg.alerts.agents, alerts.agents; tr("Off") => Agents::Off, tr("When needed") => Agents::Needed, tr("Also when done") => Agents::All));
            l.section(tr("From other programs"));
            for id in &cfg.alerts.muted {
                let name = l.st().app_name(id);
                let k = id.clone();
                l.button(&name, tr("Muted"), tr("Unmute"), move || Act::Set(Rc::new(move |c| c.alerts.muted.retain(|x| *x != k))));
            }
            if l.st().notes_denied {
                l.button(tr("Windows is not sharing notifications"), tr("Allow access in Windows settings"), tr("Open settings"), || Act::Url("ms-settings:privacy-notifications".into()));
            }
            l.button(tr("Windows shows its own banners too"), tr("You can switch them off there"), tr("Open settings"), || Act::Url("ms-settings:notifications".into()));
        }
        Page::Keys => {
            l.ui().read(topic::CUSTOMIZE);
            l.section(tr("Taken over from Windows"));
            l.toggle(tr("Windows key"), tr("Start, Win+1–9, Win+A, Win+B, Win+S"), cfg.general.win_key, |c| c.general.win_key ^= true);
            if cfg.general.win_key || cfg.general.win_key_bar_only {
                l.toggle(tr("Windows key shows taskbar only"), tr("Reveal the bar without opening Start and search"), cfg.general.win_key_bar_only, |c| c.general.win_key_bar_only ^= true);
            }
            l.toggle("Alt+Tab", tr("Live window switcher; type to filter, Del closes"), cfg.general.alt_tab, |c| c.general.alt_tab ^= true);
            l.toggle(tr("Volume keys"), tr("The pill shows the volume instead of the Windows bubble"), cfg.general.media_keys, |c| c.general.media_keys ^= true);
            l.toggle(
                "Win+V",
                if cfg.feeds.clipboard { tr("What you copied, with pictures and a search") } else { tr("Needs “Remember what I copy”, under Privacy") },
                cfg.general.clips_key,
                |c| c.general.clips_key ^= true,
            );
            l.toggle("Win+E", tr("Opens Files, and so do folders and “Show in folder” here"), cfg.general.files_app, |c| c.general.files_app ^= true);
            l.toggle("Ctrl+Shift+Esc", tr("Opens our Task Manager instead of the one of Windows"), cfg.general.tasks_app, |c| c.general.tasks_app ^= true);
            let tasks_everywhere = l.st().tasks_everywhere;
            if !sheen_core::in_store() && (cfg.general.tasks_app || tasks_everywhere) {
                l.switch(tr("Our Task Manager everywhere"), tr("From Ctrl+Alt+Del and other programs too; needs an administrator"), tasks_everywhere, move || Act::TasksEverywhere(!tasks_everywhere));
            }
            let elevated_on = l.st().elevated_running || l.st().elevated_task;
            let elevated_sub = if l.st().elevated_running {
                tr("Running as administrator — Windows key works in games and admin apps with no Start flash")
            } else {
                tr("Intercepts the Windows key in games and admin apps with no Start flash; needs an administrator")
            };
            if !sheen_core::in_store() {
                l.switch(tr("Run as administrator"), elevated_sub, elevated_on, move || Act::ElevatedMode(!elevated_on));
            }
            l.section(tr("All shortcuts"));
            let conflicts = cfg.hotkeys.conflicts();
            let recording = l.st().recording_hotkey.clone();
            let labels = [
                ("start", tr("Start and search")),
                ("switcher", tr("Switch windows")),
                ("clipboard", tr("What you copied")),
                ("files", tr("Files")),
                ("tasks", tr("Task Manager")),
                ("quick", tr("Quick settings")),
                ("home", tr("Home panel")),
                ("search", tr("Search")),
                ("shortcuts", tr("Shortcuts")),
                ("mic_mute", tr("Mute mic")),
                ("snap_left", tr("Left half")),
                ("snap_right", tr("Right half")),
                ("snap_up", tr("Top half")),
                ("snap_down", tr("Bottom half")),
                ("ocr", tr("Screen OCR")),
                ("eyedropper", tr("Eyedropper")),
                ("paste_plain", tr("Paste plain text")),
                ("pin_top", tr("Always on top")),
                ("pip", tr("Picture-in-Picture")),
                ("hud", tr("Performance HUD")),
                ("tile_toggle", tr("Toggle tiling mode")),
                ("tile_scroll_left", tr("Scroll strip left")),
                ("tile_scroll_right", tr("Scroll strip right")),
            ];
            for (slot, val) in cfg.hotkeys.entries() {
                let title = labels.iter().find(|x| x.0 == slot).map_or(slot, |x| x.1);
                let has_conflict = conflicts.iter().any(|(a, b, _)| *a == slot || *b == slot);
                let is_rec = recording.as_deref() == Some(slot);
                let is_none = val.trim().is_empty();
                let cap = if is_rec {
                    tr("Press key (Esc: None)").to_string()
                } else if is_none {
                    tr("None").to_string()
                } else {
                    val.to_string()
                };
                let sub = if has_conflict { tr("Shortcut conflict") } else { "" };
                let slot_owned = slot.to_string();
                let clear_slot = slot.to_string();
                let alt_clear_slot = slot.to_string();
                let show_clear = !is_rec && !is_none;
                let clear_w = if show_clear { 26.0 } else { 0.0 };
                let clear_gap = if show_clear { 6.0 } else { 0.0 };
                let key_w = (l.ui().p.measure(&cap, 12.5, 600) + 22.0).max(80.0);
                let cw = if has_conflict { l.ui().p.measure(tr("Shortcut conflict"), 11.0, 600) + 14.0 } else { 0.0 };
                let right_w = key_w + clear_gap + clear_w;
                let row_ctl = (if has_conflict { right_w + 8.0 + cw } else { right_w }).min(inner_w);
                l.row(title, sub, row_ctl, move |ui, q| {
                    let clr_total = if show_clear && q.w > clear_w + 64.0 { clear_w + clear_gap } else { 0.0 };
                    let w = key_w.min((q.w - clr_total).max(48.0));
                    let pill_right = q.right() - clr_total;
                    if has_conflict && pill_right - w > q.x + 24.0 {
                        let c_w = cw.min((pill_right - w - q.x - 8.0).max(0.0));
                        let cr = rect(pill_right - w - 8.0 - c_w, q.cy() - 11.0, c_w, 22.0);
                        ui.p.fill(cr, 7.0, ui.c.warn.alpha(0.2));
                        ui.center(tr("Shortcut conflict"), cr.inset(4.0, 0.0), 11.0, 600, ui.c.warn);
                    }
                    let r = rect(pill_right - w, q.cy() - 14.0, w, 28.0);
                    ui.p.fill(r, 8.0, if is_rec { ui.c.accent } else { ui.c.track });
                    let ink = if is_rec {
                        ui.c.on_accent
                    } else if is_none {
                        ui.c.faint
                    } else {
                        ui.c.text
                    };
                    ui.center(&cap, r.inset(6.0, 0.0), 12.5, 600, ink);
                    let spot = ui.spot(r, title, 8.0, Act::RecordHotkey(if is_rec { None } else { Some(slot_owned) }));
                    if !is_none {
                        spot.alt = Act::Set(Rc::new(move |c| {
                            c.hotkeys.set_slot(&alt_clear_slot, String::new());
                        }));
                    }
                    if clr_total > 0.0 {
                        let cr = rect(q.right() - clear_w, q.cy() - 13.0, clear_w, 26.0);
                        let cb = ui.icon_button(
                            cr,
                            g::CLOSE,
                            tr("Clear shortcut"),
                            Act::Set(Rc::new(move |c| {
                                c.hotkeys.set_slot(&clear_slot, String::new());
                            })),
                        );
                        cb.tip = Some(tr("Clear shortcut").into());
                    }
                });
            }
            l.button(tr("Shortcuts"), "", tr("Reset shortcuts"), || Act::ResetHotkeys);
            l.note(tr("While a window that runs as administrator is in front, Windows keeps these keys to itself."));
        }
        Page::Ai => {
            l.ui().read(topic::LIMITS | topic::EDIT | topic::HEALTH);
            let ai_st = l.st().ai_status.clone();
            l.section(tr("Where the numbers come from"));
            {
                let (badge, ok) = ai_badge(ai_st.t3);
                let sub = match l.st().found.t3 {
                    Some(n) => format!("{badge} · {} {}", tr("Found:"), plural(n as u64, "account with limits", "accounts with limits", ["konto z limitami", "konta z limitami", "kont z limitami"])),
                    None => format!("{badge} · {}", tr("Not on this PC. It knows the limits of all accounts you use in it")),
                };
                if l.st().found.t3.is_some() {
                    l.toggle("T3 Code", &sub, cfg.ai.t3, |c| c.ai.t3 ^= true);
                } else if ai_st.t3 == AiProviderStatus::NeedsSignIn {
                    let t3_id = l.st().t3().map(|a| a.id.clone());
                    l.button("T3 Code", &sub, tr("Open"), move || match t3_id {
                        Some(id) => Act::Launch(id),
                        None => Act::Open(What::Widget(Island::Ai)),
                    });
                } else {
                    let bw = (l.ui().p.measure(badge, 11.5, 600) + 16.0).min(160.0);
                    l.row("T3 Code", &sub, bw, move |ui, q| {
                        let w = bw.min(q.w);
                        let br = rect(q.right() - w, q.cy() - 12.0, w, 24.0);
                        ui.p.fill(br, 8.0, if ok { ui.c.good.alpha(0.2) } else { ui.c.track });
                        ui.center(badge, br.inset(6.0, 0.0), 11.5, 600, if ok { ui.c.good } else { ui.c.dim });
                    });
                }
            }
            {
                let (badge, ok) = ai_badge(ai_st.claude);
                if l.st().claude_ready && ok {
                    let bw = (l.ui().p.measure(badge, 11.5, 600) + 16.0).min(160.0);
                    l.row("Claude Code", &format!("{badge} · {}", tr("Connected: limits update while you use it")), bw, move |ui, q| {
                        let w = bw.min(q.w);
                        let br = rect(q.right() - w, q.cy() - 12.0, w, 24.0);
                        ui.p.fill(br, 8.0, ui.c.good.alpha(0.2));
                        ui.center(badge, br.inset(6.0, 0.0), 11.5, 600, ui.c.good);
                    });
                } else if l.st().claude_ready {
                    l.button("Claude Code", &format!("{} · {}", tr("Hook ready"), tr("Limits appear after a turn in Claude Code CLI")), tr("Open Claude"), || Act::ClaudeSetup);
                } else {
                    l.button("Claude Code", &format!("{badge} · {}", tr("Reads your limits from its status line, never your account")), tr("Connect"), || Act::ClaudeSetup);
                }
            }
            let (agy_badge, _) = ai_badge(ai_st.antigravity);
            let sub = match l.st().found.antigravity {
                _ if !cfg.ai.antigravity => format!("{agy_badge} · {}", tr("Asks the command line tool of Antigravity")),
                None => format!("{agy_badge} · {}", tr("Needs agy, the command line tool of Antigravity")),
                Some(0) => format!("{agy_badge} · {}", tr("No limits in there")),
                Some(n) => format!("{agy_badge} · {}", plural(n as u64, "account with limits", "accounts with limits", ["konto z limitami", "konta z limitami", "kont z limitami"])),
            };
            l.toggle("Gemini, Antigravity", &sub, cfg.ai.antigravity, |c| c.ai.antigravity ^= true);
            let (cdx_badge, _) = ai_badge(ai_st.codex);
            l.toggle("Codex", &format!("{cdx_badge} · {}", tr("Reads what it writes down on this PC")), cfg.ai.codex, |c| c.ai.codex ^= true);
            for (i, s) in cfg.ai.sources.iter().enumerate() {
                let name = if s.starts_with("https://") { short_url(s) } else { sheen_platform::util::file_stem(s) };
                let sub = match l.st().found.own.get(i) {
                    Some(0) => tr("No limits in there").to_string(),
                    Some(n) => plural(*n as u64, "account with limits", "accounts with limits", ["konto z limitami", "konta z limitami", "kont z limitami"]),
                    None => String::new(),
                };
                let gone = s.clone();
                l.button(&name, &sub, tr("Remove"), move || Act::Set(Rc::new(move |c| c.ai.sources.retain(|x| *x != gone))));
            }
            l.field(tr("Something else"), tr("A JSON file or an https:// address"), Field::Limits, "C:\\…\\limits.json");
            l.button(tr("Example of such a file"), tr("Any program or script can write one"), tr("Copy"), || Act::Copy(EXAMPLE.into()));
            let accounts = l.st().accounts.clone();
            if !accounts.is_empty() {
                l.section(tr("Accounts"));
                let now_utc = utc(l.st());
                for (p, seat) in accounts.iter().zip(seats(&cfg.ai, &accounts)) {
                    let used = p.main(cfg.ai.number, now_utc).map_or(String::new(), |w| limit(&cfg.ai, w.used));
                    let sub = if p.maker == p.name { used } else { format!("{}, {used}", p.maker) };
                    let id = p.id.clone();
                    let name = p.name.clone();
                    l.pick(&name, &sub, move || {
                        let to = |s: Seat| -> Change {
                            let id = id.clone();
                            Rc::new(move |c: &mut Config| {
                                c.ai.accounts.insert(id.clone(), s);
                            })
                        };
                        [(tr("On the bar"), Seat::Bar), (tr("In the panel"), Seat::Panel), (tr("Hidden"), Seat::Hidden)].map(|(n, s)| (n.to_string(), seat == s, to(s))).to_vec()
                    });
                }
            }
            l.section(tr("On the bar"));
            l.pick(
                tr("How much to show"),
                tr("A click always shows everything"),
                picks!(cfg.ai.detail, ai.detail; tr("Only rings") => Detail::Rings, tr("Numbers") => Detail::Numbers, tr("Names too") => Detail::Names),
            );
            l.pick(tr("Numbers and rings show"), "", picks!(cfg.ai.count, ai.count; tr("What is left") => Count::Left, tr("What is used") => Count::Used));
            l.pick(tr("Which limit"), "", picks!(cfg.ai.number, ai.number; tr("The most used") => Number::Fullest, tr("Session") => Number::Session, tr("Week") => Number::Week));
            let on = cfg.bar.order.contains(&Island::Ai);
            l.switch(tr("Show this island"), "", on, move || Act::Set(Rc::new(move |c| if on { c.bar.order.retain(|x| *x != Island::Ai) } else { c.bar.order.push(Island::Ai) })));
            l.section(tr("Notifications"));
            l.toggle(tr("Tell me about my limits"), tr("When one is nearly used up, and when it is back"), cfg.ai.warn, |c| c.ai.warn ^= true);
        }
        Page::Feeds => {
            l.ui().read(topic::EDIT | topic::WEATHER | topic::HEALTH);
            l.section(tr("Weather"));
            match &cfg.weather.town {
                Some(t) => l.button(&t.name, &t.region, tr("Remove"), || Act::Set(Rc::new(|c| c.weather.town = None))),
                None => {
                    l.field(tr("Town"), tr("Weather comes from Open-Meteo once you choose one"), Field::Town, tr("Search for a town"));
                    let detecting = l.st().city_detecting;
                    l.button(tr("Detect my city"), "", if detecting { "..." } else { tr("Detect my city") }, || Act::DetectCity);
                    let towns = l.st().towns.clone();
                    for t in towns.into_iter().take(6) {
                        l.button(&t.name.clone(), &t.region.clone(), tr("Choose"), move || Act::Town(t));
                    }
                }
            }
            l.pick(tr("Units"), "", picks!(cfg.weather.units, weather.units; "°C" => Units::Celsius, "°F" => Units::Fahrenheit));
            l.section(tr("Calendars"));
            l.note(tr("Private .ics address from Google, Outlook or Apple"));
            for (i, u) in cfg.feeds.calendars.iter().enumerate() {
                let status = l.st().ics_status.iter().find(|(url, _)| url == u).map(|(_, res)| match res {
                    Ok(n) => format!("Loaded {n} events"),
                    Err(e) => e.clone(),
                });
                let sub = status.as_deref().unwrap_or(tr("Refreshes every half hour"));
                l.button(&short_url(u), sub, tr("Remove"), move || {
                    Act::Set(Rc::new(move |c| {
                        if i < c.feeds.calendars.len() {
                            c.feeds.calendars.remove(i);
                        }
                    }))
                });
            }
            l.field(tr("Add a calendar"), tr("Only addresses that start with https:// work"), Field::Calendar, "https://…");
            l.section(tr("Accounts"));
            l.field("GitHub", tr("Shows public contributions of this user"), Field::Github, tr("User name"));
        }
        Page::Privacy => {
            l.section(tr("What stays here"));
            l.note(tr("There is no account and no tracking. Notes, codes, clipboard and screen time live in one folder on this PC and are never sent anywhere."));
            l.toggle(tr("Remember what I copy"), tr("Passwords from password managers are always skipped"), cfg.feeds.clipboard, |c| c.feeds.clipboard ^= true);
            if !l.st().habits.is_empty() {
                l.button(tr("What Start has learned"), tr("Which apps you open, and the letters you type for them"), tr("Forget it"), || Act::ForgetHabits);
            }
            l.section(tr("What goes online"));
            l.note(tr("GitHub is asked for new versions, unless you switch that off. The rest only if you switch it on: weather (Open-Meteo), calendars at the addresses you add, public contributions from GitHub. Web searches open in your browser."));
            l.button(tr("Your data"), "", tr("Open folder"), || Act::Url(sheen_platform::util::data_dir().to_string_lossy().into_owned()));
        }
        Page::About => {
            l.ui().read(topic::UPDATE);
            l.section(sheen_core::APP);
            let u = &l.st().update;
            let title = format!("{} {}", tr("Version"), Version::own());
            let last = || u.looked.map_or(String::new(), |t| format!("{} {}", tr("looked at"), l.st().clock(minutes(t))));
            match (&u.stage, u.newer()) {
                _ if sheen_core::in_store() => l.row(&title, tr("The Microsoft Store keeps it up to date"), 0.0, |_, _| {}),
                (Stage::Fetching(_) | Stage::Ready, _) => l.row(&title, tr("Fetching the new version"), 0.0, |_, _| {}),
                (_, Some(r)) => {
                    let msg = tr("Sheen {} is here").replace("{}", &r.version.to_string());
                    l.button(&title, &msg, tr("See what is new"), || Act::Open(What::Update));
                }
                (Stage::Looking, _) => l.row(&title, tr("Looking for a new version…"), 0.0, |_, _| {}),
                (Stage::Failed(e), _) => {
                    let e = e.clone();
                    l.button(&title, &e, tr("Look again"), || Act::LookForUpdate);
                }
                (Stage::Rest, None) if u.looked.is_some() => l.button(&title, &format!("{} · {}", tr("This is the newest version"), last()), tr("Look again"), || Act::LookForUpdate),
                (Stage::Rest, None) => l.button(&title, "", tr("Look for a new one"), || Act::LookForUpdate),
            }
            if !sheen_core::in_store() {
                l.toggle(tr("Look for new versions"), tr("Asks GitHub every two hours"), cfg.general.updates, |c| c.general.updates ^= true);
            }
            if cfg.general.updates && !sheen_core::in_store() {
                l.toggle(tr("Install updates by itself"), tr("Waits until you have left mouse and keyboard alone for a minute"), cfg.general.install_updates, |c| c.general.install_updates ^= true);
            }
            l.note(tr("Built on Smooth by fursonek. Free software under the GPL 3.0 licence. An independent project, not connected with Microsoft."));
            l.button(tr("Quit"), tr("The Windows taskbar comes back at once"), tr("Quit"), || Act::Quit);
        }
    }
    if !matches!(p, Page::Everyday | Page::About) {
        l.section("");
        l.button(tr("Reset this page"), "", tr("Reset this page"), move || Act::ResetSettingsPage(p));
    }
}

/// Limits from anywhere, in the format of `usage::own`.
const EXAMPLE: &str = r#"{"name": "Budget", "windows": [{"label": "Tokens", "used": 40, "of": 200, "resets_at": "2027-02-01", "minutes": 43200}]}"#;

fn accent<'a, 'p: 'a>(l: &mut impl Sink<'a, 'p>) {
    let cur = l.st().cfg.look.accent.clone();
    let win_accent = l.st().look.accent;
    let fallback_accent = l.st().accent;
    let inner_w = (l.w() - 2.0 * row_pad(l.st())).max(0.0);
    let ctl = 321.0f32.min((inner_w * 0.62).max(160.0)).min(inner_w);
    l.row(tr("Accent"), tr("Automatic follows the wallpaper"), ctl, move |ui, q| {
        let c = ui.c;
        let choices = ["", "windows", "#7aa2f7", "#a78bfa", "#f472b6", "#fb7185", "#fb923c", "#facc15", "#4ade80", "#2dd4bf"];
        let step = (ctl / choices.len() as f32).min(31.0);
        let side = (step - 5.0).clamp(14.0, 26.0);
        let mut x = q.right();
        for hex in choices.iter().rev() {
            let r = rect(x - side - 2.0, q.cy() - side / 2.0, side, side);
            x -= step;
            if ui.p.sees(r) {
                let letter = match *hex {
                    "" => "A",
                    "windows" => "W",
                    _ => "",
                };
                let own = win_accent.filter(|_| *hex == "windows").map(|c| sheen_core::color::readable(sheen_core::color::rgb(c)));
                let col = own.or(sheen_core::color::Color::parse(hex)).unwrap_or(fallback_accent);
                ui.p.circle(r.cx(), r.cy(), side * (10.0 / 26.0), col);
                if !letter.is_empty() {
                    ui.center(letter, r, 11.0, 600, sheen_core::color::rgb(0x101014));
                }
                if *hex == cur {
                    ui.p.ring(r.cx(), r.cy(), side * (12.6 / 26.0), 1.8, 1.0, c.text, c.text);
                }
            }
            let v = hex.to_string();
            let name = match *hex {
                "" => tr("Automatic"),
                "windows" => tr("As in Windows"),
                _ => hex,
            };
            ui.spot(r, name, 13.0, Act::Set(Rc::new(move |c| c.look.accent = v.clone()))).role = Role::Radio(*hex == cur);
        }
    });
}

fn short_url(u: &str) -> String {
    let host = u.split("//").nth(1).unwrap_or(u).split('/').next().unwrap_or(u);
    format!("{host}/…")
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// The language belongs to the whole process. A test that draws or changes it holds this meanwhile.
    pub static SETTINGS_I18N_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    struct PolishGuard(bool);
    impl PolishGuard {
        fn set(on: bool) -> Self {
            let prev = sheen_core::i18n::polish();
            sheen_core::i18n::set_polish(on);
            Self(prev)
        }
    }
    impl Drop for PolishGuard {
        fn drop(&mut self) {
            sheen_core::i18n::set_polish(self.0);
        }
    }

    #[test]
    fn v2_settings_pages_emit_all_expected_controls_and_fields() {
        let _i18n_lock = SETTINGS_I18N_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _pl = PolishGuard::set(false);
        std::thread::spawn(|| {
            use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT};
            let opts = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
            let _dq = unsafe { CreateDispatcherQueueController(opts) }.expect("dispatcher queue");
            let gfx = sheen_compose::Gfx::new().expect("gfx");
            let look = sheen_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false, accent: None, text: 1.0, contrast: None };
            let mut st = State::new(Default::default(), look);
            st.cfg.workspaces.push(WorkspaceSessionCfg { name: "Focus".into(), ..Default::default() });
            st.snippets.items.push(sheen_core::snippets::Snippet { trigger: ";sig".into(), title: "Sig".into(), body: "Best".into(), enabled: true });
            st.cfg.notify_rules.push(NotifyRuleCfg { app: "Discord".into(), keyword: "urgent".into(), vip: true, mute: false });
            st.mft_ready = true;
            st.mft_count = 42_000;
            let ctx = Ctx { apps: 4, monitor: 1, w: 1280.0, h: 800.0 };
            let body_w = W - NAV - 52.0;

            let render_page = |st: &State, pg: Page| -> Out {
                let mut out = Out::default();
                gfx.offscreen(body_w.ceil() as u32, 2400, 1.0, |p| {
                    let mut ui = Ui::new(p, st, ctx);
                    body(&mut ui, pg);
                    out = ui.out;
                })
                .expect("offscreen");
                out
            };

            let look_out = render_page(&st, Page::Look);
            assert!(look_out.spots.iter().any(|s| s.label == tr("Compact")));
            assert!(look_out.spots.iter().any(|s| s.label == tr("Spacious")));
            assert!(look_out.spots.iter().any(|s| s.label == tr("Adaptive contrast guard")));
            assert!(look_out.spots.iter().any(|s| s.label == tr("Tactile sound effects")));
            assert!(look_out.spots.iter().any(|s| matches!(s.act, Act::Slide(Slide::SoundVolume)) && s.role == Role::Slider), "Sound volume must be a real draggable Slide::SoundVolume slider");

            // Verify UI density changes actual Settings layout metrics.
            let balanced_h = card_h(&st, "");
            let mut st_compact = State::new(Default::default(), look);
            st_compact.cfg.look.density = Density::Compact;
            let mut st_spacious = State::new(Default::default(), look);
            st_spacious.cfg.look.density = Density::Spacious;
            assert!(card_h(&st_compact, "") < balanced_h);
            assert!(card_h(&st_spacious, "") > balanced_h);

            let bar_out = render_page(&st, Page::Bar);
            assert!(bar_out.spots.iter().any(|s| s.label == tr("Keep space for the bar")));
            assert!(bar_out.spots.iter().any(|s| s.label == tr("Drag-to-snap glass zones")));
            assert!(bar_out.spots.iter().any(|s| s.label == tr("Scroll Strip")));
            assert!(bar_out.spots.iter().any(|s| matches!(s.act, Act::FocusDimToggle)));
            assert!(bar_out.spots.iter().any(|s| matches!(s.act, Act::HudToggle)));
            assert!(bar_out.spots.iter().any(|s| s.label == tr("Top right")));
            assert!(bar_out.spots.iter().any(|s| matches!(s.act, Act::WorkspaceSave)));
            assert!(bar_out.spots.iter().any(|s| matches!(&s.act, Act::WorkspaceRestore(n) if n == "Focus")));
            assert!(bar_out.spots.iter().any(|s| matches!(&s.act, Act::WorkspaceDelete(n) if n == "Focus")));
            assert!(bar_out.edits.iter().any(|(f, _, _)| *f == Field::WorkspaceName));

            let search_out = render_page(&st, Page::Search);
            assert!(search_out.spots.iter().any(|s| s.label == tr("Instant NTFS search")));
            assert!(search_out.spots.iter().any(|s| s.label == tr("Global text snippets")));
            assert!(search_out.spots.iter().any(|s| matches!(s.act, Act::SnippetAdd)));
            assert!(search_out.spots.iter().any(|s| matches!(&s.act, Act::SnippetToggle(t) if t == ";sig")));
            assert!(search_out.spots.iter().any(|s| matches!(&s.act, Act::SnippetDelete(t) if t == ";sig")));
            assert!(search_out.edits.iter().any(|(f, _, _)| *f == Field::SnippetTrigger));
            assert!(search_out.edits.iter().any(|(f, _, _)| *f == Field::SnippetBody));
            assert!(search_out.spots.iter().any(|s| matches!(s.act, Act::ExtReload)));
            assert!(search_out.spots.iter().any(|s| matches!(s.act, Act::ExtOpenFolder)));

            let alerts_out = render_page(&st, Page::Alerts);
            assert!(alerts_out.spots.iter().any(|s| s.label == tr("Live downloads in the pill")));
            assert!(alerts_out.spots.iter().any(|s| s.label == tr("Runaway process guard")));
            assert!(alerts_out.spots.iter().any(|s| s.label == tr("Foreground balance")));
            assert!(alerts_out.spots.iter().any(|s| s.label == tr("Auto-trim RAM")));
            assert!(alerts_out.spots.iter().any(|s| s.label == "75%"));
            assert!(alerts_out.spots.iter().any(|s| s.label == "6 GB"));
            assert!(alerts_out.spots.iter().any(|s| s.label == "85%"));
            assert!(alerts_out.spots.iter().any(|s| matches!(s.act, Act::NotifyRuleAdd)));
            assert!(alerts_out.spots.iter().any(|s| matches!(s.act, Act::NotifyRuleDelete(0))));
            assert!(alerts_out.edits.iter().any(|(f, _, _)| *f == Field::NotifyRuleApp));
            assert!(alerts_out.edits.iter().any(|(f, _, _)| *f == Field::NotifyRuleKw));

            let keys_out = render_page(&st, Page::Keys);
            assert!(keys_out.spots.iter().any(|s| s.label == tr("Windows key shows taskbar only")));
            for slot in ["ocr", "eyedropper", "paste_plain", "pin_top", "pip", "hud", "tile_toggle", "tile_scroll_left", "tile_scroll_right"] {
                assert!(keys_out.spots.iter().any(|s| matches!(&s.act, Act::RecordHotkey(Some(k)) if k == slot) && s.label != slot), "missing localized hotkey label for slot `{slot}`");
            }

            // Page::Ai must expose a clickable Claude action both before connect and while waiting for CLI data.
            st.claude_ready = false;
            st.ai_status.claude = AiProviderStatus::NeedsSignIn;
            st.ai_status.t3 = AiProviderStatus::NeedsSignIn;
            let ai_before = render_page(&st, Page::Ai);
            assert!(ai_before.spots.iter().any(|s| matches!(s.act, Act::ClaudeSetup) && s.label == tr("Connect")));
            assert!(ai_before.spots.iter().any(|s| s.label == tr("Open")), "T3 Code NeedsSignIn must be clickable");

            st.claude_ready = true;
            st.ai_status.claude = AiProviderStatus::Waiting;
            let ai_waiting = render_page(&st, Page::Ai);
            assert!(ai_waiting.spots.iter().any(|s| matches!(s.act, Act::ClaudeSetup) && s.label == tr("Open Claude")), "Claude hook-ready waiting state must expose clickable Open Claude button");
        })
        .join()
        .expect("settings test panicked");
    }

    #[test]
    fn all_settings_pages_have_no_overlapping_controls_or_text_bleed() {
        let _i18n_lock = SETTINGS_I18N_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _pl = PolishGuard::set(false);
        std::thread::spawn(|| {
            use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT};
            let opts = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
            let _dq = unsafe { CreateDispatcherQueueController(opts) }.expect("dispatcher queue");
            let gfx = sheen_compose::Gfx::new().expect("gfx");

            let check_layout = |panel_w: f32| {
                let look = sheen_platform::util::SystemLook { dark: true, transparency: true, animations: false, h24: true, polish: false, accent: None, text: 1.0, contrast: None };
                let mut st = State::new(Default::default(), look);
                st.cfg.bar.all_screens = true;
                st.cfg.bar.order.push(Island::Disk);
                st.cfg.bar.hidden_apps.push("notepad.exe".into());
                st.cfg.profiles.push(Profile { name: "Gaming".into(), trigger: Some(ProfileTrigger::OnAc), ..Default::default() });
                st.cfg.workspaces.push(WorkspaceSessionCfg { name: "Focus Work".into(), ..Default::default() });
                st.snippets.items.push(sheen_core::snippets::Snippet { trigger: ";sig".into(), title: "Sig".into(), body: "Best regards, Alex".into(), enabled: true });
                st.cfg.notify_rules.push(NotifyRuleCfg { app: "Discord".into(), keyword: "urgent".into(), vip: true, mute: false });
                st.cfg.alerts.muted.push("slack.exe".into());
                st.cfg.feeds.calendars.push("https://calendar.example.com/private.ics".into());
                // Force a real hotkey conflict + recording state on Page::Keys.
                st.cfg.hotkeys.ocr = "Ctrl+Shift+Space".into();
                st.cfg.hotkeys.eyedropper = "Ctrl+Shift+Space".into();
                st.recording_hotkey = Some("pip".into());
                st.mft_ready = true;
                st.mft_count = 128_400;
                let ctx = Ctx { apps: 4, monitor: 1, w: 1280.0, h: 800.0 };
                let body_w = panel_w - NAV - 52.0;

                for pg in Page::ALL {
                    let hide_modes: &[Hide] = if pg == Page::Bar { &[Hide::Never, Hide::Covered, Hide::Always] } else { &[Hide::Never] };
                    for &hm in hide_modes {
                        st.cfg.bar.hide = hm;
                        let mut out = Out::default();
                        let mut hide_sub_w = 0.0f32;
                        gfx.offscreen(body_w.ceil() as u32, 3200, 1.0, |p| {
                            hide_sub_w = p.measure("Touch the edge of the screen to bring it back", 12.0, 400);
                            let mut ui = Ui::new(p, &st, ctx);
                            body(&mut ui, pg);
                            out = ui.out;
                        })
                        .expect("offscreen");

                        // 1. Every control stays strictly inside the body column.
                        for s in &out.spots {
                            assert!(s.r.x >= -0.5 && s.r.right() <= body_w + 0.5, "page {pg:?} (w={panel_w}) spot `{}` overflows body [0..{body_w}]: {:?}", s.label, s.r);
                        }

                        // 2. Sibling controls on the same row never intersect horizontally.
                        for (i, a) in out.spots.iter().enumerate() {
                            if a.r.w >= body_w - 2.0 {
                                continue; // Full-row toggle card backdrop.
                            }
                            for b in out.spots.iter().skip(i + 1) {
                                if b.r.w >= body_w - 2.0 {
                                    continue;
                                }
                                let y_overlap = a.r.y < b.r.bottom() - 1.0 && b.r.y < a.r.bottom() - 1.0;
                                if y_overlap {
                                    let x_overlap = a.r.x < b.r.right() - 0.5 && b.r.x < a.r.right() - 0.5;
                                    assert!(!x_overlap, "page {pg:?} (w={panel_w}) controls `{}` ({:?}) and `{}` ({:?}) overlap!", a.label, a.r, b.label, b.r);
                                }
                            }
                        }

                        // 3. Specifically verify `Hide by itself` ("Touch the edge...") never collides with its segmented picker.
                        if pg == Page::Bar && panel_w >= W {
                            let never_spot = out.spots.iter().find(|s| s.detail == tr("Hide by itself") && s.label == tr("Never")).expect("Hide by itself Never segment");
                            let text_right = row_pad(&st) + hide_sub_w;
                            assert!(text_right + 14.0 <= never_spot.r.x + 0.5, "Hide by itself subtitle (right={text_right:.1}) collides with picker (x={:.1})", never_spot.r.x);
                        }
                    }
                }
            };

            check_layout(W);
            check_layout(720.0);
            check_layout(620.0);
        })
        .join()
        .expect("settings overlap regression test panicked");
    }

    #[test]
    fn motion_settings_controls_search_and_zero_overlap() {
        let _i18n_lock = SETTINGS_I18N_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _pl = PolishGuard::set(false);
        // Verify search_index finds all new Motion rows cleanly (both English and Polish scheme keywords).
        for (query, expected_title) in [
            ("refraction", "Liquid Glass edges"),
            ("blur", "Optical blur transitions"),
            ("odometer", "Rolling telemetry numbers"),
            ("crisp", "Character"),
            ("expressive", "Character"),
            ("spokojny", "Character"),
            ("precyzyjny", "Character"),
            ("sprężysty", "Character"),
            ("ekspresyjny", "Character"),
            ("battery", "Adaptive battery & game motion"),
            ("reduced", "Instant reduced motion"),
        ] {
            let hits = search_settings(query);
            assert!(
                hits.iter().any(|(pg, title, _, _)| *pg == Page::Look && (*title == expected_title || *title == tr(expected_title))),
                "settings search for `{query}` must find `{expected_title}` on Page::Look, got: {hits:?}"
            );
        }

        std::thread::spawn(|| {
            use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT};
            let opts = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
            let _dq = unsafe { CreateDispatcherQueueController(opts) }.expect("dispatcher queue");
            let gfx = sheen_compose::Gfx::new().expect("gfx");
            let ctx = Ctx { apps: 4, monitor: 1, w: 1280.0, h: 800.0 };

            for polish in [false, true] {
                let _lang = PolishGuard::set(polish);
                let look = sheen_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, polish, accent: None, text: 1.0, contrast: None };
                let st = State::new(Default::default(), look);
                let widths: &[f32] = if polish { &[W, 720.0] } else { &[W, 720.0, 620.0] };

                for &panel_w in widths {
                    let body_w = panel_w - NAV - 52.0;
                    let inner_w = (body_w - 2.0 * row_pad(&st)).max(0.0);
                    let mut out = Out::default();
                    let mut char_widths: Vec<(String, f32)> = vec![];
                    let mut gpu_sub_widths: Vec<(String, f32)> = vec![];
                    gfx.offscreen(body_w.ceil() as u32, 3200, 1.0, |p| {
                        for lbl in ["Calm", "Crisp", "Springy", "Expressive"] {
                            let localized = tr(lbl);
                            char_widths.push((localized.to_string(), p.measure(localized, 12.5, 600)));
                        }
                        for sub in ["Adds a brighter, faintly tinted rim to the glass", "Soft micro-blur when panels crossfade (uses extra GPU)"] {
                            let localized = tr(sub);
                            gpu_sub_widths.push((localized.to_string(), p.measure(localized, 12.0, 400)));
                        }
                        let mut ui = Ui::new(p, &st, ctx);
                        body(&mut ui, Page::Look);
                        out = ui.out;
                    })
                    .expect("offscreen");

                    // All 4 Character schemes exist as non-overlapping radio segments inside body bounds,
                    // AND every label fits inside its segment text box (`cell.w - 8.0`) without clipping!
                    let chars: Vec<_> = ["Calm", "Crisp", "Springy", "Expressive"]
                        .iter()
                        .map(|lbl| {
                            out.spots.iter().find(|s| s.detail == tr("Character") && s.label == tr(lbl)).unwrap_or_else(|| panic!("missing Character scheme `{lbl}` (polish={polish}) at w={panel_w}"))
                        })
                        .collect();
                    assert_eq!(chars.len(), 4);
                    for pair in chars.windows(2) {
                        assert!(
                            pair[0].r.right() <= pair[1].r.x + 0.5,
                            "Character segments overlap (polish={polish}, w={panel_w}): `{}` ({:?}) vs `{}` ({:?})",
                            pair[0].label,
                            pair[0].r,
                            pair[1].label,
                            pair[1].r
                        );
                    }
                    for (c, (lbl, text_w)) in chars.iter().zip(&char_widths) {
                        assert!(c.r.x >= -0.5 && c.r.right() <= body_w + 0.5, "Character segment overflows (polish={polish}, w={panel_w}): {:?}", c.r);
                        let avail_text_w = (c.r.w - 8.0).max(0.0);
                        assert!(
                            *text_w <= avail_text_w + 0.5,
                            "Character label `{lbl}` clips (polish={polish}, w={panel_w}): measured {text_w:.1} DIP > cell text box {avail_text_w:.1} DIP (cell {:?})",
                            c.r
                        );
                    }

                    // At >= 720 px, both GPU subtitles fit cleanly in the toggle text column without truncating `(uses extra GPU)` / `(większe użycie GPU)`.
                    if panel_w >= 720.0 {
                        let toggle_text_w = (inner_w - 44.0 - 14.0).max(0.0);
                        for (sub, sub_w) in &gpu_sub_widths {
                            assert!(*sub_w <= toggle_text_w + 0.5, "GPU subtitle `{sub}` clips (polish={polish}, w={panel_w}): measured {sub_w:.1} DIP > available {toggle_text_w:.1} DIP");
                        }
                    }

                    // All 5 new Motion toggles exist with safe opt-in/default states.
                    let expected_toggles = [
                        ("Rolling telemetry numbers", true),
                        ("Adaptive battery & game motion", true),
                        ("Liquid Glass edges", false),
                        ("Optical blur transitions", false),
                        ("Instant reduced motion", false),
                    ];
                    for (lbl, default_on) in expected_toggles {
                        let spot = out.spots.iter().find(|s| s.label == tr(lbl)).unwrap_or_else(|| panic!("missing toggle `{lbl}` (polish={polish}) at w={panel_w}"));
                        assert_eq!(spot.role, Role::Toggle(default_on), "unexpected default toggle state for `{lbl}`");
                        assert!(spot.r.x >= -0.5 && spot.r.right() <= body_w + 0.5, "toggle `{lbl}` overflows at w={panel_w}");
                    }
                }
            }
        })
        .join()
        .expect("motion settings test panicked");
    }
}
