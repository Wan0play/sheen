//! Alt+Tab: live pictures of every window, numbered, filtered by typing, plus virtual desktops & snap zones.
use super::topic;
use crate::state::*;
use crate::ui::*;
use sheen_core::config::TileMode;
use sheen_core::i18n::tr;
use sheen_core::layout::SnapZone;
use sheen_core::{rect, Rect};

const PAD: f32 = 16.0;
const HEAD: f32 = 32.0;
const SPATIAL_BAR: f32 = 34.0;
const DESK_BAR: f32 = 36.0;
const SNAP_BAR: f32 = 38.0;

fn extra_chrome_h(st: &State, ctx: Ctx, has_windows: bool) -> (f32, f32, f32, f32) {
    let spatial = if ctx.h >= 260.0 { SPATIAL_BAR } else { 0.0 };
    let filter = if st.draft(Field::Filter).is_empty() { 0.0 } else { 40.0 };
    let desk = if ctx.h >= 220.0 { DESK_BAR } else { 0.0 };
    let snap = if has_windows && ctx.h >= 260.0 { SNAP_BAR } else { 0.0 };
    (spatial, desk, filter, snap)
}

/// Columns and tile size for `n` windows on this screen.
#[cfg(test)]
fn grid(n: usize, ctx: Ctx) -> (usize, f32, f32) {
    grid_in(n, (ctx.w * 0.86 - 2.0 * PAD, ctx.h * 0.74 - 2.0 * PAD))
}

fn grid_in(n: usize, room: (f32, f32)) -> (usize, f32, f32) {
    let n = n.max(1);
    let tile = |cols: usize| (room.0 / cols as f32).min(330.0).min((room.1 / n.div_ceil(cols) as f32 - HEAD) * 1.6);
    // As big as possible while everything fits. Several ways to do that: rather wide than tall, and full rows.
    let most = (1..=n.min(9)).map(tile).fold(0.0, f32::max);
    let shape = |cols: usize| {
        let rows = n.div_ceil(cols);
        let wide = cols as f32 * most / (rows as f32 * (most / 1.6 + HEAD));
        (wide / 2.2).ln().abs() + 0.3 * (cols * rows - n) as f32
    };
    let cols = (1..=n.min(9)).filter(|c| tile(*c) > most - 0.5).min_by(|a, b| shape(*a).total_cmp(&shape(*b))).unwrap_or(1);
    (cols, most, most / 1.6 + HEAD)
}

/// Layout for `n` windows on screen: paginates when tiles would shrink below a usable thumbnail.
fn layout(n: usize, ctx: Ctx, chrome_h: f32) -> (usize, usize, f32, f32) {
    let n = n.max(1);
    let room_h = (ctx.h * 0.74 - 2.0 * PAD).max(HEAD + 24.0).min((ctx.h - 24.0 - 2.0 * PAD - chrome_h).max(HEAD + 24.0));
    let room = (ctx.w * 0.86 - 2.0 * PAD, room_h);
    let (cols, w, h) = grid_in(n, room);
    if h >= HEAD + 24.0 && w > 40.0 {
        return (cols, n, w, h);
    }
    let max_rows = ((room.1 / (HEAD + 24.0)).floor() as usize).max(1);
    let max_cols = ((room.0 / 80.0).floor() as usize).clamp(1, 9);
    let cap = (max_cols * max_rows).min(n);
    let (cols, w, _) = grid_in(cap, room);
    let rows = cap.div_ceil(cols).min(max_rows);
    let th = (room.1 / rows as f32).max(HEAD + 24.0);
    let tw = w.max(41.0).min(room.0 / cols as f32);
    (cols, cap, tw, th)
}

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    let n = st.switch.iter().filter(|h| st.wins.iter().any(|w| w.hwnd == **h)).count();
    let (spatial, desk, filter, snap) = extra_chrome_h(st, ctx, n > 0);
    let chrome_h = spatial + desk + filter + snap;
    if n == 0 {
        return (560.0f32.min((ctx.w - 24.0).max(240.0)), (130.0f32 + chrome_h).min((ctx.h - 24.0).max(110.0)));
    }
    let (cols, cap, w, h) = layout(n, ctx, chrome_h);
    let shown = n.min(cap);
    ((cols as f32 * w + 2.0 * PAD).max(560.0f32.min(ctx.w - 24.0)).min((ctx.w - 24.0).max(240.0)), (shown.div_ceil(cols) as f32 * h + 2.0 * PAD + chrome_h).min((ctx.h - 24.0).max(120.0)))
}

