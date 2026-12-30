//! Shell-level black-box acceptance & regression tests covering V1-V10, F1-F10, E1-E10, and 1.1.1 invariants.
use crate::acts::At;
use crate::app::{App, Run};
use crate::jobs::Copied;
use crate::overlay::Slot;
use crate::search;
use crate::state::*;
use crate::ui::{Ctx, Ui};
use crate::views;
use crate::win::{Button, Ev};
use sheen_compose::Gfx;
use sheen_core::config::{Bar, Config, Edge, Island};
use sheen_core::date::Date;
use sheen_core::edit::TextBox;
use sheen_core::ics::Event;
use sheen_core::layout::SnapZone;
use sheen_core::looks;
use sheen_core::stash::{Picture, StashKind, Transform};
use sheen_core::usage;
use sheen_core::Rect;
use sheen_platform as os;
use sheen_platform::audio::Device;
use sheen_platform::image::Pixels;
use sheen_platform::media::{Player, Track};
use sheen_platform::util::SystemLook;
use sheen_platform::wins::{VirtualDesktop, Win};
use std::sync::Mutex;
use std::time::Instant;

pub(crate) static APP_TEST_LOCK: Mutex<()> = Mutex::new(());

fn test_look() -> SystemLook {
    SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false, accent: None, text: 1.0, contrast: None }
}

fn with_ui<T: Send + 'static>(ctx: Ctx, st_fn: impl FnOnce(&mut State) + Send + 'static, draw_fn: impl FnOnce(&State, &mut Ui) -> T + Send + 'static) -> T {
    std::thread::spawn(move || {
        use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT};
        let opts = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
        let _dq = unsafe { CreateDispatcherQueueController(opts) }.expect("dispatcher queue");
        let gfx = Gfx::new().expect("WARP Gfx::new");
        let mut st = State::new(Config::default(), test_look());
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
    .expect("v12 view test thread panicked")
}

#[test]
fn f1_search_results_units_currency_tz_color_commands_and_bangs() {
    let mut st = State::new(Config::default(), test_look());
    st.now = Date::new(2026, 1, 15).at(12 * 60);
    st.wins.push(Win { hwnd: 42, title: "Scratchpad".into(), aumid: "Notepad".into(), exe: r"C:\Windows\notepad.exe".into(), pid: 4242, minimized: false, monitor: 1 });
    st.owner.insert(42, "Notepad".into());

    // Unit conversion
    let u = search::results(&st, "180 cm in ft");
    assert!(u.iter().any(|h| h.title.contains("ft") && matches!(&h.act, Act::Copy(_))), "{:?}", u.iter().map(|h| &h.title).collect::<Vec<_>>());

    // Offline/cached currency conversion
    let c = search::results(&st, "120 usd to eur");
    assert!(c.iter().any(|h| h.title.contains("EUR") && matches!(&h.act, Act::Copy(_))));

    // Timezone conversion
    let tz_hits = search::results(&st, "3pm est in warsaw");
    assert!(tz_hits.iter().any(|h| h.title.contains("Europe/Warsaw") && matches!(&h.act, Act::Copy(_))));

    // Color swatch + copy actions
    let col = search::results(&st, "#3b82f6");
    let swatch = col.iter().find(|h| matches!(h.icon, IconRef::Swatch(_))).expect("color swatch hit");
    assert_eq!(swatch.title, "#3b82f6");
    assert_eq!(swatch.more.len(), 4);

    // Search bangs
    for (q, host) in
        [("!yt lofi", "youtube.com"), ("!gh sheen", "github.com"), ("!w rust", "wikipedia.org"), ("!g rust", "google.com"), ("!ddg rust", "duckduckgo.com"), ("!maps warsaw", "google.com/maps")]
    {
        let hits = search::results(&st, q);
        assert!(hits.iter().any(|h| matches!(&h.act, Act::Url(u) if u.contains(host))), "missing bang {q}");
    }

    // `>` system commands
    for (q, check) in [
        ("> restart explorer", Box::new(|a: &Act| matches!(a, Act::RestartExplorer)) as Box<dyn Fn(&Act) -> bool>),
        ("> empty recycle bin", Box::new(|a: &Act| matches!(a, Act::EmptyRecycleBin))),
        ("> lock", Box::new(|a: &Act| matches!(a, Act::Session(Session::Lock)))),
        ("> sleep", Box::new(|a: &Act| matches!(a, Act::Session(Session::Sleep)))),
        ("> sleep in 30m", Box::new(|a: &Act| matches!(a, Act::SleepIn(1800)))),
        ("> toggle hdr", Box::new(|a: &Act| matches!(a, Act::ToggleHdr))),
        ("> toggle dnd", Box::new(|a: &Act| matches!(a, Act::ToggleDnd))),
        ("> keep awake", Box::new(|a: &Act| matches!(a, Act::KeepAwake(KeepAwakeMode::Indefinite)))),
        ("> restore taskbar", Box::new(|a: &Act| matches!(a, Act::RestoreTaskbar))),
        ("> kill Scratchpad", Box::new(|a: &Act| matches!(a, Act::EndProcess(4242)))),
    ] {
        let hits = search::results(&st, q);
        assert!(hits.iter().any(|h| check(&h.act)), "missing command for `{q}`: {:?}", hits.iter().map(|h| &h.title).collect::<Vec<_>>());
    }

    // Gate 2 regression (F1): `> sleep in 30m` must emit a single SleepIn(1800) hit (no duplicate).
    let sleep_hits = search::results(&st, "> sleep in 30m");
    let sleep_count = sleep_hits.iter().filter(|h| matches!(h.act, Act::SleepIn(1800))).count();
    assert_eq!(sleep_count, 1, "expected 1 hit for `> sleep in 30m`, got {sleep_count}: {:?}", sleep_hits.iter().map(|h| &h.title).collect::<Vec<_>>());
}

