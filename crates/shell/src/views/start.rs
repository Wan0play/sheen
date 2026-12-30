//! Start and search are one panel: typing turns the first into the second.
use super::topic;
use crate::search;
use crate::state::*;
use crate::ui::*;
use sheen_core::actions::{filter_actions, ActionKind, ActionTarget, ContextAction};
use sheen_core::i18n::tr;
use sheen_core::{rect, Rect};

const PAD: f32 = 18.0;
const COLS: usize = 6;
const TILE: f32 = 92.0;
pub const ROWS: usize = 7;
const ROW: f32 = 50.0;
/// The card next to the results: its picture, names and button, and a line for everything else that can be done.
const CARD: f32 = 198.0;
const LINE: f32 = 34.0;
const PALETTE_ROW: f32 = 32.0;
const PALETTE_CHROME: f32 = 88.0;

/// What is pinned in Start: the user's choice, or else the taskbar's pins.
pub fn pinned(st: &State) -> Vec<String> {
    match &st.cfg.bar.start_pins {
        Some(p) => p.clone(),
        None => st.pins().to_vec(),
    }
}
/// The apps listed below the pins.
fn listed(st: &State) -> &[sheen_platform::apps::App] {
    if st.cfg.search.all_apps {
        &st.apps
    } else {
        &[]
    }
}
fn searching(st: &State) -> bool {
    !st.draft(Field::Search).trim().is_empty()
}

fn palette_height(st: &State) -> f32 {
    let Some((_, actions, _)) = &st.action_palette else {
        return 0.0;
    };
    let n = filter_actions(actions, st.draft(Field::ActionFilter)).len().clamp(1, 11);
    PALETTE_CHROME + n as f32 * PALETTE_ROW + 16.0
}

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    if searching(st) {
        let list = (st.results.len().min(ROWS) as f32 * ROW).max(CARD + 3.0 * LINE).max(palette_height(st));
        // Enough for any of them, so that it stays as it is while going through the list.
        let list = st.results.iter().take(ROWS).map(|h| CARD + h.more.len() as f32 * LINE).fold(list, f32::max);
        return (800.0f32.min(ctx.w - 24.0), (PAD + 48.0 + 12.0 + list + 12.0 + 20.0 + PAD).min(ctx.h - 24.0));
    }
    if st.action_palette.is_some() {
        let ph = palette_height(st).max(260.0);
        return (640.0f32.min((ctx.w - 24.0).max(260.0)), (PAD + 48.0 + 12.0 + ph + 12.0 + 20.0 + PAD).min((ctx.h - 24.0).max(160.0)));
    }
    let pins = pinned(st).len().div_ceil(COLS).clamp(1, 3) as f32;
    let recent = if st.cfg.search.recent { st.recent.len().min(6).div_ceil(2) as f32 } else { 0.0 };
    // Pins, recent files and the beginning of all apps, so that it is clear there is more below.
    let apps = if listed(st).is_empty() { 0.0 } else { 34.0 + 2.4 * TILE };
    let list = 30.0 + pins * TILE + if recent > 0.0 { 34.0 + recent * 48.0 } else { 0.0 } + apps;
    (640.0f32.min((ctx.w - 24.0).max(260.0)), (PAD + 48.0 + 12.0 + list + 10.0 + 40.0 + PAD).min((ctx.h - 24.0).max(160.0)))
}

fn track_start(ui: &mut Ui) {
    ui.read(topic::SEARCH | topic::APPS | topic::ICONS | topic::EDIT | topic::VIEW | topic::CUSTOMIZE | topic::REMINDERS | topic::CLOCK | topic::SNIPPETS | topic::EXT);
}

fn active_start_tip(st: &State) -> Option<(&str, &str)> {
    st.active_tip.as_ref().filter(|(id, _)| id == "search_plugins").map(|(id, t)| (id.as_str(), t.as_str()))
}

