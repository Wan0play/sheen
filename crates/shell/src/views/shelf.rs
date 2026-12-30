//! Pill "Drop Shelf" (`E7`): temporary drag-and-drop holding tray for files, images, and text.
use super::topic;
use crate::state::*;
use crate::ui::*;
use sheen_core::i18n::tr;
use sheen_core::rect;
use sheen_core::stash::is_picture;

const W: f32 = 432.0;
const PAD: f32 = 18.0;
const ROW_H: f32 = 54.0;
const PIPELINE_H: f32 = 34.0;

fn has_files_or_images(st: &State) -> bool {
    st.shelf.iter().any(|it| matches!(it.kind, ShelfKind::Files(_) | ShelfKind::Image(..)))
}

fn has_images(st: &State) -> bool {
    st.shelf.iter().any(|it| match &it.kind {
        ShelfKind::Image(..) => true,
        ShelfKind::Files(fs) => fs.iter().any(|p| is_picture(p)),
        ShelfKind::Text(_) => false,
    })
}

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    let rows = st.shelf.len().clamp(1, 6) as f32;
    let pipeline = if has_files_or_images(st) { 10.0 + PIPELINE_H } else { 0.0 };
    let h = PAD * 2.0 + 38.0 + 10.0 + rows * ROW_H + pipeline + 12.0;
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
    if has_files_or_images(st) {
        let strip = a.cut_bottom(PIPELINE_H);
        a.cut_bottom(10.0);
        draw_pipeline_strip(ui, strip, has_images(st));
    }
    ui.out.body = Some((a, st.shelf.len() as f32 * ROW_H));
}

fn draw_pipeline_strip(ui: &mut Ui, strip: sheen_core::Rect, images: bool) {
    let c = ui.c;
    ui.p.fill(strip, 11.0, c.well);
    let mut row = strip.inset(4.0, 4.0);
    let mut chips: Vec<(&str, Act)> = vec![(tr("Zip all"), Act::ShelfZip), (tr("Copy paths"), Act::ShelfCopyPaths)];
    if images {
        chips.extend([("PNG", Act::ShelfConvert("png")), ("JPG", Act::ShelfConvert("jpg")), (tr("Resize 50%"), Act::ShelfResize), (tr("Strip EXIF"), Act::ShelfStripExif)]);
    }
    let gap = 4.0;
    let total_gap = gap * chips.len().saturating_sub(1) as f32;
    let widths: Vec<f32> = chips.iter().map(|(lbl, _)| ui.p.measure(lbl, 11.0, 600) + 12.0).collect();
    let natural_sum: f32 = widths.iter().sum();
    let avail = (row.w - total_gap).max(1.0);
    let scale = if natural_sum > avail { avail / natural_sum } else { 1.0 };

    for ((lbl, act), w) in chips.into_iter().zip(widths) {
        let cw = (w * scale).max(24.0).min(row.w);
        let r = row.cut_left(cw);
        row.cut_left(gap);
        ui.p.fill(r, 8.0, c.track);
        ui.center(lbl, r.inset(3.0, 0.0), 11.0, 600, c.text);
        ui.spot(r, lbl, 8.0, act);
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use sheen_platform::util::SystemLook;

    #[test]
    fn shelf_renders_active_pipeline_strip_without_clipping() {
        std::thread::spawn(|| {
            use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT};
            let opts = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
            let _dq = unsafe { CreateDispatcherQueueController(opts) }.expect("dq");
            let gfx = sheen_compose::Gfx::new().expect("gfx");
            let look = SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false, accent: None, text: 1.0, contrast: None };
            let ctx = Ctx { apps: 0, monitor: 1, w: 1280.0, h: 900.0 };

            let mut st = State::new(Default::default(), look);
            st.shelf.push(ShelfItem { id: 1, label: "photo.png".into(), kind: ShelfKind::Image(r"C:\tmp\photo.png".into(), None), added: 100 });
            let sz = size(&st, ctx);
            gfx.offscreen(sz.0.ceil() as u32, sz.1.ceil() as u32, 1.0, |p| {
                let mut ui = Ui::new(p, &st, ctx);
                draw(&mut ui);
                for check in [
                    Box::new(|a: &Act| matches!(a, Act::ShelfZip)) as Box<dyn Fn(&Act) -> bool>,
                    Box::new(|a: &Act| matches!(a, Act::ShelfCopyPaths)),
                    Box::new(|a: &Act| matches!(a, Act::ShelfConvert("png"))),
                    Box::new(|a: &Act| matches!(a, Act::ShelfConvert("jpg"))),
                    Box::new(|a: &Act| matches!(a, Act::ShelfResize)),
                    Box::new(|a: &Act| matches!(a, Act::ShelfStripExif)),
                ] {
                    let sp = ui.out.spots.iter().find(|s| check(&s.act)).expect("missing shelf pipeline action");
                    assert!(sp.r.x >= 0.0 && sp.r.right() <= sz.0 && sp.r.bottom() <= sz.1, "pipeline button clipped: {:?} vs {sz:?}", sp.r);
                }
            })
            .expect("offscreen");
        })
        .join()
        .expect("shelf test panicked");
    }
}
