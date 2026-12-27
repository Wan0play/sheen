use sheen_core::config::Number;
use sheen_core::date::Date;
use sheen_core::{calc, feeds, i18n, ics, layout, quickadd, release, removal, store, tasks, toast, usage};
use std::collections::HashSet;

#[test]
fn i18n_context_and_unique_pl_keys() {
    let mut seen = HashSet::new();
    for (idx, line) in include_str!("../src/pl.txt").lines().enumerate() {
        if let Some((key, _)) = line.split_once(" = ") {
            assert!(seen.insert(key), "duplicate translation key at line {}: {key}", idx + 1);
        }
    }

    let was = i18n::polish();
    i18n::set_polish(true);
    assert_eq!(i18n::tr("Light"), "Jasny");
    assert_eq!(i18n::tr_ctx("Light|glass", "Light"), "Światło");
    i18n::set_polish(false);
    assert_eq!(i18n::tr("Light"), "Light");
    assert_eq!(i18n::tr_ctx("Light|glass", "Light"), "Light");
    i18n::set_polish(was);
}

#[test]
fn ics_recurrence_edge_cases_and_stray_end_valarm() {
    let from = Date::new(2026, 1, 1);
    let to = Date::new(2027, 12, 31);
    let cal = concat!(
        "BEGIN:VCALENDAR\n",
        "BEGIN:VEVENT\nEND:VALARM\nSUMMARY:AfterStrayEnd\nDTSTART:20261201T090000\nDURATION:PT30M\nEND:VEVENT\n",
        "BEGIN:VEVENT\nSUMMARY:HugeInterval\nDTSTART:20261201T090000\nRRULE:FREQ=MONTHLY;INTERVAL=99999999999999999\nEND:VEVENT\n",
        "BEGIN:VEVENT\nSUMMARY:DupWeekly\nDTSTART:20261207T100000\nRRULE:FREQ=WEEKLY;BYDAY=MO,MO;COUNT=3\nEND:VEVENT\n",
        "BEGIN:VEVENT\nSUMMARY:MonthlyByMonth\nDTSTART:20260115T080000\nRRULE:FREQ=MONTHLY;BYMONTH=1,6;COUNT=4\nEND:VEVENT\n",
        "BEGIN:VEVENT\nSUMMARY:YearlyByDay\nDTSTART:20260101T080000\nRRULE:FREQ=YEARLY;BYDAY=1MO;COUNT=2\nEND:VEVENT\n",
        "BEGIN:VEVENT\nSUMMARY:LeapYearly\nDTSTART:20240229T080000\nRRULE:FREQ=YEARLY\nEND:VEVENT\n",
        "END:VCALENDAR\n",
    );
    let evs = ics::events(cal, from, to, &|u| u);
    assert!(evs.iter().any(|e| e.title == "AfterStrayEnd"));
    assert_eq!(evs.iter().filter(|e| e.title == "HugeInterval").count(), 1);
    assert_eq!(evs.iter().filter(|e| e.title == "DupWeekly").count(), 3);
    assert_eq!(evs.iter().filter(|e| e.title == "MonthlyByMonth").count(), 4);
    assert!(evs.iter().filter(|e| e.title == "YearlyByDay").count() >= 2);
}

#[test]
fn usage_rejects_non_finite_prefers_session_length_and_validates_moments() {
    let now = 1_782_290_000;
    let claude_json = r#"{"rate_limits":{"five_hour":{"used_percentage":"NaN","resets_at":1782300000},"seven_day":{"used_percentage":150,"resets_at":1782900000}}}"#;
    let claude_plans = usage::claude(claude_json, now);
    if let Some(p) = &claude_plans {
        for w in &p.windows {
            assert!(w.used.is_finite() && (0.0..=100.0).contains(&w.used));
        }
    }

    let nan_win = usage::Window { label: String::new(), used: f32::NAN, resets_at: now + 1000, length: 3600 };
    assert_eq!(nan_win.runs_out(now), None);

    let plan = usage::Plan {
        id: "p".into(),
        name: "p".into(),
        maker: "p".into(),
        seen: now,
        spare: 0,
        windows: vec![usage::Window { label: String::new(), used: 10.0, resets_at: 0, length: 0 }, usage::Window { label: String::new(), used: 50.0, resets_at: now + 3600, length: 18_000 }],
    };
    assert_eq!(plan.main(Number::Session, now).unwrap().length, 18_000);

    let inf_own = r#"[{"name":"Budget","windows":[{"label":"Tokens","used":"Infinity","of":100,"resets_at":"2026-12-26T25:99:00Z","minutes":60}]}]"#;
    let own_plans = usage::own(inf_own, "file", now);
    assert!(own_plans.iter().all(|p| p.windows.iter().all(|w| w.used.is_finite() && w.resets_at == 0)));

    let t3_json = r#"{"displayName":"Work","driver":"cursor","instanceId":"c","enabled":true,"usageLimits":{"checkedAt":"2026-12-24T21:05:33.309Z","windows":[{"label":"Overall","usedPercent":220.0,"resetsAt":"2026-12-26T25:99:00Z","windowDurationMins":60}],"resetCredits":{"availableCount":4294967296}}}"#;
    let t3_plan = usage::t3(t3_json).expect("valid t3 plan");
    assert_eq!(t3_plan.spare, u32::MAX);
    assert_eq!(t3_plan.windows[0].used, 100.0);
    assert_eq!(t3_plan.windows[0].resets_at, 0);
}

