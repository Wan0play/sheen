//! Sheen 2.0 end-to-end automated acceptance & non-regression suite.
//!
//! Covers Master UI Engine 2.0, Built-in ZIP & Universal Archive Manager, all 20 standout
//! v2.0 features, Stage 3 runtime `Act` handlers, and prior release invariants (v1.1.1, v1.1.2, v1.2.1).
use crate::acts::At;
use crate::app::{App, Run};
use crate::capture::{build_loupe_bgra, clamp_loupe_origin, crop_pixels, normalize_selection, CaptureMode, CaptureOutcome, PixelRect};
use crate::hud::{hud_rect, HudSnapshot, PerfHud};
use crate::jobs::Msg;
use crate::overlay::{compute_scrim_boost, pointer_in_safe_corridor, sample_bitmap_luma, Overlay, Slot};
use crate::snap_overlay::{clamp_dim_alpha, clamp_pip_rect, pip_default_rect, SnapZoneState};
use crate::state::*;
use crate::ui::{Ctx, Ui};
use crate::views;
use crate::win::{Button, Ev};
use sheen_apps::pack;
use sheen_compose::{Bitmap, Gfx};
use sheen_core::actions::{actions_for, filter_actions, ActionKind, ActionTarget};
use sheen_core::color::{apca_lc, Color, Palette};
use sheen_core::config::{Config, Density, Hotkeys, HudCfg, HudCorner, NotifyRuleCfg, TileMode, WorkspaceSessionCfg};
use sheen_core::edit::TextBox;
use sheen_core::extensions::{load_manifests, match_prefix, parse_output, parse_widget, ExtAction, ExtWidget};
use sheen_core::geom::{concentric_radius, in_safe_triangle};
use sheen_core::i18n::{set_polish, tr};
use sheen_core::notify_rules::{evaluate_rules, group_stacks, NoteEntry, NotifyHistory, RuleAction};
use sheen_core::rules::{BalanceTracker, ProcSample, ProcessRule, RuleStore, RunawayReason, RunawayTracker};
use sheen_core::snippets::{expand_template, Snippet, SnippetStore, TriggerRing};
use sheen_core::stash::{transform_text, Transform};
use sheen_core::tiling::{drag_zones_for_monitor, hit_drag_zones, restore_window_rect, scroll_to_reveal, snapshot_window, solve_master_stack, solve_scroll_strip};
use sheen_core::{rect, Rect};
use sheen_platform as os;
use sheen_platform::image::Pixels;
use sheen_platform::keys::{self, Key};
use sheen_platform::live_ops::DownloadActivity;
use sheen_platform::ocr::{format_color_codes, sample_pixel};
use sheen_platform::sound_fx::{self, Cue};
use sheen_platform::util::SystemLook;
use std::time::{Duration, Instant};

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
    .expect("v20 view test panicked")
}

#[test]
fn master_ui_craft_apca_concentric_safe_triangle_scrim_and_sound_fx() {
    // 1. APCA perceptual contrast + adaptive palette boost
    let lc_high = apca_lc(Color::WHITE, Color::BLACK).abs();
    let lc_low = apca_lc(Color { r: 0.5, g: 0.5, b: 0.5, a: 1.0 }, Color { r: 0.55, g: 0.55, b: 0.55, a: 1.0 }).abs();
    assert!(lc_high > 90.0 && lc_low < 15.0, "APCA Lc bounds: high={lc_high}, low={lc_low}");

    let dark_pal = Palette::new(true, sheen_core::color::rgb(0x7aa2f7), 0.25);
    let boosted = dark_pal.for_backdrop_luminance(0.95);
    assert!(boosted.tint.0.a > dark_pal.tint.0.a, "bright backdrop must raise dark scrim alpha");

    // 2. Adaptive contrast scrim boost + pure Color::BLACK dark shadow invariant (v1.2.1 non-regression)
    let mut st = State::new(Config::default(), test_look());
    st.cfg.look.adaptive_contrast = true;
    let white = Bitmap::new(16, 16, [255, 255, 255, 255].repeat(256));
    let luma = sample_bitmap_luma(&white, false).expect("luma");
    assert!(compute_scrim_boost(&st, Some(luma)) > 0.15);
    st.cfg.look.adaptive_contrast = false;
    assert_eq!(compute_scrim_boost(&st, Some(luma)), 0.0);

    // 3. Concentric corner radii + safe-triangle hover corridor
    assert_eq!(concentric_radius(18.0, 6.0), 12.0);
    assert_eq!(concentric_radius(8.0, 12.0), 4.0);
    let target = rect(100.0, 100.0, 260.0, 160.0);
    assert!(in_safe_triangle((210.0, 290.0), (230.0, 320.0), target));
    assert!(pointer_in_safe_corridor((210.0, 290.0), (230.0, 320.0), target));
    assert!(!pointer_in_safe_corridor((230.0, 360.0), (230.0, 320.0), target));

    // 4. Density variants
    assert_eq!(Density::ALL, &[Density::Balanced, Density::Compact, Density::Spacious]);

    // 5. Tactile sound synthesis stays bounded, deterministic, and suppressed safely
    for cue in Cue::ALL {
        let pcm = sound_fx::synthesize(cue);
        assert!(pcm.len() >= 176 && pcm.len() <= 353);
        sound_fx::play(cue, 0.4, true); // suppressed: zero audio thread / zero crash
    }
}