pub fn draw(ui: &mut Ui) {
    ui.read(topic::VIEW | topic::ICONS | topic::EDIT | topic::APPS | topic::DESKTOPS | topic::TILING | topic::PIP);
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(PAD, PAD);
    let visible = visible_wins(st);
    let (spatial_h, desk_h, filter_h, snap_h) = extra_chrome_h(st, ui.ctx, !visible.is_empty());
    let spatial_rect = if spatial_h > 0.0 { Some(a.cut_top(spatial_h)) } else { None };
    let desk_rect = if desk_h > 0.0 { Some(a.cut_top(desk_h)) } else { None };
    if filter_h > 0.0 {
        let mut f = a.cut_top(34.0);
        a.cut_top(6.0);
        ui.p.icon(g::SEARCH, f.cut_left(28.0), 14.0, c.dim);
        ui.edit(f, Field::Filter, "", 14.0);
    }
    let snap_rect = if snap_h > 0.0 { Some(a.cut_bottom(snap_h)) } else { None };

    if visible.is_empty() {
        ui.empty(a, g::WINDOW, tr("No windows"), if st.draft(Field::Filter).is_empty() { "" } else { tr("Nothing matches") });
    } else {
        let (cols, cap, w, h) = layout(visible.len(), ui.ctx, spatial_h + desk_h + filter_h + snap_h);
        let sel_pos = visible.iter().position(|(i, _, _)| *i == st.selected).unwrap_or(0);
        let page = sel_pos / cap.max(1);
        let start = page * cap;
        let end = (start + cap).min(visible.len());
        let rows = (end - start).div_ceil(cols).max(1) as f32;
        let total_h = rows * h;
        if total_h > a.h + 0.5 {
            ui.out.body = Some((a, total_h));
        } else {
            // Emit tile spots first so `out.spots[selected]` matches `go_switcher`.
            draw_tiles(ui, a, &visible[start..end], cols, w, h);
        }
    }

    let sel_hwnd = visible.iter().find(|(i, _, _)| *i == st.selected).or_else(|| visible.first()).map(|(_, h, _)| *h);
    if let Some(sp) = spatial_rect {
        draw_spatial_bar(ui, sp);
    }
    if let Some(dr) = desk_rect {
        draw_desktops(ui, dr, sel_hwnd);
    }
    if let (Some(sr), Some(hwnd)) = (snap_rect, sel_hwnd) {
        draw_snap_bar(ui, sr, hwnd);
    }
}

pub fn body(ui: &mut Ui) {
    ui.read(topic::VIEW | topic::ICONS | topic::EDIT | topic::APPS | topic::DESKTOPS | topic::TILING | topic::PIP);
    let st = ui.st;
    let visible = visible_wins(st);
    if visible.is_empty() {
        return;
    }
    let (spatial_h, desk_h, filter_h, snap_h) = extra_chrome_h(st, ui.ctx, true);
    let (cols, cap, w, h) = layout(visible.len(), ui.ctx, spatial_h + desk_h + filter_h + snap_h);
    let sel_pos = visible.iter().position(|(i, _, _)| *i == st.selected).unwrap_or(0);
    let page = sel_pos / cap.max(1);
    let start = page * cap;
    let end = (start + cap).min(visible.len());
    draw_tiles(ui, ui.p.area(), &visible[start..end], cols, w, h);
}

