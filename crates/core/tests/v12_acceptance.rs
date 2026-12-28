//! Black-box acceptance tests for Sheen v1.2 `sheen-core` (F1, F2, F3, F5, F8, F10, E3, E4, E6, E8, E10, pl.txt).
use sheen_core::calc::{convert_currency, convert_unit, default_currency_rates, parse_color};
use sheen_core::config::{Config, Edge, Glass, Hide, Hotkeys, Island, Profile, ProfileTrigger, Theme};
use sheen_core::date::Date;
use sheen_core::i18n;
use sheen_core::ics::events;
use sheen_core::layout::{snap_rect, SnapZone};
use sheen_core::looks::{apply_preset, find_preset, PRESETS};
use sheen_core::quickadd::{parse_quick_time, QuickTime};
use sheen_core::rect;
use sheen_core::rename::{has_collisions, preview_batch, preview_batch_with_existing, CaseTransform, RenameSpec};
use sheen_core::search::shortcut;
use sheen_core::stash::{looks_sensitive, transform_text, Sort, Stash, StashKind, Transform};
use sheen_core::store::ScreenTime;
use sheen_core::tz::parse_query;
use sheen_core::usage::{focus_minutes, focus_streak, record_focus};
use std::collections::{BTreeMap, HashSet};

#[test]
fn f1_unit_currency_timezone_color_and_bangs() {
    // Unit conversions across categories
    let cases = [
        ("180 cm in ft", "ft", 5.9055, 1e-3),
        ("72 f to c", "°C", 22.2222, 1e-3),
        ("500 mb to gb", "GB", 0.5, 1e-9),
        ("100 km to mi", "mi", 62.1371, 1e-3),
        ("10 kg to lb", "lb", 22.0462, 1e-3),
        ("36 km/h to m/s", "m/s", 10.0, 1e-9),
        ("2 h to min", "min", 120.0, 1e-9),
        ("1 ha to m2", "m²", 10_000.0, 1e-9),
        ("2 l to ml", "mL", 2000.0, 1e-9),
    ];
    for (q, unit, expected, tol) in cases {
        let res = convert_unit(q).unwrap_or_else(|| panic!("failed unit query: {q}"));
        assert_eq!(res.unit, unit, "{q}");
        assert!((res.value - expected).abs() < tol, "{q}: got {} vs {expected}", res.value);
    }
    assert_eq!(convert_unit("100 km to kg"), None);

    // Offline/cached currency conversions
    let base = default_currency_rates();
    let eur = convert_currency("120 usd to eur", Some(&base)).unwrap();
    assert_eq!((eur.from.as_str(), eur.to.as_str()), ("USD", "EUR"));
    assert!((eur.value - 110.4).abs() < 1e-6);

    let mut custom = BTreeMap::new();
    custom.insert("EUR".into(), 0.5);
    assert_eq!(convert_currency("100 usd to eur", Some(&custom)).unwrap().formatted, "50.00 EUR");

    // Timezone conversions
    let now_utc = Date::new(2026, 1, 15).at(12 * 60);
    let q1 = parse_query("3pm est in warsaw", now_utc).unwrap();
    assert_eq!(q1.to_zone, "Europe/Warsaw");
    assert_eq!(q1.to_minutes, 21 * 60);
    let q2 = parse_query("now in tokyo", now_utc).unwrap();
    assert_eq!(q2.to_zone, "Asia/Tokyo");
    assert_eq!(q2.to_minutes, 21 * 60);
    let q3 = parse_query("14:00 utc in pst", now_utc).unwrap();
    assert_eq!(q3.to_minutes, 6 * 60);

    // Color swatch & converter
    let hex_c = parse_color("#3b82f6").unwrap();
    assert_eq!(hex_c.hex, "#3b82f6");
    assert_eq!(hex_c.rgb, "rgb(59, 130, 246)");
    assert!(hex_c.hsl.starts_with("hsl("));
    assert!(hex_c.oklch.starts_with("oklch("));
    assert_eq!(parse_color("rgb(59, 130, 246)").unwrap().hex, "#3b82f6");

    // Search bangs
    for (q, expected_host) in [
        ("!yt lofi beats", "youtube.com"),
        ("!gh sheen", "github.com"),
        ("!w rust", "wikipedia.org"),
        ("!g rust", "google.com/search"),
        ("!ddg rust", "duckduckgo.com"),
        ("!maps warsaw", "google.com/maps"),
    ] {
        let (_, url) = shortcut(q).unwrap_or_else(|| panic!("missing bang for {q}"));
        assert!(url.contains(expected_host), "{q} -> {url}");
    }
}

