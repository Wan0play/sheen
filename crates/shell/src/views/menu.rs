//! Right-click menus.
use super::topic;
use crate::search;
use crate::state::*;
use crate::ui::*;
use sheen_compose::painter::Shared;
use sheen_core::actions::ActionTarget;
use sheen_core::i18n::tr;
use sheen_core::layout::SnapZone;
use sheen_core::rect;
use sheen_core::removal::{self, Remove};
use sheen_core::stash::{StashKind, Transform};

struct Item {
    glyph: char,
    label: String,
    act: Act,
    bad: bool,
}
const ROW: f32 = 34.0;
const GAP: f32 = 9.0;

#[inline]
fn row_h(st: &State) -> f32 {
    (ROW * density_scale(st)).round()
}

#[inline]
fn gap_h(st: &State) -> f32 {
    (GAP * density_scale(st)).round()
}
/// Marks a line that only says something.
const QUESTION: char = ' ';
/// Marks the name of the lines below it.
const HEADING: char = '\0';

/// Names what the uninstaller belongs to, which may be more than the app that was clicked.
pub fn question(st: &State, id: &str) -> String {
    let name = match st.app(id).map(|a| &a.remove) {
        Some(Remove::Entry(e)) => removal::title(&st.app_name(id), e),
        _ => st.app_name(id),
    };
    tr("Uninstall {}?").replace("{}", &name)
}
/// What the app had open last, with the folder where two are called the same.
fn recent(st: &State, id: &str) -> Vec<Option<Item>> {
    if st.recents.is_empty() {
        return vec![];
    }
    let part = |p: &str, n: usize| p.trim_end_matches('\\').rsplit('\\').nth(n).unwrap_or(p).to_string();
    let folders = id == crate::apps::files::ID || id.eq_ignore_ascii_case(sheen_core::tasks::EXPLORER);
    let mut v = vec![Some(Item { glyph: HEADING, label: if folders { tr("Often used") } else { tr("Recent files") }.into(), act: Act::None, bad: false })];
    for p in &st.recents {
        let name = part(p, 0);
        let twin = st.recents.iter().filter(|q| part(q, 0) == name).count() > 1;
        let label = if twin { format!("{name} · {}", part(p, 1)) } else { name };
        let act = if folders { Act::Url(p.clone()) } else { Act::OpenIn(id.into(), p.clone()) };
        v.push(Some(Item { glyph: if folders { g::FOLDER } else { g::FILE }, label, act, bad: false }));
    }
    v.push(None);
    v
}
fn items(st: &State, monitor: isize, m: &Menu) -> Vec<Option<Item>> {
    let i = |glyph, label: &str, act| Some(Item { glyph, label: label.into(), act, bad: false });
    let bad = |glyph, label: &str, act| Some(Item { glyph, label: label.into(), act, bad: true });
    match m {
        Menu::App(id) => {
            let t = st.tasks.iter().find(|t| t.id == *id);
            let windows = st.windows_on(id, monitor).len();
            let open = windows > 0;
            let game = id.starts_with("steam:");
            let mut v = recent(st, id);
            if open && !game {
                v.push(i(g::ADD, tr("New window"), Act::NewWindow(id.clone())));
            } else if !open {
                v.push(i(g::WINDOW, tr("Open"), Act::Launch(id.clone())));
            }
            if !game {
                v.push(i(g::SHIELD, tr("Run as administrator"), Act::Admin(id.clone())));
            }
            v.extend(search::place(st, id).map(|(glyph, label, act)| i(glyph, label, act)));
            if windows > 1 {
                // The way to them without a mouse to hover with.
                v.push(i(g::APPS, tr("All windows"), Act::Windows(id.clone())));
            }
            if let Some(hwnd) = st.windows_on(id, monitor).first().map(|w| w.hwnd) {
                v.push(None);
                for zone in [SnapZone::HalfLeft, SnapZone::HalfRight, SnapZone::TopHalf, SnapZone::BottomHalf, SnapZone::CenterFocus] {
                    v.push(i(g::WINDOW, &format!("{}: {}", tr("Snap"), tr(zone.label())), Act::Snap(hwnd, zone)));
                }
                for d in st.desktops.iter().filter(|d| !d.active) {
                    v.push(i(g::RIGHT, &format!("{} → {}", tr("Move to desktop"), d.name), Act::MoveToDesktop(hwnd, d.id.clone())));
                }
            }
            v.push(None);
            v.push(if t.is_some_and(|t| t.pinned) { i(g::UNPIN, tr("Unpin from the bar"), Act::Unpin(id.clone())) } else { i(g::PIN, tr("Pin to the bar"), Act::Pin(id.clone())) });
            v.push(if st.cfg.bar.icons.contains_key(id) { i(g::RESTART, tr("Original icon"), Act::ResetIcon(id.clone())) } else { i(g::PICTURE, tr("Change icon…"), Act::ChooseIcon(id.clone())) });
            v.push(i(g::HIDE, tr("Hide from the bar"), Act::HideApp(id.clone())));
            if open {
                v.push(None);
                if let Some(ra) = st.runaway.as_ref().filter(|ra| st.windows_on(id, monitor).iter().any(|w| w.pid == ra.pid)) {
                    v.push(i(g::LEAF, &format!("{}: {}", tr("Eco"), ra.name), Act::RunawayEco(ra.pid)));
                    v.push(i(g::SPEED, &format!("{}: {}", tr("Inspect"), ra.name), Act::RunawayInspect(ra.pid)));
                    v.push(None);
                }
                v.push(i(g::CLOSE, if windows > 1 { tr("Close all windows") } else { tr("Close") }, Act::CloseApp(id.clone())));
                // Explorer is also the desktop.
                if !id.eq_ignore_ascii_case(sheen_core::tasks::EXPLORER) {
                    v.push(bad(g::STOP, tr("End task"), Act::EndTask(id.clone())));
                }
            }
            v
        }
        Menu::StartApp(id) => {
            let [run, pins, gone] = search::with_app(st, id);
            let mut v = recent(st, id);
            v.push(i(g::WINDOW, tr("Open"), Act::Launch(id.clone())));
            v.extend(run.into_iter().map(|(glyph, label, act)| i(glyph, label, act)));
            v.push(None);
            v.extend(pins.into_iter().map(|(glyph, label, act)| i(glyph, label, act)));
            if !gone.is_empty() {
                v.push(None);
                v.extend(gone.into_iter().map(|(glyph, label, act)| bad(glyph, label, act)));
            }
            v
        }
        Menu::Uninstall(id) => {
            // The question comes first, right under the pointer, so a second click hits nothing.
            let first = Item { glyph: QUESTION, label: question(st, id), act: Act::None, bad: false };
            vec![Some(first), None, bad(g::DELETE, tr("Uninstall"), Act::Uninstall(id.clone())), i(g::CLOSE, tr("Cancel"), Act::None)]
        }
        Menu::File(path) => {
            let target = search::file_action_target(path, std::path::Path::new(path).is_dir());
            vec![
                i(g::WINDOW, tr("Open"), Act::Url(path.clone())),
                i(g::FOLDER, tr("Show in folder"), Act::Reveal(path.clone())),
                i(g::COPY, tr("Copy the path"), Act::Copy(path.clone())),
                None,
                i(g::BOLT, tr("Actions"), Act::ActionPaletteOpen(target)),
            ]
        }
        Menu::Bar => {
            let mut v = vec![];
            if st.update.newer().is_some() {
                v = vec![i(g::DOWNLOAD, tr("Update Sheen"), Act::Open(What::Update)), None];
            }
            if let Some(ra) = &st.runaway {
                v.extend([
                    i(g::SPEED, &format!("{}: {}", tr("Inspect"), ra.name), Act::RunawayInspect(ra.pid)),
                    i(g::LEAF, &format!("{}: {}", tr("Eco"), ra.name), Act::RunawayEco(ra.pid)),
                    i(g::CLOSE, &format!("{}: {}", tr("Dismiss"), ra.name), Act::RunawayDismiss(ra.pid)),
                    bad(g::STOP, &format!("{}: {}", tr("End task"), ra.name), Act::RunawayEnd(ra.pid)),
                    None,
                ]);
            }
            v.extend([
                i(g::EDIT, tr("Customize Bar"), Act::Open(What::Customize)),
                i(g::SETTINGS, tr("Settings"), Act::Open(What::Settings(Page::Everyday))),
                i(g::APPS, tr("What is on the bar"), Act::Open(What::Settings(Page::Bar))),
            ]);
            if !st.cfg.profiles.is_empty() {
                v.push(None);
                for p in &st.cfg.profiles {
                    let on = st.cfg.active_profile.as_deref().is_some_and(|a| a.eq_ignore_ascii_case(&p.name));
                    v.push(i(if on { g::CHECK } else { g::BRUSH }, &format!("{}: {}", tr("Profiles"), p.name), Act::ApplyProfile(p.name.clone())));
                }
            }
            v.extend([None, i(g::SPEED, tr("Task Manager"), Act::Url("taskmgr.exe".into())), i(g::RESTART, tr("Restart Explorer"), Act::RestartExplorer), None, i(g::CLOSE, tr("Quit"), Act::Quit)]);
            v
        }
        Menu::Memory => vec![
            i(g::BOLT, tr("Trim RAM"), Act::TrimRam),
            i(g::SETTINGS, tr("Auto-trim settings"), Act::Open(What::Settings(Page::Alerts))),
            None,
            i(g::SPEED, tr("Task Manager"), Act::Url("taskmgr.exe".into())),
            i(g::EDIT, tr("Customize Bar"), Act::Open(What::Customize)),
            None,
            i(g::CLOSE, tr("Quit"), Act::Quit),
        ],
        Menu::Power => vec![
            i(g::LOCK, tr("Lock"), Act::Session(Session::Lock)),
            i(g::MOON, tr("Sleep"), Act::Session(Session::Sleep)),
            i(g::SIGN_OUT, tr("Sign out"), Act::Session(Session::SignOut)),
            None,
            i(g::RESTART, tr("Restart"), Act::Session(Session::Restart)),
            i(g::POWER, tr("Shut down"), Act::Session(Session::ShutDown)),
        ],
        Menu::Tray(pid, key) => {
            let (glyph, label) = if st.cfg.bar.tray_pins.contains(key) { (g::UNPIN, tr("Unpin from the bar")) } else { (g::PIN, tr("Pin to the bar")) };
            let mut rows = vec![i(glyph, label, super::quick::toggle_pin(key.clone()))];
            if let Some(pid) = pid {
                rows.push(bad(g::STOP, tr("End task"), Act::EndProcess(*pid)));
            }
            rows
        }
        Menu::Stash(id) => {
            let Some(x) = st.stash.items.iter().find(|i| i.id == *id) else {
                return vec![i(g::CLOSE, tr("Close"), Act::Close)];
            };
            let mut v = vec![i(g::PASTE, tr("Paste"), Act::Paste(*id)), i(g::COPY, tr("Copy"), Act::StashCopy(*id))];
            if x.sensitive {
                v.push(i(g::HIDE, if x.revealed { tr("Hide") } else { tr("Reveal") }, Act::StashReveal(*id)));
            } else {
                v.push(i(if x.pinned { g::UNPIN } else { g::PIN }, if x.pinned { tr("Unpin") } else { tr("Keep") }, Act::StashPin(*id)));
            }
            v.push(None);
            match &x.kind {
                StashKind::Files(f) => {
                    if let Some(f) = f.first() {
                        v.push(i(g::WINDOW, tr("Open"), Act::Url(f.clone())));
                        v.push(i(g::FOLDER, tr("Show in folder"), Act::Reveal(f.clone())));
                        let target = search::file_action_target(f, std::path::Path::new(f).is_dir());
                        v.push(i(g::BOLT, tr("Actions"), Act::ActionPaletteOpen(target)));
                    }
                }
                StashKind::Text(txt) | StashKind::Code { code: txt, .. } => {
                    if let Some(l) = x.link() {
                        v.push(i(g::GLOBE, tr("Open link"), Act::Url(l.into())));
                    }
                    if !x.sensitive || x.revealed {
                        v.push(i(g::BOLT, tr("Actions"), Act::ActionPaletteOpen(ActionTarget::ClipText(*id))));
                        let trimmed = txt.trim();
                        let mut transforms = vec![(Transform::PlainText, tr("Plain text")), (Transform::TrimFlatten, tr("Trim & flatten")), (Transform::CaseCycle, tr("Cycle case"))];
                        if trimmed.starts_with('{') || trimmed.starts_with('[') {
                            transforms.push((Transform::PrettyJson, tr("Pretty JSON")));
                            transforms.push((Transform::MinifyJson, tr("Minify JSON")));
                        }
                        if x.link().is_some() || trimmed.contains("http://") || trimmed.contains("https://") {
                            transforms.push((Transform::CleanUrlTracking, tr("Clean URL tracking")));
                            transforms.push((Transform::ExtractUrls, tr("Extract URLs")));
                        }
                        if trimmed.split('.').count() == 3 && !trimmed.contains(char::is_whitespace) && trimmed.len() >= 20 {
                            transforms.push((Transform::DecodeJwt, tr("Decode JWT")));
                        }
                        if trimmed.len() >= 8 && !trimmed.contains(char::is_whitespace) && trimmed.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=' | b'-' | b'_')) {
                            transforms.push((Transform::Base64Decode, tr("Base64 decode")));
                        }
                        for (t, lbl) in transforms {
                            v.push(i(g::EDIT, lbl, Act::PasteTransform(*id, t)));
                        }
                    }
                }
                StashKind::Image(p) => {
                    v.extend([
                        i(g::TEXT, tr("OCR text"), Act::OcrClip(*id)),
                        i(g::WINDOW, tr("Open"), Act::Url(p.clone())),
                        i(g::EDIT, tr("Draw on it"), Act::Edit(p.clone())),
                        i(g::FOLDER, tr("Show in folder"), Act::Reveal(p.clone())),
                        i(g::BOLT, tr("Actions"), Act::ActionPaletteOpen(ActionTarget::ClipImage(*id, p.clone()))),
                    ]);
                }
            }
            if !x.sensitive {
                v.push(None);
                let mut folders = st.stash.folders();
                for preset in ["Work", "Code", "Links"] {
                    if !folders.iter().any(|f| f == preset) {
                        folders.push(preset.into());
                    }
                }
                for folder in folders.into_iter().take(4) {
                    let active = x.folder.as_deref() == Some(folder.as_str());
                    let next = if active { None } else { Some(folder.clone()) };
                    v.push(i(if active { g::CHECK } else { g::FOLDER }, &format!("{}: {folder}", tr("Pin folder")), Act::StashFolder(*id, next)));
                }
            }
            if v.last().is_some_and(|l| l.is_some()) {
                v.push(None);
            }
            v.push(bad(g::DELETE, tr("Delete"), Act::StashDelete(*id)));
            v
        }
    }
}