fn draw_spatial_bar(ui: &mut Ui, mut r: Rect) {
    let (st, c) = (ui.st, ui.c);
    r.cut_bottom(6.0);
    let mon = ui.ctx.monitor;
    let mode = st.tile_modes.get(&mon).copied().unwrap_or(st.cfg.tiling.mode);

    let items = [
        (tr("Floating").to_string(), mode == TileMode::Floating, Act::TileSetMode(mon, TileMode::Floating)),
        (tr("Master-Stack").to_string(), mode == TileMode::MasterStack, Act::TileSetMode(mon, TileMode::MasterStack)),
        (tr("Scroll Strip").to_string(), mode == TileMode::ScrollStrip, Act::TileSetMode(mon, TileMode::ScrollStrip)),
    ];
    let seg_labels: Vec<&str> = items.iter().map(|(l, _, _)| l.as_str()).collect();
    let seg_w = ui.segments_fit_width(&seg_labels, (r.w * 0.55).min(290.0));
    ui.segments(r.cut_left(seg_w), &items);

    if mode == TileMode::ScrollStrip && r.w >= 62.0 {
        r.cut_left(6.0);
        let lr = r.cut_left(26.0).center(26.0, r.h.min(26.0));
        ui.p.fill(lr, lr.concentric(12.0, 3.0), c.card);
        ui.icon_button(lr, g::LEFT, tr("Scroll strip left"), Act::TileScroll(mon, -1)).tip = Some(tr("Scroll strip left").into());
        r.cut_left(4.0);
        let rr = r.cut_left(26.0).center(26.0, r.h.min(26.0));
        ui.p.fill(rr, rr.concentric(12.0, 3.0), c.card);
        ui.icon_button(rr, g::RIGHT, tr("Scroll strip right"), Act::TileScroll(mon, 1)).tip = Some(tr("Scroll strip right").into());
    }

    let save_lbl = tr("Save session");
    let save_w = (ui.p.measure(save_lbl, 11.5, 600) + 32.0).clamp(96.0, 140.0);
    if r.w >= save_w + 8.0 {
        ui.button(r.cut_right(save_w), Some(g::ADD), save_lbl, Kind::Normal, Act::WorkspaceSave);
        r.cut_right(8.0);
    }
    r.cut_left(8.0);

    for ws in &st.cfg.workspaces {
        let lw = (ui.p.measure(&ws.name, 11.5, 600) + 20.0).clamp(48.0, 128.0);
        if r.w < lw {
            break;
        }
        let pill = r.cut_left(lw);
        let rad = pill.concentric(14.0, 4.0);
        ui.p.fill(pill, rad, c.card);
        ui.center(&ws.name, pill.inset(8.0, 0.0), 11.5, 500, c.text);
        ui.spot(pill, &ws.name, rad, Act::WorkspaceRestore(ws.name.clone()));
        r.cut_left(5.0);
    }
}

fn draw_desktops(ui: &mut Ui, mut r: Rect, sel_hwnd: Option<isize>) {
    let (st, c) = (ui.st, ui.c);
    r = r.inset(0.0, 2.0);
    r.cut_bottom(6.0);
    let add_w = (ui.p.measure(tr("New desktop"), 11.5, 600) + 32.0).max(106.0);
    ui.button(r.cut_right(add_w), Some(g::ADD), tr("New desktop"), Kind::Normal, Act::NewDesktop);
    if let Some(hwnd) = sel_hwnd {
        if let Some(other) = st.desktops.iter().find(|d| !d.active) {
            r.cut_right(6.0);
            let mv_lbl = format!("{} → {}", tr("Move to desktop"), other.index + 1);
            let mw = (ui.p.measure(&mv_lbl, 11.5, 600) + 18.0).min(170.0);
            ui.button(r.cut_right(mw), None, &mv_lbl, Kind::Normal, Act::MoveToDesktop(hwnd, other.id.clone()));
        }
    }
    r.cut_right(8.0);
    if st.desktops.is_empty() {
        ui.text(tr("Virtual desktops"), r, 12.0, 600, c.dim);
        return;
    }
    for d in &st.desktops {
        let close_extra = if st.desktops.len() > 1 && d.active { 22.0 } else { 0.0 };
        let lw = (ui.p.measure(&d.name, 12.0, 600) + 22.0 + close_extra).min(150.0);
        if r.w < lw {
            break;
        }
        let pill = r.cut_left(lw);
        ui.p.fill(pill, 10.0, if d.active { c.accent.alpha(0.24) } else { c.card });
        if d.active {
            ui.p.stroke(pill, 10.0, 1.0, c.accent);
        }
        let label_r = rect(pill.x + 10.0, pill.y, pill.w - 14.0 - close_extra, pill.h);
        ui.text(&d.name, label_r, 12.0, if d.active { 600 } else { 400 }, if d.active { c.text } else { c.dim });
        ui.spot(pill, &d.name, 10.0, Act::SwitchDesktop(d.index));
        if close_extra > 0.0 {
            let xr = rect(pill.right() - 22.0, pill.cy() - 10.0, 20.0, 20.0);
            ui.icon_button(xr, g::CLOSE, tr("Close"), Act::CloseDesktop);
        }
        r.cut_left(6.0);
    }
}

