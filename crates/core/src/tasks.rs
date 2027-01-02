//! Which app buttons the bar shows, and matching windows to apps.
use std::collections::{HashMap, HashSet};

/// The app that is also the desktop.
pub const EXPLORER: &str = "Microsoft.Windows.Explorer";
/// The two of this program that do what two of Windows did.
pub const FILES: &str = "Sheen.Files";
pub const MANAGER: &str = "Sheen.Tasks";

/// Which of ours opens in place of this app of Windows, if any. `files` and `manager`: whether they may.
pub fn stand_in(id: &str, files: bool, manager: bool) -> Option<&'static str> {
    let last = id.rsplit(['\\', '/']).next().unwrap_or(id);
    if files && id.eq_ignore_ascii_case(EXPLORER) {
        Some(FILES)
    } else if manager && (last.eq_ignore_ascii_case("taskmgr.exe") || id.eq_ignore_ascii_case("taskmgr")) {
        // Windows names it by its path, or by the number of the folder it is in.
        Some(MANAGER)
    } else {
        None
    }
}
/// Whether this is *This PC*, the place with all the disks, by one of the names Windows has for it.
pub fn is_pc(what: &str) -> bool {
    let w = what.trim().trim_matches('"').to_lowercase();
    let w = w.strip_prefix("shell:").unwrap_or(&w);
    w == "mycomputerfolder" || w.trim_start_matches(':') == "{20d04fe0-3aea-1069-a2d8-08002b30309d}"
}
/// Pins with ours in place of those of Windows, each once.
pub fn with_ours(pins: &[String], files: bool, manager: bool) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for p in pins {
        let id = stand_in(p, files, manager).map_or_else(|| p.clone(), str::to_string);
        if !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Task {
    pub id: String,
    pub windows: Vec<isize>,
    pub pinned: bool,
}

/// `order` is the user's arrangement and survives between calls; new apps go to its end.
/// `windows` are `(window, app id)`, front to back.
pub fn arrange(order: &mut Vec<String>, pins: &[String], windows: &[(isize, String)], hidden: &[String]) -> Vec<Task> {
    let pin_set: HashSet<&str> = pins.iter().map(String::as_str).collect();
    let hidden_set: HashSet<&str> = hidden.iter().map(String::as_str).collect();
    let mut win_map: HashMap<&str, Vec<isize>> = HashMap::new();
    for (hwnd, id) in windows {
        win_map.entry(id.as_str()).or_default().push(*hwnd);
    }

    let mut seen: HashSet<String> = HashSet::with_capacity(order.len());
    order.retain(|id| (pin_set.contains(id.as_str()) || win_map.contains_key(id.as_str())) && seen.insert(id.clone()));

    if !pins.is_empty() {
        let mut front: Vec<&str> = Vec::new();
        let mut after: HashMap<&str, Vec<&str>> = HashMap::new();
        let mut queued: HashSet<&str> = HashSet::new();
        let mut last_present: Option<&str> = None;

        for p in pins {
            let ps = p.as_str();
            if seen.contains(ps) {
                last_present = Some(ps);
            } else if queued.insert(ps) {
                match last_present {
                    Some(prev) => after.entry(prev).or_default().push(ps),
                    None => front.push(ps),
                }
            }
        }

        if !front.is_empty() || !after.is_empty() {
            let old = std::mem::take(order);
            order.reserve(old.len() + queued.len());
            for p in front {
                order.push(p.to_string());
                seen.insert(p.to_string());
            }
            for id in old {
                if let Some(followers) = after.remove(id.as_str()) {
                    order.push(id);
                    for f in followers {
                        order.push(f.to_string());
                        seen.insert(f.to_string());
                    }
                } else {
                    order.push(id);
                }
            }
        }
    }

    // Older windows are at the back.
    for (_, id) in windows.iter().rev() {
        if seen.insert(id.clone()) {
            order.push(id.clone());
        }
    }

    order
        .iter()
        .filter(|id| !hidden_set.contains(id.as_str()))
        .map(|id| Task { id: id.clone(), windows: win_map.get(id.as_str()).cloned().unwrap_or_default(), pinned: pin_set.contains(id.as_str()) })
        .collect()
}

/// The window of an app to bring forward when one of its messages is clicked: the one in use, or else the
/// one that was used last. `windows` are front to back.
pub fn to_show(windows: &[isize], active: isize) -> Option<isize> {
    windows.iter().find(|w| **w == active).or(windows.first()).copied()
}

/// What is left of `tasks` for a screen that shows only its own windows. `pins`: whether pinned apps stay without one.
pub fn only(tasks: &[Task], pins: bool, here: impl Fn(isize) -> bool) -> Vec<Task> {
    let own = tasks.iter().map(|t| Task { id: t.id.clone(), windows: t.windows.iter().copied().filter(|w| here(*w)).collect(), pinned: t.pinned });
    own.filter(|t| !t.windows.is_empty() || pins && t.pinned).collect()
}

/// Pins first and in their order, then the rest as it was. For when the pins become known after the open windows.
pub fn pins_first(order: &mut [String], pins: &[String]) {
    order.sort_by_key(|id| pins.iter().position(|p| p == id).unwrap_or(pins.len()));
}

/// Finds the installed app a window belongs to. `apps` are `(id, program behind the shortcut)`.
pub fn match_app(aumid: &str, exe: &str, apps: &[(&str, &str)]) -> Option<usize> {
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    if !aumid.is_empty() {
        if let Some(i) = apps.iter().position(|a| same(a.0, aumid)) {
            return Some(i);
        }
    }
    if exe.is_empty() {
        return None;
    }
    // Folder windows do not say whose they are.
    if exe.to_lowercase().ends_with("\\explorer.exe") {
        if let Some(i) = apps.iter().position(|a| same(a.0, EXPLORER)) {
            return Some(i);
        }
    }
    if let Some(i) = apps.iter().position(|a| same(a.1, exe)) {
        return Some(i);
    }
    // Launchers that update themselves: `…\Name\Update.exe` or `…\Name\Name.exe` starts `…\Name\app-1.2\Name.exe`.
    let split = |p: &str| p.rfind('\\').map(|i| (p[..=i].to_lowercase(), p[i + 1..].to_lowercase()));
    let (dir, name) = split(exe)?;
    let same_name = apps.iter().position(|a| split(a.1).is_some_and(|(d, n)| (n == "update.exe" || n == name) && dir.starts_with(&d)));
    // Games are below the folder of Steam, but they are not Steam.
    if same_name.is_some() || dir.contains("\\steamapps\\") {
        return same_name;
    }
    // Programs that leave their windows to a helper further down: `…\Steam.exe` to `…\bin\steamwebhelper.exe`,
    // `…\Name.Launcher.exe` to `…\v1.2\Name.Client.exe`.
    apps.iter().position(|a| {
        split(a.1).is_some_and(|(d, n)| {
            let own = n.trim_end_matches(".exe").trim_end_matches("launcher").trim_end_matches(['.', '-', '_', ' ']);
            own.len() > 2 && name.starts_with(own) && dir.len() > d.len() && dir.starts_with(&d)
        })
    })
}

/// Which task owns a media session? Each window supplies (task, app id, executable).
/// Some players publish only a file name. Two browser profiles can share that file.
pub fn media_owner<'a>(source: &str, windows: impl Iterator<Item = (&'a str, &'a str, &'a str)> + Clone) -> Option<&'a str> {
    if source.is_empty() {
        return None;
    }
    let same = |s: &str| source.eq_ignore_ascii_case(s);
    let mut exact = windows.clone().filter_map(|(task, app, _)| (same(app) || same(task)).then_some(task));
    if let Some(first) = exact.next() {
        return exact.all(|id| id == first).then_some(first);
    }
    let file = source.rsplit_once('.').is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("exe"));
    let mut by_exe = windows.filter_map(|(task, _, exe)| (same(exe) || file && exe.rsplit('\\').next().is_some_and(same)).then_some(task));
    let first = by_exe.next()?;
    by_exe.all(|id| id == first).then_some(first)
}

