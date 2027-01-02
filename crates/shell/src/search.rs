//! What typing in Start finds.
use crate::state::*;
use crate::ui::g;
use sheen_core::actions::ActionTarget;
use sheen_core::extensions::{self, ExtAction};
use sheen_core::i18n::tr;
use sheen_core::removal::Remove;
use sheen_core::stash::{is_picture, StashKind};
use sheen_core::{calc, quickadd, search, tz};

/// Internal built-in command sentinel handled directly in `App` for Motion Lab 0.25x slow-mo QA mode.
pub const CMD_MOTION_SLOW: &str = "sheen:motion-slow";

/// Pages of Windows settings people look for, with words they might type.
const PAGES: &[(&str, &str, char)] = &[
    ("Display", "ms-settings:display", g::SCREEN),
    ("Sound", "ms-settings:sound", g::SPEAKER),
    ("Bluetooth and devices", "ms-settings:bluetooth", g::BLUETOOTH),
    ("Wi-Fi", "ms-settings:network-wifi", g::WIFI[4]),
    ("Network and internet", "ms-settings:network", g::NETWORK),
    ("Wallpaper", "ms-settings:personalization-background", g::PICTURE),
    ("Colours", "ms-settings:personalization-colors", g::BRUSH),
    ("Installed apps", "ms-settings:appsfeatures", g::APPS),
    ("Default apps", "ms-settings:defaultapps", g::APPS),
    ("Startup apps", "ms-settings:startupapps", g::APPS),
    ("Windows Update", "ms-settings:windowsupdate", g::RESTART),
    ("Power and sleep", "ms-settings:powersleep", g::POWER),
    ("Storage", "ms-settings:storagesense", g::DISK),
    ("Mouse", "ms-settings:mousetouchpad", g::SETTINGS),
    ("Keyboard", "ms-settings:easeofaccess-keyboard", g::KEYBOARD),
    ("Language and region", "ms-settings:regionlanguage", g::GLOBE),
    ("Date and time", "ms-settings:dateandtime", g::CLOCK),
    ("Printers and scanners", "ms-settings:printers", g::FILE),
    ("Accounts", "ms-settings:yourinfo", g::PERSON),
    ("Privacy and security", "ms-settings:privacy", g::SHIELD),
    ("Windows Security", "windowsdefender:", g::SHIELD),
    ("Night light", "ms-settings:nightlight", g::NIGHT),
    ("Taskbar", "ms-settings:taskbar", g::APPS),
    ("About this PC", "ms-settings:about", g::INFO),
];

fn hit(title: &str, sub: &str, icon: IconRef, kind: &'static str, act: Act, score: i32) -> Hit {
    Hit { title: title.into(), sub: sub.into(), icon, act, kind, more: vec![], score, habit: String::new() }
}

