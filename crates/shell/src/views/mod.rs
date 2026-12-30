//! What each piece of glass shows. Views only read the state; clicking returns an `Act`.
pub mod bar;
pub mod clips;
pub mod customize;
pub mod home;
pub mod menu;
pub mod quick;
pub mod settings;
pub mod shelf;
pub mod shortcuts;
pub mod start;
pub mod switcher;
pub mod update;
pub mod welcome;
pub mod widgets;

use crate::state::*;
use crate::ui::{Ctx, Ui};
use sheen_compose::painter::Shared;

/// Parts of the state. A view is painted again only when one of its parts changed.
pub mod topic {
    pub const CLOCK: u64 = 1;
    pub const MEDIA: u64 = 1 << 1;
    pub const SOUND: u64 = 1 << 2;
    pub const NET: u64 = 1 << 3;
    pub const POWER: u64 = 1 << 4;
    pub const STATS: u64 = 1 << 5;
    pub const APPS: u64 = 1 << 6;
    pub const ICONS: u64 = 1 << 7;
    pub const NOTES: u64 = 1 << 8;
    pub const TRAY: u64 = 1 << 9;
    pub const WEATHER: u64 = 1 << 10;
    pub const AGENDA: u64 = 1 << 11;
    pub const LISTS: u64 = 1 << 12;
    pub const TIMER: u64 = 1 << 13;
    pub const SEARCH: u64 = 1 << 14;
    pub const LIMITS: u64 = 1 << 15;
    pub const GITHUB: u64 = 1 << 16;
    pub const SCREEN: u64 = 1 << 17;
    pub const WALL: u64 = 1 << 18;
    pub const EDIT: u64 = 1 << 19;
    pub const PRIVACY: u64 = 1 << 20;
    pub const PILL: u64 = 1 << 21;
    pub const VIEW: u64 = 1 << 22;
    pub const UPDATE: u64 = 1 << 23;
    pub const PLAYERS: u64 = 1 << 24;
    /// Pictures that somebody waits for. No view names it: a page is painted again when one of them was missing on it.
    pub const ARRIVED: u64 = 1 << 25;
    pub const DESKTOPS: u64 = 1 << 26;
    pub const REMINDERS: u64 = 1 << 27;
    pub const SHELF: u64 = 1 << 28;
    pub const CUSTOMIZE: u64 = 1 << 29;
    pub const HEALTH: u64 = 1 << 30;
    // Stage 0 frozen contracts consumed by Stages 2–3 views and hub integration.
    #[allow(dead_code)]
    pub const SNIPPETS: u64 = 1 << 31;
    #[allow(dead_code)]
    pub const TILING: u64 = 1 << 32;
    #[allow(dead_code)]
    pub const PIP: u64 = 1 << 33;
    #[allow(dead_code)]
    pub const LIVE_OPS: u64 = 1 << 34;
    #[allow(dead_code)]
    pub const HUD: u64 = 1 << 35;
    #[allow(dead_code)]
    pub const EXT: u64 = 1 << 36;
    #[allow(dead_code)]
    pub const GUARD: u64 = 1 << 37;
    pub const ALL: u64 = u64::MAX;
}

/// What a surface is called, for those who cannot see it.
pub fn title(st: &State, w: &What) -> String {
    use sheen_core::i18n::tr;
    match w {
        What::Home => tr("Home").into(),
        What::Start => tr("Start").into(),
        What::Code => tr("Login code").into(),
        What::Clips => tr("Clipboard").into(),
        What::Shot => tr("Screenshot").into(),
        What::Update => tr("New version").into(),
        What::Quick(_) => tr("Quick settings").into(),
        What::Weather => tr("Weather").into(),
        What::Windows(id) => st.app_name(id),
        What::Carried(w) => st.wins.iter().find(|x| x.hwnd == *w).map_or(String::new(), |x| x.title.clone()),
        What::Settings(_) => tr("Settings").into(),
        What::Welcome(_) => sheen_core::APP.into(),
        What::Switcher => tr("Switch windows").into(),
        What::Menu(Menu::Uninstall(id)) => menu::question(st, id),
        What::Menu(_) => tr("Menu").into(),
        What::Tip(t) => t.clone(),
        What::Customize => tr("Customize Bar").into(),
        What::Shortcuts => tr("Shortcuts").into(),
        What::Shelf => tr("Drop shelf").into(),
        What::Island(i) | What::Widget(i) => settings::island_name(*i).into(),
    }
}

/// What a surface is, in two parts: the panel around the list, and the list in it. The month
/// in Home is in neither: opening it only makes the panel taller, painted in place.
pub struct Key {
    shell: String,
    content: String,
}