/// Something pinned to the Windows taskbar.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shortcut {
    pub id: String,
    /// What it starts, if that is all it does. With arguments it can be anything the program does, such as a web
    /// page in a window of its own or one profile of a browser.
    pub program: String,
    /// The file of the shortcut.
    pub file: String,
}

/// The pins, with those that cannot be started exchanged for the app they stand for. That is a helper pinned
/// from its window, or a name that only the shortcut on the taskbar uses. If the program is in no list of apps, it
/// goes by its path, and if there is more to it than the program, by the shortcut. A pin that nobody recognises
/// stays as it is.
pub fn mend(pins: &[String], shortcuts: &[Shortcut], apps: &[(&str, &str)]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for p in pins {
        let known = apps.iter().any(|a| a.0.eq_ignore_ascii_case(p));
        let shortcut = shortcuts.iter().find(|s| s.id.eq_ignore_ascii_case(p));
        let exe = if p.contains(":\\") { p } else { shortcut.map_or("", |s| &s.program) };
        let app = if known { None } else { match_app("", exe, apps) };
        let id = match app {
            Some(i) => apps[i].0,
            None if known || apps.is_empty() => p,
            None if exe.is_empty() => shortcut.filter(|s| !s.file.is_empty()).map_or(p, |s| &s.file),
            None => exe,
        };
        let id = id.to_string();
        if !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

/// A window that names itself like a shortcut on the taskbar belongs to that one: it is how the profiles of a browser
/// stay apart. Apps in the list keep their own names.
pub fn own_shortcut<'a>(aumid: &str, shortcuts: &'a [Shortcut], apps: &[(&str, &str)]) -> Option<&'a str> {
    let s = shortcuts.iter().find(|s| !aumid.is_empty() && s.id.eq_ignore_ascii_case(aumid))?;
    (s.program.is_empty() && !s.file.is_empty() && !apps.iter().any(|a| a.0.eq_ignore_ascii_case(aumid))).then_some(&s.file)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }
    fn ids(t: &[Task]) -> String {
        t.iter().map(|t| t.id.as_str()).collect()
    }
    #[test]
    fn a_message_shows_the_window_in_use() {
        assert_eq!(to_show(&[], 7), None);
        assert_eq!(to_show(&[1, 2], 7), Some(1));
        // Already in front: that one stays, instead of the next one coming or it being put away.
        assert_eq!(to_show(&[1], 1), Some(1));
        assert_eq!(to_show(&[1, 2], 2), Some(2));
    }
    #[test]
    fn pins_first_then_open_ones() {
        let mut o = vec![];
        let w = [(1, "x".to_string()), (2, "b".into()), (3, "y".into()), (4, "x".into())];
        let t = arrange(&mut o, &s(&["a", "b"]), &w, &[]);
        assert_eq!(ids(&t), "abxy");
        assert_eq!((t[2].windows.as_slice(), t[2].pinned, t[0].windows.len()), (&[1, 4][..], false, 0));
        // Moved by the user: the arrangement holds, a closed app leaves, a new pin finds its place.
        o = s(&["x", "a", "b", "y"]);
        let t = arrange(&mut o, &s(&["a", "c", "b"]), &w[..2], &[]);
        assert_eq!(ids(&t), "xacb");
        assert_eq!(ids(&arrange(&mut o, &s(&["a"]), &w, &s(&["x"]))), "aby");
    }
    #[test]
    fn a_screen_with_only_its_own_windows() {
        let w = [(1, "x".to_string()), (2, "b".into()), (3, "y".into()), (4, "x".into())];
        let all = arrange(&mut vec![], &s(&["a", "b"]), &w, &[]);
        let there = only(&all, false, |h| h == 3 || h == 4);
        assert_eq!(ids(&there), "xy");
        assert_eq!(there[0].windows, [4], "not the one on the other screen");
        let main = only(&all, true, |h| h == 1);
        assert_eq!((ids(&main).as_str(), main[1].windows.len()), ("abx", 0), "pins stay, without a mark");
    }
    #[test]
    fn a_helper_belongs_to_its_app() {
        let apps = [("Steam", r"C:\Steam\steam.exe"), ("Vpn", r"C:\P\Vpn\Vpn.Launcher.exe"), ("Go", r"C:\P\go.exe")];
        assert_eq!(match_app("", r"C:\Steam\bin\cef\steamwebhelper.exe", &apps), Some(0));
        assert_eq!(match_app("", r"C:\P\Vpn\v5.1\Vpn.Client.exe", &apps), Some(1));
        assert_eq!(match_app("", r"C:\Steam\steamapps\common\World\steamworld.exe", &apps), None, "a game is not Steam");
        assert_eq!(match_app("", r"C:\Steam\steamreport.exe", &apps), None, "next to the app, not below it");
        assert_eq!(match_app("", r"C:\P\Other\gopher.exe", &apps), None, "too short a name to go by");
    }
    #[test]
    fn pins_that_cannot_be_started_are_exchanged() {
        let apps = [("Edge", r"C:\Edge\msedge.exe"), ("Steam", r"C:\Steam\steam.exe"), ("Vpn", r"C:\P\Vpn\Vpn.Launcher.exe")];
        let shortcuts = [("Vpn.Taskbar", r"C:\P\Vpn\Vpn.Launcher.exe"), ("Only.Pinned", r"D:\only.exe"), ("Edge", r"C:\old.exe")];
        let shortcuts = shortcuts.map(|(id, exe)| Shortcut { id: id.into(), program: exe.into(), file: format!(r"C:\Pins\{id}.lnk") });
        let pins = s(&["Edge", r"C:\Steam\bin\cef\steamwebhelper.exe", "Vpn.Taskbar", "Gone", r"C:\other.exe", "Steam", "Only.Pinned"]);
        let good = mend(&pins, &shortcuts, &apps);
        assert_eq!(good, s(&["Edge", "Steam", "Vpn", "Gone", r"C:\other.exe", r"D:\only.exe"]));
        assert_eq!(mend(&good, &shortcuts, &apps), good);
        assert_eq!(mend(&pins, &shortcuts, &[]), pins, "before the apps are known");
    }
    #[test]
    fn profiles_of_a_browser_stay_apart() {
        let apps = [("Browser", r"C:\B\browser.exe")];
        let own = |n: u8| Shortcut { id: format!("Browser.UserData.Profile{n}"), program: String::new(), file: format!(r"C:\Pins\{n}\Browser.lnk") };
        let shortcuts = [own(1), own(2), Shortcut { id: "Browser".into(), program: String::new(), file: r"C:\Pins\Browser.lnk".into() }];
        let pins = s(&["Browser.UserData.Profile1", "Browser", "Browser.UserData.Profile2"]);
        assert_eq!(mend(&pins, &shortcuts, &apps), s(&[r"C:\Pins\1\Browser.lnk", "Browser", r"C:\Pins\2\Browser.lnk"]));
        assert_eq!(own_shortcut("Browser.UserData.Profile2", &shortcuts, &apps), Some(r"C:\Pins\2\Browser.lnk"));
        assert_eq!(own_shortcut("Browser", &shortcuts, &apps), None, "an app of its own");
        assert_eq!(own_shortcut("", &shortcuts, &apps), None);
        assert_eq!(own_shortcut("Browser.UserData.Profile3", &shortcuts, &apps), None);
    }
    #[test]
    fn pins_that_come_late_still_lead() {
        let w = [(1, "c".to_string()), (2, "x".into()), (3, "a".into())];
        let mut o = vec![];
        arrange(&mut o, &[], &w, &[]);
        let pins = s(&["a", "b", "c"]);
        pins_first(&mut o, &pins);
        assert_eq!(ids(&arrange(&mut o, &pins, &w, &[])), "abcx");
    }
    #[test]
    fn media_owner_needs_one_task_even_with_several_windows() {
        let work = ("work.lnk", "Browser.Work", r"C:\Apps\Browser.exe");
        let home = ("home.lnk", "Browser.Home", work.2);
        let windows = [work, home, work];
        assert_eq!(media_owner("browser.WORK", windows.into_iter()), Some("work.lnk"));
        assert_eq!(media_owner("browser.exe", windows.into_iter()), None);
        assert_eq!(media_owner(work.2, windows.into_iter()), None);
        assert_eq!(media_owner("BROWSER.exe", [work, work].into_iter()), Some("work.lnk"));
        assert_eq!(media_owner("", [("task", "", "")].into_iter()), None);
    }

    #[test]
    fn whose_window() {
        let apps = [
            ("Brave", r"C:\Brave\brave.exe"),
            ("Discord.Discord", r"C:\L\Discord\Update.exe"),
            ("Edge", r"C:\Edge\msedge.exe"),
            ("Kit", r"C:\Windows\explorer.exe"),
            ("Microsoft.Windows.Explorer", ""),
        ];
        assert_eq!(match_app("", r"C:\Windows\Explorer.EXE", &apps), Some(4));
        assert_eq!(match_app("brave", r"C:\other.exe", &apps), Some(0));
        assert_eq!(match_app("", r"c:\edge\MSEDGE.exe", &apps), Some(2));
        assert_eq!(match_app("", r"C:\L\Discord\app-1.0\Discord.exe", &apps), Some(1));
        let apps = [("Discord.Discord", r"C:\L\Discord\Discord.exe")];
        assert_eq!(match_app("", r"C:\L\discord\app-1.0\Discord.exe", &apps), Some(0));
        assert_eq!(match_app("", r"C:\L\Discord\app-1.0\Tool.exe", &apps), None);
        assert_eq!(match_app("Unknown", r"C:\L\tool.exe", &apps), None);
        assert_eq!(match_app("", "", &[("a", "")]), None);
    }
    #[test]
    fn ours_open_in_place_of_those_of_windows() {
        for id in [r"C:\Windows\System32\Taskmgr.exe", r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\Taskmgr.exe", "taskmgr.exe", "taskmgr"] {
            assert_eq!(stand_in(id, true, true), Some(MANAGER), "{id}");
            assert_eq!(stand_in(id, true, false), None);
        }
        assert_eq!((stand_in(EXPLORER, true, true), stand_in(EXPLORER, false, true)), (Some(FILES), None));
        assert_eq!((stand_in("Chrome", true, true), stand_in(MANAGER, true, true)), (None, None));
        let pins = ["Chrome", EXPLORER, r"C:\Windows\System32\Taskmgr.exe", MANAGER].map(String::from);
        assert_eq!(with_ours(&pins, true, true), ["Chrome", FILES, MANAGER]);
        assert_eq!(with_ours(&pins, false, false), pins);
    }
    #[test]
    fn this_pc_has_several_names() {
        for w in ["shell:MyComputerFolder", "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}", "shell:::{20d04fe0-3aea-1069-a2d8-08002b30309d}"] {
            assert!(is_pc(w), "{w}");
        }
        // The bin, a telephone below This PC, and nothing at all.
        for w in ["::{645FF040-5081-101B-9F08-00AA002F954E}", r"::{20D04FE0-3AEA-1069-A2D8-08002B30309D}\\\?\usb#vid_04e8", r"C:\", "", "shell:"] {
            assert!(!is_pc(w), "{w}");
        }
    }
    #[test]
    fn mend_ignores_case_and_empty_shortcut_file() {
        let apps = [("Steam", r"C:\Steam\steam.exe")];
        let shortcuts = [Shortcut { id: "steam".into(), program: String::new(), file: r"C:\Pins\Steam.lnk".into() }, Shortcut { id: "Unknown".into(), program: String::new(), file: String::new() }];
        assert_eq!(mend(&s(&["steam", "Unknown"]), &shortcuts, &apps), s(&["steam", "Unknown"]));
    }
    #[test]
    fn arrange_preserves_reordered_pins_and_scales_linearly() {
        let mut o = s(&["b", "a"]);
        let t = arrange(&mut o, &s(&["a", "b", "c"]), &[], &[]);
        assert_eq!(ids(&t), "bca");
        let big_pins: Vec<String> = (0..1000).map(|i| format!("p{i}")).collect();
        let big_wins: Vec<(isize, String)> = (0..1000).map(|i| (i as isize, format!("w{i}"))).collect();
        let mut big_order = Vec::new();
        let res = arrange(&mut big_order, &big_pins, &big_wins, &[]);
        assert_eq!(res.len(), 2000);
    }
}