#[test]
fn f2_snap_rect_bounds_for_all_14_zones() {
    assert_eq!(SnapZone::ALL.len(), 14);
    let work = rect(100.0, 40.0, 2560.0, 1400.0);
    for gap in [0.0f32, 8.0, 12.0] {
        for zone in SnapZone::ALL {
            let r = snap_rect(work, zone, gap);
            assert!(r.x >= work.x && r.y >= work.y, "{zone:?} escaped top-left: {r:?}");
            assert!(r.right() <= work.right() && r.bottom() <= work.bottom(), "{zone:?} escaped bottom-right: {r:?}");
            assert!(r.w > 0.0 && r.h > 0.0, "{zone:?} non-positive size: {r:?}");
        }
    }
    let work_even = rect(100.0, 40.0, 2400.0, 1400.0);
    let left = snap_rect(work_even, SnapZone::ThirdLeft, 0.0);
    let mid = snap_rect(work_even, SnapZone::ThirdCenter, 0.0);
    let right = snap_rect(work_even, SnapZone::ThirdRight, 0.0);
    assert_eq!(left.x, work_even.x);
    assert_eq!(left.right(), mid.x);
    assert_eq!(mid.right(), right.x);
    assert_eq!(right.right(), work_even.right());
}

#[test]
fn f3_batch_rename_preview_collisions_and_templates() {
    let spec =
        RenameSpec { find: "draft".into(), replace: "final".into(), prefix: "01_".into(), suffix: "_v2".into(), pattern: String::new(), case: CaseTransform::Title, start_index: 1, pad_width: 1 };
    let previews = preview_batch(&["draft plan.txt", "draft notes.md"], &spec);
    assert_eq!(previews[0].renamed, "01_Final Plan_V2.txt");
    assert_eq!(previews[1].renamed, "01_Final Notes_V2.md");
    assert!(!has_collisions(&previews));

    let tpl = RenameSpec { pattern: "img_{n}_{name}".into(), start_index: 10, pad_width: 3, ..Default::default() };
    let tpl_previews = preview_batch(&["cat.png", "dog.jpg"], &tpl);
    assert_eq!(tpl_previews[0].renamed, "img_010_cat.png");
    assert_eq!(tpl_previews[1].renamed, "img_011_dog.jpg");

    // Batch duplicate collision (case-insensitive)
    let dup = preview_batch(&["a.txt", "b.txt"], &RenameSpec { pattern: "SAME".into(), ..Default::default() });
    assert!(has_collisions(&dup));
    assert!(dup.iter().all(|p| p.collision));

    // Existing file collision
    let existing = preview_batch_with_existing(&["a.txt"], &["B.TXT"], &RenameSpec { find: "a".into(), replace: "b".into(), ..Default::default() });
    assert!(has_collisions(&existing));
    assert!(existing[0].collision);
}