pub fn draw(ui: &mut Ui) {
    track_start(ui);
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(PAD, PAD);
    let mut top = a.cut_top(48.0);
    let q_btn = top.cut_right(42.0);
    top.cut_right(8.0);
    ui.field(top, Field::Search, tr("Search apps, files and the web"), Some(g::SEARCH), 15.0);
    let q_r = q_btn.center(38.0, 38.0);
    ui.p.fill(q_r, 12.0, c.card);
    ui.center("?", q_r, 15.0, 600, c.dim);
    ui.spot(q_r, tr("Shortcuts"), 12.0, Act::Open(What::Shortcuts)).tip = Some(tr("Shortcuts").into());
    a.cut_top(10.0);
    if let Some((tip_id, tip_text)) = active_start_tip(st) {
        let mut tip_r = a.cut_top(34.0);
        a.cut_top(8.0);
        ui.p.fill(tip_r, 10.0, c.accent.alpha(0.14));
        tip_r = tip_r.inset(10.0, 0.0);
        ui.p.icon(g::INFO, tip_r.cut_left(18.0), 14.0, c.accent);
        tip_r.cut_left(8.0);
        ui.icon_button(tip_r.cut_right(26.0).center(24.0, 24.0), g::CLOSE, tr("Dismiss"), Act::DismissTip(tip_id.to_string()));
        tip_r.cut_right(6.0);
        let no_tips = tr("Don't show tips");
        let ntw = (ui.p.measure(no_tips, 11.5, 600) + 18.0).max(90.0);
        ui.button(tip_r.cut_right(ntw).center(ntw, 24.0), None, no_tips, Kind::Normal, Act::DisableAllTips);
        tip_r.cut_right(8.0);
        ui.text(tip_text, tip_r, 12.0, 500, c.text);
    }
    if searching(st) {
        return results(ui, a);
    }
    if let Some((target, actions, selected)) = &st.action_palette {
        let foot = a.cut_bottom(20.0);
        draw_palette_footer(ui, foot);
        a.cut_bottom(10.0);
        draw_action_palette(ui, a, target, actions, *selected);
        return;
    }
    let mut foot = a.cut_bottom(40.0);
    a.cut_bottom(10.0);
    let list = 30.0
        + pinned(st).len().div_ceil(COLS).max(1) as f32 * TILE
        + if recent(st) > 0 { 34.0 + recent(st).div_ceil(2) as f32 * 48.0 } else { 0.0 }
        + if listed(st).is_empty() { 0.0 } else { 34.0 + listed(st).len().div_ceil(COLS) as f32 * TILE };
    ui.out.body = Some((a, list));

    let me = foot.cut_left(260.0);
    let pic = rect(me.x, me.cy() - 15.0, 30.0, 30.0);
    ui.p.fill(pic, 15.0, c.accent);
    let name = if st.cfg.general.name.is_empty() { st.user.split(' ').next().unwrap_or("") } else { &st.cfg.general.name };
    let initial: String = name.chars().next().unwrap_or('S').to_uppercase().collect();
    ui.center(&initial, pic, 13.5, 600, c.on_accent);
    ui.text(name, rect(pic.right() + 10.0, me.y, me.w - 40.0, me.h), 13.0, 600, c.text);
    ui.spot(me.inset(-4.0, 1.0), tr("Account settings"), 16.0, Act::Url("ms-settings:yourinfo".into()));
    for (gl, l, act) in [
        // Behind a menu, so that no single click turns the computer off.
        (g::POWER, tr("Power"), Act::Open(What::Menu(Menu::Power))),
        (g::LOCK, tr("Lock"), Act::Session(Session::Lock)),
        (g::SETTINGS, tr("Windows settings"), Act::Url("ms-settings:".into())),
    ] {
        let b = foot.cut_right(40.0);
        ui.icon_button(b.center(36.0, 36.0), gl, l, act).tip = Some(l.into());
    }
}
fn recent(st: &State) -> usize {
    if st.cfg.search.recent {
        st.recent.len().min(6)
    } else {
        0
    }
}

fn tile(ui: &mut Ui, r: Rect, id: &str) {
    let name = ui.st.app_name(id);
    let q = r.inset(4.0, 3.0);
    let s = ui.spot(q, &name, 16.0, Act::Launch(id.into()));
    s.alt = Act::Open(What::Menu(Menu::StartApp(id.into())));
    s.drag = Some(id.into());
    let key = ui.st.cfg.bar.icons.get(id).map_or(id, |s| s.as_str());
    ui.picture(&IconRef::App(key.into()), rect(q.cx() - 20.0, q.y + 12.0, 40.0, 40.0));
    ui.center(&name, rect(q.x + 5.0, q.bottom() - 28.0, q.w - 10.0, 20.0), 12.0, 400, ui.c.text);
}

