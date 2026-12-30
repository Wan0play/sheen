//! The first run: three short questions and nothing else.
use super::topic;
use crate::state::*;
use crate::ui::*;
use sheen_core::config::{Config, Edge, General, Hide, Theme};
use sheen_core::i18n::tr;
use sheen_core::{rect, Rect};
use std::rc::Rc;

pub const SIZE: (f32, f32) = (520.0, 400.0);

pub fn size(ctx: Ctx) -> (f32, f32) {
    (SIZE.0.min(ctx.w - 24.0), SIZE.1.min(ctx.h - 24.0))
}

/// Whether the last question still waits for a yes. Only in the Store version: there nothing is replaced before it.
fn asks(g: &General) -> bool {
    sheen_core::in_store() && !g.replace_taskbar && !g.takes_keys()
}
/// Take the place of the taskbar, or leave it alone. In the Store version, where that is a question, the bar waits at the
/// top until then and makes way for windows, so that it covers neither the taskbar nor a title.
pub fn take_taskbar(c: &mut Config, on: bool) {
    c.general.replace_taskbar = on;
    if sheen_core::in_store() {
        (c.bar.edge, c.bar.hide) = if on { (Edge::Bottom, Hide::Never) } else { (Edge::Top, Hide::Covered) };
    }
}
/// What the button on the right does, and Enter with it.
pub fn onward(step: u8, g: &General) -> Act {
    match step {
        0 | 1 => Act::Open(What::Welcome(step + 1)),
        _ if asks(g) => Act::Set(Rc::new(|c| {
            take_taskbar(c, true);
            c.general.take_keys(true);
        })),
        _ => Act::Close,
    }
}