#[test]
fn f5_transforms_sensitive_detection_never_serialized_and_60s_expiry() {
    assert_eq!(transform_text("a\r\nb", Transform::PlainText), "a\nb");
    assert_eq!(transform_text("  one\n\t two  ", Transform::TrimFlatten), "one two");
    assert_eq!(transform_text(r#"{"k":1}"#, Transform::PrettyJson), "{\n  \"k\": 1\n}");
    assert_eq!(transform_text("go to https://sheen.app/docs now", Transform::ExtractUrls), "https://sheen.app/docs");
    assert_eq!(transform_text("mixedCase", Transform::UpperLower), "MIXEDCASE");
    assert_eq!(transform_text("ALLCAPS", Transform::UpperLower), "allcaps");

    assert!(looks_sensitive("123456"));
    assert!(looks_sensitive("123-456"));
    assert!(looks_sensitive("ghp_abcdef1234567890"));
    assert!(looks_sensitive("P@ssw0rd!987654"));
    assert!(!looks_sensitive("normal sentence"));
    assert!(!looks_sensitive("#3b82f6"));

    let mut stash = Stash::default();
    stash.push(StashKind::Text("public note".into()), 1000, None);
    let pub_id = stash.items[0].id;
    assert!(stash.set_folder(pub_id, Some("Snippets".into())));
    assert_eq!(stash.find_in_folder("", Sort::All, Some("Snippets")), vec![pub_id]);

    // Sensitive via privacy flag and via pattern detection
    stash.push_with_privacy(StashKind::Text("super-secret-value".into()), 1000, None, true);
    let sec1 = stash.items[0].id;
    stash.push(StashKind::Text("ghp_SuperSecretToken12345".into()), 1010, None);
    let sec2 = stash.items[0].id;

    assert!(stash.get(sec1).unwrap().sensitive);
    assert!(stash.get(sec2).unwrap().sensitive);
    assert!(!stash.pin(sec1, true), "ephemeral secrets must never be pinnable");

    // Ephemeral items NEVER serialize to stash.json
    let json = serde_json::to_string(&stash).unwrap();
    assert!(json.contains("public note"));
    assert!(!json.contains("super-secret-value"));
    assert!(!json.contains("ghp_SuperSecretToken12345"));

    // 60s expiry sweep
    stash.sweep_expired(1059);
    assert!(stash.get(sec1).is_some());
    assert!(stash.get(sec2).is_some());
    stash.sweep_expired(1060);
    assert!(stash.get(sec1).is_none());
    assert!(stash.get(sec2).is_some());
    stash.sweep_expired(1070);
    assert!(stash.get(sec2).is_none());
    assert!(stash.get(pub_id).is_some());
}

#[test]
fn f8_ics_join_url_extraction_and_focus_streak() {
    let cal = concat!(
        "BEGIN:VCALENDAR\r\n",
        "BEGIN:VEVENT\r\nSUMMARY:Meet\r\nDTSTART:20261224T090000\r\nURL:https://meet.google.com/aaa-bbbb-ccc\r\nEND:VEVENT\r\n",
        "BEGIN:VEVENT\r\nSUMMARY:Zoom\r\nDTSTART:20261224T100000\r\nLOCATION:https://zoom.us/j/998877\r\nEND:VEVENT\r\n",
        "BEGIN:VEVENT\r\nSUMMARY:Teams\r\nDTSTART:20261224T110000\r\nDESCRIPTION:Link https://teams.microsoft.com/l/meetup-join/xyz\r\nEND:VEVENT\r\n",
        "BEGIN:VEVENT\r\nSUMMARY:Discord\r\nDTSTART:20261224T120000\r\nDESCRIPTION:https://discord.gg/abc\r\nEND:VEVENT\r\n",
        "BEGIN:VEVENT\r\nSUMMARY:Webex\r\nDTSTART:20261224T130000\r\nLOCATION:https://acme.webex.com/meet/room\r\nEND:VEVENT\r\n",
        "END:VCALENDAR\r\n"
    );
    let evs = events(cal, Date::new(2026, 12, 24), Date::new(2026, 12, 25), &|u| u);
    assert_eq!(evs.len(), 5);
    assert!(evs.iter().all(|e| e.join_url.is_some()));

    let mut st = ScreenTime::default();
    let today = Date::new(2026, 12, 24);
    record_focus(&mut st, today.add(-2), 25);
    record_focus(&mut st, today.add(-1), 25);
    record_focus(&mut st, today, 50);
    assert_eq!(focus_minutes(&st, today), 50);
    assert_eq!(focus_streak(&st, today), 3);
}

#[test]
fn f10_profile_serde_repair_and_apply() {
    let mut cfg = Config::default();
    cfg.profiles.push(Profile {
        name: "Work".into(),
        order: Some(vec![Island::Status, Island::Pill, Island::Apps]),
        edge: Some(Edge::Top),
        hide: Some(Hide::Never),
        glass: Some(Glass::Mixed),
        tint: Some(9.9), // out of range -> repaired to 0.95
        do_not_disturb: Some(true),
        trigger: Some(ProfileTrigger::MultiMonitor),
    });
    cfg.profiles.push(Profile { name: "   ".into(), ..Default::default() });
    cfg.repair();
    assert_eq!(cfg.profiles.len(), 1);
    assert_eq!(cfg.profiles[0].tint, Some(0.95));

    let toml_str = toml::to_string_pretty(&cfg).unwrap();
    let parsed = Config::parse(&toml_str);
    assert_eq!(parsed.profiles, cfg.profiles);

    let mut applied = parsed.clone();
    assert!(applied.apply_profile("work"));
    assert_eq!(applied.active_profile.as_deref(), Some("Work"));
    assert_eq!(applied.bar.edge, Edge::Top);
    assert_eq!(applied.look.glass, Glass::Mixed);
    assert!((applied.look.tint - 0.95).abs() < 1e-6);
    assert!(applied.alerts.do_not_disturb);
    assert!(!applied.apply_profile("nonexistent"));
}

#[test]
fn e3_six_looks_presets_and_e4_hotkeys_conflicts_defaults() {
    assert_eq!(PRESETS.len(), 6);
    let mut ids = HashSet::new();
    for preset in PRESETS {
        assert!(ids.insert(preset.id));
        assert!(find_preset(preset.id).is_some());
        assert!(find_preset(preset.name).is_some());
        let mut look = Default::default();
        apply_preset(&mut look, &preset);
        assert_eq!(look.theme, preset.theme);
        assert_eq!(look.glass, preset.glass);
        assert_eq!(look.album_colour, preset.album_colour);
        assert!((0.05..=0.95).contains(&look.tint));
        assert!((0.0..=1.0).contains(&look.light));
    }
    assert_eq!(find_preset("oled-minimal").unwrap().theme, Theme::Dark);

    let mut hk = Hotkeys::default();
    assert!(hk.conflicts().is_empty(), "default hotkeys must have zero conflicts");
    hk.shortcuts = hk.files.clone();
    let conflicts = hk.conflicts();
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].0, "files");
    assert_eq!(conflicts[0].1, "shortcuts");
    hk.reset();
    assert!(hk.conflicts().is_empty());

    // Partial/legacy [hotkeys] table preserves defaults for omitted fields
    let partial = Config::parse("[hotkeys]\nmic_mute = \"Ctrl+Alt+M\"\n");
    assert_eq!(partial.hotkeys.mic_mute, "Ctrl+Alt+M");
    assert_eq!(partial.hotkeys.start, Hotkeys::default().start);
    assert_eq!(partial.hotkeys.shortcuts, Hotkeys::default().shortcuts);
}