fn draw_snap_bar(ui: &mut Ui, mut r: Rect, hwnd: isize) {
    let c = ui.c;
    r.cut_top(8.0);
    let lbl = tr("Snap");
    let lw = ui.p.measure(lbl, 12.0, 600) + 12.0;
    ui.text(lbl, r.cut_left(lw), 12.0, 600, c.dim);
    let zones: &[SnapZone] = &[
        SnapZone::HalfLeft,
        SnapZone::HalfRight,
        SnapZone::TopHalf,
        SnapZone::BottomHalf,
        SnapZone::QuarterTL,
        SnapZone::QuarterTR,
        SnapZone::QuarterBL,
        SnapZone::QuarterBR,
        SnapZone::ThirdLeft,
        SnapZone::ThirdCenter,
        SnapZone::ThirdRight,
        SnapZone::CenterFocus,
    ];
    for &zone in zones {
        if r.w < 28.0 {
            break;
        }
        let cell = r.cut_left(28.0);
        r.cut_left(4.0);
        ui.p.fill(cell, 7.0, c.card);
        draw_snap_glyph(ui, cell.inset(5.0, 5.0), zone);
        let tip = tr(zone.label());
        ui.spot(cell, tip, 7.0, Act::Snap(hwnd, zone)).tip = Some(tip.into());
    }
}

fn draw_snap_glyph(ui: &Ui, b: Rect, zone: SnapZone) {
    let c = ui.c;
    ui.p.stroke(b, 2.0, 1.0, c.faint);
    let inner = b.inset(2.0, 2.0);
    let hw = inner.w / 2.0;
    let hh = inner.h / 2.0;
    let tw = inner.w / 3.0;
    let hi = match zone {
        SnapZone::HalfLeft => rect(inner.x, inner.y, hw - 0.5, inner.h),
        SnapZone::HalfRight => rect(inner.x + hw + 0.5, inner.y, hw - 0.5, inner.h),
        SnapZone::TopHalf => rect(inner.x, inner.y, inner.w, hh - 0.5),
        SnapZone::BottomHalf => rect(inner.x, inner.y + hh + 0.5, inner.w, hh - 0.5),
        SnapZone::QuarterTL => rect(inner.x, inner.y, hw - 0.5, hh - 0.5),
        SnapZone::QuarterTR => rect(inner.x + hw + 0.5, inner.y, hw - 0.5, hh - 0.5),
        SnapZone::QuarterBL => rect(inner.x, inner.y + hh + 0.5, hw - 0.5, hh - 0.5),
        SnapZone::QuarterBR => rect(inner.x + hw + 0.5, inner.y + hh + 0.5, hw - 0.5, hh - 0.5),
        SnapZone::ThirdLeft => rect(inner.x, inner.y, tw - 0.5, inner.h),
        SnapZone::ThirdCenter => rect(inner.x + tw + 0.5, inner.y, tw - 1.0, inner.h),
        SnapZone::ThirdRight => rect(inner.x + 2.0 * tw + 0.5, inner.y, tw - 0.5, inner.h),
        SnapZone::TwoThirdsLeft => rect(inner.x, inner.y, 2.0 * tw, inner.h),
        SnapZone::TwoThirdsRight => rect(inner.x + tw, inner.y, 2.0 * tw, inner.h),
        SnapZone::CenterFocus => inner.inset(inner.w * 0.16, inner.h * 0.12),
    };
    ui.p.fill(hi, 1.0, c.accent);
}