pub fn body(ui: &mut Ui) {
    track_start(ui);
    let (st, c) = (ui.st, ui.c);
    if searching(st) {
        results_body(ui);
        return;
    }
    if st.action_palette.is_some() {
        return;
    }
    let mut a = ui.p.area();
    ui.text(tr("Pinned"), a.cut_top(30.0).inset(6.0, 0.0), 13.0, 600, c.dim);
    let pins = pinned(st);
    if pins.is_empty() {
        ui.text(tr("Right-click an app to pin it here"), a.cut_top(TILE).inset(6.0, 0.0), 13.0, 400, c.faint);
    }
    for row in pins.chunks(COLS) {
        for (id, r) in row.iter().zip(a.cut_top(TILE).columns(COLS, 0.0)) {
            tile(ui, r, id);
        }
    }
    if recent(st) > 0 {
        ui.text(tr("Recent"), a.cut_top(34.0).inset(6.0, 0.0), 13.0, 600, c.dim);
        for row in st.recent[..recent(st)].chunks(2) {
            for ((name, path), mut r) in row.iter().zip(a.cut_top(48.0).columns(2, 6.0)) {
                r = r.inset(2.0, 2.0);
                ui.spot(r, name, 12.0, Act::Url(path.clone())).alt = Act::Open(What::Menu(Menu::File(path.clone())));
                r.cut_left(8.0);
                ui.picture(&IconRef::File(path.clone()), r.cut_left(28.0).center(26.0, 26.0));
                r.cut_left(10.0);
                ui.text(name, r, 12.5, 400, c.text);
            }
        }
    }
    // The list takes a moment after the start.
    if !listed(st).is_empty() {
        ui.text(tr("All apps"), a.cut_top(34.0).inset(6.0, 0.0), 13.0, 600, c.dim);
    }
    for row in listed(st).chunks(COLS) {
        for (app, r) in row.iter().zip(a.cut_top(TILE).columns(COLS, 0.0)) {
            tile(ui, r, &app.id);
        }
    }
}