#[test]
fn f2_f4_f5_f7_f8_f9_e1_e2_e4_e6_e7_e8_e9_e10_views_and_state() {
    let ctx = Ctx { apps: 4, monitor: 1, w: 1280.0, h: 900.0 };

    // F2 Switcher emits Snap, SwitchDesktop, NewDesktop, MoveToDesktop; Menu emits Snap & PasteTransform
    with_ui(
        ctx,
        |st| {
            st.wins.push(Win { hwnd: 101, title: "Editor".into(), aumid: "Code".into(), exe: "Code.exe".into(), pid: 101, minimized: false, monitor: 1 });
            st.switch.push(101);
            st.desktops = vec![
                VirtualDesktop { id: "{1111}".into(), index: 0, name: "Desktop 1".into(), active: true },
                VirtualDesktop { id: "{2222}".into(), index: 1, name: "Desktop 2".into(), active: false },
            ];
        },
        move |st, ui| {
            let sz = views::size(st, ui.p.shared(), ctx, &What::Switcher);
            ui.p.inner(Rect { x: 0.0, y: 0.0, w: sz.0, h: sz.1 }, |p| {
                let mut p_ui = Ui::new(p, st, ctx);
                views::draw(&mut p_ui, &What::Switcher);
                assert!(p_ui.out.spots.iter().any(|s| matches!(s.act, Act::Snap(101, SnapZone::HalfLeft))));
                assert!(p_ui.out.spots.iter().any(|s| matches!(s.act, Act::SwitchDesktop(1))));
                assert!(p_ui.out.spots.iter().any(|s| matches!(s.act, Act::NewDesktop)));
                assert!(p_ui.out.spots.iter().any(|s| matches!(s.act, Act::MoveToDesktop(101, ref d) if d == "{2222}")));
            });
        },
    );

    // F4 Quick::Sound & Bar mic_muted indicator; F7 link_brightness & night_light in Quick::Power; F9 hover scrub & pill_hover; F8 join_url 10m window
    with_ui(
        ctx,
        |st| {
            st.sound.has_mic = true;
            st.sound.mic_muted = true;
            st.sound.devices = vec![Device { id: "dev1".into(), name: "Speakers".into(), headphones: false }];
            st.cfg.look.night_light = true;
            st.cfg.look.link_brightness = true;
            st.screens = vec![os::power::Screen { monitor: 1, level: 0.6 }, os::power::Screen { monitor: 2, level: 0.4 }];
            st.track = Some(Track {
                app: "Spotify.exe".into(),
                title: "Track One".into(),
                artist: "Artist".into(),
                cover: None,
                playing: true,
                position: 45.0,
                duration: 180.0,
                at: Instant::now(),
                can_next: true,
                can_prev: true,
                can_seek: true,
                sources: 2,
            });
            st.players = vec![
                Player { key: 1, app: "Spotify.exe".into(), playing: true, can_play_pause: true, can_prev: true, can_next: true },
                Player { key: 2, app: "msedge.exe".into(), playing: false, can_play_pause: true, can_prev: true, can_next: true },
            ];
            st.pinned_player = Some("Spotify.exe".into());
            st.media_hover_secs = Some(90.0);
            st.pill_hover = true;

            let now = Date::new(2026, 1, 15).at(12 * 60);
            st.now = now;
            st.day = Date::of(now);
            st.events.push(Event {
                title: "Standup".into(),
                place: String::new(),
                start: now + 300, // 5 min from now (within 10m join window)
                end: now + 1800,
                all_day: false,
                join_url: Some("https://meet.google.com/abc-defg-hij".into()),
            });
            st.events.push(Event { title: "Afternoon sync".into(), place: String::new(), start: now + 3600, end: now + 5400, all_day: false, join_url: None });
        },
        move |st, ui| {
            // Bar Status shows mic muted indicator; Home shows Join button & player switcher; Pill hover shows media controls
            let s_sz = views::size(st, ui.p.shared(), ctx, &What::Island(Island::Status));
            let mut unmuted = State::new(st.cfg.clone(), test_look());
            unmuted.now = st.now;
            unmuted.sound = st.sound.clone();
            unmuted.sound.mic_muted = false;
            let unmuted_sz = views::size(&unmuted, ui.p.shared(), ctx, &What::Island(Island::Status));
            assert!(s_sz.0 > unmuted_sz.0, "muted mic indicator should widen status island: muted={} unmuted={}", s_sz.0, unmuted_sz.0);
            ui.p.inner(Rect { x: 0.0, y: 0.0, w: s_sz.0, h: s_sz.1 }, |p| {
                let mut s_ui = Ui::new(p, st, ctx);
                views::draw(&mut s_ui, &What::Island(Island::Status));
                assert!(s_ui.out.spots.iter().any(|s| matches!(s.act, Act::Toggle(What::Quick(Quick::Main)))));
            });

            let p_sz = views::size(st, ui.p.shared(), ctx, &What::Island(Island::Pill));
            ui.p.inner(Rect { x: 0.0, y: 0.0, w: p_sz.0, h: p_sz.1 }, |p| {
                let mut p_ui = Ui::new(p, st, ctx);
                views::draw(&mut p_ui, &What::Island(Island::Pill));
                assert!(p_ui.out.spots.iter().any(|s| matches!(s.act, Act::Media(os::media::Cmd::Toggle))));
            });

            let h_sz = views::size(st, ui.p.shared(), ctx, &What::Home);
            ui.p.inner(Rect { x: 0.0, y: 0.0, w: h_sz.0, h: h_sz.1 }, |p| {
                let mut h_ui = Ui::new(p, st, ctx);
                views::draw(&mut h_ui, &What::Home);
                assert!(h_ui.out.spots.iter().any(|s| matches!(s.act, Act::PinPlayer(None))));
                assert!(h_ui.out.spots.iter().any(|s| matches!(s.act, Act::SelectPlayer(ref app) if app == "msedge.exe")));
                assert!(h_ui.out.spots.iter().any(|s| matches!(&s.act, Act::Url(u) if u.contains("meet.google.com"))));
            });

            // Quick::Sound exposes ToggleMicMute, HideAudio, FavoriteAudio
            let qs_sz = views::size(st, ui.p.shared(), ctx, &What::Quick(Quick::Sound));
            ui.p.inner(Rect { x: 0.0, y: 0.0, w: qs_sz.0, h: 600.0 }, |p| {
                let mut q_ui = Ui::new(p, st, ctx);
                views::body(&mut q_ui, &What::Quick(Quick::Sound));
                assert!(q_ui.out.spots.iter().any(|s| matches!(s.act, Act::ToggleMicMute)));
                assert!(q_ui.out.spots.iter().any(|s| matches!(s.act, Act::HideAudio(ref id) if id == "dev1")));
                assert!(q_ui.out.spots.iter().any(|s| matches!(s.act, Act::FavoriteAudio(ref id) if id == "dev1")));
            });

            // Quick::Power exposes KeepAwake
            let qp_sz = views::size(st, ui.p.shared(), ctx, &What::Quick(Quick::Power));
            ui.p.inner(Rect { x: 0.0, y: 0.0, w: qp_sz.0, h: 600.0 }, |p| {
                let mut q_ui = Ui::new(p, st, ctx);
                views::body(&mut q_ui, &What::Quick(Quick::Power));
                assert!(q_ui.out.spots.iter().any(|s| matches!(s.act, Act::KeepAwake(KeepAwakeMode::Mins(30)))));
            });
        },
    );

    // E1 Customize, E2 SettingsSearch & ResetSettingsPage, E4 Shortcuts, E6 bar_gestures, E7 Shelf, E9 DetectCity/ics_status/ai_status, E10 tips
    with_ui(
        ctx,
        |st| {
            st.customize = true;
            st.drafts.insert(Field::SettingsSearch, TextBox::new("gestures"));
            st.ics_status.push(("https://cal.example/a.ics".into(), Ok(3)));
            st.ai_status = AiStatus { claude: AiProviderStatus::Connected, codex: AiProviderStatus::NeedsSignIn, antigravity: AiProviderStatus::NotInstalled, t3: AiProviderStatus::Offline };
            st.cfg.feeds.calendars.push("https://cal.example/a.ics".into());
            st.shelf.push(ShelfItem { id: 1, label: "notes.txt".into(), kind: ShelfKind::Text("hello".into()), added: 100 });
            st.active_tip = Some(("shot_drag".into(), "Tip: drag the thumbnail straight into any app".into()));
        },
        move |st, ui| {
            for w in [What::Customize, What::Shortcuts, What::Shelf] {
                let sz = views::size(st, ui.p.shared(), ctx, &w);
                let mut body = None;
                ui.p.inner(Rect { x: 0.0, y: 0.0, w: sz.0, h: sz.1 }, |p| {
                    let mut p_ui = Ui::new(p, st, ctx);
                    views::draw(&mut p_ui, &w);
                    body = p_ui.out.body;
                    assert!(!p_ui.out.spots.is_empty(), "{w:?} draw emitted no spots");
                });
                if let Some((r, h)) = body {
                    ui.p.inner(Rect { x: 0.0, y: 0.0, w: r.w, h: h.max(r.h) }, |p| {
                        let mut b_ui = Ui::new(p, st, ctx);
                        views::body(&mut b_ui, &w);
                        assert!(!b_ui.out.spots.is_empty() || w == What::Shortcuts, "{w:?} body");
                    });
                }
            }

            // SettingsSearch finds "bar_gestures" / JumpSetting
            let s_sz = views::size(st, ui.p.shared(), ctx, &What::Settings(Page::General));
            ui.p.inner(Rect { x: 0.0, y: 0.0, w: s_sz.0, h: 600.0 }, |p| {
                let mut b_ui = Ui::new(p, st, ctx);
                views::body(&mut b_ui, &What::Settings(Page::General));
                assert!(b_ui.out.spots.iter().any(|s| matches!(s.act, Act::JumpSetting(Page::Bar, _))));
            });

            // Active tip emits DismissTip / DisableAllTips on Pill
            let p_sz = views::size(st, ui.p.shared(), ctx, &What::Island(Island::Pill));
            ui.p.inner(Rect { x: 0.0, y: 0.0, w: p_sz.0, h: p_sz.1 }, |p| {
                let mut p_ui = Ui::new(p, st, ctx);
                views::draw(&mut p_ui, &What::Island(Island::Pill));
                assert!(p_ui.out.spots.iter().any(|s| matches!(s.act, Act::DismissTip(ref id) if id == "shot_drag")));
                assert!(p_ui.out.spots.iter().any(|s| matches!(s.act, Act::DisableAllTips)));
            });
        },
    );

    // E5 Menu::Stash PasteTransform actions
    with_ui(
        ctx,
        |st| {
            st.stash.push(StashKind::Text("{\"a\":1}".into()), 100, None);
        },
        move |st, ui| {
            let id = st.stash.items[0].id;
            let w = What::Menu(Menu::Stash(id));
            let sz = views::size(st, ui.p.shared(), ctx, &w);
            ui.p.inner(Rect { x: 0.0, y: 0.0, w: sz.0, h: sz.1 }, |p| {
                let mut m_ui = Ui::new(p, st, ctx);
                views::draw(&mut m_ui, &w);
                assert!(m_ui.out.spots.iter().any(|s| matches!(s.act, Act::PasteTransform(x, Transform::PrettyJson) if x == id)));
                assert!(m_ui.out.spots.iter().any(|s| matches!(s.act, Act::StashFolder(x, _) if x == id)));
            });
        },
    );

    // Gate 2 regression (E10): views::bar::draw on Pill::Idle must NOT leak "search_plugins"
    with_ui(
        ctx,
        |st| {
            st.active_tip = Some(("search_plugins".into(), "Tip: try math, unit conversions, or '>' commands".into()));
        },
        move |st, ui| {
            assert_eq!(st.pill(), Pill::Idle);
            let p_sz = views::size(st, ui.p.shared(), ctx, &What::Island(Island::Pill));
            ui.p.inner(Rect { x: 0.0, y: 0.0, w: p_sz.0, h: p_sz.1 }, |p| {
                let mut p_ui = Ui::new(p, st, ctx);
                views::draw(&mut p_ui, &What::Island(Island::Pill));
                assert!(!p_ui.out.spots.iter().any(|s| matches!(&s.act, Act::DismissTip(id) if id == "search_plugins")), "Pill::Idle leaked search_plugins tip");
            });
        },
    );
}

