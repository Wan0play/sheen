//! Interactive "Customize Bar" drawer (`E1`): browse inactive islands, add/remove/reorder, reset layout.
use super::settings::island_name;
use super::topic;
use crate::state::*;
use crate::ui::*;
use sheen_core::config::Island;
use sheen_core::i18n::tr;
use sheen_core::rect;

const W: f32 = 390.0;
const PAD: f32 = 18.0;
const ROW_H: f32 = 54.0;
const ACTIVE_H: f32 = 42.0;

pub fn size(_st: &State, ctx: Ctx) -> (f32, f32) {
    (W.min((ctx.w - 24.0).max(260.0)), 440.0f32.min((ctx.h - 24.0).max(200.0)))
}

fn island_desc(i: Island) -> &'static str {
    match i {
        Island::Memory => tr("Memory"),
        Island::Cpu => tr("Processor"),
        Island::Gpu => tr("Graphics processor"),
        Island::Disk => tr("Disks"),
        Island::Network => tr("Network"),
        Island::Ai => tr("AI limits"),
        Island::Github => "GitHub",
        Island::ScreenTime => tr("Screen time"),
        Island::Wallpaper => tr("Wallpaper"),
        Island::Tray => tr("Tray icons"),
        Island::Status => tr("Clock and status"),
        Island::Pill => tr("Pill"),
        Island::Apps => tr("Apps"),
    }
}

fn body_height(st: &State) -> f32 {
    let inactive = Island::ALL.iter().filter(|i| !i.fixed() && !st.cfg.bar.order.contains(i)).count();
    let active = st.cfg.bar.order.len();
    28.0 + (inactive.max(1) as f32) * ROW_H + 14.0 + 28.0 + (active as f32) * ACTIVE_H + 8.0
}

pub fn draw(ui: &mut Ui) {
    ui.read(topic::CUSTOMIZE | topic::VIEW | topic::ICONS);
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(PAD, PAD);
    let mut head = a.cut_top(36.0);
    ui.icon_button(head.cut_right(32.0).center(30.0, 30.0), g::CLOSE, tr("Close"), Act::Close);
    head.cut_right(6.0);
    let done_label = if st.customize { tr("Done") } else { tr("Customize Bar") };
    let done_w = (ui.p.measure(done_label, 12.5, 600) + 24.0).max(66.0);
    ui.button(head.cut_right(done_w), None, done_label, if st.customize { Kind::Primary } else { Kind::Normal }, Act::CustomizeToggle);
    head.cut_right(8.0);
    ui.text(tr("Customize Bar"), head, 16.0, 600, c.text);
    a.cut_top(4.0);
    ui.text(tr("Drag islands along the bar to arrange them."), a.cut_top(20.0), 12.0, 400, c.dim);
    a.cut_top(8.0);
    let mut foot = a.cut_bottom(34.0);
    a.cut_bottom(8.0);
    ui.button(foot.cut_left(140.0), Some(g::RESTART), tr("Reset layout"), Kind::Normal, Act::BarResetLayout);
    ui.out.body = Some((a, body_height(st)));
}

pub fn body(ui: &mut Ui) {
    ui.read(topic::CUSTOMIZE | topic::VIEW | topic::ICONS);
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area();
    let inactive: Vec<Island> = Island::ALL.iter().copied().filter(|i| !i.fixed() && !st.cfg.bar.order.contains(i)).collect();
    ui.text(tr("Add island"), a.cut_top(28.0).inset(4.0, 0.0), 12.5, 600, c.dim);
    if inactive.is_empty() {
        ui.text(tr("All"), a.cut_top(ROW_H).inset(8.0, 0.0), 12.5, 400, c.faint);
    } else {
        for i in inactive {
            let r = a.cut_top(ROW_H).inset(0.0, 3.0);
            ui.card(r);
            let mut q = r.inset(12.0, 0.0);
            let add_label = format!("+ {}", tr("Add"));
            let bw = (ui.p.measure(&add_label, 12.5, 600) + 24.0).max(68.0);
            ui.button(q.cut_right(bw).center(bw, 30.0), None, &add_label, Kind::Primary, Act::BarAddIsland(i));
            q.cut_right(8.0);
            ui.text(island_name(i), rect(q.x, q.y + 6.0, q.w, 19.0), 13.0, 600, c.text);
            ui.text(island_desc(i), rect(q.x, q.y + 25.0, q.w, 16.0), 11.5, 400, c.dim);
        }
    }
    a.cut_top(14.0);
    ui.text(tr("Islands"), a.cut_top(28.0).inset(4.0, 0.0), 12.5, 600, c.dim);
    let len = st.cfg.bar.order.len();
    for (idx, &i) in st.cfg.bar.order.iter().enumerate() {
        let r = a.cut_top(ACTIVE_H).inset(0.0, 2.0);
        ui.card(r);
        let mut q = r.inset(12.0, 0.0);
        if !i.fixed() {
            ui.icon_button(q.cut_right(28.0).center(26.0, 26.0), g::CLOSE, tr("Remove"), Act::BarRemoveIsland(i));
        } else {
            q.cut_right(28.0);
        }
        if idx + 1 < len {
            ui.icon_button(q.cut_right(26.0).center(24.0, 24.0), g::RIGHT, tr("Later"), Act::BarReorderIsland(idx, idx + 1));
        } else {
            q.cut_right(26.0);
        }
        if idx > 0 {
            ui.icon_button(q.cut_right(26.0).center(24.0, 24.0), g::LEFT, tr("Earlier"), Act::BarReorderIsland(idx, idx - 1));
        } else {
            q.cut_right(26.0);
        }
        ui.text(island_name(i), q, 13.0, 500, c.text);
    }
}
