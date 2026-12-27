//! What each piece of glass shows. Views only read the state; clicking returns an `Act`.
pub mod bar;
pub mod clips;
pub mod home;
pub mod menu;
pub mod quick;
pub mod settings;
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
    pub const CLOCK: u32 = 1;
    pub const MEDIA: u32 = 1 << 1;
    pub const SOUND: u32 = 1 << 2;
    pub const NET: u32 = 1 << 3;
    pub const POWER: u32 = 1 << 4;
    pub const STATS: u32 = 1 << 5;
    pub const APPS: u32 = 1 << 6;
    pub const ICONS: u32 = 1 << 7;
    pub const NOTES: u32 = 1 << 8;
    pub const TRAY: u32 = 1 << 9;
    pub const WEATHER: u32 = 1 << 10;
    pub const AGENDA: u32 = 1 << 11;
    pub const LISTS: u32 = 1 << 12;
    pub const TIMER: u32 = 1 << 13;
    pub const SEARCH: u32 = 1 << 14;
    pub const LIMITS: u32 = 1 << 15;
    pub const GITHUB: u32 = 1 << 16;
    pub const SCREEN: u32 = 1 << 17;
    pub const WALL: u32 = 1 << 18;
    pub const EDIT: u32 = 1 << 19;
    pub const PRIVACY: u32 = 1 << 20;
    pub const PILL: u32 = 1 << 21;
    pub const VIEW: u32 = 1 << 22;
    pub const UPDATE: u32 = 1 << 23;
    pub const PLAYERS: u32 = 1 << 24;
    /// Pictures that somebody waits for. No view names it: a page is painted again when one of them was missing on it.
    pub const ARRIVED: u32 = 1 << 25;
    pub const ALL: u32 = u32::MAX;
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
        What::Island(i) | What::Widget(i) => settings::island_name(*i).into(),
    }
}

pub fn topics(w: &What) -> u32 {
    use sheen_core::config::Island as I;
    use topic::*;
    match w {
        What::Island(I::Pill) => PILL | MEDIA | TIMER | NOTES | ICONS | AGENDA | CLOCK | SOUND | LISTS,
        What::Island(I::Status) => CLOCK | NET | SOUND | POWER | WEATHER | PRIVACY,
        What::Island(I::Tray) => TRAY | ICONS,
        What::Island(I::Apps) | What::Widget(I::Apps) => APPS | ICONS,
        What::Island(I::Memory | I::Cpu | I::Gpu | I::Disk | I::Network) => STATS,
        What::Widget(I::Memory | I::Cpu | I::Gpu | I::Disk | I::Network) => STATS | ICONS,
        What::Island(I::Ai) => LIMITS | CLOCK,
        What::Widget(I::Ai) => LIMITS | CLOCK | APPS | ICONS,
        What::Island(I::Github) | What::Widget(I::Github) => GITHUB | CLOCK,
        What::Island(I::ScreenTime) | What::Widget(I::ScreenTime) => SCREEN | ICONS | VIEW | CLOCK | APPS,
        What::Island(I::Wallpaper) | What::Widget(I::Wallpaper) => WALL | ICONS,
        What::Widget(_) => VIEW,
        What::Home => MEDIA | TIMER | NOTES | ICONS | AGENDA | CLOCK | LISTS | EDIT | VIEW | UPDATE,
        What::Start => SEARCH | ICONS | APPS | EDIT | VIEW,
        What::Code => PILL | VIEW,
        What::Clips => LISTS | ICONS | EDIT | VIEW | CLOCK,
        What::Shot => PILL | LISTS | ICONS | VIEW,
        What::Update => UPDATE | VIEW,
        What::Switcher => VIEW | ICONS | EDIT,
        What::Quick(_) => SOUND | NET | POWER | TRAY | ICONS | VIEW | EDIT | TIMER | PRIVACY,
        What::Weather => WEATHER,
        What::Windows(_) => APPS | ICONS | PLAYERS | MEDIA,
        What::Carried(_) => APPS | ICONS,
        What::Menu(_) => VIEW,
        What::Tip(_) => 0,
        What::Settings(_) => VIEW | EDIT | ICONS | UPDATE | LIMITS | NOTES,
        What::Welcome(_) => VIEW | EDIT | ICONS | UPDATE,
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

pub fn key(st: &State, w: &What) -> Key {
    use sheen_core::config::Island as I;
    let (shell, content) = match w {
        What::Island(I::Pill) => (
            match st.pill() {
                Pill::Media => format!("m{}", st.track.as_ref().map_or("", |t| t.title.as_str())),
                Pill::Shot => format!("s{}", st.shot.map_or(0, |s| s.id)),
                Pill::Toast => st.toast.as_ref().map_or(String::new(), |t| format!("t{}{}", t.note.id, t.note.title)),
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
        What::Settings(_) => (settings::W.min(ctx.w - 24.0), settings::H.min(ctx.h - 90.0)),
        What::Welcome(_) => welcome::size(ctx),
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
    }
}

/// The scrolled part, if `draw` declared one. The area is as wide as the window onto it.
pub fn body(ui: &mut Ui, w: &What) {
    match w {
        What::Home => home::body(ui),
        What::Start => start::body(ui),
        What::Clips => clips::body(ui),
        What::Quick(q) => quick::body(ui, *q),
        What::Settings(p) => settings::body(ui, *p),
        What::Update => update::body(ui),
        What::Widget(_) | What::Weather | What::Windows(_) => widgets::body(ui, w),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::Role;

    fn test_state() -> State {
        let look = sheen_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false, accent: None };
        State::new(Default::default(), look)
    }

    fn with_ui<T: Send + 'static>(ctx: Ctx, st_fn: impl FnOnce(&mut State) + Send + 'static, draw_fn: impl FnOnce(&State, &mut Ui) -> T + Send + 'static) -> T {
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
    fn topics_cover_all_consumed_state() {
        use sheen_core::config::Island as I;
        use topic::*;
        assert_eq!(topics(&What::Settings(Page::Ai)) & (LIMITS | NOTES), LIMITS | NOTES);
        assert_eq!(topics(&What::Quick(Quick::Main)) & PRIVACY, PRIVACY);
        assert_eq!(topics(&What::Widget(I::Ai)) & (APPS | ICONS), APPS | ICONS);
        assert_eq!(topics(&What::Island(I::Github)) & CLOCK, CLOCK);
        assert_eq!(topics(&What::Widget(I::Github)) & CLOCK, CLOCK);
        assert_eq!(topics(&What::Island(I::ScreenTime)) & (CLOCK | APPS), CLOCK | APPS);
        assert_eq!(topics(&What::Widget(I::ScreenTime)) & (CLOCK | APPS), CLOCK | APPS);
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
                    let radios: Vec<_> = b_ui.out.spots.iter().filter(|s| matches!(s.role, Role::Radio(_))).collect();
                    assert!(!radios.is_empty());
                    let min_x = radios.iter().map(|s| s.r.x).fold(f32::MAX, f32::min);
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
}