#[test]
fn app_actions_lifecycle_and_1_1_1_non_regression() {
    let _guard = APP_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    // 1.1.1 non-regression: Start host check preserves broadened is_start semantics
    assert!(!os::wins::is_start(0));

    // Isolated SHEEN_HOME temp directory so e:\apps\Sheen\data\* is never touched.
    let temp_home = std::env::temp_dir().join(format!("sheen-shell-v12-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_home);
    std::fs::create_dir_all(&temp_home).unwrap();
    let prev_home = std::env::var_os("SHEEN_HOME");
    std::env::set_var("SHEEN_HOME", &temp_home);

    let res = std::thread::spawn(move || {
        use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
        use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DispatcherQueueOptions, RoInitialize, RoUninitialize, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT, RO_INIT_SINGLETHREADED};
        unsafe {
            let _ = RoInitialize(RO_INIT_SINGLETHREADED);
            let _ = OleInitialize(None);
        }
        let opts = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
        let dq = unsafe { CreateDispatcherQueueController(opts) }.expect("dispatcher queue");

        struct HostCleanup(isize);
        impl Drop for HostCleanup {
            fn drop(&mut self) {
                if self.0 != 0 {
                    crate::win::destroy(self.0);
                }
            }
        }

        let mut app = App::new(Run { trial: true, hands_off: true, screens: 1, ready_event: None }).expect("App::new(trial, hands_off)");
        let _host_cleanup = HostCleanup(app.link_host());
        app.game = false;
        app.covered.clear();
        let at = At { monitor: app.st.monitor, slot: Slot::Bar(Island::Pill), from: Rect::default(), x: 0.0, y: 0.0 };

        // F4 HideAudio / FavoriteAudio
        app.act(Act::HideAudio("dev_hidden".into()), at);
        app.act(Act::FavoriteAudio("dev_fav".into()), at);
        assert!(app.st.cfg.hidden_audio.contains(&"dev_hidden".into()));
        assert!(app.st.cfg.favorite_audio.contains(&"dev_fav".into()));
        app.act(Act::HideAudio("dev_hidden".into()), at);
        assert!(!app.st.cfg.hidden_audio.contains(&"dev_hidden".into()));

        // F5 StashReveal / StashFolder / ClipFolder / StashPin sensitive refusal / sensitive expiry sweep
        app.keep(StashKind::Text("ghp_1234567890abcdefghij".into()));
        let sec_id = app.st.stash.items[0].id;
        assert!(app.st.stash.get(sec_id).unwrap().sensitive);
        app.act(Act::StashPin(sec_id), at);
        assert!(!app.st.stash.get(sec_id).unwrap().pinned, "sensitive ephemeral item must refuse pinning");
        app.act(Act::StashReveal(sec_id), at);
        assert!(app.st.stash.get(sec_id).unwrap().revealed);
        app.act(Act::StashFolder(sec_id, Some("Secrets".into())), at);
        app.act(Act::ClipFolder(Some("Secrets".into())), at);
        assert_eq!(app.st.clip_folder.as_deref(), Some("Secrets"));
        app.st.stash.items[0].expires_at = Some(0);
        app.sweep_stash_expired();
        assert!(app.st.stash.get(sec_id).is_none());

        // F7 KeepAwake
        app.act(Act::KeepAwake(KeepAwakeMode::Mins(30)), at);
        assert!(app.st.keep_awake.is_some());
        app.act(Act::KeepAwake(KeepAwakeMode::Off), at);
        assert!(app.st.keep_awake.is_none());

        // F8 FocusSession auto-DND save & restore + ScreenTime focus record
        assert!(!app.st.cfg.alerts.do_not_disturb);
        app.act(Act::FocusSession(25), at);
        assert!(app.st.focus_mode);
        assert!(app.st.cfg.alerts.do_not_disturb);
        assert_eq!(app.st.prev_dnd, Some(false));
        app.act(Act::TimerStop, at);
        assert!(!app.st.focus_mode);
        assert!(!app.st.cfg.alerts.do_not_disturb);
        let today = app.st.today();
        usage::record_focus(&mut app.st.screen, today, 25);
        assert_eq!(usage::focus_minutes(&app.st.screen, today), 25);

        // F9 PinPlayer / SelectPlayer
        app.act(Act::PinPlayer(Some("Spotify.exe".into())), at);
        assert_eq!(app.st.pinned_player.as_deref(), Some("Spotify.exe"));
        app.act(Act::SelectPlayer("Spotify.exe".into()), at);
        app.act(Act::PinPlayer(None), at);
        assert_eq!(app.st.pinned_player, None);

        // F10 Profiles Save / Apply / Delete
        app.set(|c| c.look.tint = 0.42);
        app.act(Act::SaveProfile("DeepFocus".into()), at);
        assert!(app.st.cfg.profiles.iter().any(|p| p.name == "DeepFocus"));
        app.set(|c| c.look.tint = 0.2);
        app.act(Act::ApplyProfile("DeepFocus".into()), at);
        assert!((app.st.cfg.look.tint - 0.42).abs() < 1e-5);
        app.act(Act::DeleteProfile("DeepFocus".into()), at);
        assert!(!app.st.cfg.profiles.iter().any(|p| p.name == "DeepFocus"));

        // E1 CustomizeToggle / BarAddIsland / BarRemoveIsland / BarResetLayout + bar drag & close(false) invariants
        assert!(!app.st.customize);
        app.act(Act::CustomizeToggle, at);
        assert!(app.st.customize);
        assert_eq!(app.panel(), Some(&What::Customize));

        // Verify bar island drag reorders cfg.bar.order even while What::Customize is open (st.customize == true).
        app.aside();
        let dirty = std::mem::replace(&mut app.dirty, 0) | crate::views::topic::ALL;
        for s in &mut app.screens {
            s.refresh(&app.st, app.motion, &app.shown, dirty).expect("refresh screen");
        }
        let (h, scale, island_id, sx_dip, sy_dip, target_dip) = {
            let scr = &app.screens[0];
            let mut all_bars = scr.bar.iter().filter(|(_, s)| s.rect.w > 0.0).map(|(i, s)| (*i, s)).collect::<Vec<_>>();
            all_bars.sort_by(|a, b| a.1.rect.x.total_cmp(&b.1.rect.x));
            let first = all_bars.iter().filter(|(i, _)| *i != Island::Pill && *i != Island::Apps).find_map(|(i, s)| {
                let sp = s.page.out.spots.iter().find(|sp| sp.drag.is_none() && !matches!(sp.act, Act::Field(_) | Act::Slide(_)))?;
                Some((*i, s.rect, (s.rect.x + sp.r.cx(), s.rect.y + sp.r.cy())))
            });
            let last = all_bars.last().map(|(_, s)| s.rect);
            first
                .zip(last)
                .and_then(|((i, r0, (sx, sy)), r1)| (r1.right() > r0.right() + 12.0).then_some((scr.input, scr.scale, i, sx, sy, r1.right() + 10.0)))
                .expect("expected draggable non-pill bar island and right neighbour on screen 0")
        };
        let before_order = app.st.cfg.bar.order.clone();
        let (sx, sy, ex) = ((sx_dip * scale).round() as i32, (sy_dip * scale).round() as i32, (target_dip * scale).round() as i32);
        app.input(Ev::Press(h, Button::Left, sx, sy));
        app.input(Ev::Move(h, ex, sy));
        app.input(Ev::Release(h, Button::Left, ex, sy));
        assert_ne!(app.st.cfg.bar.order, before_order, "island {island_id:?} drag while Customize is open should reorder bar");
        app.act(Act::BarResetLayout, at);
        assert!(app.st.customize && app.panel() == Some(&What::Customize));

        // Second CustomizeToggle closes What::Customize and resets st.customize = false.
        app.act(Act::CustomizeToggle, at);
        assert!(!app.st.customize);
        assert_ne!(app.panel(), Some(&What::Customize));

        // Opening CustomizeToggle then calling app.close(false) also resets st.customize = false.
        app.act(Act::CustomizeToggle, at);
        assert!(app.st.customize && app.panel() == Some(&What::Customize));
        app.close(false);
        assert!(!app.st.customize);
        assert!(app.panel().is_none());

        app.act(Act::BarRemoveIsland(Island::Cpu), at);
        assert!(!app.st.cfg.bar.order.contains(&Island::Cpu));
        app.act(Act::BarAddIsland(Island::Cpu), at);
        assert!(app.st.cfg.bar.order.contains(&Island::Cpu));
        app.act(Act::BarResetLayout, at);
        assert_eq!(app.st.cfg.bar.order, Bar::default().order);

        // E2 ResetSettingsPage, JumpSetting & Open(Settings) clearing Field::SettingsSearch
        app.act(Act::Open(What::Settings(Page::General)), at);
        app.st.drafts.insert(Field::SettingsSearch, TextBox::new("hotkey"));
        app.set_field(Some(Field::SettingsSearch));
        app.act(Act::JumpSetting(Page::Keys, "Keys".into()), at);
        assert_eq!(app.panel(), Some(&What::Settings(Page::Keys)));
        assert!(app.st.draft(Field::SettingsSearch).is_empty(), "JumpSetting must clear SettingsSearch");
        assert_ne!(app.st.field, Some(Field::SettingsSearch));

        app.st.drafts.insert(Field::SettingsSearch, TextBox::new("tint"));
        app.set_field(Some(Field::SettingsSearch));
        app.act(Act::Open(What::Settings(Page::Look)), at);
        assert_eq!(app.panel(), Some(&What::Settings(Page::Look)));
        assert!(app.st.draft(Field::SettingsSearch).is_empty(), "Open(Settings(Look)) must clear SettingsSearch");
        assert_ne!(app.st.field, Some(Field::SettingsSearch));
        app.close(false);

        app.set(|c| c.bar.bar_gestures = false);
        assert!(!app.st.cfg.bar.bar_gestures);
        app.act(Act::ResetSettingsPage(Page::Bar), at);
        assert!(app.st.cfg.bar.bar_gestures);

        // E3 ApplyLookPreset (all 6 presets)
        for idx in 0..looks::PRESETS.len() {
            app.act(Act::ApplyLookPreset(idx), at);
            assert_eq!(app.st.cfg.look.glass, looks::PRESETS[idx].glass);
        }

        // E4 RecordHotkey / ResetHotkeys
        app.act(Act::RecordHotkey(Some("mic_mute".into())), at);
        assert_eq!(app.st.recording_hotkey.as_deref(), Some("mic_mute"));
        app.set(|c| c.hotkeys.mic_mute = "Ctrl+Alt+M".into());
        app.act(Act::ResetHotkeys, at);
        assert_eq!(app.st.cfg.hotkeys.mic_mute, "Win+Shift+M");

        // E5 PendingRevert confirm & revert
        app.set(|c| c.bar.edge = Edge::Top);
        assert!(app.st.pending_revert.is_some());
        app.act(Act::RevertChange, at);
        assert_eq!(app.st.cfg.bar.edge, Edge::Bottom);
        assert!(app.st.pending_revert.is_none());
        app.set(|c| c.bar.edge = Edge::Top);
        assert!(app.st.pending_revert.is_some());
        app.act(Act::ConfirmChange, at);
        assert_eq!(app.st.cfg.bar.edge, Edge::Top);
        assert!(app.st.pending_revert.is_none());
        app.set_without_revert(Config::default());

        // E7 Drop shelf cap 12 (Files / Image / Text) + ShelfRemove / ShelfClear
        app.drop_on_pill = true;
        app.dropped(0, vec![r"C:\tmp\photo.png".into()], None);
        assert!(matches!(app.st.shelf[0].kind, ShelfKind::Image(..)));
        app.drop_on_pill = true;
        app.dropped(0, vec![r"C:\tmp\a.txt".into(), r"C:\tmp\b.txt".into()], None);
        assert!(matches!(app.st.shelf[0].kind, ShelfKind::Files(_)));
        for n in 0..12 {
            app.drop_on_pill = true;
            app.dropped(0, vec![], Some(format!("snippet {n}")));
        }
        assert_eq!(app.st.shelf.len(), 12, "shelf must cap at 12 items");
        let rm_id = app.st.shelf[0].id;
        app.act(Act::ShelfRemove(rm_id), at);
        assert_eq!(app.st.shelf.len(), 11);
        app.act(Act::ShelfClear, at);
        assert!(app.st.shelf.is_empty());

        // E8 AddReminder / SnoozeReminder (+5m / +10m) / DismissReminder
        let now_s = app.st.now;
        app.act(Act::AddReminder("Check oven".into(), now_s + 60), at);
        assert_eq!(app.st.reminders.len(), 1);
        let rem_id = app.st.reminders[0].id;
        app.act(Act::SnoozeReminder(rem_id, 5), at);
        assert!(app.st.reminders[0].at >= now_s + 4 * 60);
        app.act(Act::SnoozeReminder(rem_id, 10), at);
        assert!(app.st.reminders[0].at >= now_s + 9 * 60);
        app.act(Act::DismissReminder(rem_id), at);
        assert!(app.st.reminders.is_empty());

        // E10 seen_tips + real runtime triggers (search_plugins, customize_bar, shot_drag, media_gestures) + DismissTip / DisableAllTips
        app.set_without_revert(Config::default());
        app.game = false;
        app.covered.clear();
        app.st.cfg.general.tips_enabled = true;
        app.st.cfg.seen_tips.clear();
        app.st.active_tip = None;

        // 1) search_plugins via prepare(What::Start)
        app.open(What::Start, Some(app.st.monitor), None);
        assert_eq!(app.st.active_tip.as_ref().map(|x| x.0.as_str()), Some("search_plugins"));
        app.act(Act::DismissTip("search_plugins".into()), at);
        assert!(app.st.cfg.has_seen_tip("search_plugins"));
        app.close(false);

        // 2) customize_bar via prepare(What::Settings(Page::Bar)) and open_menu(Menu::Bar)
        app.open(What::Settings(Page::Bar), Some(app.st.monitor), None);
        assert_eq!(app.st.active_tip.as_ref().map(|x| x.0.as_str()), Some("customize_bar"));
        app.st.active_tip = None;
        app.close(false);
        app.open_menu(What::Menu(Menu::Bar), app.st.monitor, 0.0, 0.0);
        assert_eq!(app.st.active_tip.as_ref().map(|x| x.0.as_str()), Some("customize_bar"));
        app.act(Act::DismissTip("customize_bar".into()), at);
        assert!(app.st.cfg.has_seen_tip("customize_bar"));
        app.close_menu();

        // 3) shot_drag via screenshot offer
        app.game = false;
        app.st.active_tip = None;
        app.copied(Copied {
            kind: StashKind::Image(r"C:\tmp\shot_reg.png".into()),
            picture: Some(Picture { w: 4, h: 4, bytes: 64, shot: true }),
            small: Some(Pixels { w: 4, h: 4, bgra: vec![255; 64] }),
            sensitive: false,
        });
        assert!(app.st.shot.is_some());
        assert_eq!(app.st.active_tip.as_ref().map(|x| x.0.as_str()), Some("shot_drag"));
        app.act(Act::DismissTip("shot_drag".into()), at);
        assert!(app.st.cfg.has_seen_tip("shot_drag"));
        app.st.shot = None;

        // 4) media_gestures via pill_hover turning true over Pill::Media
        app.st.active_tip = None;
        app.st.toast = None;
        app.st.pill_hover = false;
        app.st.track = Some(Track {
            app: "Spotify.exe".into(),
            title: "Song".into(),
            artist: "Artist".into(),
            cover: None,
            playing: true,
            position: 5.0,
            duration: 120.0,
            at: Instant::now(),
            can_next: true,
            can_prev: true,
            can_seek: true,
            sources: 1,
        });
        assert_eq!(app.st.pill(), Pill::Media);
        app.aside();
        let dirty = std::mem::replace(&mut app.dirty, 0) | crate::views::topic::ALL;
        for s in &mut app.screens {
            s.refresh(&app.st, app.motion, &app.shown, dirty).expect("refresh screen");
        }
        let pill_r = app.screens.first().and_then(|s| s.island(Island::Pill)).expect("expected Pill island rect on screen 0");
        app.point(0, Some((pill_r.cx(), pill_r.cy())));
        assert!(app.st.pill_hover);
        assert_eq!(app.st.active_tip.as_ref().map(|x| x.0.as_str()), Some("media_gestures"));
        app.act(Act::DismissTip("media_gestures".into()), at);
        assert!(app.st.cfg.has_seen_tip("media_gestures"));
        app.point(0, None);
        app.st.track = None;

        app.act(Act::DisableAllTips, at);
        assert!(!app.st.cfg.general.tips_enabled);

        // 1.1.1 non-regression runtime probes
        app.look_around();
        app.step_in();
        app.act(Act::Snap(0, SnapZone::HalfLeft), at);

        app.screens.clear();
        drop(app);
        os::wins::stop();
        os::privacy::stop();
        os::apps::stop();
        os::audio::stop();
        os::media::stop();
        os::net::stop();
        os::notify::stop();
        os::keys::stop();
        os::tray::stop();
        drop(dq);
        unsafe {
            OleUninitialize();
            RoUninitialize();
        }
    })
    .join();

    if let Some(prev) = prev_home {
        std::env::set_var("SHEEN_HOME", prev);
    } else {
        std::env::remove_var("SHEEN_HOME");
    }
    let _ = std::fs::remove_dir_all(&temp_home);
    res.expect("app lifecycle test thread panicked");
}