/// How much of a surface a change replaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// The same list: paint in place.
    InPlace,
    /// The same panel, another list in it: the chrome stays, only the list cross-fades.
    Content,
    /// Another panel: the whole page cross-fades.
    Page,
}

pub fn change(old: &Key, new: &Key) -> Change {
    if old.shell != new.shell {
        Change::Page
    } else if old.content != new.content {
        Change::Content
    } else {
        Change::InPlace
    }
}

fn home_tab_index(content: &str) -> Option<usize> {
    match content {
        "Stash" => Some(0),
        "Todo" => Some(1),
        "Notes" => Some(2),
        _ => None,
    }
}

/// Spatial transition direction between two views:
/// `+1` when drilling deeper (`Quick::Main -> Quick::other`) or moving forward in tab order
/// (`Page::ALL` for Settings, `Tab` order for Home), `-1` when backing out or moving backward,
/// and `0` otherwise.
pub fn transition_dir(old: &What, new: &What, old_key: &Key, new_key: &Key) -> i8 {
    match (old, new) {
        (What::Quick(Quick::Main), What::Quick(other)) if *other != Quick::Main => 1,
        (What::Quick(other), What::Quick(Quick::Main)) if *other != Quick::Main => -1,
        (What::Settings(a), What::Settings(b)) if a != b => {
            let ia = Page::ALL.iter().position(|p| p == a);
            let ib = Page::ALL.iter().position(|p| p == b);
            match (ia, ib) {
                (Some(a), Some(b)) if b > a => 1,
                (Some(a), Some(b)) if b < a => -1,
                _ => 0,
            }
        }
        (What::Home, What::Home) if old_key.content != new_key.content => match (home_tab_index(&old_key.content), home_tab_index(&new_key.content)) {
            (Some(a), Some(b)) if b > a => 1,
            (Some(a), Some(b)) if b < a => -1,
            _ => 0,
        },
        _ => 0,
    }
}

pub fn key(st: &State, w: &What) -> Key {
    use sheen_core::config::Island as I;
    let (shell, content) = match w {
        What::Island(I::Pill) => (
            match st.pill() {
                Pill::Media => format!("m{}", st.track.as_ref().map_or("", |t| t.title.as_str())),
                Pill::Shot => format!("s{}", st.shot.map_or(0, |s| s.id)),
                Pill::Toast => st.toast.as_ref().map_or(String::new(), |t| format!("t{}{}", t.note.id, t.note.title)),
                Pill::LiveOp => format!("lo{}", st.live_downloads.iter().find(|d| !d.finished).map_or("", |d| d.name.as_str())),
                Pill::Runaway => format!("ra{}", st.runaway.as_ref().map_or(0, |r| r.pid)),
                p => format!("{p:?}"),
            },
            String::new(),
        ),
        What::Island(i) => (format!("{i:?}"), String::new()),
        What::Home => ("home".into(), format!("{:?}", st.tab)),
        What::Clips => ("clips".into(), format!("{:?}", st.sort)),
        // The results are chrome, not a list, and the panel changes size: a page change.
        What::Start => (format!("start{}", st.draft(Field::Search).is_empty()), String::new()),
        What::Update => (format!("update{:?}", std::mem::discriminant(&st.update.stage)), String::new()),
        What::Settings(p) => ("settings".into(), format!("{p:?}")),
        w => (format!("{w:?}"), String::new()),
    };
    Key { shell, content }
}

/// Size in units of the interface, before scaling.
pub fn size(st: &State, sh: &Shared, ctx: Ctx, w: &What) -> (f32, f32) {
    match w {
        What::Island(i) => bar::size(st, sh, ctx, *i),
        What::Home => home::size(st, ctx),
        What::Start => start::size(st, ctx),
        What::Code => bar::CODE_SIZE,
        What::Clips => clips::size(ctx),
        What::Shot => clips::shot_size(st),
        What::Update => update::size(st, sh, ctx),
        What::Switcher => switcher::size(st, ctx),
        What::Quick(q) => quick::size(st, ctx, *q),
        What::Widget(_) | What::Weather | What::Windows(_) => widgets::size(st, ctx, w),
        What::Carried(_) => widgets::PREVIEW,
        What::Menu(m) => menu::size(st, sh, ctx, m),
        What::Tip(t) => (sh.measure(t, 12.5, 400, None).0.min(420.0).ceil() + 22.0 + if swatch(t).is_some() { 22.0 } else { 0.0 }, 30.0),
        What::Settings(_) => (settings::W.min((ctx.w - 24.0).max(260.0)), settings::H.min((ctx.h - 90.0).max(200.0))),
        What::Welcome(_) => welcome::size(ctx),
        What::Customize => customize::size(st, ctx),
        What::Shortcuts => shortcuts::size(ctx),
        What::Shelf => shelf::size(st, ctx),
    }
}

