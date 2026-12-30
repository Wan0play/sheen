//! A piece of glass together with what is in it. Painting happens only here; everything that
//! moves is handed to the compositor.
use crate::state::{Field, State, What};
use crate::ui::{draw_sprite, Ctx, Drawn, Out, Role, Spot, Sprite, Ui};
use crate::views;
use sheen_compose::glass::{blur_dissolve, fade, go, go_vel, scale, zoom};
use sheen_compose::parts::{glide, glide_vel, soft_edges, Caret, Frame, Lens, Marquee, Odometer, PillIndicator, SliderVisual, ToggleVisual, Wave};
use sheen_compose::play;
use sheen_compose::{Align, Gfx, Glass, GlassStyle, Layer, Shape};
use sheen_core::color::Color;
use sheen_core::config::Edge;
use sheen_core::{rect, Rect};
use sheen_motion::{Motion, Spring, Style};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

/// What painting needs to know.
pub struct Cx<'a> {
    pub gfx: &'a Rc<Gfx>,
    pub st: &'a State,
    pub motion: Motion,
    pub ctx: Ctx,
    pub scale: f32,
    pub lens: &'a Lens,
}

const TILE: f32 = 480.0;
/// Where strip `i` begins and how high it is. It ends on a whole pixel, or two strips would share one,
/// and what is translucent would show a line there.
fn strip(i: i32, total: f32, k: f32) -> (f32, f32) {
    let tile = tile(k);
    let y = i as f32 * tile;
    // A hair less than whole pixels, as layers round up.
    (y, (tile - 0.01 / k).min(total - y).max(1.0))
}
fn tile(k: f32) -> f32 {
    (TILE * k).round() / k
}
/// How much an icon grows right under the pointer.
const GROWTH: f32 = 1.4;
/// Underdamped boundary snap-back spring parameters for cushioned rubber-band overscroll.
const RUBBER_OMEGA: f32 = 22.0;
const RUBBER_ZETA: f32 = 0.78;

/// Logarithmic/concave rubber-band overscroll displacement in physical pixels for `excess_dip > 0`.
/// Saturates smoothly below `38.0 * scale`.
pub(crate) fn rubber_band_offset(excess_dip: f32, scale: f32) -> f32 {
    if !excess_dip.is_finite() || excess_dip <= 0.0 || !scale.is_finite() || scale <= 0.0 {
        return 0.0;
    }
    let max_over = 38.0 * scale;
    max_over * (1.0 - 1.0 / (1.0 + excess_dip / 72.0))
}

fn rubber_band_spring(motion: Motion) -> Spring {
    let omega = if motion.slow_mo { RUBBER_OMEGA * 0.25 } else { RUBBER_OMEGA };
    Spring::new(omega, RUBBER_ZETA)
}

/// Exact analytical velocity multiplier so an underdamped `RUBBER_ZETA` impulse from rest reaches peak `over`.
fn rubber_band_velocity_gain() -> f32 {
    let s = (1.0 - RUBBER_ZETA * RUBBER_ZETA).sqrt();
    (RUBBER_ZETA * (s / RUBBER_ZETA).atan() / s).exp()
}

fn odometer_spring(motion: Motion) -> Option<Spring> {
    let eff = motion.effects()?;
    let k = (eff.omega / 32.0).clamp(0.1, 4.0);
    let zeta = if motion.style == Style::Calm { 1.0 } else { Odometer::SPRING.zeta };
    Some(Spring::new(Odometer::SPRING.omega * k, zeta))
}

fn caret_spring(motion: Motion) -> Option<Spring> {
    (!motion.reduced).then(|| Spring::new(56.0 * if motion.slow_mo { 0.25 } else { 1.0 }, 1.0))
}

/// Pure formula matching the GPU `ExpressionAnimation` fading every `ControlBank` visual inside
/// a scrolled `Body` in exact lockstep with strip `soft_edges`.
#[cfg(test)]
pub(crate) fn body_control_fade_opacity(c_top: f32, c_bot: f32, offset_y: f32, view: f32, total: f32, soft: f32) -> f32 {
    let soft = soft.clamp(0.0, view * 0.49);
    if soft <= 0.5 || view <= 1.0 || total <= view {
        return 1.0;
    }
    let c_mid = 0.5 * (c_top + c_bot);
    let top_fade = (-offset_y).clamp(0.0, soft).max(0.001);
    let bot_fade = (total - view + offset_y).clamp(0.0, soft).max(0.001);
    let top_op = ((c_mid + offset_y) / top_fade).clamp(0.0, 1.0);
    let bot_op = ((view - c_mid - offset_y) / bot_fade).clamp(0.0, 1.0);
    top_op.min(bot_op)
}

/// Next rapid-spin `wheel_streak` in `[0.0, 1.4]`. Skips streak amplification on precision
/// touchpad sub-notch deltas (`by.abs() < 45.0` DIP) so slow two-finger crawling never hyper-accelerates.
pub(crate) fn next_wheel_streak(prev_streak: f32, by: f32, dt_secs: f32, same_dir: bool) -> f32 {
    if !same_dir || dt_secs > 0.180 || by.abs() < 45.0 {
        return 0.0;
    }
    let cadence = (1.0 - dt_secs / 0.180).clamp(0.0, 1.0);
    let notch_scale = (by.abs() / 92.0).min(1.0);
    (prev_streak + (0.28 + 0.32 * cadence) * notch_scale).min(1.4)
}

/// Decays prior boundary overscroll exponentially by elapsed `dt` and returns `(next_excess, delta_v0)`
/// for continuous velocity handoff (`from = None`) with zero single-frame teleport.
pub(crate) fn boundary_overscroll_impulse(prev_excess: f32, excess: f32, dt_secs: f32, scale: f32, snap: Spring, sign: f32) -> (f32, f32) {
    let decayed = if prev_excess > 0.0 { prev_excess * (-dt_secs.max(0.0) * 8.0).exp() } else { 0.0 };
    let next_excess = (decayed + excess.max(0.0)).min(480.0);
    let prev_over = rubber_band_offset(decayed, scale);
    let next_over = rubber_band_offset(next_excess, scale);
    let delta_over = (next_over - prev_over).max(0.0);
    let v0 = sign * delta_over * snap.omega * rubber_band_velocity_gain();
    (next_excess, v0)
}

/// Whether the magnetic hover highlight may spring-glide from `a` to `r` (physical px at scale `k`).
/// Requires non-overlapping bounds (`gap >= -2 * k`) plus compatible size/alignment so parent/child
/// spots and separated Settings section groups never morph violently across one another.
pub(crate) fn hover_can_glide(a: Rect, r: Rect, k: f32) -> bool {
    let h_gap = a.x.max(r.x) - a.right().min(r.right());
    let v_gap = a.y.max(r.y) - a.bottom().min(r.bottom());
    let w_ratio = a.w.max(r.w) / a.w.min(r.w).max(1.0);
    let same_row = (a.cy() - r.cy()).abs() < 10.0 * k && h_gap >= -2.0 * k && h_gap < 48.0 * k && (a.h - r.h).abs() < 14.0 * k && w_ratio < 3.0;
    let same_col = (a.cx() - r.cx()).abs() < 10.0 * k && v_gap >= -2.0 * k && v_gap < 20.0 * k && (a.w - r.w).abs() < 24.0 * k;
    same_row || same_col
}

struct BodyFade {
    scroller: Visual,
    view: f32,
    total: f32,
    soft: f32,
}

impl BodyFade {
    fn key(&self) -> (u32, u32, u32) {
        ((self.view * 10.0).round() as u32, (self.total * 10.0).round() as u32, (self.soft * 10.0).round() as u32)
    }
}

fn bind_body_fade(gfx: &Gfx, visual: &Visual, fade: Option<&BodyFade>, c_top: f32, c_bot: f32) -> Result<()> {
    let Some(f) = fade else {
        let _ = visual.StopAnimation(h!("Opacity"));
        return visual.SetOpacity(1.0);
    };
    let soft = f.soft.clamp(0.0, f.view * 0.49);
    if soft <= 0.5 || f.view <= 1.0 || f.total <= f.view {
        let _ = visual.StopAnimation(h!("Opacity"));
        return visual.SetOpacity(1.0);
    }
    let c_mid = 0.5 * (c_top + c_bot);
    let expr = format!(
        "Min(Clamp(({c_mid} + s.Offset.Y) / Max(Clamp(-s.Offset.Y, 0, {soft}), 0.001), 0, 1), Clamp(({view} - {c_mid} - s.Offset.Y) / Max(Clamp({total} - {view} + s.Offset.Y, 0, {soft}), 0.001), 0, 1))",
        view = f.view,
        total = f.total,
    );
    let e = gfx.compositor.CreateExpressionAnimationWithExpression(&HSTRING::from(expr))?;
    e.SetReferenceParameter(h!("s"), &f.scroller)?;
    visual.StartAnimation(h!("Opacity"), &e)
}

struct LiveToggle {
    visual: ToggleVisual,
    rect: Rect,
    colors: (Color, Color, Color),
}

#[derive(PartialEq)]
struct SegLabelSig {
    w_q: u32,
    h_q: u32,
    scale_q: u32,
    dark: bool,
    text_col: Color,
    dim_col: Color,
    cells: Vec<(Rect, String, bool)>,
}

struct LiveSegment {
    root: ContainerVisual,
    visual: PillIndicator,
    labels: Layer,
    bounds: Rect,
    active: Rect,
    colors: (Color, Color),
    label_sig: SegLabelSig,
}

struct LiveSlider {
    visual: SliderVisual,
    rect: Rect,
    colors: (Color, Color),
    glyph: Option<(char, Color, Layer)>,
}

struct LiveOdometer {
    visual: Odometer,
    rect: Rect,
    scale: f32,
}

/// Shared compositor control visuals for a `Page` or `Body`:
/// `over` sits strictly above painted chrome/strips (`c.card + c.well`) and holds `ToggleVisual`,
/// `LiveSegment` (`PillIndicator` + crisp label `Layer`), `SliderVisual` (with top glyph overlay),
/// and rolling `Odometer` digits.
struct ControlBank {
    over: ContainerVisual,
    toggles: HashMap<String, LiveToggle>,
    segments: HashMap<String, LiveSegment>,
    sliders: HashMap<String, LiveSlider>,
    odometers: HashMap<String, LiveOdometer>,
    fade_key: Option<(u32, u32, u32)>,
    pressed_toggle: RefCell<Option<String>>,
    pressed_seg: RefCell<Option<String>>,
    pressed_slider: RefCell<Option<String>>,
    /// How far the pointer has pulled the pressed slider past its end, as a part of its length.
    pull: Cell<f32>,
    odo_gc_at: Option<Instant>,
}

impl ControlBank {
    fn new(gfx: &Gfx) -> Result<Self> {
        let over = gfx.compositor.CreateContainerVisual()?;
        Ok(Self {
            over,
            toggles: HashMap::new(),
            segments: HashMap::new(),
            sliders: HashMap::new(),
            odometers: HashMap::new(),
            fade_key: None,
            pressed_toggle: RefCell::new(None),
            pressed_seg: RefCell::new(None),
            pressed_slider: RefCell::new(None),
            pull: Cell::new(0.0),
            odo_gc_at: None,
        })
    }

