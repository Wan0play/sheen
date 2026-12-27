//! Alt+Tab: live pictures of every window, numbered, filtered by typing.
use super::topic;
use crate::state::*;
use crate::ui::*;
use sheen_core::i18n::tr;
use sheen_core::{rect, Rect};

const PAD: f32 = 16.0;
const HEAD: f32 = 32.0;

/// Columns and tile size for `n` windows on this screen.
fn grid(n: usize, ctx: Ctx) -> (usize, f32, f32) {
    let n = n.max(1);
    let room = (ctx.w * 0.86 - 2.0 * PAD, ctx.h * 0.74 - 2.0 * PAD);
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
fn layout(n: usize, ctx: Ctx) -> (usize, usize, f32, f32) {
    let n = n.max(1);
    let room = (ctx.w * 0.86 - 2.0 * PAD, ctx.h * 0.74 - 2.0 * PAD);
    let (cols, w, h) = grid(n, ctx);
    if h >= HEAD + 24.0 && w > 40.0 {
        return (cols, n, w, h);
    }
    let max_rows = ((room.1 / (HEAD + 24.0)).floor() as usize).max(1);
    let max_cols = ((room.0 / 80.0).floor() as usize).clamp(1, 9);
    let cap = (max_cols * max_rows).min(n);
    let (cols, w, _) = grid(cap, ctx);
    let rows = cap.div_ceil(cols).min(max_rows);
    let th = (room.1 / rows as f32).max(HEAD + 24.0);
    let tw = w.max(41.0).min(room.0 / cols as f32);
    (cols, cap, tw, th)
}

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    let n = st.switch.iter().filter(|h| st.wins.iter().any(|w| w.hwnd == **h)).count();
    let filter = if st.draft(Field::Filter).is_empty() { 0.0 } else { 40.0 };
    if n == 0 {
        return (380.0f32.min((ctx.w - 24.0).max(240.0)), (130.0f32 + filter).min((ctx.h - 24.0).max(110.0)));
    }
    let (cols, cap, w, h) = layout(n, ctx);
    let shown = n.min(cap);
    ((cols as f32 * w + 2.0 * PAD).max(260.0).min((ctx.w - 24.0).max(240.0)), (shown.div_ceil(cols) as f32 * h + 2.0 * PAD + filter).min((ctx.h - 24.0).max(120.0)))
}

pub fn draw(ui: &mut Ui) {
    ui.read(topic::VIEW | topic::ICONS | topic::EDIT | topic::APPS);
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(PAD, PAD);
    if !st.draft(Field::Filter).is_empty() {
        let mut f = a.cut_top(34.0);
        a.cut_top(6.0);
        ui.p.icon(g::SEARCH, f.cut_left(28.0), 14.0, c.dim);
        ui.edit(f, Field::Filter, "", 14.0);
    }
    let visible = visible_wins(st);
    if visible.is_empty() {
        return ui.empty(a, g::WINDOW, tr("No windows"), if st.draft(Field::Filter).is_empty() { "" } else { tr("Nothing matches") });
    }
    let (cols, cap, w, h) = layout(visible.len(), ui.ctx);
    let sel_pos = visible.iter().position(|(i, _, _)| *i == st.selected).unwrap_or(0);
    let page = sel_pos / cap.max(1);
    let start = page * cap;
    let end = (start + cap).min(visible.len());
    let rows = (end - start).div_ceil(cols).max(1) as f32;
    let total_h = rows * h;
    if total_h > a.h + 0.5 {
        ui.out.body = Some((a, total_h));
        return;
    }
    draw_tiles(ui, a, &visible[start..end], cols, w, h);
}

pub fn body(ui: &mut Ui) {
    ui.read(topic::VIEW | topic::ICONS | topic::EDIT | topic::APPS);
    let st = ui.st;
    let visible = visible_wins(st);
    if visible.is_empty() {
        return;
    }
    let (cols, cap, w, h) = layout(visible.len(), ui.ctx);
    let sel_pos = visible.iter().position(|(i, _, _)| *i == st.selected).unwrap_or(0);
    let page = sel_pos / cap.max(1);
    let start = page * cap;
    let end = (start + cap).min(visible.len());
    draw_tiles(ui, ui.p.area(), &visible[start..end], cols, w, h);
}

fn visible_wins(st: &State) -> Vec<(usize, isize, &sheen_platform::wins::Win)> {
    st.switch.iter().enumerate().filter_map(|(i, hwnd)| st.wins.iter().find(|x| x.hwnd == *hwnd).map(|w| (i, *hwnd, w))).collect()
}

fn draw_tiles(ui: &mut Ui, a: Rect, slice: &[(usize, isize, &sheen_platform::wins::Win)], cols: usize, w: f32, h: f32) {
    let (st, c) = (ui.st, ui.c);
    let w = w.min(a.w / cols as f32);
    let left = a.cx() - cols as f32 * w / 2.0;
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
            ui.center(&(orig_i + 1).to_string(), t.cut_right(18.0), 11.0, 600, c.faint);
        }
        ui.text(&win.title, t, 12.0, if on { 600 } else { 400 }, if on { c.text } else { c.dim });
        let shot = rect(r.x + 7.0, r.y + 30.0, r.w - 14.0, r.h - 37.0);
        if shot.w > 0.0 && shot.h > 0.0 {
            ui.p.fill(shot, 11.0, c.card);
            if win.minimized {
                ui.picture(&IconRef::App(id), shot.center(48.0, 48.0));
            } else {
                ui.out.thumbs.push((hwnd, shot));
            }
        }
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
}