#[test]
fn e6_e10_legacy_config_backwards_compatibility_and_seen_tips() {
    let legacy = r#"
[general]
replace_taskbar = true
[look]
tint = 0.35
[bar]
magnify = false
"#;
    let (mut cfg, warnings) = Config::parse_with_warnings(legacy);
    assert!(warnings.is_empty(), "unexpected warnings for legacy config: {warnings:?}");
    assert!(cfg.bar.bar_gestures, "E6 bar_gestures must default to true");
    assert!(cfg.general.tips_enabled, "E10 tips_enabled must default to true");
    assert!(cfg.seen_tips.is_empty());
    assert!(cfg.profiles.is_empty());
    assert_eq!(cfg.hotkeys, Hotkeys::default());
    assert_eq!(cfg.look.night_kelvin, 3400);

    assert!(!cfg.has_seen_tip("shot_drag"));
    cfg.mark_tip_seen("shot_drag");
    cfg.mark_tip_seen("shot_drag");
    assert_eq!(cfg.seen_tips, vec!["shot_drag".to_string()]);
    assert!(cfg.has_seen_tip("shot_drag"));
    assert!(!cfg.has_seen_tip("media_gestures"));
    cfg.disable_tips();
    assert!(cfg.has_seen_tip("media_gestures"));
}

#[test]
fn e8_quickadd_natural_language_timers_reminders_alarms() {
    let now_14_00 = 14 * 60;
    let timer = parse_quick_time("timer 15m pasta", now_14_00).unwrap();
    assert_eq!(timer.kind, QuickTime::Timer { secs: 900, label: "pasta".into() });
    assert_eq!(timer.trigger_in_secs, 900);

    let rel = parse_quick_time("remind me in 20m check oven", now_14_00).unwrap();
    assert_eq!(rel.kind, QuickTime::RelativeReminder { secs: 1200, text: "check oven".into() });
    assert_eq!(rel.title, "check oven");

    let wall = parse_quick_time("remind me at 16:30 call Alex", now_14_00).unwrap();
    assert_eq!(wall.kind, QuickTime::Alarm { minutes: 16 * 60 + 30, text: "call Alex".into(), next_day: false });
    assert_eq!(wall.trigger_in_secs, 150 * 60);

    let alarm = parse_quick_time("alarm 7:30am", now_14_00).unwrap();
    assert_eq!(alarm.kind, QuickTime::Alarm { minutes: 7 * 60 + 30, text: "Alarm".into(), next_day: true });
    assert_eq!(alarm.target_minutes, Some(7 * 60 + 30));
}

#[test]
fn pl_txt_keys_are_unique_and_include_v12_entries() {
    let text = include_str!("../src/pl.txt");
    let mut seen = HashSet::new();
    for (idx, line) in text.lines().enumerate() {
        if let Some((k, _)) = line.split_once(" = ") {
            assert!(seen.insert(k), "duplicate key in pl.txt line {}: {k}", idx + 1);
        }
    }
    for required in [
        "Copy Hex",
        "Snap",
        "Virtual desktops",
        "Split view",
        "Batch rename",
        "Mic muted",
        "Pretty JSON",
        "Find file lock",
        "Keep awake",
        "Focus mode (DND)",
        "Pin player",
        "Profiles",
        "Customize Bar",
        "Search settings...",
        "Looks gallery",
        "Shell Health & Recovery",
        "Scroll & middle-click gestures on the bar",
        "Drop shelf",
        "Snooze +5m",
        "Detect my city",
        "Don't show tips",
    ] {
        assert!(i18n::known(required), "missing v1.2 key in pl.txt: {required}");
    }
}
