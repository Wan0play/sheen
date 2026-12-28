//! Pill "Drop Shelf" (`E7`): temporary drag-and-drop holding tray for files, images, and text.
use super::topic;
use crate::state::*;
use crate::ui::*;
use sheen_core::i18n::tr;
use sheen_core::rect;

const W: f32 = 360.0;
const PAD: f32 = 18.0;
const ROW_H: f32 = 54.0;

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    let rows = st.shelf.len().clamp(1, 6) as f32;
    let h = PAD * 2.0 + 38.0 + 10.0 + rows * ROW_H + 12.0;
    (W.min((ctx.w - 24.0).max(260.0)), h.max(200.0).min((ctx.h - 24.0).max(160.0)))
}

pub fn draw(ui: &mut Ui) {
    ui.read(topic::SHELF | topic::ICONS | topic::VIEW);
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(PAD, PAD);
    let mut head = a.cut_top(38.0);
    ui.icon_button(head.cut_right(32.0).center(30.0, 30.0), g::CLOSE, tr("Close"), Act::Close);
    if !st.shelf.is_empty() {
        head.cut_right(6.0);
        let cw = (ui.p.measure(tr("Clear shelf"), 12.0, 600) + 22.0).max(88.0);
        ui.button(head.cut_right(cw), None, tr("Clear shelf"), Kind::Normal, Act::ShelfClear);
    }
    ui.p.icon(g::STASH, head.cut_left(20.0), 16.0, c.accent);
    head.cut_left(8.0);
    let title = if st.shelf.is_empty() { tr("Drop shelf").to_string() } else { format!("{} ({})", tr("Drop shelf"), st.shelf.len()) };
    ui.text(&title, head, 15.5, 600, c.text);
    a.cut_top(10.0);
    if st.shelf.is_empty() {
        ui.empty(a, g::STASH, tr("Drop shelf"), tr("Drag it anywhere"));
        return;
    }
    ui.out.body = Some((a, st.shelf.len() as f32 * ROW_H));
}

pub fn body(ui: &mut Ui) {
    ui.read(topic::SHELF | topic::ICONS | topic::VIEW);
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area();
    for item in &st.shelf {
        let r = a.cut_top(ROW_H).inset(0.0, 2.0);
        ui.card(r);
        let s = ui.spot(r, &item.label, 12.0, Act::None);
        s.take = Some(item.id);
        s.tip = Some(tr("Drag it anywhere").into());

        let mut q = r.inset(10.0, 0.0);
        let icon_r = q.cut_left(34.0).center(30.0, 30.0);
        match &item.kind {
            ShelfKind::Files(f) => ui.picture(&IconRef::File(f.first().cloned().unwrap_or_default()), icon_r),
            ShelfKind::Image(path, _) => ui.picture(&IconRef::File(path.clone()), icon_r),
            ShelfKind::Text(_) => ui.p.icon(g::TEXT, icon_r, 17.0, c.accent),
        }
        q.cut_left(10.0);
        ui.icon_button(q.cut_right(30.0).center(26.0, 26.0), g::CLOSE, tr("Delete"), Act::ShelfRemove(item.id));
        q.cut_right(6.0);
        let kind_label = match &item.kind {
            ShelfKind::Files(f) if f.len() > 1 => format!("{} ({})", tr("Files"), f.len()),
            ShelfKind::Files(_) => tr("File").to_string(),
            ShelfKind::Image(..) => tr("Picture").to_string(),
            ShelfKind::Text(_) => tr("Texts").to_string(),
        };
        ui.text(&item.label, rect(q.x, q.y + 6.0, q.w, 19.0), 13.0, 600, c.text);
        ui.text(&kind_label, rect(q.x, q.y + 25.0, q.w, 16.0), 11.5, 400, c.dim);
    }
}