pub fn draw(ui: &mut Ui, step: u8) {
    ui.read(topic::VIEW);
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(34.0, 30.0);
    let mut foot = a.cut_bottom(40.0);
    for i in 0..3u8 {
        let on = i == step;
        ui.p.fill(rect(foot.x + i as f32 * 14.0 + if i > step { 14.0 } else { 0.0 }, foot.cy() - 3.5, if on { 21.0 } else { 7.0 }, 7.0), 3.5, if on { c.accent } else { c.track });
    }
    let next = foot.cut_right(140.0);
    match step {
        0 => {
            mark(ui, rect(a.x, a.y, 44.0, 44.0));
            a.cut_top(62.0);
            ui.text(&format!("{} {}", tr("This is"), sheen_core::APP), a.cut_top(36.0), 26.0, 600, c.text);
            a.cut_top(6.0);
            let h = ui.para(tr("A floating bar instead of the taskbar, and one pill in the middle that turns into whatever you need: music, search, notes, a timer."), a, 14.0, c.dim);
            a.cut_top(h + 14.0);
            for (gl, t) in [
                (g::KEYBOARD, tr("The Windows key opens Start and search")),
                (g::SHIELD, tr("No account, no tracking, everything stays on this PC")),
                (g::RESTART, tr("Quit at any time and your taskbar comes back")),
            ] {
                if a.h < 28.0 {
                    break;
                }
                let mut r = a.cut_top(30.0f32.min(a.h));
                ui.p.icon(gl, r.cut_left(20.0), 15.0, c.accent);
                r.cut_left(12.0);
                ui.text(t, r, 13.5, 400, c.text);
            }
            ui.button(next, None, tr("Continue"), Kind::Primary, onward(0, &st.cfg.general));
        }
        1 => {
            head(ui, &mut a, tr("How should it look?"), tr("You can change all of this later in settings."));
            ui.text(tr("Theme"), a.cut_top(26.0), 12.5, 600, c.dim);
            let t = st.cfg.look.theme;
            let set = |t: Theme| Act::Set(Rc::new(move |c| c.look.theme = t));
            ui.segments(
                a.cut_top(42.0),
                &[(tr("Dark").into(), t == Theme::Dark, set(Theme::Dark)), (tr("Light").into(), t == Theme::Light, set(Theme::Light)), (tr("Like Windows").into(), t == Theme::Auto, set(Theme::Auto))],
            );
            a.cut_top(14.0);
            if !asks(&st.cfg.general) {
                ui.text(tr("Place on the screen"), a.cut_top(26.0), 12.5, 600, c.dim);
                let e = st.cfg.bar.edge;
                let set = |e: Edge| Act::Set(Rc::new(move |c| c.bar.edge = e));
                ui.segments(a.cut_top(42.0), &[(tr("Bottom").into(), e == Edge::Bottom, set(Edge::Bottom)), (tr("Top").into(), e == Edge::Top, set(Edge::Top))]);
            }
            ui.button(foot.cut_right(110.0).inset(6.0, 0.0), None, tr("Back"), Kind::Quiet, Act::Open(What::Welcome(0)));
            ui.button(next, None, tr("Continue"), Kind::Primary, onward(1, &st.cfg.general));
        }
        _ => {
            head(ui, &mut a, tr("How deep should it go?"), tr("Everything here can be undone with one click."));
            let g = &st.cfg.general;
            type Row<'a> = (&'a str, &'a str, bool, Act);
            let store = sheen_core::in_store();
            let keys = if store {
                (tr("Keys, Files and Task Manager"), tr("Their shortcuts open the ones from here"), g.takes_keys(), {
                    let on = !g.takes_keys();
                    Act::Set(Rc::new(move |c| c.general.take_keys(on)))
                })
            } else {
                (tr("Windows key and Alt+Tab"), tr("Open Start and the window switcher from here"), g.takes_keys(), {
                    let on = !g.takes_keys();
                    Act::Set(Rc::new(move |c| (c.general.win_key, c.general.alt_tab) = (on, on)))
                })
            };
            let rows: [Row; 3] = [
                (tr("Replace the taskbar"), tr("The Windows taskbar hides while this runs"), g.replace_taskbar, {
                    let on = !g.replace_taskbar;
                    Act::Set(Rc::new(move |c| take_taskbar(c, on)))
                }),
                keys,
                (tr("Start with Windows"), tr("Be there right after signing in"), st.autostart, Act::Autostart(!st.autostart)),
            ];
            for (t, s, on, act) in rows {
                let r = a.cut_top(60.0).inset(0.0, 4.0);
                ui.card(r);
                let pad = 16.0;
                let q = r.inset(pad, 0.0);
                ui.text(t, rect(q.x, q.y + 7.0, q.w - 60.0, 20.0), 13.5, 600, c.text);
                ui.text(s, rect(q.x, q.y + 27.0, q.w - 60.0, 18.0), 12.0, 400, c.dim);
                ui.toggle(r, pad, 16.0, on, t, act);
            }
            ui.button(foot.cut_right(110.0).inset(6.0, 0.0), None, tr("Back"), Kind::Quiet, Act::Open(What::Welcome(1)));
            if asks(g) {
                ui.button(foot.cut_right(110.0).inset(6.0, 0.0), None, tr("Not now"), Kind::Quiet, Act::Close);
                ui.button(next, None, tr("Use Sheen"), Kind::Primary, onward(2, g));
            } else {
                ui.button(next, None, tr("Start"), Kind::Primary, onward(2, g));
            }
        }
    }
}
fn head(ui: &mut Ui, a: &mut Rect, title: &str, sub: &str) {
    let th = ui.p.height(title, 24.0, 600, a.w).ceil().max(32.0);
    ui.para(title, a.cut_top(th), 24.0, ui.c.text);
    let sh = ui.para(sub, *a, 13.5, ui.c.dim);
    a.cut_top(sh + 14.0);
}
/// The mark of the app: four drops around a point.
pub fn mark(ui: &Ui, r: Rect) {
    let c = ui.c;
    let (s, gap) = (r.w * 0.46, r.w * 0.08);
    for (i, col) in [c.accent, c.accent.mix(c.text, 0.55), c.accent.mix(c.text, 0.55), c.accent].into_iter().enumerate() {
        ui.p.fill(rect(r.x + (i % 2) as f32 * (s + gap), r.y + (i / 2) as f32 * (s + gap), s, s), s * 0.38, col);
    }
}