    fn sync(&mut self, cx: &Cx, out: &Out, body_fade: Option<&BodyFade>) -> Result<()> {
        let k = cx.scale;
        let pal = &cx.st.pal;
        let over_kids = self.over.Children()?;
        let next_fade_key = body_fade.map(BodyFade::key);
        let fade_changed = self.fade_key != next_fade_key;
        self.fade_key = next_fade_key;

        // 1. Toggle switches
        let mut old_toggles = std::mem::take(&mut self.toggles);
        for d in &out.toggles {
            let pr = px(d.r, k);
            let thumb_col = if d.on {
                pal.on_accent
            } else if pal.dark {
                Color::WHITE.alpha(0.82)
            } else {
                Color::WHITE
            };
            let cols = (pal.accent, pal.track, thumb_col);
            let (mut live, needs_fade) = match old_toggles.remove(&d.key) {
                Some(mut existing) => {
                    if existing.colors != cols {
                        existing.visual.set_colors(cols.0, cols.1, cols.2)?;
                        existing.colors = cols;
                    }
                    let y_changed = (existing.rect.y - pr.y).abs() > 0.5 || (existing.rect.h - pr.h).abs() > 0.5;
                    if existing.rect != pr {
                        existing.visual.set_rect(pr)?;
                        existing.rect = pr;
                    }
                    existing.visual.set(d.on, cx.motion.follow())?;
                    (existing, fade_changed || y_changed)
                }
                None => {
                    let tv = ToggleVisual::new(cx.gfx, pr, d.on, cols.0, cols.1, cols.2)?;
                    over_kids.InsertAtTop(&tv.visual)?;
                    (LiveToggle { visual: tv, rect: pr, colors: cols }, body_fade.is_some())
                }
            };
            if needs_fade {
                let vis: Visual = live.visual.visual.cast()?;
                bind_body_fade(cx.gfx, &vis, body_fade, pr.y, pr.bottom())?;
            }
            live.rect = pr;
            self.toggles.insert(d.key.clone(), live);
        }
        for (_, old) in old_toggles {
            let _ = over_kids.Remove(&old.visual.visual);
        }

        // 2. Segmented control sliding pills + crisp label overlay (above c.card + c.well in controls.over)
        let pill_cols = (pal.raised, Color::WHITE.alpha(if pal.dark { 0.14 } else { 0.72 }));
        let mut old_segs = std::mem::take(&mut self.segments);
        for d in &out.segments {
            let seg_px = px(d.r, k);
            let active_px = px(d.active, k);
            let local_active = rect(active_px.x - seg_px.x, active_px.y - seg_px.y, active_px.w, active_px.h);
            let rel_cells: Vec<(Rect, String, bool)> = d.cells.iter().map(|c| (rect(c.r.x - d.r.x, c.r.y - d.r.y, c.r.w, c.r.h), c.label.clone(), c.on)).collect();
            let sig = SegLabelSig {
                w_q: (d.r.w * 10.0).round() as u32,
                h_q: (d.r.h * 10.0).round() as u32,
                scale_q: (k * 100.0).round() as u32,
                dark: pal.dark,
                text_col: pal.text,
                dim_col: pal.dim,
                cells: rel_cells,
            };
            let paint_labels = |layer: &Layer, sig: &SegLabelSig| -> Result<()> {
                layer.paint(d.r.w.max(1.0), d.r.h.max(1.0), k, |p| {
                    p.set_dark_glass(sig.dark);
                    for (cell_r, label, on) in &sig.cells {
                        p.text(label, cell_r.inset(4.0, 0.0), Ui::style(12.5, if *on { 600 } else { 400 }, if *on { sig.text_col } else { sig.dim_col }, Align::Center));
                    }
                })?;
                layer.visual.SetOffset(Vector3::default())
            };
            let (live, needs_fade) = match old_segs.remove(&d.key) {
                Some(mut existing) => {
                    let same_row = (existing.active.y - active_px.y).abs() < 2.0 * k;
                    let y_changed = (existing.bounds.y - seg_px.y).abs() > 0.5 || (existing.bounds.h - seg_px.h).abs() > 0.5;
                    if existing.colors != pill_cols {
                        existing.visual.set_colors(cx.gfx, pill_cols.0, pill_cols.1)?;
                        existing.colors = pill_cols;
                    }
                    if existing.bounds != seg_px {
                        existing.root.SetOffset(Vector3 { X: seg_px.x, Y: seg_px.y, Z: 0.0 })?;
                        existing.root.SetSize(Vector2 { X: seg_px.w.max(1.0), Y: seg_px.h.max(1.0) })?;
                        existing.visual.visual.SetSize(Vector2 { X: seg_px.w.max(1.0), Y: seg_px.h.max(1.0) })?;
                        existing.bounds = seg_px;
                    }
                    if existing.label_sig != sig || existing.labels.stale() {
                        paint_labels(&existing.labels, &sig)?;
                        existing.label_sig = sig;
                    }
                    // Suppress vertical spring bounce on layout reflow (`Body::resize_total`).
                    let pill_spring = if same_row { cx.motion.follow() } else { None };
                    existing.visual.go(local_active, d.radius * k, pill_spring, Duration::ZERO)?;
                    existing.active = active_px;
                    (existing, fade_changed || y_changed)
                }
                None => {
                    let root = cx.gfx.compositor.CreateContainerVisual()?;
                    root.SetOffset(Vector3 { X: seg_px.x, Y: seg_px.y, Z: 0.0 })?;
                    root.SetSize(Vector2 { X: seg_px.w.max(1.0), Y: seg_px.h.max(1.0) })?;
                    let pill = PillIndicator::new(cx.gfx, (seg_px.w.max(1.0), seg_px.h.max(1.0)), pill_cols.0, pill_cols.1)?;
                    let labels = cx.gfx.layer()?;
                    paint_labels(&labels, &sig)?;
                    let rkids = root.Children()?;
                    rkids.InsertAtTop(&pill.visual)?;
                    rkids.InsertAtTop(&labels.visual)?;
                    over_kids.InsertAtTop(&root)?;
                    pill.go(local_active, d.radius * k, None, Duration::ZERO)?;
                    (LiveSegment { root, visual: pill, labels, bounds: seg_px, active: active_px, colors: pill_cols, label_sig: sig }, body_fade.is_some())
                }
            };
            if needs_fade {
                let vis: Visual = live.root.cast()?;
                bind_body_fade(cx.gfx, &vis, body_fade, seg_px.y, seg_px.bottom())?;
            }
            self.segments.insert(d.key.clone(), live);
        }
        for (_, old) in old_segs {
            let _ = over_kids.Remove(&old.root);
        }

        // 3. Sliders (with top icon glyph overlay when present)
        let slider_cols = (pal.track, pal.accent);
        let mut old_sliders = std::mem::take(&mut self.sliders);
        for d in &out.sliders {
            let pr = px(d.r, k);
            let pulled = if self.pressed_slider.borrow().as_deref() == Some(d.key.as_str()) { self.pull.get() } else { 0.0 };
            let glyph_col = if d.value <= 1e-4 { pal.text } else { pal.on_accent };
            let (mut live, rect_changed, needs_fade) = match old_sliders.remove(&d.key) {
                Some(mut existing) => {
                    if existing.colors != slider_cols {
                        existing.visual.set_colors(slider_cols.0, slider_cols.1)?;
                        existing.colors = slider_cols;
                    }
                    let y_changed = (existing.rect.y - pr.y).abs() > 0.5 || (existing.rect.h - pr.h).abs() > 0.5;
                    let rc = existing.rect != pr;
                    if rc {
                        existing.visual.set_rect(pr)?;
                        existing.visual.set_expand(2.0 * k);
                        existing.rect = pr;
                    }
                    existing.visual.set_value(d.value + pulled, cx.motion.effects())?;
                    (existing, rc, fade_changed || y_changed)
                }
                None => {
                    let sv = SliderVisual::new(cx.gfx, pr, d.value, slider_cols.0, slider_cols.1)?;
                    sv.set_expand(2.0 * k);
                    over_kids.InsertAtTop(&sv.visual)?;
                    (LiveSlider { visual: sv, rect: pr, colors: slider_cols, glyph: None }, true, body_fade.is_some())
                }
            };
            if needs_fade {
                let vis: Visual = live.visual.visual.cast()?;
                bind_body_fade(cx.gfx, &vis, body_fade, pr.y, pr.bottom())?;
            }
            match d.glyph {
                Some(gl) => {
                    let repaint = rect_changed
                        || match &live.glyph {
                            Some((pg, pc, l)) => *pg != gl || *pc != glyph_col || l.stale(),
                            None => true,
                        };
                    if repaint {
                        let layer = match live.glyph.take() {
                            Some((_, _, l)) => l,
                            None => {
                                let l = cx.gfx.layer()?;
                                live.visual.visual.Children()?.InsertAtTop(&l.visual)?;
                                l
                            }
                        };
                        let side_dip = d.r.h.max(1.0);
                        layer.paint(side_dip, side_dip, k, |p| {
                            p.icon(gl, rect(0.0, 0.0, side_dip, side_dip), (side_dip * 0.44).min(17.0), glyph_col);
                        })?;
                        layer.visual.SetOffset(Vector3::default())?;
                        layer.visual.SetSize(Vector2 { X: pr.h.max(1.0), Y: pr.h.max(1.0) })?;
                        live.glyph = Some((gl, glyph_col, layer));
                    }
                }
                None => {
                    if let Some((_, _, old_l)) = live.glyph.take() {
                        let _ = live.visual.visual.Children().and_then(|kids| kids.Remove(&old_l.visual));
                    }
                }
            }
            self.sliders.insert(d.key.clone(), live);
        }
        for (_, old) in old_sliders {
            let _ = over_kids.Remove(&old.visual.visual);
        }

        // 4. Rolling tabular odometers
        let odo_spring = odometer_spring(cx.motion);
        let mut old_odos = std::mem::take(&mut self.odometers);
        let mut any_rolling = false;
        for d in &out.odometers {
            let pr = px(d.r, k);
            let (mut live, needs_fade) = match old_odos.remove(&d.key) {
                Some(mut existing) => {
                    let y_changed = (existing.rect.y - pr.y).abs() > 0.5 || (existing.rect.h - pr.h).abs() > 0.5;
                    if existing.rect != pr || (existing.scale - k).abs() > 1e-3 {
                        existing.visual.set_rect(pr, k)?;
                        existing.rect = pr;
                        existing.scale = k;
                    }
                    (existing, fade_changed || y_changed)
                }
                None => {
                    let odo = Odometer::new(cx.gfx, pr, k)?;
                    over_kids.InsertAtTop(&odo.visual)?;
                    (LiveOdometer { visual: odo, rect: pr, scale: k }, body_fade.is_some())
                }
            };
            if needs_fade {
                let vis: Visual = live.visual.visual.cast()?;
                bind_body_fade(cx.gfx, &vis, body_fade, pr.y, pr.bottom())?;
            }
            live.visual.set_dark_glass(pal.dark);
            live.visual.set_text(cx.gfx, &d.text, d.style, cx.motion.reduced, odo_spring)?;
            if live.visual.outgoing_count() > 0 {
                any_rolling = true;
            }
            self.odometers.insert(d.key.clone(), live);
        }
        for (_, old) in old_odos {
            let _ = over_kids.Remove(&old.visual.visual);
        }
        if any_rolling {
            let settle = odo_spring.map_or(0.15, |s| s.settle(0.005).clamp(0.15, 4.0)) + 0.15;
            let deadline = Instant::now() + Duration::from_secs_f32(settle);
            self.odo_gc_at = Some(self.odo_gc_at.map_or(deadline, |prev| prev.max(deadline)));
        }

        // Drop pressed tracking if a control disappeared during sync.
        if self.pressed_toggle.borrow().as_ref().is_some_and(|key| !self.toggles.contains_key(key)) {
            *self.pressed_toggle.borrow_mut() = None;
        }
        if self.pressed_seg.borrow().as_ref().is_some_and(|key| !self.segments.contains_key(key)) {
            *self.pressed_seg.borrow_mut() = None;
        }
        if self.pressed_slider.borrow().as_ref().is_some_and(|key| !self.sliders.contains_key(key)) {
            *self.pressed_slider.borrow_mut() = None;
            self.pull.set(0.0);
        }
        Ok(())
    }

    fn gc(&mut self, now: Instant) -> Option<Instant> {
        let mut remaining = false;
        for live in self.odometers.values_mut() {
            if live.visual.outgoing_count() > 0 {
                let _ = live.visual.gc(now);
                if live.visual.outgoing_count() > 0 {
                    remaining = true;
                }
            }
        }
        if remaining {
            let next = match self.odo_gc_at {
                Some(at) if at > now => at,
                _ => now + Duration::from_millis(120),
            };
            self.odo_gc_at = Some(next);
            Some(next)
        } else {
            self.odo_gc_at = None;
            None
        }
    }