fn results(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let mut foot = a.cut_bottom(20.0);
    if st.action_palette.is_some() {
        draw_palette_footer(ui, foot);
    } else {
        if st.results.len() > ROWS {
            let more = format!("+{} · {}", st.results.len() - ROWS, tr("scroll"));
            let w = ui.p.measure(&more, 11.0, 600) + 8.0;
            ui.right(&more, foot.cut_right(w), 11.0, 600, c.accent);
        }
        for (key, what) in [("Enter", tr("Open")), ("Tab", tr("Actions")), ("Ctrl + Enter", tr("As administrator")), ("↑ ↓", tr("Choose")), ("Esc", tr("Close"))] {
            let kw = ui.p.measure(key, 11.0, 600) + 12.0;
            let ww = ui.p.measure(what, 11.5, 400) + 18.0;
            if foot.w < kw + ww {
                break;
            }
            let k = foot.cut_left(kw);
            ui.p.fill(k, 6.0, c.track);
            ui.center(key, k, 11.0, 600, c.dim);
            foot.cut_left(7.0);
            ui.text(what, foot.cut_left(ww), 11.5, 400, c.faint);
        }
    }
    a.cut_bottom(12.0);
    let side_frac = if st.action_palette.is_some() { 0.48 } else { 0.4 };
    let mut side = a.cut_right(a.w * side_frac);
    a.cut_right(14.0);
    if st.results.is_empty() && st.action_palette.is_none() {
        ui.empty(a, g::SEARCH, tr("Nothing found"), st.draft(Field::Search));
        return;
    }
    if !st.results.is_empty() {
        ui.out.body = Some((a, st.results.len() as f32 * ROW));
    }
    if let Some((target, actions, selected)) = &st.action_palette {
        draw_action_palette(ui, side, target, actions, *selected);
        return;
    }
    let Some(h) = st.results.get(st.selected) else { return };
    ui.card(side);
    side = side.inset(14.0, 16.0);
    let file = matches!(h.icon, IconRef::File(_));
    let swatch = match h.icon {
        IconRef::Swatch(col) => Some(col),
        _ => None,
    };
    let pic = side.cut_top(if file || swatch.is_some() { 76.0 } else { 62.0 });
    match &h.icon {
        IconRef::File(p) => ui.picture(&IconRef::File(format!("preview:{p}")), pic.center(110.0, 72.0)),
        IconRef::Swatch(col) => {
            let sw = pic.center(150.0, 68.0);
            ui.p.fill(sw, 14.0, *col);
            ui.p.stroke(sw, 14.0, 1.0, c.rim);
            let ink = if col.luminance() > 0.42 { sheen_core::color::Color::BLACK } else { sheen_core::color::Color::WHITE };
            ui.center(&h.title, sw, 14.5, 600, ink);
        }
        i => ui.picture(i, pic.center(58.0, 58.0)),
    }
    side.cut_top(10.0);
    ui.center(&h.title, side.cut_top(24.0), 16.0, 600, c.text);
    let sub_text = if h.sub.is_empty() { h.kind.to_string() } else { format!("{} · {}", h.kind, h.sub) };
    ui.center(&sub_text, side.cut_top(20.0), 12.0, 400, c.dim);
    side.cut_top(12.0);
    let primary_label = match &h.act {
        Act::AddReminder(..) => tr("Add"),
        Act::Copy(_) => tr("Copy"),
        _ => tr("Open"),
    };
    let mut btn_row = side.cut_top(36.0);
    if let Some(target) = search::action_target_of(h) {
        let act_lbl = format!("Tab · {}", tr("Actions"));
        let aw = (ui.p.measure(&act_lbl, 12.0, 600) + 20.0).clamp(86.0, 128.0);
        if btn_row.w > aw + 80.0 {
            let ab = btn_row.cut_right(aw);
            btn_row.cut_right(6.0);
            ui.button(ab, None, &act_lbl, Kind::Normal, Act::ActionPaletteOpen(target));
        }
    }
    ui.button(btn_row, None, primary_label, Kind::Primary, Act::Result(st.selected));
    for (gl, l, act) in &h.more {
        if side.h < LINE {
            break;
        }
        side.cut_top(2.0);
        let mut r = side.cut_top(32.0);
        let bad = *gl == g::DELETE;
        ui.spot(r, l, 10.0, act.clone());
        r.cut_left(10.0);
        ui.p.icon(*gl, r.cut_left(18.0), 14.0, if bad { c.bad } else { c.dim });
        r.cut_left(10.0);
        ui.text(l, r, 13.0, 400, if bad { c.bad } else { c.text });
    }
}

fn draw_palette_footer(ui: &mut Ui, mut foot: Rect) {
    let c = ui.c;
    for (key, what) in [("Enter", tr("Run")), ("↑ ↓", tr("Choose")), ("Esc", tr("Close"))] {
        let kw = ui.p.measure(key, 11.0, 600) + 12.0;
        let ww = ui.p.measure(what, 11.5, 400) + 18.0;
        if foot.w < kw + ww {
            break;
        }
        let k = foot.cut_left(kw);
        ui.p.fill(k, 6.0, c.track);
        ui.center(key, k, 11.0, 600, c.dim);
        foot.cut_left(7.0);
        ui.text(what, foot.cut_left(ww), 11.5, 400, c.faint);
    }
}

fn target_heading(st: &State, target: &ActionTarget) -> (char, String) {
    let base = |p: &str| p.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or(p).to_string();
    match target {
        ActionTarget::File(p) => (g::FILE, base(p)),
        ActionTarget::Folder(p) => (g::FOLDER, base(p)),
        ActionTarget::Archive(p) => (g::FOLDER, base(p)),
        ActionTarget::Image(p) | ActionTarget::ClipImage(_, p) => (g::PICTURE, base(p)),
        ActionTarget::App(id) => (g::APPS, st.app_name(id)),
        ActionTarget::ClipText(_) => (g::STASH, tr("Clipboard").to_string()),
        ActionTarget::Color(hex) => (g::PICKER, hex.clone()),
    }
}