pub fn app_hit(st: &State, id: &str, score: i32) -> Hit {
    let key = st.cfg.bar.icons.get(id).cloned().unwrap_or(id.into());
    let game = id.starts_with("steam:");
    let mut h = hit(&st.app_name(id), "", IconRef::App(key), if game { tr("Game") } else { tr("App") }, Act::Launch(id.into()), score);
    h.more = with_app(st, id).concat();
    h.habit = format!("app:{id}");
    h
}
/// Where the program of an app is.
pub fn place(st: &State, id: &str) -> Option<(char, &'static str, Act)> {
    let a = st.app(id);
    let act = match a {
        // A pinned program goes by its path.
        None if id.contains(":\\") => Act::Reveal(id.into()),
        Some(a) if a.target.contains(":\\") => Act::Reveal(a.target.clone()),
        Some(a) if !a.place.is_empty() => Act::Url(a.place.clone()),
        _ => return None,
    };
    Some((g::FOLDER, tr("Open file location"), act))
}
/// What else can be done with an app: to run it, to have it at hand, to be rid of it.
pub fn with_app(st: &State, id: &str) -> [Vec<(char, &'static str, Act)>; 3] {
    let mut run = vec![];
    if !id.starts_with("steam:") {
        run.push((g::SHIELD, tr("Run as administrator"), Act::Admin(id.into())));
    }
    run.extend(place(st, id));
    if let Some((family, _)) = id.split_once('!') {
        run.push((g::SETTINGS, tr("App settings"), Act::Url(format!("ms-settings:appsfeatures-app?{family}"))));
    }
    let mut v = vec![];
    let start = crate::views::start::pinned(st).iter().any(|p| p == id);
    v.push(if start { (g::UNPIN, tr("Unpin from Start"), Act::StartPin(id.into(), false)) } else { (g::PIN, tr("Pin to Start"), Act::StartPin(id.into(), true)) });
    let bar = st.pins().iter().any(|p| p == id);
    v.push(if bar { (g::UNPIN, tr("Unpin from the bar"), Act::Unpin(id.into())) } else { (g::PIN, tr("Pin to the bar"), Act::Pin(id.into())) });
    let gone = match st.app(id).map_or(&Remove::No, |a| &a.remove) {
        Remove::No => vec![],
        // Steam asks by itself, and the list of Windows has a button of its own.
        Remove::Steam(_) => vec![(g::DELETE, tr("Uninstall…"), Act::Uninstall(id.into()))],
        Remove::List => vec![(g::DELETE, tr("Uninstall…"), Act::Url("ms-settings:appsfeatures".into()))],
        Remove::Package(_) | Remove::Entry(_) => vec![(g::DELETE, tr("Uninstall…"), Act::Open(What::Menu(Menu::Uninstall(id.into()))))],
    };
    [run, v, gone]
}
/// After something was pinned or unpinned, with the results still on the screen.
pub fn pins_changed(st: &mut State) {
    let more: Vec<_> = st.results.iter().map(|h| if let Act::Launch(id) = &h.act { Some(with_app(st, id).concat()) } else { None }).collect();
    for (h, more) in st.results.iter_mut().zip(more) {
        h.more = more.unwrap_or(std::mem::take(&mut h.more));
    }
}
pub fn file_hit(f: &sheen_platform::files::Hit) -> Hit {
    let dir = std::path::Path::new(&f.path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let mut h = hit(&f.name, &dir, IconRef::File(f.path.clone()), if f.folder { tr("Folder") } else { tr("File") }, Act::Url(f.path.clone()), 60);
    h.more = vec![(g::FOLDER, tr("Show in folder"), Act::Reveal(f.path.clone())), (g::COPY, tr("Copy the path"), Act::Copy(f.path.clone()))];
    h
}

/// Archive file extensions recognized for contextual actions.
const ARCHIVE_EXTS: &[&str] = &["zip", "7z", "rar", "tar", "gz", "tgz", "bz2", "xz", "zst"];

fn is_archive_path(path: &str) -> bool {
    let ext = path.rsplit(['\\', '/']).next().and_then(|n| n.rsplit_once('.')).map(|(_, e)| e.to_ascii_lowercase());
    ext.as_deref().is_some_and(|e| ARCHIVE_EXTS.contains(&e))
}

/// Classifies a filesystem path into a contextual [`ActionTarget`].
pub fn file_action_target(path: &str, is_folder: bool) -> ActionTarget {
    if is_folder {
        ActionTarget::Folder(path.to_string())
    } else if is_archive_path(path) {
        ActionTarget::Archive(path.to_string())
    } else if is_picture(path) {
        ActionTarget::Image(path.to_string())
    } else {
        ActionTarget::File(path.to_string())
    }
}

/// Maps a search [`Hit`] to its Universal Contextual Action Palette [`ActionTarget`].
#[allow(dead_code)] // Also invoked by Stage 3 Tab/Ctrl+K keyboard routing
pub fn action_target_of(hit: &Hit) -> Option<ActionTarget> {
    match (&hit.icon, &hit.act) {
        (IconRef::Swatch(_), _) => Some(ActionTarget::Color(hit.title.clone())),
        (IconRef::File(path), _) => {
            let is_folder = hit.kind == tr("Folder") || std::path::Path::new(path).is_dir();
            Some(file_action_target(path, is_folder))
        }
        (_, Act::Launch(id)) => Some(ActionTarget::App(id.clone())),
        (IconRef::App(id), Act::Window(_)) if !id.is_empty() => Some(ActionTarget::App(id.clone())),
        _ => None,
    }
}

fn latest_clip_text(st: &State) -> &str {
    st.stash
        .items
        .iter()
        .find_map(|i| match &i.kind {
            StashKind::Text(t) if !i.sensitive => Some(t.as_str()),
            _ => None,
        })
        .unwrap_or("")
}

fn snippet_hit(snip: &sheen_core::snippets::Snippet, clip: &str, now: i64, score: i32) -> Hit {
    let expanded = snip.expand(clip, now);
    let title = if snip.title.is_empty() { snip.trigger.as_str() } else { snip.title.as_str() };
    let preview: String = expanded.text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(80).collect();
    let sub = if snip.title.is_empty() { preview } else { format!("{} · {}", snip.trigger, preview) };
    let mut h = hit(title, &sub, IconRef::Glyph(g::TEXT), tr("Snippet"), Act::ExtRun(ExtAction::Copy(expanded.text.clone())), score);
    h.more = vec![(g::COPY, tr("Copy"), Act::Copy(expanded.text))];
    h
}

/// Everything that can be answered at once. Files arrive later, from `file_hit`.
pub fn results(st: &State, query: &str) -> Vec<Hit> {
    let q = query.trim();
    if q.is_empty() {
        return vec![];
    }
    let mut v = vec![];
    if let Some((ext, arg)) = extensions::match_prefix(&st.ext_manifests, q) {
        if !st.ext_results.is_empty() {
            for (idx, item) in st.ext_results.iter().enumerate() {
                let sub = match (item.subtitle.is_empty(), item.badge.is_empty()) {
                    (false, false) => format!("{} · {}", item.subtitle, item.badge),
                    (false, true) => item.subtitle.clone(),
                    (true, false) => format!("{} · {}", ext.name, item.badge),
                    (true, true) => ext.name.clone(),
                };
                let glyph = match &item.action {
                    ExtAction::Copy(_) => g::COPY,
                    ExtAction::Open(_) => g::GLOBE,
                    ExtAction::Run(_) => g::BOLT,
                };
                v.push(hit(&item.title, &sub, IconRef::Glyph(glyph), tr("Extension"), Act::ExtRun(item.action.clone()), 1200 - (idx as i32).min(100)));
            }
        } else {
            let sub = if arg.is_empty() { ext.prefix.clone() } else { arg.to_string() };
            v.push(hit(&ext.name, &sub, IconRef::Glyph(g::CODE), tr("Extension"), Act::None, 1150));
        }
        sort(&mut v);
        return v;
    }
    if q.starts_with(';') {
        let clip = latest_clip_text(st);
        for (idx, snip) in st.snippets.search(q).into_iter().enumerate() {
            v.push(snippet_hit(snip, clip, st.now, 1100 - (idx as i32).min(100)));
        }
        if !v.is_empty() || q == ";" {
            sort(&mut v);
            return v;
        }
    }
    if let Some(cmd_raw) = q.strip_prefix('>') {
        let cmd = cmd_raw.trim();
        let low = cmd.to_lowercase();
        let mut has_sleep_in = false;
        if let Some(rest) = low.strip_prefix("sleep in ") {
            if let Some(secs) = quickadd::duration(rest.trim()) {
                has_sleep_in = true;
                v.push(hit(&format!("Sleep in {}", sheen_core::date::exact(secs)), "> sleep in", IconRef::Glyph(g::MOON), tr("Command"), Act::SleepIn(secs), 1000));
            }
        }
        if let Some(app_q) = cmd.strip_prefix("kill ").or_else(|| cmd.strip_prefix("KILL ")).map(str::trim).filter(|s| !s.is_empty()) {
            let mut seen_pids = std::collections::HashSet::new();
            for w in &st.wins {
                if w.pid <= 4 || w.pid == std::process::id() || !seen_pids.insert(w.pid) {
                    continue;
                }
                let app_id = st.owner.get(&w.hwnd).cloned().unwrap_or_default();
                let app_name = st.app_name(&app_id);
                let s = search::score(app_q, &app_name).into_iter().chain(search::score(app_q, &w.title)).max();
                if let Some(score) = s {
                    v.push(hit(&format!("Kill {} ({})", app_name, w.pid), &w.title, IconRef::App(app_id), tr("Command"), Act::EndProcess(w.pid), score + 50));
                }
            }
        }
        let sys_cmds: [(&str, &str, char, Act); 11] = [
            ("restart explorer", tr("Restart Explorer"), g::RESTART, Act::RestartExplorer),
            ("trim ram", tr("Trim RAM"), g::BOLT, Act::TrimRam),
            ("empty recycle bin", "Empty Recycle Bin", g::DELETE, Act::EmptyRecycleBin),
            ("lock", tr("Lock"), g::LOCK, Act::Session(Session::Lock)),
            ("sleep", tr("Sleep"), g::MOON, Act::Session(Session::Sleep)),
            ("toggle hdr", "Toggle HDR", g::SCREEN, Act::ToggleHdr),
            ("toggle dnd", tr("Do not disturb"), g::BELL, Act::ToggleDnd),
            ("keep awake", tr("Keep awake"), g::SUN, Act::KeepAwake(KeepAwakeMode::Indefinite)),
            ("restore taskbar", tr("Restore taskbar"), g::APPS, Act::RestoreTaskbar),
            ("sleep in 30m", "Sleep in 30m", g::MOON, Act::SleepIn(1800)),
            ("motion slow", "Motion Lab Slow-Mo (0.25x)", g::SPEED, Act::ExtRun(ExtAction::Run(CMD_MOTION_SLOW.into()))),
        ];
        for (alias, label, glyph, act) in sys_cmds {
            if has_sleep_in && alias == "sleep in 30m" {
                continue;
            }
            let extra = (alias == "motion slow").then(|| search::score(cmd, "slow motion")).flatten();
            let score = if cmd.is_empty() { Some(900) } else { search::score(cmd, alias).into_iter().chain(search::score(cmd, label)).chain(extra).max() };
            if let Some(s) = score {
                v.push(hit(label, &format!("> {alias}"), IconRef::Glyph(glyph), tr("Command"), act, s + 40));
            }
        }
        sort(&mut v);
        return v;
    }
    if let Some(ci) = calc::parse_color(q) {
        let mut h = hit(&ci.hex, &format!("{} · {}", ci.rgb, ci.oklch), IconRef::Swatch(ci.color), tr("Result"), Act::Copy(ci.hex.clone()), 998);
        h.more = vec![
            (g::COPY, tr("Copy Hex"), Act::Copy(ci.hex)),
            (g::COPY, tr("Copy RGB"), Act::Copy(ci.rgb)),
            (g::COPY, tr("Copy HSL"), Act::Copy(ci.hsl)),
            (g::COPY, tr("Copy OKLCH"), Act::Copy(ci.oklch)),
        ];
        v.push(h);
    }
    if let Some(conv) = calc::convert_unit(q) {
        v.push(hit(&conv.formatted, conv.category, IconRef::Glyph(g::CALC), tr("Result"), Act::Copy(conv.formatted.clone()), 995));
    }
    if let Some(curr) = calc::convert_currency(q, Some(&calc::default_currency_rates())) {
        v.push(hit(&curr.formatted, &format!("{} → {}", curr.from, curr.to), IconRef::Glyph(g::CALC), tr("Result"), Act::Copy(curr.formatted.clone()), 995));
    }
    if let Some(tz_res) = tz::parse_query(q, sheen_platform::util::now()) {
        v.push(hit(&tz_res.formatted, &format!("{} → {}", tz_res.from_zone, tz_res.to_zone), IconRef::Glyph(g::CLOCK), tr("Result"), Act::Copy(tz_res.formatted.clone()), 992));
    }
    if let Some(x) = calc::eval(q) {
        let s = calc::show(x);
        v.push(hit(&s, q, IconRef::Glyph(g::CALC), tr("Result"), Act::Copy(s.replace(' ', "")), 1000));
    }
    let now_minutes = (st.now.rem_euclid(86400) / 60) as u32;
    if let Some(parsed) = quickadd::parse_quick_time(q, now_minutes.into()) {
        match parsed.kind {
            quickadd::QuickTime::Timer { secs, .. } => {
                v.push(hit(&format!("{} {}", tr("Timer"), sheen_core::date::exact(secs)), "", IconRef::Glyph(g::TIMER), tr("Command"), Act::Timer(secs), 990));
            }
            quickadd::QuickTime::RelativeReminder { secs, text } => {
                let at = st.now + secs;
                let title = if text.is_empty() { tr("Reminder").to_string() } else { text };
                v.push(hit(&title, &sheen_core::date::exact(secs), IconRef::Glyph(g::BELL), tr("Reminder"), Act::AddReminder(title.clone(), at), 990));
            }
            quickadd::QuickTime::Alarm { minutes, text, .. } => {
                let at = st.now + parsed.trigger_in_secs;
                let title = if text.is_empty() { tr("Alarm").to_string() } else { text };
                v.push(hit(&title, &st.clock(minutes), IconRef::Glyph(g::BELL), tr("Alarm"), Act::AddReminder(title.clone(), at), 990));
            }
        }
    }
    let words: Vec<&str> = q.split_whitespace().collect();
    if let Some((name, url)) = search::shortcut(q) {
        v.push(hit(&format!("{}: {}", name, words[1..].join(" ")), "", IconRef::Glyph(g::GLOBE), tr("Web"), Act::Url(url), 950));
    }
    let q_folded = search::fold_str(q);
    for a in &st.apps {
        let matched = if a.folded.is_empty() { search::score(q, &a.name) } else { search::score_folded(&q_folded, &a.folded) };
        if let Some(s) = matched {
            // Something already open or pinned is more likely to be meant.
            let known = st.tasks.iter().any(|t| t.id == a.id) as i32 * 25;
            v.push(app_hit(st, &a.id, s + known));
        }
    }
    if !st.snippets.items.is_empty() {
        let clip = latest_clip_text(st);
        for snip in st.snippets.search(q).into_iter().take(4) {
            let exact = snip.trigger.eq_ignore_ascii_case(q) || snip.trigger.trim_start_matches(';').eq_ignore_ascii_case(q);
            let sc = if exact { Some(920) } else { search::score(q, &snip.trigger).max(search::score(q, &snip.title)).map(|s| s - 25) };
            if let Some(score) = sc {
                v.push(snippet_hit(snip, clip, st.now, score));
            }
        }
    }
    let commands: [(&'static str, char, Act); 15] = [
        ("Settings", g::SETTINGS, Act::Open(What::Settings(Page::Everyday))),
        ("This PC", g::DISK, Act::Url("shell:MyComputerFolder".into())),
        ("Trim RAM", g::BOLT, Act::TrimRam),
        ("Lock", g::LOCK, Act::Session(Session::Lock)),
        ("Sleep", g::MOON, Act::Session(Session::Sleep)),
        ("Restart", g::RESTART, Act::Session(Session::Restart)),
        ("Shut down", g::POWER, Act::Session(Session::ShutDown)),
        ("Sign out", g::SIGN_OUT, Act::Session(Session::SignOut)),
        ("Focus", g::FOCUS, Act::Focus),
        ("Quick settings", g::SETTINGS, Act::Open(What::Quick(Quick::Main))),
        ("Screenshot", g::PICTURE, Act::Url("ms-screenclip:".into())),
        ("Clipboard", g::STASH, Act::Open(What::Clips)),
        ("Colour picker", g::PICKER, Act::ColorPicker),
        ("Task Manager", g::SPEED, Act::Url("taskmgr.exe".into())),
        ("Weather", g::SUN, Act::Open(What::Weather)),
    ];
    for (name, glyph, act) in commands {
        if name == "Weather" && st.weather.is_none() {
            continue;
        }
        // What it was called for twenty years.
        let before = if name == "This PC" { search::score(q, "My Computer") } else { None };
        if let Some(s) = search::score(q, tr(name)).max(search::score(q, name)).max(before) {
            // An Enter too many must not end the day, so what does that stays where it is.
            let habit = if matches!(act, Act::Session(Session::Restart | Session::ShutDown | Session::SignOut)) { String::new() } else { format!("do:{name}") };
            v.push(Hit { habit, ..hit(tr(name), sheen_core::APP, IconRef::Glyph(glyph), tr("Command"), act, s - 30) });
        }
    }
    for (name, url, glyph) in PAGES {
        if let Some(s) = search::score(q, tr(name)).max(search::score(q, name)) {
            v.push(Hit { habit: format!("win:{url}"), ..hit(tr(name), tr("Windows settings"), IconRef::Glyph(*glyph), tr("Settings"), Act::Url(url.to_string()), s - 45) });
        }
    }
    v.extend(crate::views::settings::for_start(q));
    if q.chars().count() >= 4 && v.iter().all(|h| h.habit.is_empty() && h.score < 900) {
        for a in &st.apps {
            if let Some(s) = search::near(&q_folded, &a.name) {
                v.push(app_hit(st, &a.id, s));
            }
        }
        for (name, url, glyph) in PAGES {
            if let Some(s) = search::near(&q_folded, tr(name)) {
                v.push(Hit { habit: format!("win:{url}"), ..hit(tr(name), tr("Windows settings"), IconRef::Glyph(*glyph), tr("Settings"), Act::Url(url.to_string()), s - 10) });
            }
        }
    }
    if st.cfg.search.learn {
        for h in v.iter_mut().filter(|h| !h.habit.is_empty()) {
            h.score = st.habits.lift(&h.habit, q, h.score, st.now);
        }
    }
    for w in &st.wins {
        if q.chars().count() >= 3 {
            if let Some(s) = search::score(q, &w.title).filter(|s| *s > 100) {
                let id = st.owner.get(&w.hwnd).cloned().unwrap_or_default();
                v.push(hit(&w.title, &st.app_name(&id), IconRef::App(id), tr("Open window"), Act::Window(w.hwnd), s - 70));
            }
        }
    }
    if let Some(u) = search::as_url(q) {
        v.push(hit(q, tr("Open in the browser"), IconRef::Glyph(g::GLOBE), tr("Web"), Act::Url(u), 940));
    }
    let e = st.cfg.search.engine;
    v.push(hit(q, &format!("{} {}", tr("Search with"), e.name()), IconRef::Glyph(g::GLOBE), tr("Web"), Act::Url(e.url(q)), 40));
    sort(&mut v);
    v
}
pub fn sort(v: &mut [Hit]) {
    v.sort_by(|a, b| b.score.cmp(&a.score).then(a.title.len().cmp(&b.title.len())));
}
/// Recompute search results after the app list changed, keeping file hits that arrived earlier.
pub fn refresh(st: &State, query: &str, previous: &[Hit]) -> Vec<Hit> {
    let mut v = results(st, query);
    if !v.is_empty() {
        v.extend(previous.iter().filter(|h| matches!(h.icon, IconRef::File(_))).cloned());
        sort(&mut v);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    fn state() -> State {
        let look = sheen_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false, accent: None, text: 1.0, contrast: None };
        let mut st = State::new(Default::default(), look);
        st.apps = ["Notepad", "Notion", "Steam", "Calculator"]
            .iter()
            .map(|n| sheen_platform::apps::App { id: n.to_lowercase(), name: n.to_string(), folded: search::fold_name(n), ..Default::default() })
            .collect();
        st
    }
    #[test]
    fn camel_case_and_diacritic_apps_match_via_prefolded_names() {
        let mut st = state();
        for (id, name) in [("ps", "PowerShell"), ("msa", "MySpecialApp"), ("pl", "Zażółć")] {
            st.apps.push(sheen_platform::apps::App { id: id.into(), name: name.into(), folded: search::fold_name(name), ..Default::default() });
        }
        assert_eq!(results(&st, "ps")[0].title, "PowerShell");
        assert_eq!(results(&st, "msa")[0].title, "MySpecialApp");
        assert_eq!(results(&st, "zazolc")[0].title, "Zażółć");
    }
    #[test]
    fn it_learns_what_is_picked_and_forgives_slips() {
        let mut st = state();
        for name in ["DaVinci Resolve", "Resource Monitor"] {
            st.apps.push(sheen_platform::apps::App { id: name.into(), name: name.into(), folded: search::fold_name(name), ..Default::default() });
        }
        let first = |st: &State, q: &str| results(st, q)[0].title.clone();
        assert_eq!(first(&st, "res"), "Resource Monitor");
        st.habits.picked("app:DaVinci Resolve", "res", st.now);
        assert_eq!(first(&st, "res"), "DaVinci Resolve");
        st.cfg.search.learn = false;
        assert_eq!(first(&st, "res"), "Resource Monitor");
        assert_eq!(first(&st, "noteapd"), "Notepad");
        assert_eq!(first(&st, "calcualtor"), "Calculator");
        // A slip is only looked for when there is nothing else, and an answer is something else.
        assert!(results(&st, "steam").iter().all(|h| h.title != "Stream"));
        assert_eq!(first(&st, "1200/7*3").chars().next(), Some('5'));
        // Nothing that ends the session can be learned.
        assert!(results(&st, "shut").iter().chain(&results(&st, "restart")).filter(|h| matches!(h.act, Act::Session(_))).all(|h| h.habit.is_empty()));
    }
    #[test]
    fn settings_of_our_own_are_found() {
        let st = state();
        let has = |q: &str, p: Page| results(&st, q).iter().any(|h| matches!(&h.act, Act::JumpSetting(x, _) if *x == p));
        assert!(has("magnify", Page::Bar));
        assert!(has("appearance", Page::Look));
        assert!(has("tint", Page::Look));
        assert!(!has("s", Page::Bar), "one letter would bring them all");
        let ours = |q: &str| results(&st, q).iter().filter(|h| matches!(h.act, Act::JumpSetting(..))).count();
        assert!(ours("clock") <= 3 && ours("notifications") <= 3);
        assert_eq!(results(&st, "calculator")[0].title, "Calculator");
    }
    #[test]
    fn the_obvious_answer_comes_first() {
        let st = state();
        let first = |q: &str| results(&st, q)[0].title.clone();
        assert_eq!((first("this pc"), first("my comp")), ("This PC".into(), "This PC".into()));
        assert_eq!(first("notep"), "Notepad");
        assert_eq!(first("2+2*3"), "8");
        assert_eq!(first("timer 10"), "Timer 10m");
        assert_eq!(first("yt lofi beats"), "YouTube: lofi beats");
        assert_eq!(first("rust-lang.org"), "rust-lang.org");
        assert_eq!(first("shut"), "Shut down");
        assert_eq!(first("how tall is the eiffel tower"), "how tall is the eiffel tower");
        assert!(results(&st, "  ").is_empty());
    }
    #[test]
    fn pinning_from_the_results_can_be_taken_back() {
        let mut st = state();
        st.results = results(&st, "notep");
        let can = |st: &State, on: bool| st.results[0].more.iter().any(|m| matches!(&m.2, Act::StartPin(id, x) if id == "notepad" && *x == on));
        assert!(can(&st, true) && !can(&st, false));
        st.cfg.bar.start_pins = Some(vec!["notepad".into()]);
        pins_changed(&mut st);
        assert!(can(&st, false) && !can(&st, true));
        assert!(st.results.iter().filter(|h| !matches!(h.act, Act::Launch(_))).all(|h| h.more.is_empty()));
    }
    #[test]
    fn an_app_can_be_found_and_removed() {
        let mut st = state();
        let what = |st: &State, id: &str| with_app(st, id).concat().iter().map(|m| m.1).collect::<Vec<_>>();
        let (at, off) = ("Open file location", "Uninstall…");
        assert!(![at, off].iter().any(|t| what(&st, "notepad").contains(t)));
        (st.apps[0].target, st.apps[0].remove) = (r"C:\Notes\n.exe".into(), Remove::Entry(Default::default()));
        assert!([at, off].iter().all(|t| what(&st, "notepad").contains(t)));
        // Nothing goes without a question.
        assert!(with_app(&st, "notepad")[2].iter().all(|m| matches!(&m.2, Act::Open(What::Menu(Menu::Uninstall(id))) if id == "notepad")));
        (st.apps[1].id, st.apps[1].place) = ("Notion_x!App".into(), r"C:\Apps\Notion".into());
        assert!([at, "App settings"].iter().all(|t| what(&st, "Notion_x!App").contains(t)));
        assert!(what(&st, r"D:\tool.exe").contains(&at));
    }
    /// Reads the sources, so that no text of the interface is forgotten.
    #[test]
    fn everything_has_a_translation() {
        fn walk(dir: &std::path::Path, out: &mut Vec<String>) {
            for f in std::fs::read_dir(dir).unwrap().flatten() {
                if f.path().is_dir() {
                    walk(&f.path(), out);
                } else if f.path().extension().is_some_and(|e| e == "rs") {
                    let s = std::fs::read_to_string(f.path()).unwrap();
                    out.extend(s.split("tr(\"").skip(1).filter_map(|t| Some(t[..t.find("\")")?].to_string())));
                }
            }
        }
        let mut all: Vec<String> = PAGES.iter().map(|p| p.0.to_string()).collect();
        walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut all);
        all.retain(|t| !t.contains("\").skip"));
        assert!(all.len() > 300);
        let missing: Vec<_> = all.iter().filter(|t| !sheen_core::i18n::known(t)).collect();
        assert!(missing.is_empty(), "{missing:?}");
    }
    #[test]
    fn the_web_is_always_an_option() {
        assert!(results(&state(), "zzzz").iter().any(|h| matches!(&h.act, Act::Url(u) if u.contains("zzzz"))));
    }
    #[test]
    fn refresh_drops_uninstalled_apps_and_keeps_files() {
        let mut st = state();
        let mut prev = results(&st, "notep");
        prev.push(file_hit(&sheen_platform::files::Hit { name: "notes.txt".into(), path: r"C:\notes.txt".into(), folder: false }));
        st.apps.retain(|a| a.id != "notepad");
        let after = refresh(&st, "notep", &prev);
        assert!(!after.iter().any(|h| matches!(&h.act, Act::Launch(id) if id == "notepad")));
        assert!(after.iter().any(|h| matches!(&h.icon, IconRef::File(p) if p == r"C:\notes.txt")));
    }

    #[test]
    fn snippets_match_semicolon_prefix_and_triggers_or_titles() {
        let mut st = state();
        st.now = sheen_core::date::Date::new(2026, 12, 28).at(9 * 60 + 30);
        st.stash.push(StashKind::Text("https://sheen.dev".into()), 100, None);
        st.snippets.upsert(sheen_core::snippets::Snippet { trigger: ";email".into(), title: "Work Email".into(), body: "alex@sheen.dev".into(), enabled: true });
        st.snippets.upsert(sheen_core::snippets::Snippet { trigger: ";link".into(), title: "Link Note".into(), body: "{date} {clip}".into(), enabled: true });

        let all = results(&st, ";");
        assert_eq!(all.len(), 2);
        assert!(all.iter().all(|h| matches!(&h.act, Act::ExtRun(ExtAction::Copy(_)))));

        let by_prefix = results(&st, ";link");
        assert_eq!(by_prefix[0].title, "Link Note");
        assert!(matches!(&by_prefix[0].act, Act::ExtRun(ExtAction::Copy(t)) if t == "2026-12-28 https://sheen.dev"));

        let by_title = results(&st, "Work Email");
        assert!(by_title.iter().any(|h| h.title == "Work Email" && matches!(&h.act, Act::ExtRun(ExtAction::Copy(t)) if t == "alex@sheen.dev")));
    }

    #[test]
    fn extensions_match_prefix_and_render_live_ext_results() {
        let mut st = state();
        st.ext_manifests.push(sheen_core::extensions::ExtensionManifest {
            id: "docker".into(),
            name: "Docker".into(),
            prefix: ">dk".into(),
            command: "docker".into(),
            enabled: true,
            ..Default::default()
        });
        st.ext_results = vec![
            sheen_core::extensions::ExtItem { title: "nginx".into(), subtitle: "Up 2h".into(), badge: "running".into(), action: ExtAction::Copy("docker logs nginx".into()) },
            sheen_core::extensions::ExtItem { title: "docs".into(), subtitle: String::new(), badge: "web".into(), action: ExtAction::Open("https://docs.docker.com".into()) },
        ];

        let hits = results(&st, ">dk nginx");
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].title, "nginx");
        assert_eq!(hits[0].sub, "Up 2h · running");
        assert!(matches!(&hits[0].act, Act::ExtRun(ExtAction::Copy(s)) if s == "docker logs nginx"));
        assert!(matches!(&hits[1].act, Act::ExtRun(ExtAction::Open(s)) if s == "https://docs.docker.com"));
    }

    #[test]
    fn action_target_of_classifies_files_folders_archives_images_apps_and_colors() {
        let st = state();
        let file = file_hit(&sheen_platform::files::Hit { name: "notes.txt".into(), path: r"C:\docs\notes.txt".into(), folder: false });
        assert_eq!(action_target_of(&file), Some(ActionTarget::File(r"C:\docs\notes.txt".into())));

        let folder = file_hit(&sheen_platform::files::Hit { name: "Projects".into(), path: r"C:\Projects".into(), folder: true });
        assert_eq!(action_target_of(&folder), Some(ActionTarget::Folder(r"C:\Projects".into())));

        let archive = file_hit(&sheen_platform::files::Hit { name: "bundle.zip".into(), path: r"C:\tmp\bundle.zip".into(), folder: false });
        assert_eq!(action_target_of(&archive), Some(ActionTarget::Archive(r"C:\tmp\bundle.zip".into())));

        let img = file_hit(&sheen_platform::files::Hit { name: "shot.PNG".into(), path: r"C:\pic\shot.PNG".into(), folder: false });
        assert_eq!(action_target_of(&img), Some(ActionTarget::Image(r"C:\pic\shot.PNG".into())));

        let app = app_hit(&st, "notepad", 500);
        assert_eq!(action_target_of(&app), Some(ActionTarget::App("notepad".into())));

        let color_hits = results(&st, "#3b82f6");
        let swatch = color_hits.iter().find(|h| matches!(h.icon, IconRef::Swatch(_))).unwrap();
        assert_eq!(action_target_of(swatch), Some(ActionTarget::Color("#3b82f6".into())));

        let web_hit = hit("query", "Search with", IconRef::Glyph(g::GLOBE), tr("Web"), Act::Url("https://example.com".into()), 40);
        assert_eq!(action_target_of(&web_hit), None);
    }

    #[test]
    fn motion_slow_command_and_alias_match() {
        let st = state();
        for query in ["> motion slow", "> slow motion"] {
            let hits = results(&st, query);
            assert!(!hits.is_empty(), "query `{query}` should return hits");
            assert!(matches!(&hits[0].act, Act::ExtRun(ExtAction::Run(cmd)) if cmd == CMD_MOTION_SLOW), "query `{query}` should rank Motion Lab Slow-Mo first, got `{}`", hits[0].title);
        }
    }
}