    fn press(&self, spot_r: Rect, role: Role, k: f32, down: bool, spring: Option<Spring>) -> Result<()> {
        let sr = px(spot_r, k);
        match role {
            Role::Toggle(_) => {
                if let Some((key, live)) = self.toggles.iter().find(|(_, l)| sr.contains(l.rect.cx(), l.rect.cy())) {
                    let mut tracked = self.pressed_toggle.borrow_mut();
                    if down {
                        if let Some(prev) = tracked.as_ref().filter(|p| *p != key) {
                            if let Some(pl) = self.toggles.get(prev) {
                                pl.visual.set_pressed(false, spring)?;
                            }
                        }
                        live.visual.set_pressed(true, spring)?;
                        *tracked = Some(key.clone());
                    } else {
                        live.visual.set_pressed(false, spring)?;
                        if tracked.as_ref() == Some(key) {
                            *tracked = None;
                        }
                    }
                }
            }
            Role::Radio(_) => {
                if let Some((key, live)) = self.segments.iter().find(|(_, l)| (l.active.x - sr.x).abs() < 2.0 && (l.active.y - sr.y).abs() < 2.0) {
                    let mut tracked = self.pressed_seg.borrow_mut();
                    if down {
                        if let Some(prev) = tracked.as_ref().filter(|p| *p != key) {
                            if let Some(pl) = self.segments.get(prev) {
                                pl.visual.squeeze(0.0, spring)?;
                            }
                        }
                        live.visual.squeeze(1.2 * k, spring)?;
                        *tracked = Some(key.clone());
                    } else {
                        live.visual.squeeze(0.0, spring)?;
                        if tracked.as_ref() == Some(key) {
                            *tracked = None;
                        }
                    }
                }
            }
            Role::Slider => {
                if let Some((key, live)) = self.sliders.iter().find(|(_, l)| (l.rect.x - sr.x).abs() < 2.0 && (l.rect.y - sr.y).abs() < 2.0) {
                    let mut tracked = self.pressed_slider.borrow_mut();
                    if down {
                        if let Some(prev) = tracked.as_ref().filter(|p| *p != key) {
                            if let Some(pl) = self.sliders.get(prev) {
                                pl.visual.set_pressed(false, spring)?;
                            }
                        }
                        live.visual.set_pressed(true, spring)?;
                        *tracked = Some(key.clone());
                    } else {
                        live.visual.set_pressed(false, spring)?;
                        if tracked.as_ref() == Some(key) {
                            *tracked = None;
                        }
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// The pointer drags the pressed slider past an end by `by` of its length: that end gives a little.
    fn pull(&self, by: f32, spring: Option<Spring>) -> Result<()> {
        if let Some(live) = self.pressed_slider.borrow().as_ref().and_then(|key| self.sliders.get(key)) {
            self.pull.set(by);
            let end = if by > 0.0 {
                1.0
            } else if by < 0.0 {
                0.0
            } else {
                live.visual.value()
            };
            live.visual.set_value(end + by, spring)?;
        }
        Ok(())
    }

    /// Let go of the slider. It springs back, and stays thick while the pointer is on it.
    fn drop_slider(&self, spring: Option<Spring>) -> Result<()> {
        self.pull(0.0, spring)?;
        *self.pressed_slider.borrow_mut() = None;
        Ok(())
    }

    fn release_all(&self, spring: Option<Spring>) -> Result<()> {
        self.pull(0.0, spring)?;
        if let Some(key) = self.pressed_toggle.borrow_mut().take() {
            if let Some(live) = self.toggles.get(&key) {
                live.visual.set_pressed(false, spring)?;
            }
        }
        if let Some(key) = self.pressed_seg.borrow_mut().take() {
            if let Some(live) = self.segments.get(&key) {
                live.visual.squeeze(0.0, spring)?;
            }
        }
        if let Some(key) = self.pressed_slider.borrow_mut().take() {
            if let Some(live) = self.sliders.get(&key) {
                live.visual.set_pressed(false, spring)?;
            }
        }
        Ok(())
    }

    fn release_controls(&self, spring: Option<Spring>) -> Result<()> {
        self.release_all(spring)?;
        for live in self.sliders.values() {
            live.visual.set_pressed(false, spring)?;
        }
        Ok(())
    }

    fn hover_slider(&self, spot_r: Option<Rect>, k: f32, spring: Option<Spring>) -> Result<()> {
        let sr = spot_r.map(|r| px(r, k));
        let pressed_key = self.pressed_slider.borrow();
        for (key, live) in &self.sliders {
            let hit = pressed_key.as_deref() == Some(key.as_str()) || sr.is_some_and(|r| (live.rect.x - r.x).abs() < 2.0 && (live.rect.y - r.y).abs() < 2.0);
            live.visual.set_pressed(hit, spring)?;
        }
        Ok(())
    }

    fn any_stale(&self) -> bool {
        self.sliders.values().any(|s| s.glyph.as_ref().is_some_and(|(_, _, l)| l.stale())) || self.odometers.values().any(|o| o.visual.any_stale()) || self.segments.values().any(|s| s.labels.stale())
    }
}

pub fn px(r: Rect, k: f32) -> Rect {
    let (x, y) = ((r.x * k).round(), (r.y * k).round());
    rect(x, y, (r.right() * k).round() - x, (r.bottom() * k).round() - y)
}

/// One of the clickable places of a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Chrome(usize),
    Body(usize),
}

/// The scrolled part. It is painted in strips, and only the ones near the view exist.
struct Body {
    clip: ContainerVisual,
    scroller: ContainerVisual,
    strips: BTreeMap<i32, Layer>,
    controls: ControlBank,
    hover: Frame,
    hover_pressed: Cell<bool>,
    ring: Option<Frame>,
    focus: Option<Frame>,
    caret: Option<Caret>,
    thumb: SpriteVisual,
    area: Rect,
    total: f32,
    scroll: f32,
    last_wheel: Option<(Instant, f32)>,
    wheel_streak: f32,
    over_excess: f32,
    hit_bound: bool,
    /// The pictures it still waits for.
    missing: HashSet<String>,
    out: Out,
}

impl Body {
    fn new(cx: &Cx, host: &ContainerVisual, area: Rect, total: f32) -> Result<Body> {
        let c = &cx.gfx.compositor;
        let k = cx.scale;
        let a = px(area, k);
        let clip = c.CreateContainerVisual()?;
        clip.SetOffset(Vector3 { X: a.x, Y: a.y, Z: 0.0 })?;
        clip.SetSize(Vector2 { X: a.w, Y: a.h })?;
        clip.SetClip(&c.CreateInsetClip()?)?;
        let scroller = c.CreateContainerVisual()?;
        clip.Children()?.InsertAtTop(&scroller)?;
        let controls = ControlBank::new(cx.gfx)?;
        let hover = Frame::new(cx.gfx, (a.w, total * k), 0.0, cx.st.pal.glow)?;
        let scroller_kids = scroller.Children()?;
        scroller_kids.InsertAtTop(&hover.visual)?;
        scroller_kids.InsertAtTop(&controls.over)?;
        let thumb = c.CreateSpriteVisual()?;
        thumb.SetBrush(&c.CreateColorBrushWithColor(sheen_compose::glass::ui_color(cx.st.pal.faint))?)?;
        thumb.SetOpacity(0.0)?;
        clip.Children()?.InsertAtTop(&thumb)?;
        host.Children()?.InsertAtTop(&clip)?;
        Ok(Body {
            clip,
            scroller,
            strips: BTreeMap::new(),
            controls,
            hover,
            hover_pressed: Cell::new(false),
            ring: None,
            focus: None,
            caret: None,
            thumb,
            area,
            total,
            scroll: 0.0,
            last_wheel: None,
            wheel_streak: 0.0,
            over_excess: 0.0,
            hit_bound: false,
            missing: HashSet::new(),
            out: Out::default(),
        })
    }
    fn paint(&mut self, cx: &Cx, w: &What, again: bool) -> Result<()> {
        let k = cx.scale;
        let tile = tile(k);
        let last = ((self.total / tile).ceil() as i32 - 1).max(0);
        let from = (((self.scroll - tile * 0.5) / tile).floor() as i32).clamp(0, last);
        let to = (((self.scroll + self.area.h + tile * 0.5) / tile).floor() as i32).clamp(0, last);
        let kids = self.scroller.Children()?;
        self.strips.retain(|i, l| {
            let keep = (from - !again as i32..=to + !again as i32).contains(i);
            if !keep {
                let _ = kids.Remove(&l.visual);
            }
            keep
        });
        cx.st.missing.borrow_mut().clear();
        if again {
            self.missing.clear();
        }
        let mut painted_any = false;
        for i in from..=to {
            if self.strips.get(&i).is_some_and(|l| !l.stale()) && !again {
                continue;
            }
            let (y, h) = strip(i, self.total, k);
            let fresh = !self.strips.contains_key(&i);
            let was_stale = !fresh && self.strips.get(&i).is_some_and(|l| l.stale());
            if fresh {
                self.strips.insert(i, cx.gfx.layer()?);
            }
            let l = &self.strips[&i];
            let out = &mut self.out;
            l.paint(self.area.w, h, k, |p| {
                p.inner(rect(0.0, -y, self.area.w, self.total), |p| {
                    let mut ui = Ui::new(p, cx.st, cx.ctx);
                    ui.composited = true;
                    views::body(&mut ui, w);
                    *out = ui.out;
                })
            })?;
            painted_any = true;
            if fresh {
                let top = (y * k).round();
                l.visual.SetOffset(Vector3 { X: 0.0, Y: top, Z: 0.0 })?;
                if self.limit() > 0.0 {
                    soft_edges(cx.gfx, l, &self.scroller.cast()?, top, self.area.h * k, self.total * k, 26.0 * k)?;
                }
                kids.InsertBelow(&l.visual, &self.hover.visual)?;
            } else if was_stale && self.limit() > 0.0 {
                let top = (y * k).round();
                soft_edges(cx.gfx, l, &self.scroller.cast()?, top, self.area.h * k, self.total * k, 26.0 * k)?;
            }
        }
        self.missing.extend(cx.st.missing.borrow_mut().drain());
        if painted_any || again {
            let body_fade = if self.limit() > 0.0 { Some(BodyFade { scroller: self.scroller.cast()?, view: self.area.h * k, total: self.total * k, soft: 26.0 * k }) } else { None };
            self.controls.sync(cx, &self.out, body_fade.as_ref())?;
        }
        match self.out.ring {
            Some((r, q)) => {
                if self.ring.is_none() {
                    let f = Frame::new(cx.gfx, (self.area.w * k, self.total * k), (2.0 * k).round(), cx.st.pal.accent)?;
                    kids.InsertAtTop(&f.visual)?;
                    self.ring = Some(f);
                }
                self.ring.as_ref().unwrap().go(px(r, k), q * k, cx.motion.ring(), Duration::ZERO)?;
            }
            None => {
                if let Some(f) = self.ring.take() {
                    kids.Remove(&f.visual)?;
                }
            }
        }
        match (self.out.caret, &self.caret) {
            (Some(r), Some(c)) => c.place_spring(px(r, k), caret_spring(cx.motion), cx.motion.slow_mo)?,
            (Some(r), None) => {
                let c = Caret::new(cx.gfx, cx.st.pal.accent)?;
                kids.InsertAtTop(&c.visual)?;
                c.place_spring(px(r, k), caret_spring(cx.motion), cx.motion.slow_mo)?;
                self.caret = Some(c);
            }
            (None, _) => {
                if let Some(c) = self.caret.take() {
                    kids.Remove(&c.visual)?;
                }
            }
        }
        Ok(())
    }
    /// Scroll no further than it takes to see all of `r`.
    fn show(&mut self, cx: &Cx, w: &What, r: Rect) -> Result<()> {
        let spring = cx.motion.follow().map(|s| Spring::new(s.omega, 1.0));
        // Clear of the edges, where everything fades. At the top the heading above it comes along.
        const EDGE: f32 = 24.0;
        if r.y < 60.0 {
            self.go(cx, w, 0.0, spring)
        } else if r.y - EDGE < self.scroll {
            self.go(cx, w, r.y - EDGE, spring)
        } else if r.bottom() + EDGE > self.scroll + self.area.h {
            self.go(cx, w, r.bottom() + EDGE - self.area.h, spring)
        } else {
            Ok(())
        }
    }
    fn limit(&self) -> f32 {
        (self.total - self.area.h).max(0.0)
    }
    /// Put the mark on the right edge where the scrolling has got to.
    fn mark(&self, k: f32, spring: Option<Spring>) -> Result<()> {
        let h = (self.area.h * self.area.h / self.total.max(1.0)).max(24.0);
        let y = (self.area.h - h) * self.scroll / self.limit().max(1.0);
        self.thumb.SetSize(Vector2 { X: (3.0 * k).round(), Y: h * k })?;
        glide(&self.thumb, ((self.area.w - 4.0) * k).round(), y * k, spring)
    }
    fn flash_thumb(&self, cx: &Cx) -> Result<()> {
        let a = cx.gfx.compositor.CreateScalarKeyFrameAnimation()?;
        for (t, v) in [(0.1, 1.0), (0.6, 1.0), (1.0, 0.0)] {
            a.InsertKeyFrame(t, v)?;
        }
        a.SetDuration(sheen_compose::glass::span(Duration::from_millis(900)))?;
        self.thumb.StartAnimation(h!("Opacity"), &a)
    }
    fn go(&mut self, cx: &Cx, w: &What, to: f32, spring: Option<Spring>) -> Result<()> {
        self.wheel_streak = 0.0;
        self.over_excess = 0.0;
        self.hit_bound = false;
        let to = to.clamp(0.0, self.limit());
        if to == self.scroll {
            return Ok(());
        }
        self.scroll = to;
        self.paint(cx, w, false)?;
        glide(&self.scroller, 0.0, -(to * cx.scale).round(), spring)?;
        // Show for a moment where we are.
        self.mark(cx.scale, spring)?;
        self.flash_thumb(cx)
    }
    /// Kinetic wheel scroll with rapid-spin inertia (~180 ms cadence window) and compositor-only
    /// logarithmic rubber-band overscroll when scrolling past `0.0` or `limit()`.
    fn wheel(&mut self, cx: &Cx, w: &What, by: f32) -> Result<()> {
        if !by.is_finite() || by.abs() < 1e-4 {
            return Ok(());
        }
        let now = Instant::now();
        let dt = self.last_wheel.map(|(t, _)| now.saturating_duration_since(t).as_secs_f32()).unwrap_or(1.0);
        let same_dir = self.last_wheel.is_some_and(|(_, prev)| prev.signum() == by.signum());
        self.wheel_streak = next_wheel_streak(self.wheel_streak, by, dt, same_dir);
        if !same_dir {
            self.over_excess = 0.0;
        }
        self.last_wheel = Some((now, by));

        let eff_by = if cx.motion.reduced { by } else { by * (1.0 + self.wheel_streak * 0.65) };
        let limit = self.limit();
        let raw = self.scroll + eff_by;
        let clamped = raw.clamp(0.0, limit);
        let excess = if raw < 0.0 {
            -raw
        } else if raw > limit {
            raw - limit
        } else {
            0.0
        };

        let scroll_spring = cx.motion.follow().map(|s| {
            let streak_norm = (self.wheel_streak / 1.4).clamp(0.0, 1.0);
            Spring::new(s.omega * (1.0 - 0.18 * streak_norm), 1.0)
        });

        if excess > 0.0 {
            self.hit_bound = true;
            let edge_y = -(clamped * cx.scale).round();
            let moved = clamped != self.scroll;
            if moved {
                self.scroll = clamped;
                self.paint(cx, w, false)?;
                self.mark(cx.scale, scroll_spring)?;
            }
            if cx.motion.reduced {
                self.over_excess = 0.0;
                if moved {
                    glide(&self.scroller, 0.0, edge_y, None)?;
                }
            } else {
                let snap = rubber_band_spring(cx.motion);
                let sign = if raw < 0.0 { 1.0 } else { -1.0 };
                let (next_excess, v0) = boundary_overscroll_impulse(self.over_excess, excess, dt, cx.scale, snap, sign);
                self.over_excess = next_excess;
                // Pass `from = None` so DComp launches continuously from live offset with zero teleport.
                go_vel(&self.scroller, h!("Offset.Y"), None, edge_y, v0, Some(snap), Duration::ZERO)?;
            }
            return self.flash_thumb(cx);
        }

        self.hit_bound = false;
        self.over_excess = 0.0;
        if clamped == self.scroll {
            return Ok(());
        }
        self.scroll = clamped;
        self.paint(cx, w, false)?;
        glide(&self.scroller, 0.0, -(clamped * cx.scale).round(), scroll_spring)?;
        self.mark(cx.scale, scroll_spring)?;
        self.flash_thumb(cx)
    }
    /// Resize total virtual height in place without destroying `ControlBank`, so toggling a setting
    /// that reveals or hides conditional rows below it never kills an in-flight toggle/pill spring.
    fn resize_total(&mut self, cx: &Cx, total: f32) -> Result<()> {
        let k = cx.scale;
        self.total = total;
        let clamped = self.scroll.clamp(0.0, self.limit());
        let scrolled = clamped != self.scroll;
        self.scroll = clamped;
        let size = (self.area.w * k, total * k);
        self.hover.visual.SetSize(Vector2 { X: size.0, Y: size.1 })?;
        if let Some(f) = &self.ring {
            f.visual.SetSize(Vector2 { X: size.0, Y: size.1 })?;
        }
        if let Some(f) = &self.focus {
            f.visual.SetSize(Vector2 { X: size.0, Y: size.1 })?;
        }
        // Drop cached strips so `soft_edges` expressions pick up the updated `total` height cleanly.
        let kids = self.scroller.Children()?;
        for (_, l) in std::mem::take(&mut self.strips) {
            let _ = kids.Remove(&l.visual);
        }
        if scrolled {
            glide(&self.scroller, 0.0, -(self.scroll * k).round(), None)?;
        }
        self.mark(k, None)
    }
    /// Begin where the page before this one had got to.
    fn resume(&mut self, cx: &Cx, w: &What, at: f32) -> Result<()> {
        self.scroll = at.clamp(0.0, self.limit());
        self.hit_bound = false;
        self.over_excess = 0.0;
        self.wheel_streak = 0.0;
        self.paint(cx, w, false)?;
        glide(&self.scroller, 0.0, -(self.scroll * cx.scale).round(), None)?;
        self.mark(cx.scale, None)
    }
    fn tick(&mut self, now: Instant) -> Option<Instant> {
        self.controls.gc(now)
    }
}

/// A sprite on screen. A picture has two parts: the outer one glides to its place and grows under
/// the pointer, the picture inside gives way and hops.
struct Live {
    sprite: Sprite,
    pic: Option<(ContainerVisual, Layer)>,
    dot: Option<Frame>,
}

/// What can happen to a picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Poke {
    Down,
    Up,
    /// So many units high.
    Hop(f32),
    Dip,
}
/// How far a hop goes when something opens, and when it only comes to the front.
pub const LEAP: f32 = 15.0;
pub const STEP: f32 = 6.0;

/// One content of the glass. Another panel is a new page fading in; another list under the
/// same chrome keeps this page and cross-fades only the list.
pub struct Page {
    root: ContainerVisual,
    /// Inner `ContainerVisual` (upgraded to `LayerVisual` only when `glass.blur_bridge()` is on)
    /// inside `root` for directional slides & opt-in blur bridge, keeping `root`'s `glass.pin` undisturbed.
    inner: ContainerVisual,
    above: ContainerVisual,
    above_inner: ContainerVisual,
    chrome: Layer,
    controls: ControlBank,
    size: Rect,
    body: Option<Body>,
    hover: Option<Frame>,
    hover_pressed: Cell<bool>,
    ring: Option<Frame>,
    focus: Option<Frame>,
    caret: Option<Caret>,
    wave: Option<(Rect, Color, Wave)>,
    marquee: Option<(Rect, String, bool, Marquee)>,
    sprites: HashMap<String, Live>,
    drop_vel: HashMap<String, f32>,
    blur_until: Option<Instant>,
    /// On their way out: from where to take them, and when.
    gone: Vec<(ContainerVisual, Visual, Instant)>,
    turned: bool,
    /// Follows the pointer, so it is not told where to be.
    pub held: Option<String>,
    /// The pictures it still waits for.
    missing: HashSet<String>,
    pub topics: u64,
    pub out: Out,
}

impl Page {
    fn new(cx: &Cx, glass: &Glass) -> Result<Page> {
        let c = &cx.gfx.compositor;
        let (root, above) = (c.CreateContainerVisual()?, c.CreateContainerVisual()?);
        let inner: ContainerVisual = if glass.blur_bridge() {
            match c.CreateLayerVisual() {
                Ok(lv) => lv.cast()?,
                Err(_) => c.CreateContainerVisual()?,
            }
        } else {
            c.CreateContainerVisual()?
        };
        let above_inner = c.CreateContainerVisual()?;
        let chrome = cx.gfx.layer()?;
        let controls = ControlBank::new(cx.gfx)?;
        let inner_kids = inner.Children()?;
        inner_kids.InsertAtTop(&chrome.visual)?;
        inner_kids.InsertAtTop(&controls.over)?;
        root.Children()?.InsertAtTop(&inner)?;
        above.Children()?.InsertAtTop(&above_inner)?;
        glass.content.Children()?.InsertAtTop(&root)?;
        glass.above.Children()?.InsertAtTop(&above)?;
        Ok(Page {
            root,
            inner,
            above,
            above_inner,
            chrome,
            controls,
            size: Rect::default(),
            body: None,
            hover: None,
            hover_pressed: Cell::new(false),
            ring: None,
            focus: None,
            caret: None,
            wave: None,
            marquee: None,
            sprites: HashMap::new(),
            drop_vel: HashMap::new(),
            blur_until: None,
            gone: vec![],
            turned: false,
            held: None,
            missing: HashSet::new(),
            topics: 0,
            out: Out::default(),
        })
    }

    fn clear_blur(&mut self) {
        self.blur_until = None;
        if let Ok(lv) = self.inner.cast::<LayerVisual>() {
            let _ = lv.SetEffect(None);
        }
    }

    fn drop_part(&self, v: &impl Interface) {
        if let Ok(v) = v.cast::<Visual>() {
            let _ = self.inner.Children().and_then(|c| c.Remove(&v));
        }
    }

    /// The list that was there fades out under the new one, then goes.
    fn retire(&mut self, cx: &Cx, old: Body, dir: i8) -> Result<()> {
        let out = cx.motion.content_out();
        fade(&old.clip, None, 0.0, out, Duration::ZERO)?;
        if !cx.motion.reduced && dir != 0 {
            go(&old.scroller, h!("Offset.X"), None, -(dir as f32) * 14.0 * cx.scale, cx.motion.effects(), Duration::ZERO)?;
        }
        self.gone.push((self.inner.clone(), old.clip.cast()?, Instant::now() + out));
        Ok(())
    }

    /// `at`: the glass' target in units of the interface. `swap`: another list under the same
    /// chrome, so the list cross-fades and starts at its top, however alike the two lists are.
    fn paint(&mut self, cx: &Cx, glass: &Glass, w: &What, at: Rect, swap: bool) -> Result<()> {
        self.paint_dir(cx, glass, w, at, swap, 0)
    }

    fn paint_dir(&mut self, cx: &Cx, glass: &Glass, w: &What, at: Rect, swap: bool, dir: i8) -> Result<()> {
        // The tabs of the settings are turned like pages: two long lists through each other only blur.
        let still = matches!(w, What::Settings(_));
        let k = cx.scale;
        let p = px(at, k);
        if (p.w, p.h) != (self.size.w, self.size.h) {
            self.size = p;
            glass.pin(&self.root, p.w, p.h)?;
            glass.pin(&self.above, p.w, p.h)?;
            self.inner.SetSize(Vector2 { X: p.w, Y: p.h })?;
            self.above_inner.SetSize(Vector2 { X: p.w, Y: p.h })?;
            self.hover_pressed.set(false);
            // These are as large as the page.
            for f in [self.hover.take(), self.ring.take(), self.focus.take()].into_iter().flatten() {
                self.drop_part(&f.visual);
            }
        }
        let mut out = Out::default();
        cx.st.missing.borrow_mut().clear();
        cx.st.begin_track();
        self.chrome.paint(at.w, at.h, k, |p| {
            let mut ui = Ui::new(p, cx.st, cx.ctx);
            ui.composited = true;
            views::draw(&mut ui, w);
            out = ui.out;
        })?;
        let mut tracked = cx.st.take_track();
        self.out = out;
        self.parts(cx, glass)?;
        self.sprites(cx)?;
        self.missing = cx.st.missing.take();
        match self.out.body {
            Some((area, total)) => {
                if !swap && self.body.as_ref().is_some_and(|b| b.area == area && b.total != total) {
                    self.body.as_mut().unwrap().resize_total(cx, total)?;
                } else if swap || self.body.as_ref().is_none_or(|b| b.area != area || b.total != total) {
                    let was = self.body.take();
                    let mut b = Body::new(cx, &self.inner, area, total)?;
                    if swap && still {
                        if let Some(old) = was {
                            self.drop_part(&old.clip);
                        }
                        if !cx.motion.reduced && dir != 0 {
                            fade(&b.clip, Some(0.0), 1.0, cx.motion.content_in().mul_f32(0.8), Duration::ZERO)?;
                            go(&b.scroller, h!("Offset.X"), Some(dir as f32 * 22.0 * k), 0.0, cx.motion.follow().or(cx.motion.effects()), Duration::ZERO)?;
                        }
                    } else if swap {
                        fade(&b.clip, Some(0.0), 1.0, cx.motion.content_in(), Duration::ZERO)?;
                        if !cx.motion.reduced && dir != 0 {
                            go(&b.scroller, h!("Offset.X"), Some(dir as f32 * 22.0 * k), 0.0, cx.motion.follow().or(cx.motion.effects()), Duration::ZERO)?;
                        }
                        if let Some(old) = was {
                            self.retire(cx, old, dir)?;
                        }
                    } else if let Some(old) = was {
                        self.drop_part(&old.clip);
                        b.scroll = old.scroll.clamp(0.0, b.limit());
                        glide(&b.scroller, 0.0, -(b.scroll * k).round(), None)?;
                    }
                    // It must be in its place before it is seen for the first time.
                    b.mark(k, None)?;
                    self.body = Some(b);
                }
                cx.st.begin_track();
                self.body.as_mut().unwrap().paint(cx, w, true)?;
                tracked |= cx.st.take_track();
            }
            None => {
                if let Some(b) = self.body.take() {
                    if swap && !still {
                        self.retire(cx, b, dir)?;
                    } else {
                        self.drop_part(&b.clip);
                    }
                }
            }
        }
        self.topics = tracked;
        if swap {
            // Places have new numbers: no frame may stay on the place it had.
            self.hover(cx, None)?;
            self.focus(cx, w, None)?;
        }
        Ok(())
    }

    fn parts(&mut self, cx: &Cx, glass: &Glass) -> Result<()> {
        let (k, pal, kids) = (cx.scale, &cx.st.pal, self.inner.Children()?);
        let area = (self.size.w, self.size.h);
        self.controls.sync(cx, &self.out, None)?;
        match self.out.ring {
            Some((r, q)) => {
                if self.ring.is_none() {
                    let f = Frame::new(cx.gfx, area, (2.0 * k).round(), pal.accent)?;
                    kids.InsertAtTop(&f.visual)?;
                    self.ring = Some(f);
                }
                self.ring.as_ref().unwrap().go(px(r, k), q * k, cx.motion.ring(), Duration::ZERO)?;
            }
            None => {
                if let Some(f) = self.ring.take() {
                    self.drop_part(&f.visual);
                }
            }
        }
        match self.out.wave {
            Some((r, c)) => {
                let r = px(r, k);
                if self.wave.as_ref().is_none_or(|w| w.1 != c) {
                    glass.aura_color(c)?;
                }
                match &mut self.wave {
                    Some((at, col, w)) if *at == r => {
                        if *col != c {
                            *col = c;
                            w.color(cx.gfx, c)?;
                        }
                    }
                    _ => {
                        if let Some(w) = self.wave.take() {
                            self.drop_part(&w.2.visual);
                        }
                        let w = Wave::new(cx.gfx, r, c)?;
                        kids.InsertAtTop(&w.visual)?;
                        self.wave = Some((r, c, w));
                    }
                }
            }
            None => {
                if let Some(w) = self.wave.take() {
                    self.drop_part(&w.2.visual);
                }
            }
        }
        match self.out.marquee.clone() {
            Some((r, t, s)) => {
                let r = px(r, k);
                if self.marquee.as_ref().is_none_or(|m| m.0 != r || m.1 != t || m.2 != pal.dark) {
                    if let Some(m) = self.marquee.take() {
                        self.drop_part(&m.3.visual);
                    }
                    let m = Marquee::new_themed(cx.gfx, r, k, &t, s, pal.dark)?;
                    let _ = m.set_paused(cx.st.pill_hover);
                    kids.InsertAtTop(&m.visual)?;
                    self.marquee = Some((r, t, pal.dark, m));
                }
            }
            None => {
                if let Some(m) = self.marquee.take() {
                    self.drop_part(&m.3.visual);
                }
            }
        }
        match self.out.caret {
            Some(r) => {
                if self.caret.is_none() {
                    let c = Caret::new(cx.gfx, pal.accent)?;
                    kids.InsertAtTop(&c.visual)?;
                    self.caret = Some(c);
                }
                self.caret.as_ref().unwrap().place_spring(px(r, k), caret_spring(cx.motion), cx.motion.slow_mo)?;
            }
            None => {
                if let Some(c) = self.caret.take() {
                    self.drop_part(&c.visual);
                }
            }
        }
        Ok(())
    }

    /// Match the sprites on screen with the ones the view declared: move, change, add, remove.
    fn sprites(&mut self, cx: &Cx) -> Result<()> {
        let k = cx.scale;
        let kids = self.above_inner.Children()?;
        let list = std::mem::take(&mut self.out.sprites);
        let first = self.sprites.is_empty();
        let mut old = std::mem::take(&mut self.sprites);
        for s in &list {
            let r = px(s.r, k);
            let was = old.remove(&s.key);
            let fresh = was.is_none();
            let mut live = was.unwrap_or(Live { sprite: s.clone(), pic: None, dot: None });
            let q = r.h / 2.0;
            match &s.draw {
                Drawn::Dot(col) => {
                    if live.dot.is_none() {
                        let f = Frame::new(cx.gfx, (self.size.w * 4.0, self.size.h * 2.0), 0.0, *col)?;
                        kids.InsertAtBottom(&f.visual)?;
                        live.dot = Some(f);
                    }
                    let d = live.dot.as_ref().unwrap();
                    if live.sprite.draw != s.draw {
                        d.color(cx.gfx, *col)?;
                    }
                    d.go(r, q, cx.motion.follow(), cx.motion.content_in())?;
                }
                _ => {
                    let changed = live.sprite.draw != s.draw || live.sprite.r.w != s.r.w;
                    let news = !fresh && matches!((&live.sprite.draw, &s.draw), (Drawn::Icon(..) | Drawn::Letter(_), Drawn::Badged(..)));
                    if live.pic.is_none() {
                        let (holder, l) = (cx.gfx.compositor.CreateContainerVisual()?, cx.gfx.layer()?);
                        holder.Children()?.InsertAtTop(&l.visual)?;
                        kids.InsertAtTop(&holder)?;
                        live.pic = Some((holder, l));
                    }
                    let (holder, l) = live.pic.as_ref().unwrap();
                    if fresh || changed || l.stale() {
                        // Twice the pixels where the picture may grow.
                        let more = if s.magnify { 2.0 } else { 1.0 };
                        l.paint(s.r.w, s.r.h, k * more, |p| {
                            let a = p.area();
                            draw_sprite(p, &cx.st.pal, &s.draw, a)
                        })?;
                        l.stretch()?;
                        l.visual.SetSize(Vector2 { X: r.w, Y: r.h })?;
                        holder.SetSize(Vector2 { X: r.w, Y: r.h })?;
                    }
                    if fresh {
                        // It stands on the edge of the screen; the mark turns around its middle.
                        let ground = if s.draw == Drawn::Mark { r.h / 2.0 } else { self.ground(cx, r.h) };
                        l.visual.SetCenterPoint(Vector3 { X: r.w / 2.0, Y: ground, Z: 0.0 })?;
                    }
                    if fresh && s.magnify {
                        holder.SetCenterPoint(Vector3 { X: r.w / 2.0, Y: self.ground(cx, r.h), Z: 0.0 })?;
                        if cx.st.cfg.bar.magnify && !cx.motion.reduced {
                            cx.lens.attach(&holder.cast()?, 92.0 * k, GROWTH)?;
                        }
                    }
                    if self.held.as_deref() != Some(&s.key) {
                        let vx = self.drop_vel.remove(&s.key).unwrap_or(0.0);
                        let spring = cx.motion.follow().filter(|_| !fresh);
                        if spring.is_some() && vx.is_finite() && vx.abs() > 1e-3 {
                            glide_vel(holder, r.x, r.y, vx.clamp(-4000.0, 4000.0), 0.0, spring)?;
                        } else {
                            glide(holder, r.x, r.y, spring)?;
                        }
                    }
                    if news {
                        scale(&l.visual, Some(0.88), 1.0, cx.motion.bounce(), Duration::ZERO)?;
                    }
                    if fresh && !first {
                        fade(holder, Some(0.0), 1.0, cx.motion.content_in(), Duration::ZERO)?;
                        scale(&l.visual, Some(0.35), 1.0, cx.motion.bounce(), Duration::ZERO)?;
                    }
                }
            }
            live.sprite = s.clone();
            self.sprites.insert(s.key.clone(), live);
        }
        let out = cx.motion.popover();
        for (key, l) in old {
            self.drop_vel.remove(&key);
            let v: Visual = match (&l.pic, &l.dot) {
                (Some((holder, l)), _) => {
                    zoom(&l.visual, None, 0.4, out)?;
                    holder.cast()?
                }
                (_, Some(d)) => d.visual.cast()?,
                _ => continue,
            };
            fade(&v, None, 0.0, out, Duration::ZERO)?;
            self.gone.push((self.above_inner.clone(), v, Instant::now() + out));
        }
        self.out.sprites = list;
        Ok(())
    }
    /// Store release horizontal velocity in physical px/sec for one sprite so the next `sprites()`
    /// glide launches with `sheen_compose::parts::glide_vel`.
    pub fn set_drop_velocity(&mut self, key: String, vx: f32) {
        if vx.is_finite() && vx.abs() > 1e-3 {
            self.drop_vel.insert(key, vx);
        } else {
            self.drop_vel.remove(&key);
        }
    }
    /// Pause or resume the scrolling marquee text on this page, if present.
    pub fn set_marquee_paused(&self, paused: bool) -> Result<()> {
        if let Some((_, _, _, m)) = &self.marquee {
            m.set_paused(paused)?;
        }
        Ok(())
    }
    /// Returns `true` if the scrollable body is currently at/past `0.0` or `limit()`,
    /// or hit a rubber-band boundary on the latest scroll.
    pub fn at_scroll_bound(&self) -> bool {
        self.body.as_ref().is_some_and(|b| b.limit() > 0.0 && (b.hit_bound || b.scroll <= 0.0 || b.scroll >= b.limit()))
    }
    /// Put a held sprite under the pointer.
    pub fn carry(&self, key: &str, x: f32, k: f32) -> Result<()> {
        if let Some((l, s)) = self.sprites.get(key).and_then(|l| Some((l.pic.as_ref()?, &l.sprite))) {
            glide(&l.0, ((x - s.r.w / 2.0) * k).round(), (s.r.y * k).round(), None)?;
        }
        Ok(())
    }

    /// The side of a picture that is towards the edge of the screen.
    fn ground(&self, cx: &Cx, h: f32) -> f32 {
        if cx.st.cfg.bar.edge == Edge::Bottom {
            h
        } else {
            0.0
        }
    }
    /// Let a picture feel what happened to it.
    pub fn poke(&self, cx: &Cx, key: &str, p: Poke) -> Result<()> {
        let Some((_, l)) = self.sprites.get(key).and_then(|l| l.pic.as_ref()) else { return Ok(()) };
        let up = if cx.st.cfg.bar.edge == Edge::Bottom { cx.scale } else { -cx.scale };
        let v: Visual = l.visual.cast()?;
        match p {
            _ if cx.motion.reduced => Ok(()),
            Poke::Down => scale(&v, None, 0.8, cx.motion.feedback(), Duration::ZERO),
            Poke::Up => scale(&v, None, 1.0, cx.motion.bounce(), Duration::ZERO),
            Poke::Hop(_) if cx.motion.hop().is_zero() => scale(&v, None, 1.0, cx.motion.bounce(), Duration::ZERO),
            // A smaller hop takes less time.
            Poke::Hop(high) => play::hop(&v, high * up, cx.motion.hop().mul_f32((high / LEAP).sqrt().min(1.0))),
            Poke::Dip => play::dip(&v, 7.0 * up, cx.motion.bounce()),
        }
    }
    /// The pictures come out one after another, starting at the pointer. `x` is where that is on the page.
    pub fn emerge(&self, cx: &Cx, x: f32, after: Duration) -> Result<()> {
        let down = if cx.st.cfg.bar.edge == Edge::Bottom { 30.0 } else { -30.0 } * cx.scale;
        for l in self.sprites.values().filter(|l| l.sprite.magnify) {
            let Some((_, p)) = &l.pic else { continue };
            let far = (l.sprite.r.cx() - x).abs();
            let after = after + cx.motion.wave(far * 2.2);
            let on = cx.motion.emerge((1.0 - far / 400.0).max(0.0));
            go(&p.visual, h!("Offset.Y"), on.map(|_| down), 0.0, on, after)?;
            scale(&p.visual, on.map(|_| 0.3), 1.0, on, after)?;
        }
        Ok(())
    }
    /// The mark lies on its side while Start is open.
    pub fn turn(&mut self, cx: &Cx, on: bool) -> Result<()> {
        if std::mem::replace(&mut self.turned, on) == on {
            return Ok(());
        }
        match self.sprites.values().find(|l| l.sprite.draw == Drawn::Mark).and_then(|l| l.pic.as_ref()) {
            Some((_, l)) => go(&l.visual, h!("RotationAngleInDegrees"), None, if on { 90.0 } else { 0.0 }, cx.motion.panel(), Duration::ZERO),
            None => Ok(()),
        }
    }

    /// A place gives way under the finger and lights up from there; `None` when it is let go.
    pub fn press(&mut self, cx: &Cx, p: Place, at: Option<(f32, f32)>) -> Result<()> {
        let k = cx.scale;
        let down = at.is_some();
        let fb = cx.motion.feedback();
        let hover_spring = if down { fb } else { cx.motion.bounce() };
        let (frame, pressed_flag) = match p {
            Place::Chrome(_) => (self.hover.as_ref(), Some(&self.hover_pressed)),
            Place::Body(_) => (self.body.as_ref().map(|b| &b.hover), self.body.as_ref().map(|b| &b.hover_pressed)),
        };
        if let Some(f) = frame {
            let by = if down { 2.0 * k } else { 0.0 };
            f.squeeze(by, hover_spring)?;
            if let Some(flag) = pressed_flag {
                flag.set(down);
            }
            if !cx.motion.reduced {
                if down {
                    if let Some(r) = f.at() {
                        f.visual.SetCenterPoint(Vector3 { X: r.cx(), Y: r.cy(), Z: 0.0 })?;
                        scale(&f.visual, None, 0.97, fb, Duration::ZERO)?;
                    }
                } else {
                    scale(&f.visual, None, 1.0, cx.motion.bounce(), Duration::ZERO)?;
                }
            }
        }
        if down {
            if let Some(spot) = self.spot(p) {
                let (sr, role) = (spot.r, spot.role);
                match p {
                    Place::Chrome(_) => self.controls.press(sr, role, k, true, fb)?,
                    Place::Body(_) => {
                        if let Some(b) = &self.body {
                            b.controls.press(sr, role, k, true, fb)?;
                        }
                    }
                }
            }
        } else {
            self.controls.release_all(fb)?;
            if let Some(b) = &self.body {
                b.controls.release_all(fb)?;
            }
        }
        let time = cx.motion.bloom();
        let Some(((x, y), (r, q))) = at.zip(self.spot(p).and_then(|s| Some((s.r, s.glow?)))).filter(|_| !time.is_zero()) else { return Ok(()) };
        let c = cx.st.pal.glow;
        let light = c.alpha((c.a * 3.2).min(0.5));
        // Above what is painted, below what moves.
        let (host, above, x, y): (_, Visual, _, _) = match (p, &self.body) {
            (Place::Body(_), Some(b)) => (b.scroller.clone(), b.hover.visual.cast()?, x - b.area.x, y - b.area.y + b.scroll),
            _ => (self.inner.clone(), self.chrome.visual.cast()?, x, y),
        };
        let v = play::bloom(cx.gfx, px(r, k), q * k, (x * k, y * k), light, time)?;
        host.Children()?.InsertAbove(&v, &above)?;
        self.gone.push((host, v.cast()?, Instant::now() + time));
        Ok(())
    }

    /// The slider at `p` is held from now on.
    pub fn hold_slider(&self, cx: &Cx, p: Place) -> Result<()> {
        let Some(r) = self.spot(p).filter(|s| s.role == Role::Slider).map(|s| s.r) else { return Ok(()) };
        let bank = match (p, &self.body) {
            (Place::Body(_), Some(b)) => &b.controls,
            _ => &self.controls,
        };
        bank.press(r, Role::Slider, cx.scale, true, cx.motion.feedback())
    }
    /// The held slider is dragged past its end by `by` of its length, or no longer.
    pub fn pull_slider(&self, by: f32, spring: Option<Spring>) -> Result<()> {
        self.banks().try_for_each(|b| b.pull(by, spring))
    }
    pub fn drop_slider(&self, spring: Option<Spring>) -> Result<()> {
        self.banks().try_for_each(|b| b.drop_slider(spring))
    }
    fn banks(&self) -> impl Iterator<Item = &ControlBank> {
        std::iter::once(&self.controls).chain(self.body.as_ref().map(|b| &b.controls))
    }

    /// Clear any stuck pressed toggle, segment, or slider visual and reset hover visual scale to `1.0`.
    pub fn release_controls(&self, cx: &Cx) -> Result<()> {
        let fb = cx.motion.feedback();
        self.controls.release_controls(fb)?;
        if let Some(b) = &self.body {
            b.controls.release_controls(fb)?;
            if b.hover_pressed.replace(false) {
                b.hover.squeeze(0.0, fb)?;
            }
            scale(&b.hover.visual, None, 1.0, fb, Duration::ZERO)?;
        }
        if let Some(f) = &self.hover {
            if self.hover_pressed.replace(false) {
                f.squeeze(0.0, fb)?;
            }
            scale(&f.visual, None, 1.0, fb, Duration::ZERO)?;
        }
        Ok(())
    }

    pub fn levels(&self, v: &[f32; 5], time: Duration) {
        if let Some(w) = &self.wave {
            let _ = w.2.set(v, time);
        }
    }
    /// Whether one of the pictures that have come was missing here.
    fn waited(&self, st: &State) -> bool {
        let mut all = self.missing.iter().chain(self.body.iter().flat_map(|b| &b.missing));
        all.any(|k| st.arrived.contains(k))
    }
    pub fn has_wave(&self) -> bool {
        self.wave.is_some()
    }

    /// What is at a point of the page. Later spots lie on top of earlier ones.
    pub fn hit(&self, x: f32, y: f32) -> Option<Place> {
        if let Some(b) = self.body.as_ref().filter(|b| b.area.contains(x, y)) {
            let (bx, by) = (x - b.area.x, y - b.area.y + b.scroll);
            return b.out.spots.iter().rposition(|s| s.r.contains(bx, by)).map(Place::Body);
        }
        self.out.spots.iter().rposition(|s| s.r.contains(x, y)).map(Place::Chrome)
    }
    pub fn spot(&self, p: Place) -> Option<&Spot> {
        match p {
            Place::Chrome(i) => self.out.spots.get(i),
            Place::Body(i) => self.body.as_ref()?.out.spots.get(i),
        }
    }
    /// Where a spot is on the page, scrolling included.
    pub fn place(&self, p: Place) -> Option<Rect> {
        let r = self.spot(p)?.r;
        Some(match (p, &self.body) {
            (Place::Body(_), Some(b)) => r.offset(b.area.x, b.area.y - b.scroll),
            _ => r,
        })
    }
    /// Whether something in the scrolled part can be seen.
    pub fn in_view(&self, r: Rect) -> bool {
        self.body.as_ref().is_none_or(|b| r.bottom() > b.area.y + 2.0 && r.y < b.area.bottom() - 2.0)
    }
    /// All places in reading order: what is above the scrolled part, the part itself, the rest.
    pub fn order(&self) -> Vec<Place> {
        let chrome = (0..self.out.spots.len()).map(Place::Chrome);
        let Some(b) = &self.body else { return chrome.collect() };
        let (top, bottom): (Vec<_>, Vec<_>) = chrome.partition(|p| matches!(p, Place::Chrome(i) if self.out.spots[*i].r.y < b.area.y));
        top.into_iter().chain((0..b.out.spots.len()).map(Place::Body)).chain(bottom).collect()
    }
    /// The place of a field's text on the page and the size of its letters.
    pub fn edit(&self, f: Field) -> Option<(Rect, f32)> {
        let find = |o: &Out| o.edits.iter().find(|e| e.0 == f).map(|e| (e.1, e.2));
        find(&self.out).or_else(|| {
            let b = self.body.as_ref()?;
            find(&b.out).map(|(r, s)| (r.offset(b.area.x, b.area.y - b.scroll), s))
        })
    }
    /// The caret on the page, for input methods.
    pub fn caret(&self) -> Option<Rect> {
        self.out.caret.or_else(|| {
            let b = self.body.as_ref()?;
            b.out.caret.map(|r| r.offset(b.area.x, b.area.y - b.scroll))
        })
    }

    pub fn hover(&mut self, cx: &Cx, p: Option<Place>) -> Result<()> {
        let k = cx.scale;
        let (chrome_slider, body_slider) = match p.and_then(|pl| self.spot(pl).filter(|s| s.role == Role::Slider).map(|s| (pl, s.r))) {
            Some((Place::Chrome(_), r)) => (Some(r), None),
            Some((Place::Body(_), r)) => (None, Some(r)),
            None => (None, None),
        };
        self.controls.hover_slider(chrome_slider, k, cx.motion.feedback())?;
        if let Some(b) = &self.body {
            b.controls.hover_slider(body_slider, k, cx.motion.feedback())?;
        }
        let glow = p.and_then(|p| self.spot(p).and_then(|s| Some((p, s.r, s.glow?))));
        let time = cx.motion.content_in().mul_f32(0.5);
        // Responsive magnetic glide spring for hover pills across same-row buttons and same-column lists.
        let glide_spring = cx.motion.feedback().map(|s| {
            let zeta = match cx.motion.style {
                Style::Calm | Style::Crisp => 1.0,
                Style::Springy => 0.86,
                Style::Expressive => 0.76,
            };
            Spring::new(s.omega * 1.08, zeta)
        });
        let near = |f: &Frame, r: Rect| glide_spring.filter(|_| f.at().is_some_and(|a| hover_can_glide(a, r, k)));
        let fb = cx.motion.feedback();
        let mut done = [false; 2];
        match glow {
            Some((Place::Chrome(_), r, q)) => {
                if self.hover.is_none() {
                    let f = Frame::new(cx.gfx, (self.size.w, self.size.h), 0.0, cx.st.pal.glow)?;
                    self.inner.Children()?.InsertAbove(&f.visual, &self.chrome.visual)?;
                    self.hover = Some(f);
                }
                let f = self.hover.as_ref().unwrap();
                let r = px(r, k);
                if f.at() != Some(r) && self.hover_pressed.replace(false) {
                    scale(&f.visual, None, 1.0, fb, Duration::ZERO)?;
                }
                f.go(r, q * k, near(f, r), time)?;
                done[0] = true;
            }
            Some((Place::Body(_), r, q)) => {
                if let Some(b) = &self.body {
                    let r = px(r, k);
                    if b.hover.at() != Some(r) && b.hover_pressed.replace(false) {
                        scale(&b.hover.visual, None, 1.0, fb, Duration::ZERO)?;
                    }
                    b.hover.go(r, q * k, near(&b.hover, r), time)?;
                    done[1] = true;
                }
            }
            None => {}
        }
        if let Some(f) = self.hover.as_ref().filter(|_| !done[0]) {
            if self.hover_pressed.replace(false) {
                scale(&f.visual, None, 1.0, fb, Duration::ZERO)?;
            }
            f.hide(time)?;
        }
        if let Some(b) = self.body.as_ref().filter(|_| !done[1]) {
            if b.hover_pressed.replace(false) {
                scale(&b.hover.visual, None, 1.0, fb, Duration::ZERO)?;
            }
            b.hover.hide(time)?;
        }
        Ok(())
    }

    /// The frame that shows where the keyboard is.
    pub fn focus(&mut self, cx: &Cx, w: &What, p: Option<Place>) -> Result<()> {
        if let Some(f) = &self.focus {
            f.hide(Duration::ZERO)?;
        }
        if let Some(f) = self.body.as_ref().and_then(|b| b.focus.as_ref()) {
            f.hide(Duration::ZERO)?;
        }
        let Some((p, r, q)) = p.and_then(|p| self.spot(p).map(|s| (p, s.r, s.glow.unwrap_or(10.0)))) else { return Ok(()) };
        let k = cx.scale;
        let make = |w: f32, h: f32| Frame::new(cx.gfx, (w, h), (2.0 * k).round(), cx.st.pal.text);
        match p {
            Place::Chrome(_) => {
                if self.focus.is_none() {
                    let f = make(self.size.w, self.size.h)?;
                    self.inner.Children()?.InsertAtTop(&f.visual)?;
                    self.focus = Some(f);
                }
                self.focus.as_ref().unwrap().go(px(r, k), q * k, None, Duration::ZERO)
            }
            Place::Body(_) => {
                let Some(b) = &mut self.body else { return Ok(()) };
                if b.focus.is_none() {
                    let f = make(b.area.w * k, b.total * k)?;
                    b.scroller.Children()?.InsertAtTop(&f.visual)?;
                    b.focus = Some(f);
                }
                b.focus.as_ref().unwrap().go(px(r, k), q * k, None, Duration::ZERO)?;
                b.show(cx, w, r)
            }
        }
    }

    /// Bring what is selected in the scrolled part into view.
    pub fn reveal(&mut self, cx: &Cx, w: &What) -> Result<()> {
        match self.body.as_mut().and_then(|b| Some((b.out.ring?.0, b))) {
            Some((r, b)) => b.show(cx, w, r),
            None => Ok(()),
        }
    }
    /// Returns whether there was anything to scroll. The pointer may be anywhere on the page.
    pub fn scroll(&mut self, cx: &Cx, w: &What, by: f32) -> Result<bool> {
        match self.body.as_mut().filter(|b| b.limit() > 0.0) {
            Some(b) => {
                cx.st.begin_track();
                let res = b.wheel(cx, w, by).map(|_| true);
                self.topics |= cx.st.take_track();
                res
            }
            None => Ok(false),
        }
    }
    /// Live window thumbnails declared in chrome or visible inside a scrolled body.
    pub fn thumbs(&self) -> Vec<(isize, Rect)> {
        let mut out = self.out.thumbs.clone();
        if let Some(b) = &self.body {
            for &(h, r) in &b.out.thumbs {
                let shifted = r.offset(b.area.x, b.area.y - b.scroll);
                if shifted.bottom() > b.area.y + 2.0 && shifted.y < b.area.bottom() - 2.0 {
                    out.push((h, shifted));
                }
            }
        }
        out
    }
    pub fn any_stale(&self) -> bool {
        self.chrome.stale()
            || self.controls.any_stale()
            || self.body.as_ref().is_some_and(|b| b.controls.any_stale() || b.strips.values().any(|l| l.stale()))
            || self.sprites.values().any(|l| l.pic.as_ref().is_some_and(|(_, p)| p.stale()))
    }

    fn leave(&self, time: Duration) -> Result<()> {
        fade(&self.inner, None, 0.0, time, Duration::ZERO)?;
        fade(&self.above_inner, None, 0.0, time, Duration::ZERO)
    }
    fn remove(&mut self, glass: &Glass) {
        self.clear_blur();
        let _ = glass.content.Children().and_then(|c| c.Remove(&self.root));
        let _ = glass.above.Children().and_then(|c| c.Remove(&self.above));
    }
    fn tick(&mut self, now: Instant) -> Option<Instant> {
        // Touching the compositor without need would wake this thread again, forever.
        if self.blur_until.is_some_and(|t| now >= t) {
            self.clear_blur();
        }
        self.gone.retain(|(host, v, t)| {
            if now >= *t {
                let _ = host.Children().and_then(|c| c.Remove(v));
            }
            now < *t
        });
        let chrome_gc = self.controls.gc(now);
        let body_gc = self.body.as_mut().and_then(|b| b.tick(now));
        self.gone.iter().map(|g| g.2).chain(self.blur_until).chain(chrome_gc).chain(body_gc).min()
    }
}

pub struct Surface {
    pub what: What,
    key: views::Key,
    /// State topics read during the last paint of this surface.
    pub topics: u64,
    /// The list under the chrome changed since anyone asked: places have new numbers.
    pub swapped: bool,
    pub glass: Glass,
    pub page: Page,
    old: Vec<(Page, Instant)>,
    /// Where it is or is heading, in units of the interface.
    pub rect: Rect,
}

impl Surface {
    /// `anchor`: the point that stays while the glass grows.
    pub fn new(cx: &Cx, style: &GlassStyle, overlay: (f32, f32), what: &What, r: Rect, anchor: (f32, f32)) -> Result<Surface> {
        let glass = Glass::new(cx.gfx, overlay, cx.lens, cx.scale.round().max(1.0))?;
        if matches!(what, What::Menu(_)) {
            glass.over()?;
        }
        glass.style(style, &cx.st.pal)?;
        glass.set_anchor(anchor.0, anchor.1)?;
        let mut s = Surface { what: what.clone(), key: views::key(cx.st, what), topics: 0, swapped: false, page: Page::new(cx, &glass)?, glass, old: vec![], rect: r };
        s.glass.move_to(s.shape(cx, r), None)?;
        s.page.paint(cx, &s.glass, what, r, false)?;
        s.topics = s.page.topics;
        Ok(s)
    }
    fn shape(&self, cx: &Cx, r: Rect) -> Shape {
        Shape { rect: px(r, cx.scale), radius: views::radius(&self.what, r.h) * cx.scale }
    }
    /// Show `what` at `r`. Paints only when `dirty` touches what is shown.
    pub fn update(&mut self, cx: &Cx, what: &What, r: Rect, dirty: u64, spring: Option<Spring>) -> Result<()> {
        let key = views::key(cx.st, what);
        let mut change = views::change(&self.key, &key);
        let other = self.what != *what;
        if change == views::Change::InPlace && other && !views::flows(&self.what, what) {
            change = views::Change::Page;
        }
        let dir = views::transition_dir(&self.what, what, &self.key, &key);
        // A panel that grows out of the bar, not one that changes a little.
        let opens = r.h > self.rect.h * 1.8 && r.h > 120.0;
        let k = cx.scale;
        self.what = what.clone();
        let sized = (px(r, k).w, px(r, k).h) != (self.page.size.w, self.page.size.h);
        if change == views::Change::Content {
            // The chrome is painted again where it stands; only the list cross-fades and slides directionally.
            self.key = key;
            self.swapped = true;
            self.page.paint_dir(cx, &self.glass, what, r, true, dir)?;
            self.topics = self.page.topics;
        } else if change == views::Change::Page {
            self.key = key;
            let ring = self.page.ring.as_ref().and_then(|f| f.at());
            let mut next = Page::new(cx, &self.glass)?;
            // The selection frame crosses over from the old page.
            if let Some(at) = ring {
                let next_px = px(r, k);
                let f = Frame::new(cx.gfx, (next_px.w, next_px.h), (2.0 * k).round(), cx.st.pal.accent)?;
                f.go(at, 12.0 * k, None, Duration::ZERO)?;
                next.inner.Children()?.InsertAtTop(&f.visual)?;
                next.size = next_px;
                self.glass.pin(&next.root, next.size.w, next.size.h)?;
                self.glass.pin(&next.above, next.size.w, next.size.h)?;
                next.inner.SetSize(Vector2 { X: next.size.w, Y: next.size.h })?;
                next.above_inner.SetSize(Vector2 { X: next.size.w, Y: next.size.h })?;
                next.ring = Some(f);
            }
            next.paint_dir(cx, &self.glass, what, r, false, 0)?;
            let (out, into) = (cx.motion.content_out(), cx.motion.content_in());
            let overlap_delay = if opens && !cx.motion.reduced {
                if cx.motion.slow_mo {
                    Duration::from_millis(100)
                } else {
                    Duration::from_millis(25)
                }
            } else {
                Duration::ZERO
            };
            let in_delay = out.mul_f32(0.5).max(overlap_delay);
            let (ax, ay) = self.glass.anchor();
            if !into.is_zero() {
                for v in [&next.inner, &next.above_inner] {
                    fade(v, Some(0.0), 1.0, into, in_delay)?;
                    if !cx.motion.reduced {
                        // It opens up together with the glass.
                        v.SetCenterPoint(Vector3 { X: next.size.w * ax, Y: next.size.h * ay, Z: 0.0 })?;
                        zoom(v, Some(0.95), 1.0, into * 3)?;
                    }
                }
            }
            if !cx.motion.reduced {
                let slide_spring = cx.motion.panel().or(cx.motion.effects());
                if dir != 0 {
                    for v in [&next.inner, &next.above_inner] {
                        go(v, h!("Offset.X"), Some(dir as f32 * 22.0 * k), 0.0, slide_spring, in_delay)?;
                    }
                }
                if opens {
                    let edge_dy = if ay >= 0.5 { 12.0 * k } else { -12.0 * k };
                    for v in [&next.inner, &next.above_inner] {
                        go(v, h!("Offset.Y"), Some(edge_dy), 0.0, slide_spring, overlap_delay)?;
                    }
                }
                if self.glass.blur_bridge() && !into.is_zero() {
                    if let Ok(vis) = next.inner.cast::<Visual>() {
                        if blur_dissolve(&vis, 4.5, 0.0, into, in_delay).unwrap_or(false) {
                            next.blur_until = Some(Instant::now() + in_delay + into + Duration::from_millis(25));
                        }
                    }
                }
            }
            let was = std::mem::replace(&mut self.page, next);
            was.leave(out)?;
            if !cx.motion.reduced {
                if dir != 0 {
                    for v in [&was.inner, &was.above_inner] {
                        go(v, h!("Offset.X"), None, -(dir as f32) * 22.0 * k, cx.motion.effects(), Duration::ZERO)?;
                    }
                }
                if self.glass.blur_bridge() && !out.is_zero() {
                    if let Ok(vis) = was.inner.cast::<Visual>() {
                        let _ = blur_dissolve(&vis, 0.0, 4.5, out, Duration::ZERO);
                    }
                }
            }
            self.old.push((was, Instant::now() + out));
            self.topics = self.page.topics;
        } else if sized || other || self.page.any_stale() || dirty & self.topics != 0 || dirty & views::topic::ARRIVED != 0 && self.page.waited(cx.st) {
            self.page.paint(cx, &self.glass, what, r, false)?;
            self.topics = self.page.topics;
        }
        self.rect = r;
        self.glass.move_to(self.shape(cx, r), spring)?;
        if opens && spring.is_some() {
            self.glass.gleam(k, cx.motion.gleam(), cx.motion.content_out())?;
        }
        Ok(())
    }
    /// Colours or sizes changed: start over, without a transition.
    pub fn redo(&mut self, cx: &Cx, style: &GlassStyle) -> Result<()> {
        self.glass.recover(style, &cx.st.pal)?;
        for (mut p, _) in self.old.drain(..) {
            p.remove(&self.glass);
        }
        let mut next = Page::new(cx, &self.glass)?;
        next.paint(cx, &self.glass, &self.what, self.rect, false)?;
        if let (Some(b), Some(old)) = (&mut next.body, &self.page.body) {
            b.resume(cx, &self.what, old.scroll)?;
        }
        self.topics = next.topics;
        std::mem::replace(&mut self.page, next).remove(&self.glass);
        Ok(())
    }
    /// A point of the overlay as a point of the page, if it is on this glass.
    pub fn local(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        self.rect.contains(x, y).then_some((x - self.rect.x, y - self.rect.y))
    }
    pub fn tick(&mut self, now: Instant) -> Option<Instant> {
        let glass = &self.glass;
        self.old.retain_mut(|(p, t)| {
            if now >= *t {
                p.remove(glass);
            }
            now < *t
        });
        let a = self.glass.tick(now).ok().flatten();
        let b = self.page.tick(now);
        self.old.iter().map(|o| o.1).chain(a).chain(b).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strips_meet_without_sharing_a_pixel() {
        for screen in [1.0, 1.25, 1.5, 1.75, 2.0, 2.25, 3.0] {
            for size in [0.88, 1.0, 1.14, 1.3] {
                let k: f32 = screen * size;
                for i in 0..20 {
                    let (y, h) = strip(i, 1e5, k);
                    let next = strip(i + 1, 1e5, k).0;
                    assert_eq!((y * k).round() + (h * k).ceil(), (next * k).round(), "strip {i} at {k}");
                    assert!(((y * k) - (y * k).round()).abs() < 0.01);
                }
            }
        }
    }

    #[test]
    fn rubber_band_overscroll_math_is_concave_bounded_and_spring_calibrated() {
        // Zero, negative, and NaN inputs safely return 0.
        assert_eq!(rubber_band_offset(0.0, 1.0), 0.0);
        assert_eq!(rubber_band_offset(-40.0, 1.5), 0.0);
        assert_eq!(rubber_band_offset(f32::NAN, 1.0), 0.0);
        assert_eq!(rubber_band_offset(50.0, 0.0), 0.0);
        assert_eq!(rubber_band_offset(50.0, f32::NAN), 0.0);

        // Exact half-saturation at d = 72 DIP and strict monotonic cap below 38 * scale.
        for scale in [1.0f32, 1.5, 2.0] {
            let max_over = 38.0 * scale;
            let at_72 = rubber_band_offset(72.0, scale);
            assert!((at_72 - max_over * 0.5).abs() < 1e-4, "expected {} at d=72, got {at_72}", max_over * 0.5);
            let d1 = rubber_band_offset(24.0, scale);
            let d2 = rubber_band_offset(96.0, scale);
            let d3 = rubber_band_offset(5000.0, scale);
            assert!(d1 > 0.0 && d1 < d2 && d2 < d3 && d3 < max_over, "monotonicity violated at scale={scale}: {d1}, {d2}, {d3} < {max_over}");
        }

        // Analytical impulse-velocity calibration reaches the exact rubber-band peak on Spring::new(22.0, 0.78).
        let snap = rubber_band_spring(Motion::default());
        assert_eq!(snap, Spring::new(22.0, 0.78));
        let target_over = rubber_band_offset(92.0, 1.5);
        let v0 = target_over * snap.omega * rubber_band_velocity_gain();
        let peak = (0..400).map(|i| snap.sample(0.0, v0, 0.0, i as f32 * 0.0005).0).fold(0.0f32, f32::max);
        assert!((peak - target_over).abs() < 0.05, "calibrated peak {peak} diverged from {target_over}");
        // Settles cleanly back to 0.0.
        assert!(snap.sample(0.0, v0, 0.0, 1.0).0.abs() < 1e-3);
    }

    #[test]
    fn page_contracts_work_with_compositor_controls_and_odometer() {
        std::thread::spawn(|| {
            use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT};
            let opts = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
            let _dq = unsafe { CreateDispatcherQueueController(opts) }.expect("dq");
            let gfx = Gfx::new().expect("gfx");
            let lens = Lens::new(&gfx).expect("lens");
            let style = GlassStyle::new(&gfx, sheen_compose::Backdrop::Solid, 1.0, 0.5).expect("style");
            let look = sheen_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false, accent: None, text: 1.0, contrast: None };
            let mut st = State::new(Default::default(), look);
            st.stats.cpu = 0.48;
            let ctx = Ctx { apps: 4, monitor: 1, w: 1280.0, h: 800.0 };
            let cx = Cx { gfx: &gfx, st: &st, motion: Motion::default(), ctx, scale: 1.0, lens: &lens };

            // Bar CPU island emits composited Odometer visual.
            let mut cpu_surf = Surface::new(&cx, &style, (1280.0, 800.0), &What::Island(sheen_core::config::Island::Cpu), rect(0.0, 0.0, 140.0, 40.0), (0.5, 1.0)).expect("cpu surface");
            assert!(!cpu_surf.page.controls.odometers.is_empty(), "composited CPU island should host live Odometer");
            assert!(!cpu_surf.page.at_scroll_bound());
            cpu_surf.page.set_marquee_paused(true).expect("marquee pause no-op");
            cpu_surf.page.set_drop_velocity("app1".into(), 640.0);
            assert!(cpu_surf.page.drop_vel.contains_key("app1"));
            let _ = cpu_surf.tick(Instant::now() + Duration::from_secs(2));

            // Settings page hosts composited ToggleVisuals & PillIndicators in scrollable Body, and reports scroll bounds.
            let mut settings_surf = Surface::new(&cx, &style, (1280.0, 800.0), &What::Settings(crate::state::Page::Look), rect(100.0, 100.0, 880.0, 620.0), (0.5, 0.5)).expect("settings surface");
            let body = settings_surf.page.body.as_ref().expect("settings body");
            assert!(body.limit() > 0.0);
            assert!(!body.controls.toggles.is_empty(), "Settings Look should host composited ToggleVisuals");
            assert!(!body.controls.segments.is_empty(), "Settings Look should host composited PillIndicators");
            assert!(!body.controls.sliders.is_empty(), "Settings Look should host composited SliderVisuals");

            // At top (scroll == 0.0): scrolling up hits rubber-band bound without repainting strips.
            assert!(settings_surf.page.at_scroll_bound());
            assert!(settings_surf.page.scroll(&cx, &What::Settings(crate::state::Page::Look), -92.0).expect("rubber band top"));
            assert!(settings_surf.page.at_scroll_bound());

            // Scrolling down into the middle clears bound; directional Settings tab switch succeeds cleanly.
            assert!(settings_surf.page.scroll(&cx, &What::Settings(crate::state::Page::Look), 180.0).expect("scroll down"));
            assert!(!settings_surf.page.at_scroll_bound());

            // P1-11: release_controls clears pressed controls & resets hover scale cleanly.
            if let Some(idx) = settings_surf.page.body.as_ref().unwrap().out.spots.iter().position(|s| matches!(s.role, Role::Toggle(_))) {
                let place = Place::Body(idx);
                let r = settings_surf.page.spot(place).unwrap().r;
                settings_surf.page.hover(&cx, Some(place)).expect("hover toggle");
                settings_surf.page.press(&cx, place, Some((r.cx(), r.cy()))).expect("press toggle");
                assert!(settings_surf.page.body.as_ref().unwrap().controls.pressed_toggle.borrow().is_some());
                assert!(settings_surf.page.body.as_ref().unwrap().hover_pressed.get());
                settings_surf.page.release_controls(&cx).expect("release_controls");
                assert!(settings_surf.page.body.as_ref().unwrap().controls.pressed_toggle.borrow().is_none());
                assert!(!settings_surf.page.body.as_ref().unwrap().hover_pressed.get());
            }

            // A held slider gives at its ends while it is pulled past them, and springs back when it is let go.
            if let Some(idx) = settings_surf.page.body.as_ref().unwrap().out.spots.iter().position(|s| s.role == Role::Slider) {
                let raw = |s: &Surface| s.page.body.as_ref().unwrap().controls.sliders.values().map(|l| l.visual.raw_value()).fold((1.0f32, 0.0f32), |(a, b), v| (a.min(v), b.max(v)));
                settings_surf.page.pull_slider(0.4, cx.motion.effects()).expect("nothing is held yet");
                assert!(raw(&settings_surf).1 <= 1.0);
                settings_surf.page.hold_slider(&cx, Place::Body(idx)).expect("hold");
                settings_surf.page.pull_slider(0.4, cx.motion.effects()).expect("pull right");
                assert!((raw(&settings_surf).1 - 1.4).abs() < 1e-3);
                settings_surf.page.pull_slider(-0.3, cx.motion.effects()).expect("pull left");
                assert!((raw(&settings_surf).0 + 0.3).abs() < 1e-3);
                settings_surf.page.drop_slider(cx.motion.effects()).expect("drop");
                let (least, most) = raw(&settings_surf);
                assert!(least >= 0.0 && most <= 1.0);
                assert!(settings_surf.page.body.as_ref().unwrap().controls.pressed_slider.borrow().is_none());
            }

            // P2-8: Page::inner uses ContainerVisual when blur_bridge == false and LayerVisual when true.
            assert!(!cpu_surf.glass.blur_bridge());
            assert!(cpu_surf.page.inner.cast::<LayerVisual>().is_err(), "blur_bridge=false should not allocate LayerVisual for Page::inner");
            cpu_surf.glass.set_blur_bridge(true);
            let blur_page = Page::new(&cx, &cpu_surf.glass).expect("blur_bridge page");
            assert!(blur_page.inner.cast::<LayerVisual>().is_ok(), "blur_bridge=true should allocate LayerVisual for Page::inner");

            settings_surf.update(&cx, &What::Settings(crate::state::Page::Bar), rect(100.0, 100.0, 880.0, 620.0), 0, cx.motion.panel()).expect("directional tab switch");
            assert!(settings_surf.swapped);
        })
        .join()
        .expect("surface contracts test panicked");
    }

    #[test]
    fn hover_can_glide_rejects_overlapping_parent_child_and_section_leaps() {
        let k = 1.25;
        // Overlapping parent/child spots must NEVER glide (prevents collapse/explosion glitches).
        assert!(!hover_can_glide(rect(0.0, 0.0, 360.0 * k, 50.0 * k), rect(320.0 * k, 11.0 * k, 28.0 * k, 28.0 * k), k)); // Home row <-> delete
        assert!(!hover_can_glide(rect(0.0, 0.0, 172.0 * k, 62.0 * k), rect(139.0 * k, 0.0, 33.0 * k, 62.0 * k), k)); // Quick wide tile <-> chevron
        assert!(!hover_can_glide(rect(0.0, 0.0, 352.0 * k, 40.0 * k), rect(312.0 * k, 7.0 * k, 26.0 * k, 26.0 * k), k)); // Quick Sound row <-> favorite/hide
        assert!(!hover_can_glide(rect(0.0, 0.0, 320.0 * k, 46.0 * k), rect(280.0 * k, 10.0 * k, 26.0 * k, 26.0 * k), k)); // Pill <-> media button

        // Separated Settings section headers (36 DIP gap >= 20 DIP limit) must NOT leap.
        assert!(!hover_can_glide(rect(0.0, 0.0, 520.0 * k, 56.0 * k), rect(0.0, 92.0 * k, 520.0 * k, 56.0 * k), k));

        // Adjacent compatible siblings DO glide smoothly.
        assert!(hover_can_glide(rect(0.0, 0.0, 38.0 * k, 34.0 * k), rect(42.0 * k, 0.0, 38.0 * k, 34.0 * k), k)); // Bar app icons
        assert!(hover_can_glide(rect(0.0, 0.0, 80.0 * k, 28.0 * k), rect(83.0 * k, 0.0, 110.0 * k, 28.0 * k), k)); // Segmented cells
        assert!(hover_can_glide(rect(0.0, 0.0, 520.0 * k, 56.0 * k), rect(0.0, 58.0 * k, 520.0 * k, 56.0 * k), k));
        // Adjacent Settings rows
    }

    #[test]
    fn wheel_touchpad_non_acceleration_and_continuous_boundary_impulse() {
        // Precision touchpad sub-notch packets (< 45 DIP every 10 ms) must never build streak.
        let mut streak = 0.0;
        for _ in 0..20 {
            streak = next_wheel_streak(streak, 12.0, 0.010, true);
            assert_eq!(streak, 0.0, "touchpad sub-notch delta must not amplify wheel_streak");
        }
        // Discrete mouse wheel notches (92 DIP within 180 ms) build streak cleanly and reset on reversal or pause.
        let s1 = next_wheel_streak(0.0, 92.0, 0.060, true);
        let s2 = next_wheel_streak(s1, 92.0, 0.060, true);
        assert!(s1 > 0.25 && s2 > s1 && s2 <= 1.4);
        assert_eq!(next_wheel_streak(s2, -92.0, 0.040, false), 0.0);
        assert_eq!(next_wheel_streak(s2, 92.0, 0.250, true), 0.0);

        // Continuous boundary overscroll impulse decays exponentially and stays strictly bounded.
        let snap = rubber_band_spring(Motion::default());
        let (ex1, v1) = boundary_overscroll_impulse(0.0, 92.0, 1.0, 1.0, snap, 1.0);
        assert!((ex1 - 92.0).abs() < 1e-4 && v1 > 0.0);
        // Immediate touchpad follow-up (12 ms, 10 DIP): smaller incremental impulse than fresh hit, never teleports.
        let (ex2, v2) = boundary_overscroll_impulse(ex1, 10.0, 0.012, 1.0, snap, 1.0);
        assert!(ex2 < ex1 + 10.0 && ex2 > ex1 * 0.85);
        assert!(v2 >= 0.0 && v2 < v1 * 0.25, "repeated touchpad boundary hit should add small continuous impulse: v1={v1}, v2={v2}");
        // After long pause (0.5 s), prior excess decays strongly.
        let (ex3, v3) = boundary_overscroll_impulse(ex2, 92.0, 0.5, 1.0, snap, 1.0);
        assert!(ex3 < 100.0 && v3 > v2);
    }

    #[test]
    fn body_control_soft_edge_fade_matches_strip_ramps() {
        let (view, total, soft) = (500.0, 1200.0, 26.0);
        // At scroll == 0: top control stays 100% opaque; bottom edge fades approaching view.
        assert_eq!(body_control_fade_opacity(10.0, 34.0, 0.0, view, total, soft), 1.0);
        assert!((body_control_fade_opacity(475.0, 499.0, 0.0, view, total, soft) - (13.0 / 26.0)).abs() < 1e-4);

        // Mid-scroll (-100): controls in top 26px zone and bottom 26px zone fade smoothly to 0.
        assert_eq!(body_control_fade_opacity(10.0, 34.0, -100.0, view, total, soft), 0.0);
        assert!((body_control_fade_opacity(101.0, 125.0, -100.0, view, total, soft) - (13.0 / 26.0)).abs() < 1e-4);
        assert_eq!(body_control_fade_opacity(250.0, 274.0, -100.0, view, total, soft), 1.0);
        assert!((body_control_fade_opacity(575.0, 599.0, -100.0, view, total, soft) - (13.0 / 26.0)).abs() < 1e-4);

        // At bottom (offset_y == -(total - view) == -700): bottom-most control stays 100% opaque!
        assert_eq!(body_control_fade_opacity(1166.0, 1190.0, -700.0, view, total, soft), 1.0);

        // Non-scrollable body (total <= view): always 100% opaque.
        assert_eq!(body_control_fade_opacity(4.0, 28.0, 0.0, 500.0, 400.0, soft), 1.0);
    }
}