fn action_glyph(kind: &ActionKind) -> char {
    match kind {
        ActionKind::Open | ActionKind::Launch => g::WINDOW,
        ActionKind::ShowInFiles | ActionKind::OpenLocation => g::FOLDER,
        ActionKind::CompressZip | ActionKind::ExtractAll => g::FOLDER,
        ActionKind::CopyPath | ActionKind::CopyText(_) => g::COPY,
        ActionKind::Checksums | ActionKind::LaunchAdmin => g::SHIELD,
        ActionKind::FindLockers => g::LOCK,
        ActionKind::PinToShelf => g::STASH,
        ActionKind::OpenTerminal => g::CODE,
        ActionKind::OcrImage => g::TEXT,
        ActionKind::ConvertImage(_) | ActionKind::StripExif => g::PICTURE,
        ActionKind::PinToBar => g::PIN,
        ActionKind::KillApp => g::STOP,
        ActionKind::PastePlain => g::PASTE,
        ActionKind::Transform(_) => g::EDIT,
    }
}

pub(crate) fn draw_action_palette(ui: &mut Ui, a: Rect, target: &ActionTarget, actions: &[ContextAction], selected: usize) {
    let (st, c) = (ui.st, ui.c);
    ui.card(a);
    ui.p.stroke(a, 16.0, 1.0, c.accent.alpha(0.45));
    let mut inner = a.inset(12.0, 10.0);

    // Header: target icon + name + Esc/Close button
    let mut head = inner.cut_top(28.0);
    ui.icon_button(head.cut_right(28.0).center(26.0, 26.0), g::CLOSE, tr("Close"), Act::ActionPaletteClose).tip = Some("Esc".into());
    head.cut_right(6.0);
    let badge = tr("Actions");
    let bw = ui.p.measure(badge, 10.5, 600) + 12.0;
    let br = head.cut_right(bw).center(bw, 20.0);
    ui.p.fill(br, 6.0, c.accent.alpha(0.18));
    ui.center(badge, br, 10.5, 600, c.accent);
    head.cut_right(6.0);
    let (glyph, title) = target_heading(st, target);
    ui.p.icon(glyph, head.cut_left(18.0), 14.0, c.accent);
    head.cut_left(6.0);
    ui.text(&title, head, 13.5, 600, c.text);

    inner.cut_top(8.0);
    ui.field(inner.cut_top(34.0), Field::ActionFilter, tr("Filter actions…"), Some(g::SEARCH), 13.0);
    inner.cut_top(8.0);

    let filtered = filter_actions(actions, st.draft(Field::ActionFilter));
    if filtered.is_empty() {
        ui.empty(inner, g::SEARCH, tr("Nothing found"), st.draft(Field::ActionFilter));
        return;
    }

    let sel = selected.min(filtered.len() - 1);
    let max_vis = (inner.h / PALETTE_ROW).floor().max(1.0) as usize;
    let start_idx = if filtered.len() > max_vis { sel.saturating_sub(max_vis / 2).min(filtered.len() - max_vis) } else { 0 };

    for (idx, act) in filtered.iter().enumerate().skip(start_idx).take(max_vis) {
        let r = inner.cut_top(PALETTE_ROW).inset(0.0, 1.5);
        let active = idx == sel;
        let bad = act.kind == ActionKind::KillApp;
        if active {
            ui.p.fill(r, 9.0, c.accent.alpha(0.20));
            ui.p.stroke(r, 9.0, 1.0, c.accent.alpha(0.55));
        }
        let lbl = tr(act.label);
        let s = ui.spot(r, lbl, 9.0, Act::ActionPaletteRun(act.kind.clone()));
        s.role = Role::Radio(active);

        let mut q = r.inset(8.0, 0.0);
        ui.p.icon(
            action_glyph(&act.kind),
            q.cut_left(18.0),
            13.5,
            if bad {
                c.bad
            } else if active {
                c.accent
            } else {
                c.dim
            },
        );
        q.cut_left(8.0);
        if !act.hint.is_empty() {
            let hw = (ui.p.measure(act.hint, 10.5, 600) + 12.0).min(q.w * 0.44);
            let hr = q.cut_right(hw).center(hw, 20.0);
            ui.p.fill(hr, 6.0, c.track);
            ui.center(act.hint, hr.inset(4.0, 0.0), 10.5, 600, c.dim);
            q.cut_right(6.0);
        }
        ui.text(lbl, q, 12.5, if active { 600 } else { 400 }, if bad { c.bad } else { c.text });
    }
}