fn visible_wins(st: &State) -> Vec<(usize, isize, &sheen_platform::wins::Win)> {
    st.switch.iter().enumerate().filter_map(|(i, hwnd)| st.wins.iter().find(|x| x.hwnd == *hwnd).map(|w| (i, *hwnd, w))).collect()
}

fn draw_tiles(ui: &mut Ui, a: Rect, slice: &[(usize, isize, &sheen_platform::wins::Win)], cols: usize, w: f32, h: f32) {
    let (st, c) = (ui.st, ui.c);
    let w = w.min(a.w / cols as f32);
    let left = a.cx() - cols as f32 * w / 2.0;
    let mut overlays: Vec<(isize, Rect, Rect, bool, bool)> = Vec::new();
    for (slot, &(orig_i, hwnd, win)) in slice.iter().enumerate() {
        let id = st.owner.get(&hwnd).cloned().unwrap_or_default();
        let r = rect(left + (slot % cols) as f32 * w, a.y + (slot / cols) as f32 * h, w, h).inset(4.0, 4.0);
        let on = orig_i == st.selected;
        if on {
            ui.out.ring = Some((r, 16.0));
        }
        let s = ui.spot(r, &win.title, 16.0, Act::Window(hwnd));
        s.role = Role::Radio(on);
        s.glow = None;
        let mut t = rect(r.x + 10.0, r.y + 5.0, r.w - 14.0, 22.0);
        ui.picture(&IconRef::App(id.clone()), t.cut_left(18.0).center(17.0, 17.0));
        t.cut_left(7.0);
        if orig_i < 9 {
            ui.center(&(orig_i + 1).to_string(), t.cut_right(16.0), 11.0, 600, c.faint);
        }
        if t.w >= 72.0 {
            let pinned = st.pinned_top.contains(&hwnd);
            let pip_on = st.pip_win.is_some_and(|(h, _)| h == hwnd);
            let pip_r = t.cut_right(20.0).center(18.0, 18.0);
            t.cut_right(2.0);
            let pin_r = t.cut_right(20.0).center(18.0, 18.0);
            t.cut_right(4.0);
            if pip_on {
                ui.p.fill(pip_r, pip_r.h * 0.5, c.accent.alpha(0.24));
            }
            ui.p.icon(g::WINDOW, pip_r, 11.0, if pip_on { c.accent } else { c.faint });
            if pinned {
                ui.p.fill(pin_r, pin_r.h * 0.5, c.accent.alpha(0.24));
            }
            ui.p.icon(g::PIN, pin_r, 11.0, if pinned { c.accent } else { c.faint });
            overlays.push((hwnd, pin_r, pip_r, pinned, pip_on));
        }
        ui.text(&win.title, t, 12.0, if on { 600 } else { 400 }, if on { c.text } else { c.dim });
        let shot = rect(r.x + 7.0, r.y + 30.0, r.w - 14.0, r.h - 37.0);
        if shot.w > 0.0 && shot.h > 0.0 {
            ui.p.fill(shot, concentric(16.0, 7.0), c.card);
            if win.minimized {
                // Its last picture goes on top of that, if Windows has one.
                ui.picture(&IconRef::App(id), shot.center(48.0, 48.0));
            }
            ui.out.thumbs.push((hwnd, shot));
        }
    }
    // Emit card pin/PiP action spots after tile spots so `out.spots[selected]` stays aligned
    // with `go_switcher` while clicking Pin/PiP hits on top of the tile card.
    for (hwnd, pin_r, pip_r, pinned, pip_on) in overlays {
        let ps = ui.spot(pin_r, tr("Always on top"), pin_r.h * 0.5, Act::PinTopToggle(hwnd));
        ps.role = Role::Toggle(pinned);
        ps.tip = Some(tr("Always on top").into());
        let vs = ui.spot(pip_r, tr("Picture-in-Picture"), pip_r.h * 0.5, Act::PipToggle(hwnd));
        vs.role = Role::Toggle(pip_on);
        vs.tip = Some(tr("Picture-in-Picture").into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn any_number_of_windows_fits_the_screen() {
        for (w, h) in [(1920.0, 1080.0), (1366.0, 768.0), (1080.0, 1920.0), (2560.0, 1440.0)] {
            let ctx = Ctx { apps: 0, monitor: 0, w, h };
            for n in 1..60 {
                let (cols, tw, th) = grid(n, ctx);
                assert!(cols as f32 * tw + 2.0 * PAD <= w && n.div_ceil(cols) as f32 * th + 2.0 * PAD <= h * 0.8, "{n} on {w}x{h}");
                assert!(tw > 40.0, "{n} on {w}x{h}: {tw}");
            }
        }
    }

    #[test]
    fn wide_rather_than_tall() {
        let ctx = Ctx { apps: 10, monitor: 1, w: 1920.0, h: 1080.0 };
        let cols = |n| grid(n, ctx).0;
        assert_eq!((cols(1), cols(2), cols(3), cols(4)), (1, 2, 3, 2));
        assert_eq!((cols(5), cols(6), cols(7), cols(8), cols(9)), (3, 3, 4, 4, 3));
    }

    #[test]
    fn spatial_bar_and_card_pin_pip_actions_preserve_tile_spot_order() {
        std::thread::spawn(|| {
            use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT};
            let opts = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
            let _dq = unsafe { CreateDispatcherQueueController(opts) }.expect("dispatcher queue");
            let gfx = sheen_compose::Gfx::new().expect("gfx");
            let look = sheen_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false, accent: None, text: 1.0, contrast: None };
            let mut st = State::new(Default::default(), look);
            let ctx = Ctx { apps: 4, monitor: 7, w: 1280.0, h: 800.0 };
            st.wins.push(sheen_platform::wins::Win { hwnd: 101, title: "Editor".into(), aumid: String::new(), exe: "code.exe".into(), pid: 1, minimized: false, monitor: 7 });
            st.wins.push(sheen_platform::wins::Win { hwnd: 102, title: "Browser".into(), aumid: String::new(), exe: "msedge.exe".into(), pid: 2, minimized: false, monitor: 7 });
            st.switch = vec![101, 102];
            st.tile_modes.insert(7, TileMode::ScrollStrip);
            st.pinned_top.insert(101);
            st.pip_win = Some((102, None));
            st.cfg.workspaces.push(sheen_core::config::WorkspaceSessionCfg { name: "Dev".into(), ..Default::default() });

            let sz = size(&st, ctx);
            let mut out = Out::default();
            gfx.offscreen(sz.0.ceil() as u32, sz.1.ceil() as u32, 1.0, |p| {
                let mut ui = Ui::new(p, &st, ctx);
                draw(&mut ui);
                out = ui.out;
            })
            .expect("offscreen");

            assert!(matches!(out.spots.first().map(|s| &s.act), Some(Act::Window(101))));
            assert!(matches!(out.spots.get(1).map(|s| &s.act), Some(Act::Window(102))));
            assert!(out.spots.iter().any(|s| matches!(s.act, Act::TileSetMode(7, TileMode::Floating))));
            assert!(out.spots.iter().any(|s| matches!(s.act, Act::TileSetMode(7, TileMode::MasterStack))));
            assert!(out.spots.iter().any(|s| matches!(s.act, Act::TileSetMode(7, TileMode::ScrollStrip))));
            assert!(out.spots.iter().any(|s| matches!(s.act, Act::TileScroll(7, -1))));
            assert!(out.spots.iter().any(|s| matches!(s.act, Act::TileScroll(7, 1))));
            assert!(out.spots.iter().any(|s| matches!(s.act, Act::WorkspaceSave)));
            assert!(out.spots.iter().any(|s| matches!(&s.act, Act::WorkspaceRestore(n) if n == "Dev")));
            assert!(out.spots.iter().any(|s| matches!(s.act, Act::PinTopToggle(101)) && s.role == Role::Toggle(true)));
            assert!(out.spots.iter().any(|s| matches!(s.act, Act::PipToggle(102)) && s.role == Role::Toggle(true)));
        })
        .join()
        .expect("switcher test panicked");
    }
}