/// Whether one simply takes the place of the other, as colours under a moving pointer do.
pub fn flows(a: &What, b: &What) -> bool {
    matches!((a, b), (What::Tip(a), What::Tip(b)) if swatch(a).is_some() && swatch(b).is_some())
}
/// A tip that names a colour shows it too.
fn swatch(t: &str) -> Option<sheen_core::color::Color> {
    t.starts_with('#').then(|| sheen_core::color::Color::parse(t)).flatten()
}

/// Corner radius of the glass.
pub fn radius(w: &What, h: f32) -> f32 {
    match w {
        What::Island(_) => (h / 2.0).min(24.0),
        What::Menu(_) => 18.0,
        What::Carried(_) => 15.0,
        What::Tip(_) => 11.0,
        What::Widget(_) | What::Weather | What::Windows(_) => 24.0,
        _ => 28.0,
    }
}

pub fn draw(ui: &mut Ui, w: &What) {
    match w {
        What::Island(i) => bar::draw(ui, *i),
        What::Home => home::draw(ui),
        What::Start => start::draw(ui),
        What::Code => bar::code(ui),
        What::Clips => clips::draw(ui),
        What::Shot => clips::shot(ui),
        What::Update => update::draw(ui),
        What::Switcher => switcher::draw(ui),
        What::Quick(q) => quick::draw(ui, *q),
        What::Widget(_) | What::Weather | What::Windows(_) | What::Carried(_) => widgets::draw(ui, w),
        What::Menu(m) => menu::draw(ui, m),
        What::Tip(t) => {
            let mut a = ui.p.area();
            if let Some(c) = swatch(t) {
                a.cut_left(9.0);
                ui.p.fill(a.cut_left(16.0).center(16.0, 16.0), 5.0, c);
            }
            ui.center(t, a.inset(6.0, 0.0), 12.5, 400, ui.c.text)
        }
        What::Settings(p) => settings::draw(ui, *p),
        What::Welcome(n) => welcome::draw(ui, *n),
        What::Customize => customize::draw(ui),
        What::Shortcuts => shortcuts::draw(ui),
        What::Shelf => shelf::draw(ui),
    }
}