fn results_body(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area();
    for (i, h) in st.results.iter().enumerate() {
        let r = a.cut_top(ROW);
        let q = r.inset(0.0, 1.5);
        if i == st.selected {
            ui.out.ring = Some((q, 13.0));
        }
        let s = ui.spot(q, &format!("{}. {}", h.title, h.kind), 13.0, Act::Result(i));
        s.role = Role::Radio(i == st.selected);
        s.alt = match (&h.act, &h.icon) {
            (Act::Launch(id), _) => Act::Open(What::Menu(Menu::StartApp(id.clone()))),
            (_, IconRef::File(p)) => Act::Open(What::Menu(Menu::File(p.clone()))),
            _ => Act::None,
        };
        let mut r = q.inset(10.0, 0.0);
        ui.picture(&h.icon, r.cut_left(30.0).center(28.0, 28.0));
        r.cut_left(12.0);
        let w = ui.p.measure(h.kind, 11.5, 400) + 4.0;
        ui.right(h.kind, r.cut_right(w), 11.5, 400, c.faint);
        r.cut_right(8.0);
        if h.sub.is_empty() {
            ui.text(&h.title, r, 13.5, 600, c.text);
        } else {
            ui.text(&h.title, rect(r.x, r.y + 5.0, r.w, 20.0), 13.5, 600, c.text);
            ui.text(&h.sub, rect(r.x, r.y + 24.0, r.w, 17.0), 11.5, 400, c.dim);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sheen_core::actions::actions_for;
    use sheen_core::edit::TextBox;
    use sheen_platform::util::SystemLook;

    #[test]
    fn start_renders_inline_action_palette_and_tab_actions_button() {
        std::thread::spawn(|| {
            use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT};
            let opts = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
            let _dq = unsafe { CreateDispatcherQueueController(opts) }.expect("dq");
            let gfx = sheen_compose::Gfx::new().expect("gfx");
            let look = SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false, accent: None, text: 1.0, contrast: None };
            let ctx = Ctx { apps: 0, monitor: 1, w: 1280.0, h: 900.0 };

            // 1. Search preview card offers ActionPaletteOpen for file hit.
            let mut st = State::new(Default::default(), look);
            st.drafts.insert(Field::Search, TextBox::new("photo"));
            st.results.push(search::file_hit(&sheen_platform::files::Hit { name: "photo.png".into(), path: r"C:\pic\photo.png".into(), folder: false }));
            let sz = size(&st, ctx);
            gfx.offscreen(sz.0.ceil() as u32, sz.1.ceil() as u32, 1.0, |p| {
                let mut ui = Ui::new(p, &st, ctx);
                draw(&mut ui);
                assert!(ui.out.spots.iter().any(|s| matches!(&s.act, Act::ActionPaletteOpen(ActionTarget::Image(path)) if path.ends_with("photo.png"))));
            })
            .expect("offscreen");

            // 2. Active Action Palette drawer emits filter field, close, and contextual run actions.
            let target = ActionTarget::Image(r"C:\pic\photo.png".into());
            let actions = actions_for(&target);
            st.action_palette = Some((target, actions, 1));
            st.drafts.insert(Field::ActionFilter, TextBox::new("ocr"));
            let psz = size(&st, ctx);
            gfx.offscreen(psz.0.ceil() as u32, psz.1.ceil() as u32, 1.0, |p| {
                let mut ui = Ui::new(p, &st, ctx);
                draw(&mut ui);
                assert!(ui.out.spots.iter().any(|s| matches!(s.act, Act::ActionPaletteClose)));
                assert!(ui.out.spots.iter().any(|s| matches!(s.act, Act::Field(Field::ActionFilter))));
                assert!(ui.out.spots.iter().any(|s| matches!(s.act, Act::ActionPaletteRun(ActionKind::OcrImage))));
            })
            .expect("offscreen");
        })
        .join()
        .expect("start test panicked");
    }
}