pub fn size(st: &State, sh: &Shared, ctx: Ctx, m: &Menu) -> (f32, f32) {
    let v = items(st, ctx.monitor, m);
    let (rh, gh) = (row_h(st), gap_h(st));
    let w = v.iter().flatten().map(|i| sh.measure(&i.label, 13.0, if i.glyph == QUESTION { 600 } else { 400 }, None).0 - if i.glyph == QUESTION { 28.0 } else { 0.0 });
    let w = w.fold(120.0, f32::max).min(320.0);
    (w.ceil() + 68.0, (v.iter().map(|i| if i.is_some() { rh } else { gh }).sum::<f32>() + 14.0).min(ctx.h - 24.0))
}

pub fn draw(ui: &mut Ui, m: &Menu) {
    ui.read(match m {
        Menu::App(_) => topic::APPS | topic::ICONS | topic::VIEW | topic::DESKTOPS | topic::GUARD,
        Menu::StartApp(_) => topic::SEARCH | topic::APPS | topic::ICONS | topic::VIEW,
        Menu::Bar => topic::UPDATE | topic::VIEW | topic::CUSTOMIZE | topic::GUARD,
        Menu::Memory => topic::VIEW | topic::STATS | topic::CUSTOMIZE,
        Menu::Tray(_, _) => topic::TRAY | topic::VIEW,
        Menu::Stash(_) => topic::LISTS | topic::VIEW,
        _ => topic::VIEW | topic::APPS,
    });
    let c = ui.c;
    let (rh, gh) = (row_h(ui.st), gap_h(ui.st));
    let mut a = ui.p.area().inset(7.0, 7.0);
    for i in items(ui.st, ui.ctx.monitor, m) {
        let Some(i) = i else {
            let r = a.cut_top(gh);
            ui.p.fill(rect(r.x + 8.0, r.cy() - 0.5, r.w - 16.0, 1.0), 0.0, c.line);
            continue;
        };
        let r = a.cut_top(rh);
        if i.glyph == QUESTION {
            ui.text(&i.label, r.inset(11.0, 0.0), 13.0, 600, c.text);
            continue;
        }
        if i.glyph == HEADING {
            ui.text(&i.label, r.inset(11.0, 0.0), 11.5, 600, c.dim);
            continue;
        }
        ui.spot(r, &i.label, 11.0, i.act);
        let mut q = r.inset(11.0, 0.0);
        let col = if i.bad { c.bad } else { c.text };
        ui.p.icon(i.glyph, q.cut_left(16.0), 14.0, if i.bad { c.bad } else { c.dim });
        q.cut_left(12.0);
        ui.text(&i.label, q, 13.0, 400, col);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sheen_core::rules::{RunawayAlert, RunawayReason};
    use sheen_platform::util::SystemLook;

    #[test]
    fn what_was_open_last_comes_first() {
        let look = SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false, accent: None, text: 1.0, contrast: None };
        let mut st = State::new(Default::default(), look);
        let menu = Menu::App("Editor".into());
        let lines = items(&st, 1, &menu).len();
        st.recents = vec![r"E:\film\cut.drp".into(), r"E:\old\cut.drp".into(), r"E:\notes.txt".into()];
        let v = items(&st, 1, &menu);
        assert_eq!(v.len(), lines + 5, "a heading, three files and a gap");
        let label = |n: usize| v[n].as_ref().unwrap().label.clone();
        assert_eq!((label(1), label(2), label(3)), ("cut.drp · film".into(), "cut.drp · old".into(), "notes.txt".into()));
        assert!(matches!(&v[1].as_ref().unwrap().act, Act::OpenIn(a, p) if a == "Editor" && p == r"E:\film\cut.drp"));
        // Files opens folders itself.
        st.recents = vec![r"E:\film".into(), "E:\\".into()];
        let v = items(&st, 1, &Menu::App(crate::apps::files::ID.into()));
        assert!(matches!(&v[1].as_ref().unwrap().act, Act::Url(p) if p == r"E:\film"));
        assert_eq!(v[2].as_ref().unwrap().label, "E:");
    }
    #[test]
    fn menus_expose_ocr_action_palette_and_runaway_entries() {
        let look = SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false, accent: None, text: 1.0, contrast: None };
        let mut st = State::new(Default::default(), look);
        st.stash.push(StashKind::Image(r"C:\tmp\img.png".into()), 100, None);
        let img_id = st.stash.items[0].id;
        let stash_img = items(&st, 1, &Menu::Stash(img_id));
        assert!(stash_img.iter().flatten().any(|it| matches!(it.act, Act::OcrClip(id) if id == img_id)));
        assert!(stash_img.iter().flatten().any(|it| matches!(&it.act, Act::ActionPaletteOpen(ActionTarget::ClipImage(id, _)) if *id == img_id)));

        let file_menu = items(&st, 1, &Menu::File(r"C:\tmp\pack.zip".into()));
        assert!(file_menu.iter().flatten().any(|it| matches!(&it.act, Act::ActionPaletteOpen(ActionTarget::Archive(p)) if p.ends_with("pack.zip"))));

        st.runaway = Some(RunawayAlert { pid: 555, exe: "hog.exe".into(), name: "Hog".into(), ram_bytes: 8 * 1_073_741_824, cpu_pct: 95.0, sustained_secs: 45, reason: RunawayReason::Both });
        let bar_menu = items(&st, 1, &Menu::Bar);
        assert!(bar_menu.iter().flatten().any(|it| matches!(it.act, Act::RunawayInspect(555))));
        assert!(bar_menu.iter().flatten().any(|it| matches!(it.act, Act::RunawayEco(555))));
        assert!(bar_menu.iter().flatten().any(|it| matches!(it.act, Act::RunawayDismiss(555))));
        assert!(bar_menu.iter().flatten().any(|it| matches!(it.act, Act::RunawayEnd(555))));

        let mem_menu = items(&st, 1, &Menu::Memory);
        assert!(mem_menu.iter().flatten().any(|it| matches!(it.act, Act::TrimRam)));
        assert!(mem_menu.iter().flatten().any(|it| matches!(it.act, Act::Open(What::Settings(Page::Alerts)))));

        // Contextual text transforms in Menu::Stash expose JSON / URL / Base64 actions.
        st.stash.push(StashKind::Text(r#"{"a":1}"#.into()), 101, None);
        let json_id = st.stash.items[0].id;
        let stash_json = items(&st, 1, &Menu::Stash(json_id));
        assert!(stash_json.iter().flatten().any(|it| matches!(it.act, Act::PasteTransform(id, Transform::MinifyJson) if id == json_id)));
        assert!(stash_json.iter().flatten().any(|it| matches!(it.act, Act::PasteTransform(id, Transform::CaseCycle) if id == json_id)));

        // UI density visibly scales context menu row heights.
        let balanced = row_h(&st);
        st.cfg.look.density = sheen_core::config::Density::Compact;
        assert!(row_h(&st) < balanced);
        st.cfg.look.density = sheen_core::config::Density::Spacious;
        assert!(row_h(&st) > balanced);
    }
}
