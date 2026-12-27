//! Settings. Each page is a list of rows; every change applies at once.
use super::bar::{limit, utc};
use super::topic;
use super::welcome::mark;
use crate::state::*;
use crate::ui::*;
use sheen_core::config::*;
use sheen_core::date::minutes;
use sheen_core::i18n::{plural, tr, tr_ctx};
use sheen_core::release::Version;
use sheen_core::usage::seats;
use sheen_core::{rect, Rect};
use std::rc::Rc;

pub const W: f32 = 880.0;
pub const H: f32 = 620.0;
pub const NAV: f32 = 216.0;
const ROW_PAD: f32 = 16.0;
const ROW_RADIUS: f32 = 14.0;

fn page(p: Page) -> (char, &'static str) {
    match p {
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

fn nav_metrics(avail_h: f32) -> (f32, f32) {
    let row_h = ((avail_h - 6.0) / Page::ALL.len() as f32).clamp(34.0, 40.0);
    let total = Page::ALL.len() as f32 * row_h;
    (row_h, (total - avail_h).max(0.0))
}

pub fn nav_max_scroll(panel_h: f32) -> f32 {
    let avail_h = (panel_h - 28.0 - 46.0 - 6.0).max(0.0);
    nav_metrics(avail_h).1
}

pub fn draw(ui: &mut Ui, p: Page) {
    ui.read(topic::VIEW | topic::UPDATE);
    let c = ui.c;
    let mut a = ui.p.area();
    let mut nav = a.cut_left(NAV).inset(12.0, 14.0);
    let mut top = nav.cut_top(46.0);
    top.cut_left(8.0);
    mark(ui, top.cut_left(22.0).center(20.0, 20.0));
    top.cut_left(10.0);
    ui.text(sheen_core::APP, top, 15.0, 600, c.text);
    nav.cut_top(6.0);
    let (row_h, max_nav_scroll) = nav_metrics(nav.h);
    let scroll = ui.st.nav_scroll.get().clamp(0.0, max_nav_scroll);
    ui.st.nav_scroll.set(scroll);
    ui.p.clip(nav);
    for (idx, x) in Page::ALL.iter().copied().enumerate() {
        let r = rect(nav.x, nav.y + idx as f32 * row_h - scroll, nav.w, row_h).inset(0.0, 1.5);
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
        let total = Page::ALL.len() as f32 * row_h;
        let thumb_h = (nav.h * nav.h / total).max(20.0).min(nav.h);
        let thumb_y = nav.y + (scroll / max_nav_scroll) * (nav.h - thumb_h);
        ui.p.fill(rect(nav.right() - 3.0, thumb_y, 3.0, thumb_h), 1.5, c.faint);
    }
    ui.p.unclip();
    ui.p.fill(rect(a.x, a.y + 16.0, 1.0, a.h - 32.0), 0.0, c.line);
    let mut a = a.inset(26.0, 16.0);
    let mut head = a.cut_top(42.0);
    ui.icon_button(head.cut_right(34.0).center(32.0, 32.0), g::CLOSE, tr("Close"), Act::Close);
    ui.text(page(p).1, head, 20.0, 600, c.text);
    a.cut_top(8.0);
    // Compute total body height in a single lightweight pass without building row widgets.
    let mut sizer = Sizer { ui, w: a.w, h: 0.0 };
    rows(&mut sizer, p);
    ui.out.body = Some((a, sizer.h + 12.0));
}

pub fn body(ui: &mut Ui, p: Page) {
    let a = ui.p.area();
    rows(&mut List { ui, a }, p);
}

fn card_h(sub: &str) -> f32 {
    if sub.is_empty() {
        50.0
    } else {
        62.0
    }
}

trait Sink<'a, 'p: 'a> {
    fn ui(&mut self) -> &mut Ui<'a, 'p>;
    fn st(&self) -> &State;
    fn w(&self) -> f32;
    fn section(&mut self, s: &str);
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
        self.h += 8.0 + 28.0;
    }
    fn row(&mut self, _: &str, sub: &str, _: f32, _: impl FnOnce(&mut Ui, Rect)) {
        self.h += card_h(sub);
    }
    fn toggle(&mut self, _: &str, sub: &str, _: bool, _: fn(&mut Config)) {
        self.h += card_h(sub);
    }
    fn switch(&mut self, _: &str, sub: &str, _: bool, _: impl FnOnce() -> Act) {
        self.h += card_h(sub);
    }
    fn pick(&mut self, _: &str, sub: &str, _: impl FnOnce() -> Vec<(String, bool, Change)>) {
        self.h += card_h(sub);
    }
    fn button(&mut self, _: &str, sub: &str, _: &str, _: impl FnOnce() -> Act) {
        self.h += card_h(sub);
    }
    fn field(&mut self, _: &str, sub: &str, _: Field, _: &str) {
        self.h += card_h(sub);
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
    fn card_seen(&mut self, title: &str, sub: &str, ctl: f32) -> (Rect, bool) {
        let r = self.a.cut_top(card_h(sub)).inset(0.0, 3.0);
        if !self.ui.p.sees(r) {
            return (r, false);
        }
        let c = self.ui.c;
        self.ui.p.fill(r, ROW_RADIUS, c.card);
        let q = r.inset(ROW_PAD, 0.0);
        let w = q.w - ctl - 14.0;
        if sub.is_empty() {
            self.ui.text(title, rect(q.x, q.y, w, q.h), 13.5, 400, c.text);
        } else {
            self.ui.text(title, rect(q.x, q.y + 9.0, w, 20.0), 13.5, 400, c.text);
            self.ui.text(sub, rect(q.x, q.y + 29.0, w, 18.0), 12.0, 400, c.faint);
        }
        (r, true)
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
        self.a.cut_top(8.0);
        let r = self.a.cut_top(28.0);
        if self.ui.p.sees(r) {
            self.ui.text(s, r.inset(4.0, 0.0), 12.5, 600, self.ui.c.dim);
        }
    }
    fn row(&mut self, title: &str, sub: &str, ctl: f32, paint: impl FnOnce(&mut Ui, Rect)) {
        let (r, seen) = self.card_seen(title, sub, ctl);
        if seen {
            paint(self.ui, r.inset(ROW_PAD, 0.0));
        }
    }
    fn toggle(&mut self, title: &str, sub: &str, on: bool, f: fn(&mut Config)) {
        let (r, seen) = self.card_seen(title, sub, 44.0);
        if seen {
            self.ui.toggle(r, ROW_PAD, ROW_RADIUS, on, title, Act::Set(Rc::new(f)));
        } else {
            self.ui.spot(r, title, ROW_RADIUS, Act::Set(Rc::new(f))).role = Role::Toggle(on);
        }
    }
    fn switch(&mut self, title: &str, sub: &str, on: bool, act: impl FnOnce() -> Act) {
        let (r, seen) = self.card_seen(title, sub, 44.0);
        if seen {
            self.ui.toggle(r, ROW_PAD, ROW_RADIUS, on, title, act());
        } else {
            self.ui.spot(r, title, ROW_RADIUS, act()).role = Role::Toggle(on);
        }
    }
    fn pick(&mut self, title: &str, sub: &str, items: impl FnOnce() -> Vec<(String, bool, Change)>) {
        let (r, seen) = self.card_seen(title, sub, (self.a.w - 2.0 * ROW_PAD) * 0.45);
        if !seen {
            self.ui.spot(r, title, ROW_RADIUS, Act::None);
            return;
        }
        let items = items();
        let w = items.iter().map(|i| self.ui.p.measure(&i.0, 12.5, 600)).fold(0.0, f32::max) + 26.0;
        let w = (w * items.len() as f32).min((self.a.w - 2.0 * ROW_PAD) * 0.62);
        let q = r.inset(ROW_PAD, 0.0);
        let box_r = rect(q.right() - w, q.cy() - 17.0, w, 34.0);
        let v: Vec<_> = items.into_iter().map(|(l, on, f)| (l, on, Act::Set(f))).collect();
        let from = self.ui.out.spots.len();
        self.ui.segments(box_r, &v);
        // Whoever cannot see the row hears which one it is.
        self.ui.out.spots[from..].iter_mut().for_each(|s| s.detail = title.into());
    }
    fn button(&mut self, title: &str, sub: &str, label: &str, act: impl FnOnce() -> Act) {
        let (r, seen) = self.card_seen(title, sub, 120.0);
        if seen {
            let w = self.ui.p.measure(label, 13.0, 600) + 32.0;
            let q = r.inset(ROW_PAD, 0.0);
            self.ui.button(rect(q.right() - w, q.cy() - 16.0, w, 32.0), None, label, Kind::Normal, act()).detail =
                [title, sub].iter().filter(|s| !s.is_empty()).map(|s| s.to_string()).collect::<Vec<_>>().join(", ");
        } else {
            self.ui.spot(r, label, ROW_RADIUS, act()).detail = title.into();
        }
    }
    fn field(&mut self, title: &str, sub: &str, f: Field, hint: &str) {
        let w = (self.a.w - 2.0 * ROW_PAD) * 0.36;
        let (r, seen) = self.card_seen(title, sub, w);
        if seen {
            let q = r.inset(ROW_PAD, 0.0);
            self.ui.field(rect(q.right() - w, q.cy() - 17.0, w, 34.0), f, hint, None, 13.0);
            if let Some(s) = self.ui.out.spots.last_mut() {
                s.detail = title.into();
            }
        } else {
            let s = self.ui.spot(r, hint, ROW_RADIUS, Act::Field(f));
            s.role = Role::Field;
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

fn rows<'a, 'p: 'a>(l: &mut impl Sink<'a, 'p>, p: Page) {
    l.ui().read(topic::VIEW);
    let cfg = l.st().cfg.clone();
    match p {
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
            let autostart = l.st().autostart;
            l.switch(tr("Start with Windows"), "", autostart, || Act::Autostart(!autostart));
            l.toggle(tr("Replace the taskbar"), tr("The Windows taskbar hides while this runs"), cfg.general.replace_taskbar, |c| c.general.replace_taskbar ^= true);
            l.toggle(tr("Open all folders in Files"), tr("Also from other programs, as long as this runs"), cfg.general.folders, |c| c.general.folders ^= true);
            l.toggle(tr("Choose files in Files"), tr("When a browser or another program asks for a file"), cfg.general.uploads, |c| c.general.uploads ^= true);
            l.toggle(tr("Step aside for games"), tr("Hides everything while a game is full screen; the Windows key brings it back"), cfg.games.step_aside, |c| c.games.step_aside ^= true);
        }
        Page::Look => {
            l.ui().read(topic::EDIT);
            l.section(tr("Glass"));
            l.pick(tr("Theme"), "", picks!(cfg.look.theme, look.theme; tr("Dark") => Theme::Dark, tr("Light") => Theme::Light, tr("Like Windows") => Theme::Auto));
            l.pick(
                tr("Background"),
                tr("Mixed is live only over windows"),
                picks!(cfg.look.glass, look.glass; tr("Live") => Glass::Live, tr("Mixed") => Glass::Mixed, tr("Wallpaper") => Glass::Wallpaper, tr("Solid") => Glass::Solid),
            );
            let tint = (cfg.look.tint - 0.05) / 0.9;
            l.row(tr("Tint"), tr("How strongly the glass is coloured"), 230.0, |ui, q| {
                let r = rect(q.right() - 220.0, q.cy() - 15.0, 220.0, 30.0);
                ui.slider(r, tint, None, tr("Tint"), Slide::Tint);
            });
            let light = cfg.look.light;
            l.row(tr_ctx("Light|glass", "Light"), tr("Reflections follow the pointer"), 230.0, |ui, q| {
                let r = rect(q.right() - 220.0, q.cy() - 15.0, 220.0, 30.0);
                ui.slider(r, light, None, tr_ctx("Light|glass", "Light"), Slide::Light);
            });
            accent(l);
            l.field(tr("Typeface"), tr("Name of an installed font; empty for the system one"), Field::Font, "Segoe UI");
            l.section(tr("Motion"));
            l.pick(tr("Character"), "", picks!(cfg.look.style, look.style; tr("Springy") => MotionStyle::Springy, tr("Calm") => MotionStyle::Calm));
            l.pick(tr("Speed"), "", picks!(cfg.look.speed, look.speed; tr("Relaxed") => MotionSpeed::Relaxed, tr("Normal") => MotionSpeed::Normal, tr("Snappy") => MotionSpeed::Snappy));
            l.toggle(tr("Scroll long titles"), "", cfg.look.marquee, |c| c.look.marquee ^= true);
            l.toggle(tr("Colour from the album cover"), "", cfg.look.album_colour, |c| c.look.album_colour ^= true);
            if !l.st().look.animations {
                l.note(tr("Animation effects are switched off in Windows, so everything appears at once here too."));
            }
        }
        Page::Bar => {
            l.ui().read(topic::ICONS);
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
            l.note(tr("Drag islands along the bar to arrange them."));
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
            let icon_size = cfg.bar.icon_size;
            l.row(tr("App icon size"), "", 250.0, |ui, q| {
                let slider = rect(q.right() - 198.0, q.cy() - 14.0, 132.0, 28.0);
                let range = Bar::ICON_SIZE_MAX - Bar::ICON_SIZE_MIN;
                ui.slider(slider, (icon_size - Bar::ICON_SIZE_MIN) / range, None, tr("App icon size"), Slide::IconSize);
                let color = ui.c.text;
                ui.right(&format!("{} px", icon_size as u32), rect(q.right() - 58.0, q.y, 58.0, q.h), 12.5, 400, color);
            });
            l.toggle(tr("Magnify icons"), "", cfg.bar.magnify, |c| c.bar.magnify ^= true);
            l.toggle(tr("Show names while pointing"), "", cfg.bar.labels, |c| c.bar.labels ^= true);
            for id in &cfg.bar.hidden_apps {
                let name = l.st().app_name(id);
                let k = id.clone();
                l.button(&name, tr("Hidden from the bar"), tr("Show again"), move || Act::Set(Rc::new(move |c| c.bar.hidden_apps.retain(|x| *x != k))));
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
            l.section(tr("Search"));
            l.pick(
                tr("Search the web with"),
                "",
                picks!(cfg.search.engine, search.engine; "Google" => Engine::Google, "DuckDuckGo" => Engine::DuckDuckGo, "Bing" => Engine::Bing, "Brave" => Engine::Brave),
            );
            l.toggle(tr("Find files"), tr("Uses the index Windows already keeps"), cfg.search.files, |c| c.search.files ^= true);
            l.section(tr("Start"));
            l.toggle(tr("Show recent files"), "", cfg.search.recent, |c| c.search.recent ^= true);
            l.toggle(tr("Show all apps"), tr("Without them only the pinned ones; search still finds everything"), cfg.search.all_apps, |c| c.search.all_apps ^= true);
            l.section(tr("Good to know"));
            l.note(tr("Type a sum to calculate it, “timer 10” to start a timer, “yt”, “gh”, “wiki” or “maps” and a few words to search there."));
        }
        Page::Alerts => {
            l.ui().read(topic::LIMITS | topic::NOTES | topic::ICONS);
            l.section(tr("Notifications"));
            l.toggle(tr("Do not disturb"), tr("New ones wait quietly in the home panel"), cfg.alerts.do_not_disturb, |c| c.alerts.do_not_disturb ^= true);
            l.toggle(tr("Show in the pill"), "", cfg.alerts.in_pill, |c| c.alerts.in_pill ^= true);
            l.pick(tr("For how long"), "", picks!(cfg.alerts.seconds, alerts.seconds; "4 s" => 4, "6 s" => 6, "10 s" => 10, "20 s" => 20));
            l.toggle(tr("Offer login codes"), tr("A code from a message is one click from the clipboard"), cfg.alerts.codes, |c| c.alerts.codes ^= true);
            l.toggle(tr("Screenshots"), tr("They wait in the pill for a moment, to be dragged where you need them"), cfg.alerts.shots, |c| c.alerts.shots ^= true);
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
            l.section(tr("Taken over from Windows"));
            l.toggle(tr("Windows key"), tr("Start, Win+1–9, Win+A, Win+B, Win+S"), cfg.general.win_key, |c| c.general.win_key ^= true);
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
            if cfg.general.tasks_app || tasks_everywhere {
                l.switch(tr("Our Task Manager everywhere"), tr("From Ctrl+Alt+Del and other programs too; needs an administrator"), tasks_everywhere, move || Act::TasksEverywhere(!tasks_everywhere));
            }
            l.section(tr("All shortcuts"));
            for (k, t) in [
                ("Win", tr("Start and search")),
                ("Win + 1…9", tr("Open or switch to an app on the bar")),
                ("Win + Shift + 1…9", tr("New window of that app")),
                ("Win + A", tr("Quick settings")),
                ("Win + B", tr("Apps in the background")),
                ("Win + V", tr("What you copied")),
                ("Win + E", tr("Files")),
                ("Ctrl + Shift + Esc", tr("Task Manager")),
                ("Alt + Tab", tr("Switch windows")),
                ("Ctrl + ↵", tr("Open a result as administrator")),
                ("Esc", tr("Close")),
            ] {
                l.row(t, "", 190.0, |ui, q| {
                    let w = ui.p.measure(k, 12.5, 600) + 20.0;
                    let r = rect(q.right() - w, q.cy() - 13.0, w, 26.0);
                    ui.p.fill(r, 8.0, ui.c.track);
                    ui.center(k, r, 12.5, 600, ui.c.dim);
                });
            }
            l.note(tr("While a window that runs as administrator is in front, Windows keeps these keys to itself."));
        }
        Page::Ai => {
            l.ui().read(topic::LIMITS | topic::EDIT);
            l.section(tr("Where the numbers come from"));
            match l.st().found.t3 {
                Some(n) => {
                    let sub = format!("{} {}", tr("Found:"), plural(n as u64, "account with limits", "accounts with limits", ["konto z limitami", "konta z limitami", "kont z limitami"]));
                    l.toggle("T3 Code", &sub, cfg.ai.t3, |c| c.ai.t3 ^= true)
                }
                None => {
                    l.row("T3 Code", tr("Not on this PC. It knows the limits of all accounts you use in it"), 0.0, |_, _| {});
                }
            }
            if l.st().claude_ready {
                l.row("Claude Code", tr("Connected: limits update while you use it"), 0.0, |_, _| {});
            } else {
                l.button("Claude Code", tr("Reads your limits from its status line, never your account"), tr("Connect"), || Act::ClaudeSetup);
            }
            let sub = match l.st().found.antigravity {
                _ if !cfg.ai.antigravity => tr("Asks the command line tool of Antigravity").to_string(),
                None => tr("Needs agy, the command line tool of Antigravity").to_string(),
                Some(0) => tr("No limits in there").to_string(),
                Some(n) => plural(n as u64, "account with limits", "accounts with limits", ["konto z limitami", "konta z limitami", "kont z limitami"]),
            };
            l.toggle("Gemini, Antigravity", &sub, cfg.ai.antigravity, |c| c.ai.antigravity ^= true);
            l.toggle("Codex", tr("Reads what it writes down on this PC"), cfg.ai.codex, |c| c.ai.codex ^= true);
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
                    let ai_num = cfg.ai.number;
                    let _ = ai_num;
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
            l.ui().read(topic::EDIT | topic::WEATHER);
            l.section(tr("Weather"));
            match &cfg.weather.town {
                Some(t) => l.button(&t.name, &t.region, tr("Remove"), || Act::Set(Rc::new(|c| c.weather.town = None))),
                None => {
                    l.field(tr("Town"), tr("Weather comes from Open-Meteo once you choose one"), Field::Town, tr("Search for a town"));
                    let towns = l.st().towns.clone();
                    for t in towns.into_iter().take(6) {
                        l.button(&t.name.clone(), &t.region.clone(), tr("Choose"), move || Act::Town(t));
                    }
                }
            }
            l.pick(tr("Units"), "", picks!(cfg.weather.units, weather.units; "°C" => Units::Celsius, "°F" => Units::Fahrenheit));
            l.section(tr("Calendars"));
            for (i, u) in cfg.feeds.calendars.iter().enumerate() {
                l.button(&short_url(u), tr("Refreshes every half hour"), tr("Remove"), move || {
                    Act::Set(Rc::new(move |c| {
                        if i < c.feeds.calendars.len() {
                            c.feeds.calendars.remove(i);
                        }
                    }))
                });
            }
            l.field(tr("Add a calendar"), tr("Private .ics address from Google, Outlook or Apple"), Field::Calendar, "https://…");
            l.section(tr("Accounts"));
            l.field("GitHub", tr("Shows public contributions of this user"), Field::Github, tr("User name"));
        }
        Page::Privacy => {
            l.section(tr("What stays here"));
            l.note(tr("There is no account and no tracking. Notes, codes, clipboard and screen time live in one folder on this PC and are never sent anywhere."));
            l.toggle(tr("Remember what I copy"), tr("Passwords from password managers are always skipped"), cfg.feeds.clipboard, |c| c.feeds.clipboard ^= true);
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
            l.toggle(tr("Look for new versions"), tr("Asks GitHub every two hours"), cfg.general.updates, |c| c.general.updates ^= true);
            if cfg.general.updates {
                l.toggle(tr("Install them by itself"), tr("Waits until you have left mouse and keyboard alone for a minute"), cfg.general.install_updates, |c| c.general.install_updates ^= true);
            }
            l.note(tr("Built on Smooth by fursonek. Free software under the GPL 3.0 licence. An independent project, not connected with Microsoft."));
            l.button(tr("Quit"), tr("The Windows taskbar comes back at once"), tr("Quit"), || Act::Quit);
        }
    }
}

/// Limits from anywhere, in the format of `usage::own`.
const EXAMPLE: &str = r#"{"name": "Budget", "windows": [{"label": "Tokens", "used": 40, "of": 200, "resets_at": "2027-02-01", "minutes": 43200}]}"#;

fn accent<'a, 'p: 'a>(l: &mut impl Sink<'a, 'p>) {
    let cur = l.st().cfg.look.accent.clone();
    let win_accent = l.st().look.accent;
    let fallback_accent = l.st().accent;
    let ctl = 321.0f32.min((l.w() * 0.65).max(160.0));
    l.row(tr("Accent"), tr("Automatic follows the wallpaper"), ctl, move |ui, q| {
        let c = ui.c;
        let choices = ["", "windows", "#7aa2f7", "#a78bfa", "#f472b6", "#fb7185", "#fb923c", "#facc15", "#4ade80", "#2dd4bf"];
        let step = (ctl / choices.len() as f32).min(31.0);
        let side = (step - 5.0).clamp(14.0, 26.0);
        let mut x = q.right();
        for hex in choices.iter().rev() {
            let r = rect(x - side - 2.0, q.cy() - side / 2.0, side, side);
            x -= step;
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