#[test]
fn removal_toast_quickadd_calc_release_tasks_layout_feeds_and_store_contracts() {
    // removal::msi with non-ASCII lowercase expansion & /i{ before msiexec
    let msi_line = "İK MsiExec.exe /i{12345678-1234-1234-1234-1234567890AB}";
    assert_eq!(removal::msi(msi_line), "İK MsiExec.exe /X{12345678-1234-1234-1234-1234567890AB}");
    let before_msi = "foo /i{1234} msiexec";
    assert_eq!(removal::msi(before_msi), before_msi);

    // toast::face & toast::link quote-aware XML
    let xml = r#"<toast title="see activationType='protocol'" activationType="foreground" launch="https://example.com"><visual><images src="C:\wrong.png"/><image alt="a>b" placement="appLogoOverride" hint-crop="circle" src="C:\ok.png"/></visual></toast>"#;
    assert_eq!(toast::link(xml), None);
    assert_eq!(toast::face(xml), Some(toast::Face { path: r"C:\ok.png".into(), round: true }));

    // quickadd durations & trailing punctuation
    let today = Date::new(2026, 12, 24);
    for bad in ["-10m", "10-20m", "2:-30", "1:90"] {
        assert_eq!(quickadd::duration(bad), None, "{bad}");
    }
    let dent = quickadd::parse("Dentist tomorrow.", today).unwrap();
    assert_eq!((dent.title.as_str(), dent.day), ("Dentist", today.add(1)));
    let dot_time = quickadd::parse("Obiad w czwartek 12.00", today).unwrap();
    assert_eq!(dot_time.minutes, Some(720));

    // calc scientific formatting, exponent input, implicit multiplication
    let big = calc::show(calc::eval("1e300 * 2").unwrap());
    assert!(big.contains('e') && big.len() < 32, "{big}");
    assert_eq!(calc::eval("1e5 + 1"), Some(100_001.0));
    assert!((calc::eval("2pi").unwrap() - std::f64::consts::TAU).abs() < 1e-12);

    // release notes link flattening
    let rel_json = r##"{"tag_name":"v1.0.5","html_url":"https://github.com/Wan0play/sheen/releases/tag/v1.0.5","body":"[tip] see [docs](https://en.wikipedia.org/wiki/Foo_(bar))","assets":[{"name":"sheen.exe","size":1024,"digest":"sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad","url":"https://api.github.com/repos/Wan0play/sheen/releases/assets/1","browser_download_url":"https://github.com/Wan0play/sheen/releases/download/v1.0.5/sheen.exe"}]}"##;
    let rel = release::read(rel_json).unwrap();
    assert_eq!(rel.notes, vec![release::Note::Text("[tip] see docs".into())]);

    // tasks::mend case-insensitive + empty shortcut preservation
    let pins = vec!["STEAM".into(), "mystery".into()];
    let shortcuts = vec![tasks::Shortcut { id: "mystery".into(), program: String::new(), file: String::new() }];
    let apps = [("Steam", r"C:\Steam\steam.exe")];
    assert_eq!(tasks::mend(&pins, &shortcuts, &apps), vec!["STEAM", "mystery"]);

    // layout::fit_apps zero/negative guards
    assert_eq!(layout::fit_apps(1, 40.0, 10.0, 0.0), 0);
    assert_eq!(layout::fit_apps(5, 0.0, 0.0, 100.0), 0);

    // feeds weather, contributions, vdf
    assert!(feeds::weather(r#"{"current":{"time":"2026-12-24T11:15","weather_code":0},"hourly":{"time":[]},"daily":{"time":[]}}"#).is_none());
    let html = r#"<td data-date="2026-12-24" data-id="wrong" id="d-0" data-level="2"></td><tool-tip for="d-0">7 contributions on Dec 24</tool-tip>"#;
    assert_eq!(feeds::contributions(html), vec![(Date::new(2026, 12, 24), 2, 7)]);
    assert_eq!(feeds::vdf("\t\"name\"\t\t\"Game \\\"Pro\\\"\"", "name"), vec![r#"Game \"Pro\""#]);

    // store save/load + invalid UTF-8/JSON backup preservation
    let dir = std::env::temp_dir().join(format!("sheen-core-store-accept-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let file = dir.join("state.json");
    let mut timer = store::KeptTimer { total: 120_000, left: 60_000, at: 1_700_000_000, ..Default::default() };
    timer.focus = true;
    store::save(&file, &timer).unwrap();
    let loaded: store::KeptTimer = store::load(&file);
    assert_eq!(loaded, timer);
    std::fs::write(&file, "{broken json").unwrap();
    let fallback: store::KeptTimer = store::load(&file);
    assert_eq!(fallback, store::KeptTimer::default());
    assert!(file.with_extension("bad").exists());
    let _ = std::fs::remove_dir_all(&dir);
}