#[test]
fn universal_archive_and_builtin_zip_manager_non_regression() {
    let dir = std::env::temp_dir().join(format!("sheen-v20-zip-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("hello.txt");
    std::fs::write(&src, b"Sheen 2.0 archive test").unwrap();

    let zip_path = dir.join("bundle.zip");
    pack::pack(&[src], &zip_path).expect("zip pack");
    assert!(zip_path.is_file());

    // Both native ZIP and universal archive path splitters recognize inner paths cleanly.
    let zip_str = zip_path.to_string_lossy().into_owned();
    assert_eq!(pack::split_archive_path(&zip_str), Some((zip_str.clone(), String::new())));
    assert_eq!(pack::split_any_archive_path(&format!("{zip_str}\\hello.txt")), Some((zip_str.clone(), "hello.txt".into())));
    for name in ["release.tar.gz", "pack.7z", "pack.rar"] {
        let f = dir.join(name);
        std::fs::write(&f, b"dummy").unwrap();
        let fs = f.to_string_lossy().into_owned();
        assert!(pack::split_any_archive_path(&fs).is_some(), "expected archive match for {fs}");
        assert_eq!(pack::split_any_archive_path(&format!("{fs}\\readme.md")), Some((fs, "readme.md".into())));
    }

    let out_dir = dir.join("out");
    std::fs::create_dir_all(&out_dir).unwrap();
    pack::unpack(&zip_path, &out_dir).expect("zip unpack");
    assert_eq!(std::fs::read_to_string(out_dir.join("hello.txt")).unwrap(), "Sheen 2.0 archive test");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn standout_features_capture_ocr_eyedropper_transforms_actions_snippets() {
    // F2/F3: Capture crop + 12x loupe + OKLCH color formatting
    let sel = normalize_selection((200, 150), (50, 30));
    assert_eq!(sel, PixelRect { x: 50, y: 30, w: 150, h: 120 });
    let frame = Pixels { w: 4, h: 4, bgra: [0xF6, 0x82, 0x3B, 0xFF].repeat(16) };
    let cropped = crop_pixels(&frame, PixelRect { x: 1, y: 1, w: 2, h: 2 }).unwrap();
    assert_eq!((cropped.w, cropped.h), (2, 2));
    assert_eq!(sample_pixel(&frame, 2, 2), Some((0x3B, 0x82, 0xF6)));
    let codes = format_color_codes(0x3B, 0x82, 0xF6);
    assert_eq!(codes.hex, "#3b82f6");
    assert!(codes.oklch.starts_with("oklch("));
    let loupe = build_loupe_bgra(&frame, 2, 2);
    assert_eq!(loupe.len(), 180 * 180 * 4);
    let (lx, ly) = clamp_loupe_origin(1910, 1070, 256, 278, 1920, 1080, 22, 12);
    assert!(lx >= 0 && lx + 256 <= 1920 && ly >= 0 && ly + 278 <= 1080);

    // F5/F6: Universal Contextual Action Palette & all 10 clipboard transforms
    let file_acts = actions_for(&ActionTarget::File(r"C:\tmp\doc.pdf".into()));
    assert!(file_acts.iter().any(|a| a.kind == ActionKind::CompressZip));
    assert!(file_acts.iter().any(|a| a.kind == ActionKind::Checksums));
    assert!(file_acts.iter().any(|a| a.kind == ActionKind::FindLockers));
    assert!(file_acts.iter().any(|a| a.kind == ActionKind::PinToShelf));
    let img_acts = actions_for(&ActionTarget::Image(r"C:\tmp\shot.png".into()));
    assert!(!filter_actions(&img_acts, "ocr").is_empty());

    assert_eq!(transform_text("{\n  \"a\": 1\n}", Transform::MinifyJson), "{\"a\":1}");
    assert_eq!(transform_text("aGVsbG8=", Transform::Base64Decode), "hello");
    assert_eq!(transform_text("https://example.com/?utm_source=x&id=42", Transform::CleanUrlTracking), "https://example.com/?id=42");
    assert_eq!(transform_text("hello world", Transform::CaseCycle), "Hello World");
    assert_eq!(transform_text("Hello World", Transform::CaseCycle), "hello-world");
    assert_eq!(transform_text("hello-world", Transform::CaseCycle), "hello_world");
    let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjMifQ.sig";
    assert!(transform_text(jwt, Transform::DecodeJwt).contains("\"sub\""));

    // F8: Snippets template expansion + rolling TriggerRing
    let exp = expand_template("Hi {clip} ({date}){cursor}!", "Alex", 1_700_000_000);
    assert!(exp.text.starts_with("Hi Alex (") && exp.text.ends_with('!'));
    assert_eq!(exp.cursor_left, 1);
    let mut ring = TriggerRing::new();
    for ch in "hello ;sig".chars() {
        ring.push(ch);
    }
    let mut store = SnippetStore::default();
    store.upsert(Snippet { trigger: ";sig".into(), title: "Sig".into(), body: "Best".into(), enabled: true });
    assert_eq!(ring.match_snippet(&store).map(|s| s.trigger.as_str()), Some(";sig"));
}

#[test]
fn standout_features_tiling_snap_zones_sessions_pip_dimmer_hud_guard_notifications_extensions() {
    let work = rect(0.0, 0.0, 3440.0, 1382.0); // 21:9 ultrawide with AppBar reserved bottom

    // F9: Ultrawide drag-to-snap zones & border spanning
    let zones = drag_zones_for_monitor(work, 10.0);
    assert!(zones.len() >= 3);
    let span = hit_drag_zones(&zones, (zones[0].rect.right() + 4.0, work.cy()), 24.0);
    assert!(span.is_some_and(|(ids, _)| ids.len() >= 2));

    // F10: Hybrid Master-Stack + Scroll Strip
    let ms = solve_master_stack(work, 3, 0.55, 10.0);
    assert_eq!(ms.len(), 3);
    assert!(ms[0].w > ms[1].w);
    let widths = [0.5, 0.5, 0.5];
    let scroll = scroll_to_reveal(work, &widths, 0.0, 2, 10.0);
    assert!(scroll > 0.0);
    let slots = solve_scroll_strip(work, &widths, scroll, 10.0);
    assert!(slots[2].visible);

    // F11: Workspace snapshot & cross-resolution restore
    let snap = snapshot_window("code.exe", "", 0, rect(0.0, 0.0, 1720.0, 1382.0), work, false);
    let restored = restore_window_rect(&snap, rect(0.0, 0.0, 1920.0, 1022.0));
    assert!((restored.w - 960.0).abs() <= 2.0);
    assert!((restored.h - 1022.0).abs() <= 2.0);

    // F13/F14/F15: PiP rect clamping, Focus dimmer alpha clamping, HUD corner placement & 0% CPU hidden state
    let pip = pip_default_rect(work, 1.0);
    assert!(pip.right() <= work.right() && pip.bottom() <= work.bottom());
    assert_eq!(clamp_pip_rect(rect(-500.0, -500.0, 200.0, 150.0), work, 1.0).x, 0.0);
    assert_eq!(clamp_dim_alpha(0.95), 0.55);
    assert_eq!(clamp_dim_alpha(0.01), 0.10);
    let hud_cfg = HudCfg { enabled: true, corner: HudCorner::TopRight, ..Default::default() };
    let hr = hud_rect(work, &hud_cfg, 320.0, 30.0);
    assert!(hr.right() <= work.right() && hr.y >= work.y);
    let mut hud = PerfHud::new();
    assert!(!hud.is_visible());
    hud.update(work, 1.0, Palette::new(true, Color::WHITE, 0.25), &hud_cfg, &HudSnapshot::default());
    assert!(!hud.is_visible());

    // SnapZoneState state machine
    let mut sz = SnapZoneState::default();
    sz.show_for_monitor(work, 1.0);
    assert!(sz.visible);
    let (_, hit) = sz.update_cursor((zones[0].rect.cx(), zones[0].rect.cy()));
    assert!(hit.is_some());
    assert!(sz.hide().is_some());
    assert!(!sz.visible);

    // F17: Runaway Process Guard & Foreground Balance
    let mut rt = RunawayTracker::new();
    let samples = vec![
        ProcSample { pid: 4, exe: "System".into(), name: "System".into(), ram_bytes: 20 * 1024 * 1024 * 1024, cpu_pct: 99.0, vital: true },
        ProcSample { pid: 777, exe: "leak.exe".into(), name: "LeakApp".into(), ram_bytes: 9 * 1024 * 1024 * 1024, cpu_pct: 12.0, vital: false },
    ];
    assert!(rt.update(&samples, 100, 0, 6.0, 85.0, 10).is_none());
    let alert = rt.update(&samples, 100, 15, 6.0, 85.0, 10).expect("runaway alert");
    assert_eq!(alert.pid, 777);
    assert_eq!(alert.reason, RunawayReason::Ram);
    rt.dismiss(777);
    assert!(rt.update(&samples, 100, 30, 6.0, 85.0, 10).is_none());

    let mut bt = BalanceTracker::new();
    let rules = RuleStore::default();
    let busy = vec![ProcSample { pid: 888, exe: "indexer.exe".into(), name: "Indexer".into(), ram_bytes: 100, cpu_pct: 40.0, vital: false }];
    let plan = bt.update_with_rules(&busy, 100, &rules);
    assert!(plan.lower_pids.contains(&888));
    let plan_fg = bt.update_with_rules(&busy, 888, &rules);
    assert!(plan_fg.restore_pids.contains(&888));

    // F18: Notification Stacking, VIP/Mute Rules, Snooze & 24h Searchable History
    let nrules = vec![NotifyRuleCfg { app: "Discord".into(), keyword: "".into(), vip: false, mute: true }, NotifyRuleCfg { app: "Discord".into(), keyword: "*urgent*".into(), vip: true, mute: false }];
    assert_eq!(evaluate_rules(&nrules, "Discord", "Chat", "hello"), RuleAction::Mute);
    assert_eq!(evaluate_rules(&nrules, "Discord", "Ping", "URGENT prod alert"), RuleAction::VipBreakDnd);
    let mut hist = NotifyHistory::default();
    let n1 = NoteEntry { id: 1, app: "Slack".into(), title: "Deploy".into(), body: "Green".into(), at_unix: 1000 };
    let n2 = NoteEntry { id: 2, app: "Slack".into(), title: "PR".into(), body: "Merged".into(), at_unix: 1010 };
    hist.push(n1.clone());
    hist.push(n2.clone());
    assert_eq!(group_stacks(&[n1.clone(), n2]).len(), 1);
    assert_eq!(hist.search("deploy").len(), 1);
    hist.snooze(n1, 1200);
    assert_eq!(hist.take_due(1199).len(), 0);
    assert_eq!(hist.take_due(1200).len(), 1);

    // F20: Declarative `.toml` Extensions
    let ext_dir = std::env::temp_dir().join(format!("sheen-v20-ext-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&ext_dir);
    std::fs::create_dir_all(&ext_dir).unwrap();
    std::fs::write(ext_dir.join("notes.toml"), "id = \"notes\"\nname = \"Quick Notes\"\nprefix = \"!n\"\ncommand = \"cmd.exe\"\nargs = [\"/C\", \"echo\", \"[]\"]\nwidget_interval_secs = 60\n")
        .unwrap();
    let manifests = load_manifests(&ext_dir);
    assert_eq!(manifests.len(), 1);
    let (m, arg) = match_prefix(&manifests, "!n buy milk").expect("prefix match");
    assert_eq!(m.id, "notes");
    assert_eq!(arg, "buy milk");
    let items = parse_output(r#"[{"title":"Buy milk","subtitle":"Personal","badge":"note","action_type":"copy","target":"buy milk"}]"#).expect("parse items");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].action, ExtAction::Copy("buy milk".into()));
    let w = parse_widget("notes", r#"{"label":"3 notes","detail":"Synced"}"#).expect("parse widget");
    assert_eq!(w, ExtWidget { id: "notes".into(), label: "3 notes".into(), detail: "Synced".into() });
    let _ = std::fs::remove_dir_all(&ext_dir);
}

#[test]
fn hotkeys_v2_and_i18n_polish_translations_complete() {
    // Verify all 9 v2.0 hotkeys exist in default Hotkeys without conflicts.
    let hk = Hotkeys::default();
    assert!(hk.conflicts().is_empty(), "default v2.0 hotkeys have conflicts: {:?}", hk.conflicts());
    assert!(!hk.ocr.is_empty() && !hk.eyedropper.is_empty() && !hk.paste_plain.is_empty());
    assert!(!hk.pin_top.is_empty() && !hk.pip.is_empty() && !hk.hud.is_empty());
    assert!(!hk.tile_toggle.is_empty() && !hk.tile_scroll_left.is_empty() && !hk.tile_scroll_right.is_empty());

    // Verify Polish translations resolve cleanly for v2.0 UI strings.
    set_polish(true);
    assert_ne!(tr("Adaptive contrast guard"), "Adaptive contrast guard");
    assert_ne!(tr("Performance HUD"), "Performance HUD");
    assert_ne!(tr("Workspace sessions"), "Workspace sessions");
    assert_ne!(tr("Runaway process guard"), "Runaway process guard");
    assert_ne!(tr("Instant NTFS search"), "Instant NTFS search");
    set_polish(false);
}

#[test]
fn v121_non_regression_settings_click_and_bar_render() {
    // Multi-strip Settings hit-testing + Bar v2.0 widgets render cleanly with zero panics.
    let ctx = Ctx { apps: 4, monitor: 1, w: 1280.0, h: 800.0 };
    let (has_ext_widget, has_dl_pill) = with_ui(
        ctx,
        |st| {
            st.ext_widgets.push(ExtWidget { id: "ci".into(), label: "CI ok".into(), detail: "All green".into() });
            st.live_downloads.push(DownloadActivity {
                name: "sheen.iso".into(),
                path: r"C:\Downloads\sheen.iso".into(),
                bytes: 42_000_000,
                bytes_per_sec: 12_000_000.0,
                finished: false,
                ..Default::default()
            });
        },
        |st, ui| {
            views::bar::draw(ui, sheen_core::config::Island::Status);
            let ext = ui.out.spots.iter().any(|s| s.label == "CI ok");
            ui.out.spots.clear();
            views::bar::draw(ui, sheen_core::config::Island::Pill);
            let dl = st.pill() == Pill::LiveOp;
            (ext, dl)
        },
    );
    assert!(has_ext_widget, "expected extension bar widget on Status island");
    assert!(has_dl_pill, "expected live download in Pill::LiveOp");
}

#[test]
fn stage3_app_runtime_handlers_and_prior_invariants() {
    let _lock = crate::v12_tests::APP_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let temp_home = std::env::temp_dir().join(format!("sheen-v20-accept-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_home);
    std::fs::create_dir_all(&temp_home).expect("create temp home");
    let prev_home = std::env::var_os("SHEEN_HOME");
    std::env::set_var("SHEEN_HOME", &temp_home);

    let home_in_thread = temp_home.clone();
    let res = std::thread::spawn(move || {
        use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
        use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DispatcherQueueOptions, RoInitialize, RoUninitialize, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT, RO_INIT_SINGLETHREADED};
        unsafe {
            let _ = RoInitialize(RO_INIT_SINGLETHREADED);
            let _ = OleInitialize(None);
        }
        let opts = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
        let dq = unsafe { CreateDispatcherQueueController(opts) }.expect("dispatcher queue");

        let mut app = App::new(Run { trial: true, hands_off: true, screens: 1, ready_event: None }).expect("App::new");
        let mon = app.st.monitor;
        let at = At { monitor: mon, slot: Slot::Pop, from: Rect::default(), x: 100.0, y: 100.0 };

        // 1. Snippets add, toggle, delete + persistence
        app.st.drafts.insert(Field::SnippetTrigger, TextBox::new(";sig"));
        app.st.drafts.insert(Field::SnippetBody, TextBox::new("Best, Sheen"));
        app.act(Act::SnippetAdd, at);
        assert_eq!(app.st.snippets.items.len(), 1);
        assert!(app.unsaved.snippets);
        app.save();
        assert!(home_in_thread.join("snippets.json").is_file());
        app.act(Act::SnippetToggle(";sig".into()), at);
        assert!(!app.st.snippets.items[0].enabled);
        app.act(Act::SnippetDelete(";sig".into()), at);
        assert!(app.st.snippets.items.is_empty());

        // 2. Action Palette open, filter, close, and run (CopyText + PinToShelf)
        app.open(What::Start, Some(mon), None);
        app.act(Act::ActionPaletteOpen(ActionTarget::Color("#3b82f6".into())), at);
        assert!(app.st.action_palette.is_some());
        assert_eq!(app.st.field, Some(Field::ActionFilter));
        app.act(Act::ActionPaletteRun(ActionKind::CopyText("#3b82f6".into())), at);
        assert!(app.st.action_palette.is_none());

        app.act(Act::ActionPaletteOpen(ActionTarget::File(r"C:\tmp\demo.txt".into())), at);
        app.act(Act::ActionPaletteRun(ActionKind::PinToShelf), at);
        assert_eq!(app.st.shelf.len(), 1);
        app.act(Act::ShelfCopyPaths, at);
        assert!(app.st.toast.is_some());
        app.act(Act::ShelfClear, at);
        assert!(app.st.shelf.is_empty());

        // 3. Tiling mode toggle & scroll strip
        app.act(Act::TileSetMode(mon, TileMode::MasterStack), at);
        assert_eq!(app.st.tile_modes.get(&mon), Some(&TileMode::MasterStack));
        app.key(Key::TileToggle);
        assert_eq!(app.st.tile_modes.get(&mon), Some(&TileMode::ScrollStrip));
        app.key(Key::TileScroll(1));
        app.key(Key::TileToggle);
        assert_eq!(app.st.tile_modes.get(&mon), Some(&TileMode::Floating));

        // 4. Workspace save & delete
        app.st.drafts.insert(Field::WorkspaceName, TextBox::new("Coding"));
        app.act(Act::WorkspaceSave, at);
        assert!(app.st.cfg.workspaces.iter().any(|w| w.name == "Coding"));
        app.act(Act::WorkspaceRestore("Coding".into()), at);
        app.act(Act::WorkspaceDelete("Coding".into()), at);
        assert!(app.st.cfg.workspaces.is_empty());

        // 5. PinTop, PiP, FocusDim, HUD toggles
        app.act(Act::PinTopToggle(999_999), at);
        assert!(app.st.pinned_top.contains(&999_999));
        app.act(Act::PinTopToggle(999_999), at);
        assert!(!app.st.pinned_top.contains(&999_999));

        app.act(Act::PipToggle(999_998), at);
        assert_eq!(app.st.pip_win, Some((999_998, None)));
        app.act(Act::PipClose, at);
        assert!(app.st.pip_win.is_none());

        let was_dim = app.st.focus_dim_active;
        app.act(Act::FocusDimToggle, at);
        assert_ne!(app.st.focus_dim_active, was_dim);
        assert_eq!(app.st.cfg.general.focus_dim, app.st.focus_dim_active);
        app.act(Act::FocusDimToggle, at);

        let was_hud = app.st.hud_open;
        app.act(Act::HudToggle, at);
        assert_ne!(app.st.hud_open, was_hud);
        assert_eq!(app.st.cfg.hud.enabled, app.st.hud_open);
        app.act(Act::HudToggle, at);

        // 6. Runaway guard vital PID refusal (PID <= 4 and self PID must NEVER be terminated!)
        app.st.toast = None;
        app.act(Act::RunawayEnd(4), at);
        assert_eq!(app.st.toast.as_ref().map(|t| t.note.title.as_str()), Some(tr("Critical process")));
        app.st.toast = None;
        app.act(Act::RunawayEnd(std::process::id()), at);
        assert_eq!(app.st.toast.as_ref().map(|t| t.note.title.as_str()), Some(tr("Critical process")));

        // Runaway alert dismissal
        app.st.toast = None;
        app.st.runaway = Some(sheen_core::rules::RunawayAlert {
            pid: 55555,
            exe: "noisy.exe".into(),
            name: "Noisy".into(),
            ram_bytes: 8 * 1024 * 1024 * 1024,
            cpu_pct: 92.0,
            sustained_secs: 20,
            reason: RunawayReason::Both,
        });
        assert_eq!(app.st.pill(), Pill::Runaway);
        app.act(Act::RunawayDismiss(55555), at);
        assert!(app.st.runaway.is_none());

        // 7. Notifications: VIP breaks DND, Mute silences, 24h archive persists, Stack collapse & Snooze wake
        app.st.drafts.insert(Field::NotifyRuleApp, TextBox::new("PagerDuty"));
        app.st.drafts.insert(Field::NotifyRuleKw, TextBox::new("SEV1"));
        app.act(Act::NotifyRuleAdd, at);
        assert_eq!(app.st.cfg.notify_rules.len(), 1);
        app.st.cfg.alerts.do_not_disturb = true;
        app.st.toast = None;
        app.toast(os::notify::Note { id: 77, app: "PagerDuty".into(), aumid: "pd".into(), title: "SEV1 Incident".into(), body: "API down".into(), at: os::util::now(), face: None, link: None });
        assert!(app.st.toast.is_some(), "VIP rule must break Do Not Disturb");
        assert!(!app.st.notify_history.items.is_empty(), "toast must be archived in 24h history");

        app.act(Act::NoteStackToggle("PagerDuty".into()), at);
        assert!(app.st.collapsed_stacks.contains("PagerDuty"));
        app.act(Act::NoteStackToggle("PagerDuty".into()), at);
        assert!(!app.st.collapsed_stacks.contains("PagerDuty"));

        app.act(Act::NoteSnooze(77, 60), at);
        assert_eq!(app.st.notify_history.snoozed.len(), 1);
        app.act(Act::NoteHistoryToggle, at);
        assert!(app.st.notify_log_open);
        app.act(Act::NoteHistoryToggle, at);
        assert!(!app.st.notify_log_open);
        app.act(Act::NotifyRuleDelete(0), at);
        assert!(app.st.cfg.notify_rules.is_empty());

        // 8. Capture & OCR message handling + MFT status + Download pill + Extension reload
        app.message(Msg::MftStatus { ready: true, count: 123_456 });
        assert!(app.st.mft_ready && app.st.mft_count == 123_456);
        app.message(Msg::CaptureDone(CaptureOutcome::OcrText("Hello OCR".into())));
        assert!(app.st.toast.as_ref().is_some_and(|t| t.note.body.contains("Hello OCR")));
        app.message(Msg::CaptureDone(CaptureOutcome::Color(format_color_codes(0x3b, 0x82, 0xf6), true)));
        assert!(app.st.toast.as_ref().is_some_and(|t| t.note.body.starts_with("oklch(")));
        app.message(Msg::Download(DownloadActivity {
            name: "model.bin".into(),
            path: r"C:\Downloads\model.bin".into(),
            bytes: 1_000_000,
            bytes_per_sec: 500_000.0,
            finished: false,
            ..Default::default()
        }));
        assert_eq!(app.st.live_downloads.len(), 1);
        // Unconfirmed browser partial rename must replace the partial (never leave an orphan 0% pill!).
        app.message(Msg::Download(DownloadActivity {
            name: "Unconfirmed 48291".into(),
            path: r"C:\Downloads\Unconfirmed 48291.crdownload".into(),
            bytes: 2_048,
            bytes_per_sec: 1_024.0,
            finished: false,
            ..Default::default()
        }));
        app.message(Msg::Download(DownloadActivity {
            name: "archive.zip".into(),
            path: r"C:\Downloads\archive.zip".into(),
            bytes: 2_048,
            bytes_per_sec: 1_024.0,
            finished: true,
            replaced_path: Some(r"C:\Downloads\Unconfirmed 48291.crdownload".into()),
            removed: false,
        }));
        assert!(!app.st.live_downloads.iter().any(|d| d.name.contains("Unconfirmed")), "renamed Unconfirmed partial must be replaced");
        assert!(app.st.live_downloads.iter().any(|d| d.name == "archive.zip" && d.finished));
        // Removed/cancelled download clears immediately, and Dismiss button removes any remaining chip.
        app.message(Msg::Download(DownloadActivity { name: "model.bin".into(), path: r"C:\Downloads\model.bin".into(), removed: true, ..Default::default() }));
        assert!(!app.st.live_downloads.iter().any(|d| d.name == "model.bin"));
        app.act(Act::LiveDownloadDismiss(r"C:\Downloads\archive.zip".into()), at);
        assert!(app.st.live_downloads.is_empty());

        // Tactile SoundVolume slider drag updates volume and auto-enables sound_fx cleanly.
        app.st.cfg.look.sound_fx = false;
        app.cues_triggered.borrow_mut().clear();
        app.slide_to(&Slide::SoundVolume, 0.72);
        assert!(app.st.cfg.look.sound_fx);
        assert!((app.st.cfg.look.sound_volume - 0.72).abs() < 0.001);
        assert_eq!(app.cues_triggered.borrow().as_slice(), &[Cue::ToggleOn], "enabling sound_fx via slider plays ToggleOn once");

        // Direct user clicks/toggles MUST still play even when music is playing, DND is active, or monitor is covered.
        app.st.track = Some(sheen_platform::media::Track {
            app: "spotify.exe".into(),
            title: "Song".into(),
            artist: "Artist".into(),
            cover: None,
            playing: true,
            position: 0.0,
            duration: 180.0,
            at: std::time::Instant::now(),
            can_next: true,
            can_prev: true,
            can_seek: true,
            sources: 1,
        });
        app.st.cfg.alerts.do_not_disturb = true;
        app.covered.push(mon);
        app.st.monitor = mon;
        app.cues_triggered.borrow_mut().clear();
        app.click_act(crate::ui::Role::Button, Act::Open(What::Settings(Page::Bar)), at);
        app.click_act(crate::ui::Role::Toggle(false), Act::Set(std::rc::Rc::new(|c| c.bar.magnify = true)), at);
        app.click_act(crate::ui::Role::Toggle(true), Act::Set(std::rc::Rc::new(|c| c.bar.magnify = false)), at);
        assert_eq!(app.cues_triggered.borrow().as_slice(), &[Cue::Click, Cue::ToggleOn, Cue::ToggleOff]);

        // Unsolicited background ambient alerts stay suppressed during DND / covered monitor.
        app.cues_triggered.borrow_mut().clear();
        app.play_ambient_cue(Cue::Alert);
        assert!(app.cues_triggered.borrow().is_empty(), "ambient alerts stay suppressed during DND / covered");

        // Disabling tactile sound silences all click cues cleanly.
        app.st.cfg.look.sound_fx = false;
        app.click_act(crate::ui::Role::Button, Act::Close, at);
        assert!(app.cues_triggered.borrow().is_empty());
        app.st.cfg.alerts.do_not_disturb = false;
        app.st.track = None;
        app.covered.clear();
        app.act(Act::ExtReload, at);

        // 9. v1.2.1 Settings multi-strip click + v1.1.1 game mode non-regression
        app.open(What::Settings(Page::Bar), Some(mon), None);
        app.input(Ev::Move(app.screens[0].input, 10, 10));
        app.input(Ev::Release(app.screens[0].input, Button::Left, 10, 10));
        app.close(false);

        // 10. M4 regressions: ActionPaletteClose restores Field::Clips, picked() emits Cue::Done,
        // Calendar validates https/webcal URLs, Escape clears SettingsSearch/NotifySearch before closing,
        // and AltGr (Ctrl+Alt) never triggers Ctrl+A / Ctrl+K shortcuts in Start search.
        {
            use sheen_core::color::rgb;
            use sheen_core::stash::StashKind;
            use windows::Win32::UI::Input::KeyboardAndMouse::{VK_A, VK_ESCAPE, VK_K};

            // ActionPaletteClose from What::Clips restores Field::Clips
            app.keep(StashKind::Text("#3b82f6".into()));
            app.open(What::Clips, Some(mon), None);
            assert_eq!(app.panel(), Some(&What::Clips));
            app.act(Act::ActionPaletteOpen(ActionTarget::Color("#3b82f6".into())), at);
            assert_eq!(app.st.field, Some(Field::ActionFilter));
            app.act(Act::ActionPaletteClose, at);
            assert!(app.st.action_palette.is_none());
            assert_eq!(app.st.field, Some(Field::Clips));
            app.close(false);

            // picked() emits Cue::Done when sound_fx is enabled and taken = true
            app.st.cfg.look.sound_fx = true;
            app.cues_triggered.borrow_mut().clear();
            app.picked(Some((rgb(0x3b82f6), 100, 100, true)));
            assert!(app.cues_triggered.borrow().contains(&Cue::Done), "picked color copy must emit Cue::Done");
            app.st.cfg.look.sound_fx = false;

            // Field::Calendar surfaces error toast for non-https URLs (both http:// and schemeless)
            app.st.cfg.feeds.calendars.clear();
            for bad in ["http://cal.example/a.ics", "cal.example/a.ics"] {
                app.st.toast = None;
                app.st.drafts.insert(Field::Calendar, TextBox::new(bad));
                app.submit(Field::Calendar);
                assert_eq!(app.st.toast.as_ref().map(|t| t.note.title.as_str()), Some(tr("Only addresses that start with https:// work")), "expected Calendar URL error toast for `{bad}`");
                assert!(app.st.cfg.feeds.calendars.is_empty());
            }
            app.st.drafts.insert(Field::Calendar, TextBox::new("webcal://cal.example/team.ics"));
            app.submit(Field::Calendar);
            assert_eq!(app.st.cfg.feeds.calendars, vec!["https://cal.example/team.ics".to_string()]);
            app.st.cfg.feeds.calendars.clear();

            // VK_ESCAPE clears SettingsSearch before closing Settings on second Escape
            app.open(What::Settings(Page::General), Some(mon), None);
            app.st.drafts.insert(Field::SettingsSearch, TextBox::new("tint"));
            app.set_field(Some(Field::SettingsSearch));
            app.key_down_mods(VK_ESCAPE.0, false, false, false, false);
            assert_eq!(app.panel(), Some(&What::Settings(Page::General)), "first Escape must clear SettingsSearch without closing");
            assert!(app.st.draft(Field::SettingsSearch).is_empty());
            app.key_down_mods(VK_ESCAPE.0, false, false, false, false);
            assert!(app.panel().is_none(), "second Escape closes Settings");

            // VK_ESCAPE clears NotifySearch before closing Home on second Escape
            app.open(What::Home, Some(mon), None);
            app.st.tab = Tab::Notes;
            app.st.notify_log_open = true;
            app.st.drafts.insert(Field::NotifySearch, TextBox::new("deploy"));
            app.set_field(Some(Field::NotifySearch));
            app.key_down_mods(VK_ESCAPE.0, false, false, false, false);
            assert_eq!(app.panel(), Some(&What::Home), "first Escape must clear NotifySearch without closing");
            assert!(app.st.draft(Field::NotifySearch).is_empty());
            app.key_down_mods(VK_ESCAPE.0, false, false, false, false);
            assert!(app.panel().is_none(), "second Escape closes Home");

            // AltGr (raw_ctrl = true, alt = true) must NOT trigger Ctrl+K palette or Ctrl+A select-all
            app.open(What::Start, Some(mon), None);
            app.st.drafts.insert(Field::Search, TextBox::new("alpha"));
            app.set_field(Some(Field::Search));
            app.key_down_mods(VK_K.0, true, false, true, false);
            assert!(app.st.action_palette.is_none(), "AltGr+K must not open Action Palette");
            app.key_down_mods(VK_A.0, true, false, true, false);
            assert!(app.st.drafts.get(&Field::Search).is_some_and(|tb| tb.caret == tb.anchor), "AltGr+A must not select all text");
            // Genuine Ctrl+A selects all text cleanly
            app.key_down_mods(VK_A.0, true, false, false, false);
            assert!(app.st.drafts.get(&Field::Search).is_some_and(|tb| tb.caret != tb.anchor), "Ctrl+A must select all text");
            app.close(false);

            // Pressing Esc while recording a hotkey clears that slot to "" ("None") instead of leaving it stuck.
            app.st.recording_hotkey = Some("files".into());
            app.key_down_mods(VK_ESCAPE.0, false, false, false, false);
            assert_eq!(app.st.recording_hotkey, None);
            assert_eq!(app.st.cfg.hotkeys.files, "");

            // Deactivating files_app immediately releases Win+E, folder interception, and Open/Save dialogs.
            app.run.trial = false;
            app.st.cfg.general.files_app = true;
            app.st.cfg.general.folders = true;
            app.st.cfg.general.uploads = true;
            app.take_folders();
            assert!(os::wins::CATCH.load(std::sync::atomic::Ordering::Relaxed));
            assert!(os::wins::ASKED.load(std::sync::atomic::Ordering::Relaxed));
            app.set(|c| c.general.files_app = false);
            assert!(!keys::FILES.load(std::sync::atomic::Ordering::Relaxed), "deactivating files_app must immediately disable Win+E");
            assert!(!os::wins::CATCH.load(std::sync::atomic::Ordering::Relaxed), "deactivating files_app must stop catching Explorer folders");
            assert!(!os::wins::ASKED.load(std::sync::atomic::Ordering::Relaxed), "deactivating files_app must stop catching file dialogs");
            app.run.trial = true;
            app.take_folders();

            // Issue #1: Windows key in bar-only mode reveals the bar without opening Start & Search,
            // toggles off on a second press, closes other open panels, and keeps Win+S opening Start.
            app.close(false);
            app.revealed = None;
            app.revealed_until = None;
            app.set(|c| c.general.win_key_bar_only = true);
            app.key(Key::Win);
            assert!(app.panel().is_none(), "Win key in bar-only mode must not open Start & Search");
            assert_eq!(app.revealed, Some(mon), "Win key in bar-only mode must reveal the bar");
            assert!(app.revealed_until.is_some(), "Win key bar-only reveal must hold a grace timer");
            app.look_around();
            assert_eq!(app.revealed, Some(mon), "grace timer must prevent immediate hide during look_around");
            app.key(Key::Win);
            assert_eq!(app.revealed, None, "second Win press in bar-only mode hides the revealed bar");
            assert!(app.revealed_until.is_none());
            // Win+S still opens Start & Search even in bar-only mode; pressing Win closes it cleanly.
            app.key(Key::Search);
            assert_eq!(app.panel(), Some(&What::Start));
            app.key(Key::Win);
            assert!(app.panel().is_none(), "Win press closes an open panel in bar-only mode");
            app.set(|c| c.general.win_key_bar_only = false);

            // Issue #2: Manual RAM trim feedback + silent auto-trim handling.
            app.st.cfg.look.sound_fx = true;
            app.cues_triggered.borrow_mut().clear();
            app.st.toast = None;
            app.act(Act::TrimRam, at);
            assert!(app.cues_triggered.borrow().contains(&Cue::Click));
            app.on_ram_trimmed(os::stats::TrimResult { trimmed_procs: 12, before_used: 8_000_000_000, after_used: 7_400_000_000, freed_bytes: 600_000_000 }, false);
            assert!(app.last_ram_trim.is_some());
            assert_eq!(app.st.toast.as_ref().map(|t| t.note.title.as_str()), Some(tr("RAM trimmed")));
            assert!(app.cues_triggered.borrow().contains(&Cue::Done));
            // Small/zero freed delta shows "Memory is already clean".
            app.st.toast = None;
            app.on_ram_trimmed(os::stats::TrimResult { trimmed_procs: 1, before_used: 4_000_000_000, after_used: 4_000_000_000, freed_bytes: 0 }, false);
            assert_eq!(app.st.toast.as_ref().map(|t| t.note.body.as_str()), Some(tr("Memory is already clean")));
            // Auto-trim remains silent with no toast.
            app.st.toast = None;
            app.on_ram_trimmed(os::stats::TrimResult { trimmed_procs: 8, before_used: 12_000_000_000, after_used: 11_000_000_000, freed_bytes: 1_000_000_000 }, true);
            assert!(app.st.toast.is_none(), "auto-trim must not spam user-facing toast notifications");
            app.st.cfg.look.sound_fx = false;

            // Issue #3: updates go in by themselves, but opening the release notes cancels any quiet fetch that is on its way.
            assert!(Config::default().general.install_updates, "updates go in by themselves unless somebody turns that off");
            let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            app.auto_update_cancel = Some(cancel.clone());
            app.open(What::Update, Some(mon), None);
            assert!(cancel.load(std::sync::atomic::Ordering::SeqCst), "opening What::Update must cancel any in-flight quiet background update");
            app.close(false);

            // Alt+Tab mouse-freeze fix: closing What::Switcher mid-click clears Grab::Press,
            // drops Slot::Sheet synchronously before window activation, and clears keys::SWITCHING.
            {
                let _sw_lock = crate::input::SWITCH_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                app.open(What::Switcher, Some(mon), None);
                keys::SWITCHING.store(true, std::sync::atomic::Ordering::Relaxed);
                let _ = app.screens[0].refresh(&app.st, app.motion, &app.shown, crate::views::topic::ALL);
                assert!(app.screens[0].surface(Slot::Sheet).is_some(), "switcher sheet should be rendered before closing");
                app.grab = crate::input::Grab::Press {
                    win: app.screens[0].input,
                    slot: Slot::Sheet,
                    place: crate::surface::Place::Chrome(0),
                    label: "Window".into(),
                    button: crate::win::Button::Left,
                    x: 100.0,
                    y: 100.0,
                    drag: None,
                    take: None,
                };
                app.end_switch();
                assert!(matches!(app.grab, crate::input::Grab::None), "end_switch must clear active mouse grab");
                assert!(!keys::SWITCHING.load(std::sync::atomic::Ordering::Relaxed), "end_switch must clear SWITCHING flag");
                assert!(app.screens[0].surface(Slot::Sheet).is_none(), "end_switch must synchronously drop Slot::Sheet and shrink input mask");
            }
        }

        app.look_around();
        app.step_in();
        app.save();
        assert!(home_in_thread.join("notify_history.json").is_file());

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
    res.expect("stage3 app acceptance test thread panicked");
}

#[test]
fn version_is_2_0_0_and_changelog_documents_release() {
    let changelog = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../CHANGELOG.md")).expect("CHANGELOG.md");
    // The release takes its text from there, so this version has to be in it.
    assert!(changelog.contains(concat!("## ", env!("CARGO_PKG_VERSION"), "\n")), "CHANGELOG.md must have a section for this version");
    assert!(changelog.contains("## 2.1.1"), "CHANGELOG.md must contain ## 2.1.1 section");
    assert!(changelog.contains("## 2.1.0"), "CHANGELOG.md must contain ## 2.1.0 section");
    assert!(changelog.contains("## 2.0.7"), "CHANGELOG.md must contain ## 2.0.7 section");
    assert!(changelog.contains("## 2.0.6"), "CHANGELOG.md must contain ## 2.0.6 section");
    assert!(changelog.contains("## 2.0.5"), "CHANGELOG.md must contain ## 2.0.5 section");
    assert!(changelog.contains("## 2.0.4"), "CHANGELOG.md must contain ## 2.0.4 section");
    assert!(changelog.contains("## 2.0.3"), "CHANGELOG.md must contain ## 2.0.3 section");
    assert!(changelog.contains("## 2.0.2"), "CHANGELOG.md must contain ## 2.0.2 section");
    assert!(changelog.contains("## 2.0.1"), "CHANGELOG.md must contain ## 2.0.1 section");
    assert!(changelog.contains("## 2.0.0"), "CHANGELOG.md must contain ## 2.0.0 section");
    assert!(changelog.contains("Master UI Engine 2.0"));
    assert!(changelog.contains("Universal Archive Manager"));
    // Smoke-check CaptureMode enum is reachable and distinct.
    assert_ne!(CaptureMode::Ocr, CaptureMode::Eyedropper);
    let _ = Duration::from_secs(1);
    let _ = Instant::now();
    let _ = Overlay::sync_scrim_boost;
    let _ = keys::set_snippets;
    let _ = WorkspaceSessionCfg::default();
    let _ = ProcessRule::default();
}
