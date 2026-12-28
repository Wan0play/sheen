//! Visual Shortcut Cheat Sheet (`E4`): groups active hotkeys and mouse gestures in plain language.
use super::topic;
use crate::state::*;
use crate::ui::*;
use sheen_core::i18n::tr;
use sheen_core::rect;

const W: f32 = 560.0;
const H: f32 = 480.0;
const PAD: f32 = 20.0;
const ROW_H: f32 = 34.0;
const SEC_H: f32 = 30.0;

pub fn size(ctx: Ctx) -> (f32, f32) {
    (W.min((ctx.w - 24.0).max(280.0)), H.min((ctx.h - 24.0).max(220.0)))
}

fn groups(st: &State) -> Vec<(&'static str, Vec<(String, &'static str)>)> {
    let hk = &st.cfg.hotkeys;
    vec![
        (
            tr("Start and search"),
            vec![(hk.start.clone(), tr("Start and search")), (hk.search.clone(), tr("Search")), (hk.switcher.clone(), tr("Switch windows")), (hk.shortcuts.clone(), tr("Shortcuts"))],
        ),
        (
            tr("Apps"),
            vec![
                (hk.quick.clone(), tr("Quick settings")),
                (hk.home.clone(), tr("Home panel")),
                (hk.clipboard.clone(), tr("Clipboard")),
                (hk.files.clone(), tr("Files")),
                (hk.tasks.clone(), tr("Task Manager")),
                ("Win + 1…9".into(), tr("Open or switch to an app on the bar")),
                ("Win + Shift + 1…9".into(), tr("New window of that app")),
            ],
        ),
        (
            tr("Snap"),
            vec![
                (hk.snap_left.clone(), tr("Left half")),
                (hk.snap_right.clone(), tr("Right half")),
                (hk.snap_up.clone(), tr("Top half")),
                (hk.snap_down.clone(), tr("Bottom half")),
                (hk.mic_mute.clone(), tr("Mute mic")),
            ],
        ),
        (
            tr("Window management"),
            vec![
                (hk.ocr.clone(), tr("Screen OCR")),
                (hk.eyedropper.clone(), tr("Eyedropper")),
                (hk.paste_plain.clone(), tr("Paste plain text")),
                (hk.pin_top.clone(), tr("Always on top")),
                (hk.pip.clone(), tr("Picture-in-Picture")),
                (hk.hud.clone(), tr("Performance HUD")),
                (hk.tile_toggle.clone(), tr("Toggle tiling mode")),
                (hk.tile_scroll_left.clone(), tr("Scroll strip left")),
                (hk.tile_scroll_right.clone(), tr("Scroll strip right")),
            ],
        ),
        (
            tr("Scroll & middle-click gestures on the bar"),
            vec![
                ("Status · Scroll".into(), tr("Volume")),
                ("Status · Shift + Scroll".into(), tr("Brightness")),
                ("Status · Middle-click".into(), tr("Do not disturb")),
                ("Media · Scroll".into(), tr("Volume")),
                ("Media · Shift + Scroll".into(), tr("Next")),
                ("Media · Middle-click".into(), tr("Play")),
            ],
        ),
    ]
}

fn body_height(st: &State) -> f32 {
    groups(st).iter().map(|(_, items)| SEC_H + items.len() as f32 * ROW_H + 8.0).sum::<f32>() + 8.0
}

pub fn draw(ui: &mut Ui) {
    ui.read(topic::VIEW | topic::CUSTOMIZE | topic::EDIT);
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(PAD, PAD);
    let mut head = a.cut_top(36.0);
    ui.icon_button(head.cut_right(32.0).center(30.0, 30.0), g::CLOSE, tr("Close"), Act::Close);
    head.cut_right(8.0);
    let cfg_label = tr("Settings");
    let bw = (ui.p.measure(cfg_label, 12.5, 600) + 34.0).max(96.0);
    ui.button(head.cut_right(bw), Some(g::SETTINGS), cfg_label, Kind::Normal, Act::Open(What::Settings(Page::Keys)));
    ui.p.icon(g::KEYBOARD, head.cut_left(22.0), 17.0, c.accent);
    head.cut_left(8.0);
    ui.text(tr("Shortcuts"), head, 17.0, 600, c.text);
    a.cut_top(10.0);
    ui.out.body = Some((a, body_height(st)));
}

pub fn body(ui: &mut Ui) {
    ui.read(topic::VIEW | topic::CUSTOMIZE | topic::EDIT);
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area();
    for (title, rows) in groups(st) {
        ui.text(title, a.cut_top(SEC_H).inset(4.0, 0.0), 12.5, 600, c.dim);
        for (combo, desc) in rows {
            let r = a.cut_top(ROW_H).inset(0.0, 2.0);
            if ui.p.sees(r) {
                ui.p.fill(r, 10.0, c.card);
                let mut q = r.inset(12.0, 0.0);
                let kw = (ui.p.measure(&combo, 12.0, 600) + 18.0).max(46.0);
                let cap = rect(q.right() - kw, q.cy() - 11.0, kw, 22.0);
                ui.p.fill(cap, 6.0, c.track);
                ui.center(&combo, cap, 12.0, 600, c.text);
                q.cut_right(kw + 10.0);
                ui.text(desc, q, 13.0, 400, c.text);
            }
        }
        a.cut_top(8.0);
    }
}