/// The scrolled part, if `draw` declared one. The area is as wide as the window onto it.
pub fn body(ui: &mut Ui, w: &What) {
    match w {
        What::Home => home::body(ui),
        What::Start => start::body(ui),
        What::Clips => clips::body(ui),
        What::Quick(q) => quick::body(ui, *q),
        What::Switcher => switcher::body(ui),
        What::Settings(p) => settings::body(ui, *p),
        What::Update => update::body(ui),
        What::Widget(_) | What::Weather | What::Windows(_) => widgets::body(ui, w),
        What::Customize => customize::body(ui),
        What::Shortcuts => shortcuts::body(ui),
        What::Shelf => shelf::body(ui),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::Role;

    fn test_state() -> State {
        let look = sheen_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false, accent: None, text: 1.0, contrast: None };
        State::new(Default::default(), look)
    }

    fn with_ui<T: Send + 'static>(ctx: Ctx, st_fn: impl FnOnce(&mut State) + Send + 'static, draw_fn: impl FnOnce(&State, &mut Ui) -> T + Send + 'static) -> T {
        let _lang = settings::tests::SETTINGS_I18N_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        std::thread::spawn(move || {
            use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT};
            let opts = DispatcherQueueOptions { dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
            let _dq = unsafe { CreateDispatcherQueueController(opts) }.expect("dispatcher queue");
            let gfx = sheen_compose::Gfx::new().expect("gfx");
            let mut st = test_state();
            st_fn(&mut st);
            let mut out = None;
            let w = (ctx.w.max(1.0) as u32).max(1);
            let h = (ctx.h.max(1.0) as u32).max(1);
            gfx.offscreen(w, h, 1.0, |p| {
                let mut ui = Ui::new(p, &st, ctx);
                out = Some(draw_fn(&st, &mut ui));
            })
            .expect("offscreen");
            out.unwrap()
        })
        .join()
        .expect("view test thread panicked")
    }

    #[test]
    fn only_the_list_changes_under_the_same_chrome() {
        let mut st = test_state();
        let home = key(&st, &What::Home);
        st.tab = Tab::Todo;
        let todo = key(&st, &What::Home);
        assert_eq!(change(&home, &todo), Change::Content);
        st.month = true;
        assert_eq!(change(&todo, &key(&st, &What::Home)), Change::InPlace);
        assert_eq!(change(&key(&st, &What::Settings(Page::General)), &key(&st, &What::Settings(Page::Look))), Change::Content);
        let clips = key(&st, &What::Clips);
        st.sort = sheen_core::stash::Sort::Pictures;
        assert_eq!(change(&clips, &key(&st, &What::Clips)), Change::Content);
        assert_eq!(change(&key(&st, &What::Quick(Quick::Main)), &key(&st, &What::Quick(Quick::Wifi))), Change::Page);
        assert_eq!(change(&key(&st, &What::Welcome(0)), &key(&st, &What::Welcome(1))), Change::Page);
        assert_eq!(change(&home, &key(&st, &What::Settings(Page::General))), Change::Page);
    }

    #[test]
    fn transition_dir_covers_quick_settings_home_and_neutral_pairs() {
        let mut st = test_state();

        // Quick settings hierarchy: drill in (+1), back out (-1), sibling/same (0).
        let qm = What::Quick(Quick::Main);
        let qw = What::Quick(Quick::Wifi);
        let qb = What::Quick(Quick::Bluetooth);
        assert_eq!(transition_dir(&qm, &qw, &key(&st, &qm), &key(&st, &qw)), 1);
        assert_eq!(transition_dir(&qw, &qm, &key(&st, &qw), &key(&st, &qm)), -1);
        assert_eq!(transition_dir(&qw, &qb, &key(&st, &qw), &key(&st, &qb)), 0);
        assert_eq!(transition_dir(&qm, &qm, &key(&st, &qm), &key(&st, &qm)), 0);

        // Settings lateral tab order along Page::ALL.
        let sg = What::Settings(Page::General);
        let sl = What::Settings(Page::Look);
        let sa = What::Settings(Page::About);
        assert_eq!(transition_dir(&sg, &sl, &key(&st, &sg), &key(&st, &sl)), 1);
        assert_eq!(transition_dir(&sg, &sa, &key(&st, &sg), &key(&st, &sa)), 1);
        assert_eq!(transition_dir(&sa, &sl, &key(&st, &sa), &key(&st, &sl)), -1);
        assert_eq!(transition_dir(&sl, &sl, &key(&st, &sl), &key(&st, &sl)), 0);

        // Home tab order: Stash (0) -> Todo (1) -> Notes (2).
        st.tab = Tab::Stash;
        let k_stash = key(&st, &What::Home);
        st.tab = Tab::Todo;
        let k_todo = key(&st, &What::Home);
        st.tab = Tab::Notes;
        let k_notes = key(&st, &What::Home);
        assert_eq!(transition_dir(&What::Home, &What::Home, &k_stash, &k_todo), 1);
        assert_eq!(transition_dir(&What::Home, &What::Home, &k_todo, &k_notes), 1);
        assert_eq!(transition_dir(&What::Home, &What::Home, &k_notes, &k_stash), -1);
        assert_eq!(transition_dir(&What::Home, &What::Home, &k_todo, &k_todo), 0);

        // Unrelated transitions remain neutral (0).
        let start = What::Start;
        assert_eq!(transition_dir(&start, &What::Home, &key(&st, &start), &k_stash), 0);
        assert_eq!(transition_dir(&What::Welcome(0), &What::Welcome(1), &key(&st, &What::Welcome(0)), &key(&st, &What::Welcome(1))), 0);
    }

    #[test]
    fn topics_cover_all_consumed_state() {
        use sheen_core::config::Island as I;
        use topic::*;
        let ctx = Ctx { apps: 0, monitor: 1, w: 1280.0, h: 720.0 };
        with_ui(
            ctx,
            |_| {},
            move |st, ui| {
                let mut sample = |w: What| {
                    let sz = size(st, ui.p.shared(), ctx, &w);
                    let mut mask = 0u64;
                    ui.p.inner(sheen_core::rect(0.0, 0.0, sz.0.max(1.0), sz.1.max(1.0)), |p| {
                        st.begin_track();
                        let mut p_ui = Ui::new(p, st, ctx);
                        draw(&mut p_ui, &w);
                        if let Some((r, _)) = p_ui.out.body {
                            p_ui.p.inner(r, |bp| {
                                let mut b_ui = Ui::new(bp, st, ctx);
                                body(&mut b_ui, &w);
                            });
                        }
                        mask = st.take_track();
                    });
                    mask
                };
                assert_eq!(sample(What::Settings(Page::Ai)) & (LIMITS | VIEW), LIMITS | VIEW);
                assert_eq!(sample(What::Settings(Page::Alerts)) & (LIMITS | NOTES), LIMITS | NOTES);
                assert_eq!(sample(What::Quick(Quick::Main)) & PRIVACY, PRIVACY);
                assert_eq!(sample(What::Widget(I::Ai)) & (APPS | ICONS), APPS | ICONS);
                assert_eq!(sample(What::Island(I::Github)) & CLOCK, CLOCK);
                assert_eq!(sample(What::Widget(I::Github)) & CLOCK, CLOCK);
                assert_eq!(sample(What::Island(I::ScreenTime)) & (CLOCK | APPS), CLOCK | APPS);
                assert_eq!(sample(What::Widget(I::ScreenTime)) & (CLOCK | APPS), CLOCK | APPS);
            },
        );
    }

    #[test]
    fn topic_bits_widen_cleanly_above_u32() {
        use topic::*;
        let bits = [
            CLOCK, MEDIA, SOUND, NET, POWER, STATS, APPS, ICONS, NOTES, TRAY, WEATHER, AGENDA, LISTS, TIMER, SEARCH, LIMITS, GITHUB, SCREEN, WALL, EDIT, PRIVACY, PILL, VIEW, UPDATE, PLAYERS, ARRIVED,
            DESKTOPS, REMINDERS, SHELF, CUSTOMIZE, HEALTH, SNIPPETS, TILING, PIP, LIVE_OPS, HUD, EXT, GUARD,
        ];
        let mut combined = 0u64;
        for b in bits {
            assert!(b.is_power_of_two(), "topic bit must be a power of two: {b:#x}");
            assert_eq!(combined & b, 0, "duplicate topic bit: {b:#x}");
            combined |= b;
        }
        assert_eq!(ALL, u64::MAX);
        let st = test_state();
        st.begin_track();
        st.track(SNIPPETS | TILING | PIP | LIVE_OPS | HUD | EXT | GUARD);
        assert_eq!(st.take_track(), SNIPPETS | TILING | PIP | LIVE_OPS | HUD | EXT | GUARD);
    }

    #[test]
    fn start_scrolls_beyond_7_results_with_overflow_hint() {
        let ctx = Ctx { apps: 0, monitor: 1, w: 1280.0, h: 720.0 };
        with_ui(
            ctx,
            |st| {
                let mut tb = sheen_core::edit::TextBox::default();
                tb.insert("app");
                st.drafts.insert(Field::Search, tb);
                for i in 0..15 {
                    st.results.push(Hit {
                        title: format!("Result {i}"),
                        sub: "C:\\Apps".into(),
                        kind: "App",
                        icon: IconRef::App(format!("app{i}.exe")),
                        act: Act::Launch(format!("app{i}.exe")),
                        more: vec![],
                        score: 0,
                        habit: String::new(),
                    });
                }
            },
            move |st, ui| {
                let sz = start::size(st, ctx);
                let mut body_info = None;
                ui.p.inner(sheen_core::rect(0.0, 0.0, sz.0, sz.1), |p| {
                    let mut p_ui = Ui::new(p, st, ctx);
                    start::draw(&mut p_ui);
                    body_info = p_ui.out.body;
                });
                let (rect, total_h) = body_info.expect("search results use scrollable body");
                assert!(total_h > rect.h, "15 results must overflow visible list height: total={total_h} rect={rect:?}");
                ui.p.inner(sheen_core::rect(0.0, 0.0, rect.w, total_h), |bp| {
                    let mut b_ui = Ui::new(bp, st, ctx);
                    start::body(&mut b_ui);
                    let radio_count = b_ui.out.spots.iter().filter(|s| matches!(s.role, Role::Radio(_))).count();
                    assert_eq!(radio_count, 15, "all 15 results must be painted in scrollable body");
                });
            },
        );
    }

    #[test]
    fn settings_nav_scrolls_on_tight_height_and_home_scrolls_overflow() {
        let ctx = Ctx { apps: 0, monitor: 1, w: 640.0, h: 320.0 };
        with_ui(
            ctx,
            |st| {
                st.cfg.home.media = true;
                st.cfg.home.timer = true;
                st.cfg.home.calendar = true;
                st.month = true;
                st.nav_scroll.set(999.0);
            },
            move |st, ui| {
                let ssz = size(st, ui.p.shared(), ctx, &What::Settings(Page::General));
                let max_nav = settings::nav_max_scroll(ssz.1);
                assert!(max_nav > 0.0, "settings nav should overflow at height {}", ssz.1);
                ui.p.inner(sheen_core::rect(0.0, 0.0, ssz.0, ssz.1), |p| {
                    let mut p_ui = Ui::new(p, st, ctx);
                    settings::draw(&mut p_ui, Page::General);
                    assert_eq!(st.nav_scroll.get(), max_nav);
                    assert!(p_ui.out.body.is_some());
                });

                let hsz = home::size(st, ctx);
                assert!(hsz.1 <= ctx.h - 24.0);
                ui.p.inner(sheen_core::rect(0.0, 0.0, hsz.0, hsz.1), |p| {
                    let mut h_ui = Ui::new(p, st, ctx);
                    home::draw(&mut h_ui);
                    let (r, total) = h_ui.out.body.expect("overflowing Home should use body scroller");
                    assert!(total > r.h);
                    h_ui.p.inner(sheen_core::rect(0.0, 0.0, r.w, total), |bp| {
                        let mut hb_ui = Ui::new(bp, st, ctx);
                        home::body(&mut hb_ui);
                        assert!(hb_ui.out.spots.iter().any(|s| matches!(s.act, Act::Field(Field::Agenda))));
                    });
                });
            },
        );
    }

    #[test]
    fn quick_bluetooth_and_widgets_emit_uia_spots_and_scroll() {
        let ctx = Ctx { apps: 0, monitor: 1, w: 480.0, h: 320.0 };
        with_ui(
            ctx,
            |st| {
                st.net.bluetooth = Some(true);
                st.net.devices.push(sheen_platform::net::Bluetooth { name: "Headphones".into(), connected: true, battery: Some(80) });
                st.stats.gpu = vec![("3D".into(), 0.42)];
                st.stats.gpu_details.apps = vec![("game.exe".into(), 0.42)];
                for i in 0..8 {
                    st.top.push(sheen_platform::stats::Process { exe: format!("proc{i}.exe"), cpu: 0.1, memory: 1024 * 1024 });
                }
            },
            move |st, ui| {
                ui.p.inner(sheen_core::rect(0.0, 0.0, 384.0, 440.0), |bp| {
                    let mut q_ui = Ui::new(bp, st, ctx);
                    quick::body(&mut q_ui, Quick::Bluetooth);
                    assert!(q_ui.out.spots.iter().any(|s| s.label.contains("Headphones")), "Bluetooth row must emit UIA Spot");
                });
                for i in [sheen_core::config::Island::Cpu, sheen_core::config::Island::Memory, sheen_core::config::Island::Gpu] {
                    let wsz = widgets::size(st, ctx, &What::Widget(i));
                    let mut body_out = None;
                    ui.p.inner(sheen_core::rect(0.0, 0.0, wsz.0, wsz.1), |p| {
                        let mut w_ui = Ui::new(p, st, ctx);
                        widgets::draw(&mut w_ui, &What::Widget(i));
                        body_out = w_ui.out.body;
                    });
                    assert!(body_out.is_some(), "{i:?} should scroll when viewport is tight ({wsz:?})");
                    let (_, total) = body_out.unwrap();
                    ui.p.inner(sheen_core::rect(0.0, 0.0, wsz.0, total), |bp| {
                        let mut wb_ui = Ui::new(bp, st, ctx);
                        widgets::body(&mut wb_ui, &What::Widget(i));
                        assert!(!wb_ui.out.spots.is_empty(), "{i:?} rows must emit interactive UIA Spots");
                    });
                }
            },
        );
    }

    #[test]
    fn home_fits_compact_screen_and_handles_empty_note_title() {
        let ctx = Ctx { apps: 0, monitor: 1, w: 1000.0, h: 640.0 };
        let (sz_h, agenda_bottom) = with_ui(
            ctx,
            |st| {
                st.cfg.home.media = true;
                st.cfg.home.timer = true;
                st.cfg.home.calendar = true;
                st.track = Some(sheen_platform::media::Track {
                    title: "Track".into(),
                    artist: "Artist".into(),
                    app: "Music.exe".into(),
                    cover: None,
                    duration: 120.0,
                    position: 30.0,
                    at: std::time::Instant::now(),
                    playing: true,
                    can_next: true,
                    can_prev: true,
                    can_seek: true,
                    sources: 1,
                });
                st.notes.push(sheen_platform::notify::Note { id: 1, app: "AppName".into(), aumid: String::new(), title: String::new(), body: "Hello".into(), at: 100, face: None, link: None });
                st.tab = Tab::Notes;
            },
            move |st, ui| {
                let sz = home::size(st, ctx);
                assert!(sz.1 <= ctx.h - 24.0);
                let mut ab = 0.0f32;
                ui.p.inner(sheen_core::rect(0.0, 0.0, sz.0, sz.1), |p| {
                    let mut p_ui = Ui::new(p, st, ctx);
                    home::draw(&mut p_ui);
                    let agenda = p_ui.out.spots.iter().find(|s| matches!(s.act, Act::Field(Field::Agenda))).expect("agenda field spot");
                    ab = agenda.r.bottom();
                    p_ui.p.inner(sheen_core::rect(0.0, 0.0, sz.0, 200.0), |bp| {
                        let mut b_ui = Ui::new(bp, st, ctx);
                        home::body(&mut b_ui);
                    });
                });
                (sz.1, ab)
            },
        );
        assert!(agenda_bottom <= sz_h);
    }

    #[test]
    fn switcher_paginates_100_windows_with_positive_shots() {
        let ctx = Ctx { apps: 0, monitor: 1, w: 960.0, h: 540.0 };
        with_ui(
            ctx,
            |st| {
                for i in 1..=100isize {
                    st.wins.push(sheen_platform::wins::Win { hwnd: i, title: format!("Window {i}"), aumid: String::new(), exe: format!("app{i}.exe"), pid: i as u32, minimized: false, monitor: 1 });
                    st.switch.push(i);
                }
            },
            move |st, ui| {
                let sz = switcher::size(st, ctx);
                assert!(sz.0 <= ctx.w && sz.1 <= ctx.h - 24.0, "size {sz:?} exceeds {ctx:?}");
                ui.p.inner(sheen_core::rect(0.0, 0.0, sz.0, sz.1), |p| {
                    let mut p_ui = Ui::new(p, st, ctx);
                    switcher::draw(&mut p_ui);
                    assert!(!p_ui.out.thumbs.is_empty());
                    for (_, shot) in &p_ui.out.thumbs {
                        assert!(shot.w > 0.0 && shot.h > 0.0, "non-positive shot {shot:?}");
                        assert!(shot.bottom() <= sz.1, "shot clips bottom: {shot:?} vs {}", sz.1);
                    }
                });
            },
        );
    }

    #[test]
    fn settings_fits_small_dpi_and_narrow_accent() {
        let ctx = Ctx { apps: 0, monitor: 1, w: 960.0, h: 540.0 };
        with_ui(
            ctx,
            |_| {},
            move |st, ui| {
                let sz = size(st, ui.p.shared(), ctx, &What::Settings(Page::Look));
                ui.p.inner(sheen_core::rect(0.0, 0.0, sz.0, sz.1), |p| {
                    let mut p_ui = Ui::new(p, st, ctx);
                    settings::draw(&mut p_ui, Page::Look);
                    let radios: Vec<_> = p_ui.out.spots.iter().filter(|s| matches!(s.role, Role::Radio(_))).collect();
                    assert_eq!(radios.len(), Page::ALL.len());
                    for s in radios {
                        assert!(s.r.bottom() <= sz.1, "nav item clipped: {:?}", s.r);
                    }
                });
                // Narrow settings body keeps Accent swatches inside bounds.
                ui.p.inner(sheen_core::rect(0.0, 0.0, 320.0, 500.0), |p| {
                    let mut b_ui = Ui::new(p, st, ctx);
                    settings::body(&mut b_ui, Page::Look);
                    let swatches: Vec<_> = b_ui.out.spots.iter().filter(|s| matches!(s.role, Role::Radio(_)) && !matches!(s.act, Act::ApplyLookPreset(_)) && s.r.w <= 32.0).collect();
                    assert_eq!(swatches.len(), 10);
                    let min_x = swatches.iter().map(|s| s.r.x).fold(f32::MAX, f32::min);
                    assert!(min_x > 80.0, "Accent swatches intruded on title area: min_x={min_x}");
                });
            },
        );
    }

    #[test]
    fn disk_zero_total_and_quick_overflow_do_not_clip() {
        let ctx = Ctx { apps: 0, monitor: 1, w: 960.0, h: 420.0 };
        with_ui(
            ctx,
            |st| {
                st.stats.disks.push(sheen_platform::stats::Disk { letter: 'Z', label: String::new(), total: 0, free: 0, busy: 0.0 });
                st.plans.push(sheen_platform::power::Plan { id: 1, name: "Balanced".into(), active: true });
                st.plans.push(sheen_platform::power::Plan { id: 2, name: "High".into(), active: false });
            },
            move |st, ui| {
                let dsz = widgets::size(st, ctx, &What::Widget(sheen_core::config::Island::Disk));
                assert!(dsz.1 <= ctx.h - 90.0);
                ui.p.inner(sheen_core::rect(0.0, 0.0, dsz.0, dsz.1), |p| {
                    let mut w_ui = Ui::new(p, st, ctx);
                    widgets::draw(&mut w_ui, &What::Widget(sheen_core::config::Island::Disk));
                });
                let qsz = quick::size(st, ctx, Quick::Main);
                assert!(qsz.1 <= ctx.h - 24.0);
                ui.p.inner(sheen_core::rect(0.0, 0.0, qsz.0, qsz.1), |p| {
                    let mut q_ui = Ui::new(p, st, ctx);
                    quick::draw(&mut q_ui, Quick::Main);
                    assert!(q_ui.out.body.is_some(), "Quick::Main overflow should populate body");
                });
                ui.p.inner(sheen_core::rect(0.0, 0.0, qsz.0, 300.0), |p| {
                    let mut qb_ui = Ui::new(p, st, ctx);
                    quick::body(&mut qb_ui, Quick::Main);
                });
            },
        );
    }

    #[test]
    fn settings_multi_strip_retains_all_spots_edits_and_looks_gallery() {
        let ctx = Ctx { apps: 0, monitor: 1, w: 1280.0, h: 720.0 };
        with_ui(
            ctx,
            |st| {
                st.field = Some(Field::Font);
            },
            move |st, ui| {
                // Simulate Body::paint multi-strip rendering: strip 0 (0..480) then strip 1 (480..960).
                // Only the final strip's `Out` survives in surface::Body, so every strip MUST emit
                // identical, complete interactive spots and text-field edits for the full page.
                let body_w = settings::W - settings::NAV - 52.0;
                for page in Page::ALL {
                    let mut out0 = crate::ui::Out::default();
                    let mut out1 = crate::ui::Out::default();
                    let mut total = 1000.0;
                    ui.p.inner(sheen_core::rect(0.0, 0.0, settings::W, settings::H), |p| {
                        let mut d_ui = Ui::new(p, st, ctx);
                        settings::draw(&mut d_ui, page);
                        if let Some((_, h)) = d_ui.out.body {
                            total = h;
                        }
                    });
                    // Strip 0: visible y in [0, 480]
                    ui.p.inner(sheen_core::rect(0.0, 0.0, body_w, 480.0), |strip_p| {
                        strip_p.inner(sheen_core::rect(0.0, 0.0, body_w, total), |p| {
                            let mut b_ui = Ui::new(p, st, ctx);
                            settings::body(&mut b_ui, page);
                            out0 = b_ui.out;
                        });
                    });
                    // Strip 1: visible y in [480, 960]
                    ui.p.inner(sheen_core::rect(0.0, 0.0, body_w, 480.0), |strip_p| {
                        strip_p.inner(sheen_core::rect(0.0, -480.0, body_w, total), |p| {
                            let mut b_ui = Ui::new(p, st, ctx);
                            settings::body(&mut b_ui, page);
                            out1 = b_ui.out;
                        });
                    });
                    assert_eq!(out0.spots.len(), out1.spots.len(), "page {page:?} lost spots on strip 1");
                    assert_eq!(out0.edits.len(), out1.edits.len(), "page {page:?} lost edits on strip 1");
                    assert_eq!(out0.caret, out1.caret, "page {page:?} lost caret on strip 1");
                    for (idx, (a, b)) in out0.spots.iter().zip(out1.spots.iter()).enumerate() {
                        assert_eq!(a.r, b.r, "page {page:?} spot {idx} rect mismatch across strips");
                        assert_eq!(a.label, b.label, "page {page:?} spot {idx} label mismatch across strips");
                        assert!(!matches!(b.act, Act::None), "page {page:?} spot {idx} ({}) degraded to Act::None on strip 1", b.label);
                    }
                    if page == Page::Look {
                        for preset_idx in 0..sheen_core::looks::PRESETS.len() {
                            assert!(out1.spots.iter().any(|s| matches!(s.act, Act::ApplyLookPreset(i) if i == preset_idx)), "Page::Look strip 1 missing Looks Gallery preset {preset_idx}");
                        }
                        assert!(out1.spots.iter().any(|s| matches!(s.act, Act::Slide(Slide::Tint))), "Page::Look strip 1 missing Tint slider");
                        assert!(out1.spots.iter().any(|s| matches!(s.act, Act::Slide(Slide::Light))), "Page::Look strip 1 missing Light slider");
                        assert!(out1.edits.iter().any(|(f, _, _)| *f == Field::Font), "Page::Look strip 1 missing Font field edit rect");
                        assert!(out1.caret.is_some(), "Page::Look strip 1 lost caret for active Field::Font");
                    }
                    if page == Page::Keys {
                        assert!(out1.spots.iter().any(|s| matches!(s.act, Act::ElevatedMode(_))), "Page::Keys strip 1 missing Run as administrator switch");
                        assert!(out1.spots.iter().any(|s| matches!(s.act, Act::RecordHotkey(_))), "Page::Keys strip 1 missing hotkey record spots");
                    }
                }
            },
        );
    }
}
