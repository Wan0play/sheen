//! Small things that move on top of painted content. The compositor runs all of them; once
//! started they cost the program nothing. Sizes are physical pixels.
use crate::gfx::{Gfx, Layer};
use crate::glass::{audio_envelope, ease, fade, go, go_vel, put, span, ui_color};
use crate::painter::{Align, TextStyle};
use sheen_motion::Spring;
use sheen_shapes::color::Color;
use sheen_shapes::{rect, Rect};
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::TypedEventHandler;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

fn v2(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}
fn v3(x: f32, y: f32) -> Vector3 {
    Vector3 { X: x, Y: y, Z: 0.0 }
}

/// Alpha-composite `top` over `bottom` in straight sRGB.
fn blend_over(top: Color, bottom: Color) -> Color {
    let ta = top.a.clamp(0.0, 1.0);
    let ba = bottom.a.clamp(0.0, 1.0);
    let out_a = ta + ba * (1.0 - ta);
    if out_a <= 1e-5 {
        return Color::BLACK.alpha(0.0);
    }
    let mix = |tc: f32, bc: f32| ((tc * ta + bc * ba * (1.0 - ta)) / out_a).clamp(0.0, 1.0);
    Color { r: mix(top.r, bottom.r), g: mix(top.g, bottom.g), b: mix(top.b, bottom.b), a: out_a }
}

/// Move a visual to a place, on a spring or at once.
pub fn glide(v: &impl Interface, x: f32, y: f32, on: Option<Spring>) -> Result<()> {
    glide_vel(v, x, y, 0.0, 0.0, on)
}

/// Move a visual to `(x, y)` with initial velocity `(vx, vy)` px/s handed off to the spring.
pub fn glide_vel(v: &impl Interface, x: f32, y: f32, vx: f32, vy: f32, on: Option<Spring>) -> Result<()> {
    let v: Visual = v.cast()?;
    match on {
        Some(s) => {
            go_vel(&v, h!("Offset.X"), None, x, vx, Some(s), Duration::ZERO)?;
            go_vel(&v, h!("Offset.Y"), None, y, vy, Some(s), Duration::ZERO)
        }
        None => {
            v.SetOffset(v3(x, y))?;
            put(&v, h!("Offset.X"), x)?;
            put(&v, h!("Offset.Y"), y)
        }
    }
}

/// A rounded outline or highlight that glides from place to place.
pub struct Frame {
    pub visual: ShapeVisual,
    geo: CompositionRoundedRectangleGeometry,
    shape: CompositionSpriteShape,
    line: f32,
    at: Cell<Option<Rect>>,
    radius: Cell<f32>,
    base_col: Cell<Color>,
    sheen: Cell<Option<Color>>,
}

impl Frame {
    /// `line`: thickness of the outline; 0 for a filled highlight.
    pub fn new(gfx: &Gfx, area: (f32, f32), line: f32, col: Color) -> Result<Frame> {
        let c = &gfx.compositor;
        let visual = c.CreateShapeVisual()?;
        visual.SetSize(v2(area.0, area.1))?;
        visual.SetOpacity(0.0)?;
        let geo = c.CreateRoundedRectangleGeometry()?;
        let shape = c.CreateSpriteShapeWithGeometry(&geo)?;
        if line > 0.0 {
            shape.SetStrokeThickness(line)?;
        }
        visual.Shapes()?.Append(&shape)?;
        let f = Frame { visual, geo, shape, line, at: Cell::new(None), radius: Cell::new(0.0), base_col: Cell::new(col), sheen: Cell::new(None) };
        f.color(gfx, col)?;
        Ok(f)
    }
    pub fn color(&self, gfx: &Gfx, col: Color) -> Result<()> {
        self.base_col.set(col);
        self.apply_brush(gfx)
    }
    /// Add a subtle vertical top-edge highlight sheen over the frame fill/stroke (pass an alpha-0 color to clear).
    pub fn set_sheen(&self, gfx: &Gfx, top_sheen: Color) -> Result<()> {
        self.sheen.set((top_sheen.a > 1e-4).then_some(top_sheen));
        self.apply_brush(gfx)
    }
    fn apply_brush(&self, gfx: &Gfx) -> Result<()> {
        let col = self.base_col.get();
        let brush: CompositionBrush = match self.sheen.get() {
            Some(top) => {
                let c = &gfx.compositor;
                let g = c.CreateLinearGradientBrush()?;
                g.SetStartPoint(v2(0.0, 0.0))?;
                g.SetEndPoint(v2(0.0, 1.0))?;
                let top_hi = blend_over(top, col);
                let mid_hi = blend_over(top.alpha(top.a * 0.25), col);
                for (at, stop_col) in [(0.0, top_hi), (0.28, mid_hi), (1.0, col)] {
                    g.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(at, ui_color(stop_col))?)?;
                }
                g.cast()?
            }
            None => gfx.compositor.CreateColorBrushWithColor(ui_color(col))?.cast()?,
        };
        if self.line > 0.0 {
            self.shape.SetStrokeBrush(&brush)
        } else {
            self.shape.SetFillBrush(&brush)
        }
    }
    pub fn at(&self) -> Option<Rect> {
        self.at.get()
    }
    /// Glides when it is already showing, otherwise appears in place.
    pub fn go(&self, r: Rect, radius: f32, on: Option<Spring>, time: Duration) -> Result<()> {
        let i = self.line / 2.0;
        let a = r.inset(i, i);
        let q = (radius - i).max(0.0).min(a.w / 2.0).min(a.h / 2.0);
        let was = self.at.replace(Some(r));
        let was_q = self.radius.replace(q);
        if was == Some(r) && (was_q - q).abs() < 1e-3 {
            return Ok(());
        }
        match on.filter(|_| was.is_some()) {
            Some(k) => self.shape_to(a, q, k)?,
            None => {
                self.geo.SetOffset(v2(a.x, a.y))?;
                self.geo.SetSize(v2(a.w, a.h))?;
                self.geo.SetCornerRadius(v2(q, q))?;
                Self::parts(a, q).into_iter().try_for_each(|(n, v)| put(&self.geo, n, v))?;
            }
        }
        if was.is_none() {
            fade(&self.visual, None, 1.0, time, Duration::ZERO)?;
        }
        Ok(())
    }
    fn shape_to(&self, a: Rect, q: f32, on: Spring) -> Result<()> {
        Self::parts(a, q).into_iter().try_for_each(|(n, v)| go(&self.geo, n, None, v, Some(on), Duration::ZERO))
    }
    fn parts(a: Rect, q: f32) -> [(&'static HSTRING, f32); 6] {
        [(h!("Offset.X"), a.x), (h!("Offset.Y"), a.y), (h!("Size.X"), a.w), (h!("Size.Y"), a.h), (h!("CornerRadius.X"), q), (h!("CornerRadius.Y"), q)]
    }
    /// Draw in by `by` under a finger, and out again with 0.
    pub fn squeeze(&self, by: f32, on: Option<Spring>) -> Result<()> {
        let i = self.line / 2.0 + by;
        match (self.at.get(), on) {
            (Some(r), Some(s)) => {
                let a = r.inset(i, i);
                let q = (self.radius.get() - by).max(0.0).min(a.w / 2.0).min(a.h / 2.0);
                self.shape_to(a, q, s)
            }
            _ => Ok(()),
        }
    }
    pub fn hide(&self, time: Duration) -> Result<()> {
        if self.at.take().is_some() {
            fade(&self.visual, None, 0.0, time, Duration::ZERO)?;
        }
        Ok(())
    }
}

/// Raised segmented-control pill indicator with a subtle top highlight rim that morphs smoothly
/// between uneven tabs on a single shared geometry (zero idle CPU, zero body/rim desync).
pub struct PillIndicator {
    pub visual: ShapeVisual,
    geo: CompositionRoundedRectangleGeometry,
    fill_shape: CompositionSpriteShape,
    rim_shape: CompositionSpriteShape,
    at: Cell<Option<Rect>>,
    radius: Cell<f32>,
    squeezed: Cell<bool>,
}

impl PillIndicator {
    pub fn new(gfx: &Gfx, area: (f32, f32), fill: Color, top_sheen: Color) -> Result<PillIndicator> {
        let c = &gfx.compositor;
        let visual = c.CreateShapeVisual()?;
        visual.SetSize(v2(area.0.max(0.0), area.1.max(0.0)))?;
        visual.SetOpacity(0.0)?;
        let geo = c.CreateRoundedRectangleGeometry()?;
        let fill_shape = c.CreateSpriteShapeWithGeometry(&geo)?;
        let rim_shape = c.CreateSpriteShapeWithGeometry(&geo)?;
        rim_shape.SetStrokeThickness(1.0)?;
        let shapes = visual.Shapes()?;
        shapes.Append(&fill_shape)?;
        shapes.Append(&rim_shape)?;
        let pill = PillIndicator { visual, geo, fill_shape, rim_shape, at: Cell::new(None), radius: Cell::new(0.0), squeezed: Cell::new(false) };
        pill.set_colors(gfx, fill, top_sheen)?;
        Ok(pill)
    }
    pub fn set_colors(&self, gfx: &Gfx, fill: Color, top_sheen: Color) -> Result<()> {
        let c = &gfx.compositor;
        let body = c.CreateLinearGradientBrush()?;
        body.SetStartPoint(v2(0.0, 0.0))?;
        body.SetEndPoint(v2(0.0, 1.0))?;
        let top_col = blend_over(top_sheen.alpha(top_sheen.a * 0.45), fill);
        for (at, col) in [(0.0, top_col), (0.35, fill), (1.0, fill)] {
            body.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(at, ui_color(col))?)?;
        }
        self.fill_shape.SetFillBrush(&body)?;

        let rim = c.CreateLinearGradientBrush()?;
        rim.SetStartPoint(v2(0.0, 0.0))?;
        rim.SetEndPoint(v2(0.0, 1.0))?;
        for (at, col) in [(0.0, top_sheen), (0.5, top_sheen.alpha(top_sheen.a * 0.25)), (1.0, top_sheen.alpha(top_sheen.a * 0.12))] {
            rim.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(at, ui_color(col))?)?;
        }
        self.rim_shape.SetStrokeBrush(&rim)
    }
    pub fn at(&self) -> Option<Rect> {
        self.at.get()
    }
    pub fn go(&self, r: Rect, radius: f32, on: Option<Spring>, time: Duration) -> Result<()> {
        let a = r.inset(0.5, 0.5);
        let q = (radius - 0.5).max(0.0).min(a.w / 2.0).min(a.h / 2.0);
        let was = self.at.replace(Some(r));
        let was_q = self.radius.replace(q);
        if was == Some(r) && (was_q - q).abs() < 1e-3 {
            return Ok(());
        }
        self.squeezed.set(false);
        match on.filter(|_| was.is_some()) {
            Some(s) => {
                for (n, v) in Frame::parts(a, q) {
                    go(&self.geo, n, None, v, Some(s), Duration::ZERO)?;
                }
            }
            None => {
                self.geo.SetOffset(v2(a.x, a.y))?;
                self.geo.SetSize(v2(a.w, a.h))?;
                self.geo.SetCornerRadius(v2(q, q))?;
                for (n, v) in Frame::parts(a, q) {
                    put(&self.geo, n, v)?;
                }
            }
        }
        if was.is_none() {
            fade(&self.visual, None, 1.0, time, Duration::ZERO)?;
        }
        Ok(())
    }
    pub fn squeeze(&self, by: f32, on: Option<Spring>) -> Result<()> {
        let squeezing = by.is_finite() && by.abs() > 1e-4;
        if !squeezing && !self.squeezed.get() {
            return Ok(());
        }
        let Some(r) = self.at.get() else {
            self.squeezed.set(false);
            return Ok(());
        };
        self.squeezed.set(squeezing);
        let by = if squeezing { by } else { 0.0 };
        let a = r.inset(0.5 + by, 0.5 + by);
        let q = (self.radius.get() - by).max(0.0).min(a.w / 2.0).min(a.h / 2.0);
        match on {
            Some(s) => {
                for (n, v) in Frame::parts(a, q) {
                    go(&self.geo, n, None, v, Some(s), Duration::ZERO)?;
                }
            }
            None => {
                self.geo.SetOffset(v2(a.x, a.y))?;
                self.geo.SetSize(v2(a.w, a.h))?;
                self.geo.SetCornerRadius(v2(q, q))?;
                for (n, v) in Frame::parts(a, q) {
                    put(&self.geo, n, v)?;
                }
            }
        }
        Ok(())
    }
    pub fn hide(&self, time: Duration) -> Result<()> {
        self.squeezed.set(false);
        if self.at.take().is_some() {
            fade(&self.visual, None, 0.0, time, Duration::ZERO)?;
        }
        Ok(())
    }
}

/// Pure formula matching `ToggleVisual`'s GPU `ExpressionAnimation` clamping `(left, width)`
/// strictly inside `[pad, tw - pad]` for any spring center `cx` and stretch width `w`.
#[cfg(test)]
pub(crate) fn toggle_thumb_clamped(cx: f32, w: f32, pad: f32, tw: f32) -> (f32, f32) {
    let max_w = (tw - pad * 2.0).max(2.0);
    let w_eff = w.clamp(2.0, max_w);
    let max_x = (tw - pad - w_eff).max(pad);
    let left = (cx - w_eff * 0.5).clamp(pad, max_x);
    (left, w_eff)
}

/// GPU-composited toggle switch: rounded pill track with smooth color crossfade and a thumb
/// that glides on a spring with M3 Expressive horizontal stretch-on-travel clamped inside the pill.
/// Zero idle CPU.
pub struct ToggleVisual {
    pub visual: ContainerVisual,
    track_vis: ShapeVisual,
    track_geo: CompositionRoundedRectangleGeometry,
    track_brush: CompositionColorBrush,
    thumb_vis: ShapeVisual,
    thumb_geo: CompositionRoundedRectangleGeometry,
    thumb_props: CompositionPropertySet,
    thumb_brush: CompositionColorBrush,
    rect: Cell<Rect>,
    on: Cell<bool>,
    pressed: Cell<bool>,
    on_col: Cell<Color>,
    off_col: Cell<Color>,
    thumb_col: Cell<Color>,
}

impl ToggleVisual {
    pub fn new(gfx: &Gfx, r: Rect, on: bool, on_col: Color, off_col: Color, thumb_col: Color) -> Result<ToggleVisual> {
        let c = &gfx.compositor;
        let rw = if r.w.is_finite() { r.w.max(4.0) } else { 36.0 };
        let rh = if r.h.is_finite() { r.h.max(4.0) } else { 20.0 };
        let rx = if r.x.is_finite() { r.x } else { 0.0 };
        let ry = if r.y.is_finite() { r.y } else { 0.0 };
        let r = rect(rx, ry, rw, rh);

        let visual = c.CreateContainerVisual()?;
        visual.SetOffset(v3(r.x, r.y))?;
        visual.SetSize(v2(r.w, r.h))?;

        let track_vis = c.CreateShapeVisual()?;
        track_vis.SetSize(v2(r.w, r.h))?;
        let track_geo = c.CreateRoundedRectangleGeometry()?;
        track_geo.SetSize(v2(r.w, r.h))?;
        track_geo.SetCornerRadius(v2(r.h * 0.5, r.h * 0.5))?;
        let track_brush = c.CreateColorBrushWithColor(ui_color(if on { on_col } else { off_col }))?;
        let track_shape = c.CreateSpriteShapeWithGeometry(&track_geo)?;
        track_shape.SetFillBrush(&track_brush)?;
        track_vis.Shapes()?.Append(&track_shape)?;

        let thumb_vis = c.CreateShapeVisual()?;
        thumb_vis.SetSize(v2(r.w, r.h))?;
        let thumb_geo = c.CreateRoundedRectangleGeometry()?;
        let thumb_brush = c.CreateColorBrushWithColor(ui_color(thumb_col))?;
        let thumb_shape = c.CreateSpriteShapeWithGeometry(&thumb_geo)?;
        thumb_shape.SetFillBrush(&thumb_brush)?;
        thumb_vis.Shapes()?.Append(&thumb_shape)?;

        let thumb_props = c.CreatePropertySet()?;
        for n in [h!("x"), h!("w"), h!("h"), h!("pad"), h!("tw")] {
            thumb_props.InsertScalar(n, 0.0)?;
        }

        let kids = visual.Children()?;
        kids.InsertAtTop(&track_vis)?;
        kids.InsertAtTop(&thumb_vis)?;

        let t = ToggleVisual {
            visual,
            track_vis,
            track_geo,
            track_brush,
            thumb_vis,
            thumb_geo,
            thumb_props,
            thumb_brush,
            rect: Cell::new(r),
            on: Cell::new(on),
            pressed: Cell::new(false),
            on_col: Cell::new(on_col),
            off_col: Cell::new(off_col),
            thumb_col: Cell::new(thumb_col),
        };
        t.snap_thumb()?;

        // Bind thumb_geo Offset & Size via PropertySet expressions so center spring (`p.x`) and
        // stretch pulse (`p.w`) can never overflow or shear against either pill end at any speed.
        const W_EFF: &str = "Clamp(p.w, 2.0, Max(2.0, p.tw - p.pad * 2.0))";
        let off_expr = c.CreateExpressionAnimationWithExpression(&HSTRING::from(format!("Vector2(Clamp(p.x - {W_EFF} * 0.5, p.pad, Max(p.pad, p.tw - p.pad - {W_EFF})), p.pad)")))?;
        off_expr.SetReferenceParameter(h!("p"), &t.thumb_props)?;
        t.thumb_geo.StartAnimation(h!("Offset"), &off_expr)?;

        let sz_expr = c.CreateExpressionAnimationWithExpression(&HSTRING::from(format!("Vector2({W_EFF}, p.h)")))?;
        sz_expr.SetReferenceParameter(h!("p"), &t.thumb_props)?;
        t.thumb_geo.StartAnimation(h!("Size"), &sz_expr)?;

        Ok(t)
    }

    /// Returns `(center_x, pad, width, height)` for the thumb in track-local coordinates.
    fn thumb_metrics(&self, on: bool, pressed: bool) -> (f32, f32, f32, f32) {
        let r = self.rect.get();
        let pad = (r.h * 0.14).round().clamp(1.0, (r.h * 0.35).max(1.0));
        let d = (r.h - pad * 2.0).max(2.0);
        let max_w = (r.w - pad * 2.0).max(2.0);
        let w = if pressed { (d * 1.28).min(max_w) } else { d.min(max_w) };
        let cx = if on { (r.w - pad - w * 0.5).max(pad + w * 0.5) } else { pad + w * 0.5 };
        (cx, pad, w, d)
    }

    fn snap_thumb(&self) -> Result<()> {
        let r = self.rect.get();
        let (cx, pad, w, h) = self.thumb_metrics(self.on.get(), self.pressed.get());
        let q = h * 0.5;
        self.thumb_geo.SetCornerRadius(v2(q, q))?;
        for (n, v) in [(h!("pad"), pad), (h!("tw"), r.w), (h!("h"), h), (h!("x"), cx), (h!("w"), w)] {
            self.thumb_props.InsertScalar(n, v)?;
            put(&self.thumb_props, n, v)?;
        }
        Ok(())
    }

    pub fn is_on(&self) -> bool {
        self.on.get()
    }

    pub fn set_rect(&self, r: Rect) -> Result<()> {
        if !r.x.is_finite() || !r.y.is_finite() || !r.w.is_finite() || !r.h.is_finite() || r.w <= 0.0 || r.h <= 0.0 {
            return Ok(());
        }
        let prev = self.rect.replace(r);
        self.visual.SetOffset(v3(r.x, r.y))?;
        if (prev.w - r.w).abs() < 1e-3 && (prev.h - r.h).abs() < 1e-3 {
            return Ok(());
        }
        self.visual.SetSize(v2(r.w, r.h))?;
        self.track_vis.SetSize(v2(r.w, r.h))?;
        self.thumb_vis.SetSize(v2(r.w, r.h))?;
        self.track_geo.SetSize(v2(r.w, r.h))?;
        self.track_geo.SetCornerRadius(v2(r.h * 0.5, r.h * 0.5))?;
        self.snap_thumb()
    }

    pub fn set_colors(&self, on_col: Color, off_col: Color, thumb_col: Color) -> Result<()> {
        let is_on = self.on.get();
        let prev_active = if is_on { self.on_col.get() } else { self.off_col.get() };
        let next_active = if is_on { on_col } else { off_col };
        let prev_thumb = self.thumb_col.get();
        self.on_col.set(on_col);
        self.off_col.set(off_col);
        self.thumb_col.set(thumb_col);
        // Only call SetColor on track_brush when the active track color actually changed so an
        // in-flight "Color" KeyFrameAnimation is never terminated by a thumb-only color update.
        if prev_active != next_active {
            self.track_brush.SetColor(ui_color(next_active))?;
        }
        if prev_thumb != thumb_col {
            self.thumb_brush.SetColor(ui_color(thumb_col))?;
        }
        Ok(())
    }

    /// Toggle state on or off. Glides thumb center on `spring` with pill-clamped M3 Expressive
    /// stretch-on-travel and crossfades the track color on the GPU thread (scaled to spring speed);
    /// snaps instantly when `spring` is `None`.
    pub fn set(&self, on: bool, spring: Option<Spring>) -> Result<()> {
        if self.on.replace(on) == on {
            return Ok(());
        }
        let target_col = if on { self.on_col.get() } else { self.off_col.get() };
        let (cx, pad, tw, th) = self.thumb_metrics(on, self.pressed.get());
        match spring {
            Some(s) => {
                let c = self.visual.Compositor()?;
                let dur_scale = (25.0 / s.omega.max(1.0)).clamp(0.5, 6.0);
                // Track color smooth crossfade scaled to spring speed (dilates cleanly in slow_mo).
                let ca = c.CreateColorKeyFrameAnimation()?;
                ca.InsertKeyFrameWithEasingFunction(1.0, ui_color(target_col), &ease(&c)?)?;
                ca.SetDuration(span(Duration::from_millis((140.0 * dur_scale).round().max(1.0) as u64)))?;
                self.track_brush.StartAnimation(h!("Color"), &ca)?;

                // Spring-gliding thumb center (`p.x`), clamped symmetrically inside track ends.
                go(&self.thumb_props, h!("x"), None, cx, Some(s), Duration::ZERO)?;

                // M3 Expressive horizontal stretch-on-travel pulse (`p.w`, pure GPU keyframe).
                let r = self.rect.get();
                let max_w = (r.w - pad * 2.0).max(tw);
                let stretch_w = (th * 1.46).min(max_w);
                let sa = c.CreateScalarKeyFrameAnimation()?;
                let out_ease = c.CreateCubicBezierEasingFunction(v2(0.18, 0.0), v2(0.0, 1.0))?;
                sa.InsertKeyFrame(0.0, tw)?;
                sa.InsertKeyFrameWithEasingFunction(0.30, stretch_w, &out_ease)?;
                sa.InsertKeyFrameWithEasingFunction(1.0, tw, &out_ease)?;
                sa.SetDuration(span(Duration::from_millis((230.0 * dur_scale).round().max(1.0) as u64)))?;
                self.thumb_props.StartAnimation(h!("w"), &sa)?;
                Ok(())
            }
            None => {
                let _ = self.track_brush.StopAnimation(h!("Color"));
                self.track_brush.SetColor(ui_color(target_col))?;
                self.snap_thumb()
            }
        }
    }

    /// Tactile M3 press expand/contract on the thumb.
    pub fn set_pressed(&self, pressed: bool, spring: Option<Spring>) -> Result<()> {
        if self.pressed.replace(pressed) == pressed {
            return Ok(());
        }
        let (cx, _, tw, _) = self.thumb_metrics(self.on.get(), pressed);
        match spring {
            Some(s) => {
                go(&self.thumb_props, h!("x"), None, cx, Some(s), Duration::ZERO)?;
                go(&self.thumb_props, h!("w"), None, tw, Some(s), Duration::ZERO)
            }
            None => self.snap_thumb(),
        }
    }
}

/// Concave logarithmic rubber-band stretch for slider overscroll past `0.0` or `1.0`.
/// Returns a value in `[0.0, max_stretch)` that grows smoothly with diminishing returns.
pub(crate) fn slider_rubber_band(overshoot: f32, max_stretch: f32) -> f32 {
    if !overshoot.is_finite() || overshoot <= 0.0 || !max_stretch.is_finite() || max_stretch <= 0.0 {
        return 0.0;
    }
    let u = (overshoot * 3.5).ln_1p();
    max_stretch * (u / (1.0 + u))
}

const SLIDER_PAD_X: f32 = 16.0;
const SLIDER_PAD_Y: f32 = 18.0;

/// GPU-composited slider: rounded pill track + spring-gliding fill bar + subtle vertical
/// press-breathing expansion (`+2px` default) + logarithmic rubber-band stretch past `0.0`/`1.0`.
pub struct SliderVisual {
    pub visual: ContainerVisual,
    track_vis: ShapeVisual,
    track_geo: CompositionRoundedRectangleGeometry,
    track_brush: CompositionColorBrush,
    fill_vis: ShapeVisual,
    fill_geo: CompositionRoundedRectangleGeometry,
    fill_brush: CompositionColorBrush,
    rect: Cell<Rect>,
    value: Cell<f32>,
    pressed: Cell<bool>,
    expand: Cell<f32>,
}

impl SliderVisual {
    pub fn new(gfx: &Gfx, r: Rect, value: f32, track_col: Color, fill_col: Color) -> Result<SliderVisual> {
        let c = &gfx.compositor;
        let rw = if r.w.is_finite() { r.w.max(4.0) } else { 120.0 };
        let rh = if r.h.is_finite() { r.h.max(2.0) } else { 6.0 };
        let rx = if r.x.is_finite() { r.x } else { 0.0 };
        let ry = if r.y.is_finite() { r.y } else { 0.0 };
        let r = rect(rx, ry, rw, rh);
        let value = if value.is_finite() { value } else { 0.0 };

        let visual = c.CreateContainerVisual()?;
        visual.SetOffset(v3(r.x, r.y))?;
        visual.SetSize(v2(r.w, r.h))?;

        // Pad ShapeVisual bounds so vertical press-breathing and horizontal overscroll rubber-band
        // stretch are never implicitly clipped flat by ShapeVisual's [0..Size] viewport.
        let padded_off = v3(-SLIDER_PAD_X, -SLIDER_PAD_Y);
        let padded_sz = v2(r.w + SLIDER_PAD_X * 2.0, r.h + SLIDER_PAD_Y * 2.0);

        let track_vis = c.CreateShapeVisual()?;
        track_vis.SetOffset(padded_off)?;
        track_vis.SetSize(padded_sz)?;
        let track_geo = c.CreateRoundedRectangleGeometry()?;
        let track_brush = c.CreateColorBrushWithColor(ui_color(track_col))?;
        let track_shape = c.CreateSpriteShapeWithGeometry(&track_geo)?;
        track_shape.SetFillBrush(&track_brush)?;
        track_vis.Shapes()?.Append(&track_shape)?;

        let fill_vis = c.CreateShapeVisual()?;
        fill_vis.SetOffset(padded_off)?;
        fill_vis.SetSize(padded_sz)?;
        let fill_geo = c.CreateRoundedRectangleGeometry()?;
        let fill_brush = c.CreateColorBrushWithColor(ui_color(fill_col))?;
        let fill_shape = c.CreateSpriteShapeWithGeometry(&fill_geo)?;
        fill_shape.SetFillBrush(&fill_brush)?;
        fill_vis.Shapes()?.Append(&fill_shape)?;

        let kids = visual.Children()?;
        kids.InsertAtTop(&track_vis)?;
        kids.InsertAtTop(&fill_vis)?;

        let s =
            SliderVisual { visual, track_vis, track_geo, track_brush, fill_vis, fill_geo, fill_brush, rect: Cell::new(r), value: Cell::new(value), pressed: Cell::new(false), expand: Cell::new(2.0) };
        s.apply_layout(None)?;
        Ok(s)
    }

    /// Logical clamped slider value in `[0.0, 1.0]`.
    pub fn value(&self) -> f32 {
        self.value.get().clamp(0.0, 1.0)
    }

    /// Raw value including any overscroll below `0.0` or above `1.0`.
    pub fn raw_value(&self) -> f32 {
        self.value.get()
    }

    /// Configure vertical press-breathing expansion in physical pixels (default `2.0`).
    pub fn set_expand(&self, px: f32) {
        if px.is_finite() {
            self.expand.set(px.clamp(0.0, 16.0));
        }
    }

    pub fn set_colors(&self, track_col: Color, fill_col: Color) -> Result<()> {
        self.track_brush.SetColor(ui_color(track_col))?;
        self.fill_brush.SetColor(ui_color(fill_col))
    }

    pub fn set_rect(&self, r: Rect) -> Result<()> {
        if !r.x.is_finite() || !r.y.is_finite() || !r.w.is_finite() || !r.h.is_finite() || r.w <= 0.0 || r.h <= 0.0 {
            return Ok(());
        }
        let prev = self.rect.replace(r);
        self.visual.SetOffset(v3(r.x, r.y))?;
        if (prev.w - r.w).abs() < 1e-3 && (prev.h - r.h).abs() < 1e-3 {
            return Ok(());
        }
        let padded_off = v3(-SLIDER_PAD_X, -SLIDER_PAD_Y);
        let padded_sz = v2(r.w + SLIDER_PAD_X * 2.0, r.h + SLIDER_PAD_Y * 2.0);
        self.visual.SetSize(v2(r.w, r.h))?;
        self.track_vis.SetOffset(padded_off)?;
        self.track_vis.SetSize(padded_sz)?;
        self.fill_vis.SetOffset(padded_off)?;
        self.fill_vis.SetSize(padded_sz)?;
        self.apply_layout(None)
    }

    /// Update slider value. Values in `0.0..=1.0` glide the fill bar; values `< 0.0` or `> 1.0`
    /// engage logarithmic rubber-band stretch along the overscrolled end.
    pub fn set_value(&self, value: f32, spring: Option<Spring>) -> Result<()> {
        let value = if value.is_finite() { value.clamp(-2.0, 3.0) } else { 0.0 };
        if (self.value.replace(value) - value).abs() < 1e-4 {
            return Ok(());
        }
        self.apply_layout(spring)
    }

    /// Engage or release subtle vertical press-breathing expansion (`+2px` default).
    pub fn set_pressed(&self, pressed: bool, spring: Option<Spring>) -> Result<()> {
        if self.pressed.replace(pressed) == pressed {
            return Ok(());
        }
        self.apply_layout(spring)
    }

    fn layout_geometry(&self) -> (Rect, Rect, f32) {
        let r = self.rect.get();
        let raw = self.value.get();
        let max_stretch = (r.w * 0.08).clamp(4.0, 14.0);
        let stretch_r = if raw > 1.0 { slider_rubber_band(raw - 1.0, max_stretch) } else { 0.0 };
        let stretch_l = if raw < 0.0 { slider_rubber_band(-raw, max_stretch) } else { 0.0 };
        let extra_h = if self.pressed.get() { self.expand.get() } else { 0.0 };
        let h = r.h + extra_h;
        let y = (r.h - h) * 0.5;
        let q = h * 0.5;

        let track_x = -stretch_l;
        let track_w = r.w + stretch_l + stretch_r;
        let clamped = raw.clamp(0.0, 1.0);
        let fill_w = if clamped <= 1e-4 {
            0.0
        } else if raw > 1.0 {
            r.w + stretch_r
        } else {
            (h + (r.w - h) * clamped).min(r.w).max(0.0)
        };
        (rect(track_x, y, track_w, h), rect(track_x, y, fill_w, h), q)
    }

    fn apply_layout(&self, spring: Option<Spring>) -> Result<()> {
        let (track_r, fill_r, q) = self.layout_geometry();
        let track_r = track_r.offset(SLIDER_PAD_X, SLIDER_PAD_Y);
        let fill_r = fill_r.offset(SLIDER_PAD_X, SLIDER_PAD_Y);
        let track_q = q.min(track_r.w * 0.5);
        let fill_q = q.min(fill_r.w * 0.5);
        for (geo, a, rad) in [(&self.track_geo, track_r, track_q), (&self.fill_geo, fill_r, fill_q)] {
            match spring {
                Some(s) => {
                    for (n, v) in Frame::parts(a, rad) {
                        go(geo, n, None, v, Some(s), Duration::ZERO)?;
                    }
                }
                None => {
                    geo.SetOffset(v2(a.x, a.y))?;
                    geo.SetSize(v2(a.w, a.h))?;
                    geo.SetCornerRadius(v2(rad, rad))?;
                    for (n, v) in Frame::parts(a, rad) {
                        put(geo, n, v)?;
                    }
                }
            }
        }
        Ok(())
    }
}

/// Bars that dance to the music with asymmetric studio audio physics (punchy attack, gravitational release).
pub struct Wave {
    pub visual: ShapeVisual,
    props: CompositionPropertySet,
    shapes: Vec<CompositionSpriteShape>,
    prev: Cell<[f32; 5]>,
}
const BAR: [&HSTRING; 5] = [h!("a"), h!("b"), h!("c"), h!("d"), h!("e")];

impl Wave {
    pub fn new(gfx: &Gfx, r: Rect, col: Color) -> Result<Wave> {
        let c = &gfx.compositor;
        let visual = c.CreateShapeVisual()?;
        visual.SetSize(v2(r.w, r.h))?;
        visual.SetOffset(v3(r.x, r.y))?;
        let props = c.CreatePropertySet()?;
        let step = r.w / BAR.len() as f32;
        let w = (step * 0.62).round().max(2.0);
        let mut shapes = vec![];
        for (i, n) in BAR.iter().enumerate() {
            props.InsertScalar(n, 0.0)?;
            let geo = c.CreateRoundedRectangleGeometry()?;
            geo.SetCornerRadius(v2(w / 2.0, w / 2.0))?;
            let x = (i as f32 * step + (step - w) / 2.0).round();
            let tall = format!("({w} + ({} - {w}) * p.{n})", r.h);
            for (name, e) in [(h!("Size"), format!("Vector2({w}, {tall})")), (h!("Offset"), format!("Vector2({x}, ({} - {tall}) / 2)", r.h))] {
                let e = c.CreateExpressionAnimationWithExpression(&HSTRING::from(e))?;
                e.SetReferenceParameter(h!("p"), &props)?;
                geo.StartAnimation(name, &e)?;
            }
            let s = c.CreateSpriteShapeWithGeometry(&geo)?;
            visual.Shapes()?.Append(&s)?;
            shapes.push(s);
        }
        let w = Wave { visual, props, shapes, prev: Cell::new([0.0; 5]) };
        w.color(gfx, col)?;
        Ok(w)
    }
    pub fn color(&self, gfx: &Gfx, col: Color) -> Result<()> {
        let b = gfx.compositor.CreateColorBrushWithColor(ui_color(col))?;
        self.shapes.iter().try_for_each(|s| s.SetFillBrush(&b))
    }
    /// Loudness of each bar, 0–1. Rising bars attack fast (`<= 38ms` cubic ease-out);
    /// falling bars release smoothly (`>= 170ms` gravitational ease).
    pub fn set(&self, levels: &[f32; 5], time: Duration) -> Result<()> {
        let c = self.props.Compositor()?;
        let old = self.prev.get();
        let mut next = [0.0f32; 5];
        let attack_ease = c.CreateCubicBezierEasingFunction(v2(0.12, 0.92), v2(0.22, 1.0))?;
        let release_ease = c.CreateCubicBezierEasingFunction(v2(0.25, 0.1), v2(0.25, 1.0))?;
        let linear = c.CreateLinearEasingFunction()?;
        for (i, (n, v)) in BAR.iter().zip(levels).enumerate() {
            let clamped = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
            next[i] = clamped;
            if (clamped - old[i]).abs() < 1e-4 {
                continue;
            }
            let (dur, rising) = audio_envelope(old[i], clamped, time);
            let a = c.CreateScalarKeyFrameAnimation()?;
            if time.is_zero() {
                a.InsertKeyFrameWithEasingFunction(1.0, clamped, &linear)?;
            } else if rising {
                a.InsertKeyFrameWithEasingFunction(1.0, clamped, &attack_ease)?;
            } else {
                a.InsertKeyFrameWithEasingFunction(1.0, clamped, &release_ease)?;
            }
            a.SetDuration(span(dur))?;
            self.props.StartAnimation(n, &a)?;
        }
        self.prev.set(next);
        Ok(())
    }
}

/// A line of text too long for its place, passing by with soft edges, C1 ease-in/out ramps,
/// and hover-friendly pause/resume.
pub struct Marquee {
    pub visual: SpriteVisual,
    text: Layer,
    _mask: Layer,
    distance: f32,
    rest_secs: f32,
    go_secs: f32,
    paused: Cell<bool>,
}
impl Marquee {
    pub fn new(gfx: &Rc<Gfx>, r: Rect, scale: f32, text: &str, style: TextStyle) -> Result<Marquee> {
        Self::new_themed(gfx, r, scale, text, style, true)
    }

    /// Create a scrolling marquee using DirectWrite text rendering tuned for `dark_glass`
    /// (`true` for light text on dark glass, `false` for dark text on light glass).
    pub fn new_themed(gfx: &Rc<Gfx>, r: Rect, scale: f32, text: &str, style: TextStyle, dark_glass: bool) -> Result<Marquee> {
        let c = &gfx.compositor;
        // The edge on the left lies before the text, so its first letter is whole at rest.
        const SOFT: f32 = 8.0;
        let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
        let r = rect(r.x - SOFT * scale, r.y, r.w + SOFT * scale, r.h);
        let one = gfx.shared.measure(text, style.size, style.weight, None).0.ceil() + 36.0;
        let (w, h) = (r.w / scale, r.h / scale);
        let line = gfx.layer()?;
        line.paint(one + w, h, scale, |p| {
            p.set_dark_glass(dark_glass);
            p.text(text, rect(SOFT, 0.0, one, h), style);
            p.text(text, rect(SOFT + one, 0.0, one, h), style);
        })?;
        let mask = gfx.layer()?;
        mask.paint(w, h, scale, |p| {
            let white = Color::WHITE;
            let stops = marquee_stops(w, SOFT, white);
            p.fill_gradient(p.area(), 0.0, &stops, true)
        })?;
        let b = c.CreateMaskBrush()?;
        b.SetSource(line.brush())?;
        b.SetMask(mask.brush())?;
        let visual = c.CreateSpriteVisual()?;
        visual.SetSize(v2(r.w, r.h))?;
        visual.SetOffset(v3(r.x, r.y))?;
        visual.SetBrush(&b)?;
        let m = Marquee { visual, text: line, _mask: mask, distance: (one * scale).round(), rest_secs: 3.0, go_secs: (one / 32.0).max(0.25), paused: Cell::new(false) };
        m.start_loop()?;
        Ok(m)
    }

    fn start_loop(&self) -> Result<()> {
        let c = self.visual.Compositor()?;
        let a = c.CreateScalarKeyFrameAnimation()?;
        let linear = c.CreateLinearEasingFunction()?;
        // Quadratic ease-in / ease-out with exact C1 velocity match into the linear cruise segment.
        let ease_in = c.CreateCubicBezierEasingFunction(v2(0.5, 0.0), v2(1.0, 1.0))?;
        let ease_out = c.CreateCubicBezierEasingFunction(v2(0.0, 0.0), v2(0.5, 1.0))?;
        let total = self.rest_secs + self.go_secs;
        let t_rest = (self.rest_secs / total).clamp(0.05, 0.85);
        let travel = 1.0 - t_rest;
        const RAMP: f32 = 0.14;
        let t_in = t_rest + travel * RAMP;
        let t_out = 1.0 - travel * RAMP;
        let d_ramp = self.distance * (0.5 * RAMP / (1.0 - RAMP));
        a.InsertKeyFrame(0.0, 0.0)?;
        a.InsertKeyFrameWithEasingFunction(t_rest, 0.0, &linear)?;
        a.InsertKeyFrameWithEasingFunction(t_in, -d_ramp, &ease_in)?;
        a.InsertKeyFrameWithEasingFunction(t_out, -(self.distance - d_ramp), &linear)?;
        a.InsertKeyFrameWithEasingFunction(1.0, -self.distance, &ease_out)?;
        a.SetDuration(span(Duration::from_secs_f32(total)))?;
        a.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
        self.text.brush().StartAnimation(h!("Offset.X"), &a)
    }

    pub fn is_paused(&self) -> bool {
        self.paused.get()
    }

    /// Pause or resume scrolling in place using `AnimationController::Pause`/`Resume` (zero
    /// teleport back to `0.0`). Falls back to `StopAnimation`/`start_loop` only if the controller
    /// is unavailable. Updates `is_paused()` only on success.
    pub fn set_paused(&self, paused: bool) -> Result<()> {
        if self.paused.get() == paused {
            return Ok(());
        }
        let res = match self.text.brush().TryGetAnimationController(h!("Offset.X")) {
            Ok(ctrl) => {
                if paused {
                    ctrl.Pause()
                } else {
                    ctrl.Resume()
                }
            }
            Err(_) => {
                if paused {
                    self.text.brush().StopAnimation(h!("Offset.X"))
                } else {
                    self.start_loop()
                }
            }
        };
        if res.is_ok() {
            self.paused.set(paused);
        }
        res
    }
}

/// Let a strip of scrolled content fade out at the edges of its view instead of being cut off.
/// `scroller` moves the strips, `y` is the strip's place on it, `view` and `total` are heights.
pub fn soft_edges(gfx: &Gfx, strip: &Layer, scroller: &Visual, y: f32, view: f32, total: f32, soft: f32) -> Result<()> {
    if view <= 0.0 {
        return Ok(());
    }
    let c = &gfx.compositor;
    let g = c.CreateLinearGradientBrush()?;
    g.SetMappingMode(CompositionMappingMode::Absolute)?;
    g.SetStartPoint(v2(0.0, 0.0))?;
    g.SetEndPoint(v2(0.0, view))?;
    let expr = |e: String| -> Result<ExpressionAnimation> {
        let e = c.CreateExpressionAnimationWithExpression(&HSTRING::from(e))?;
        e.SetReferenceParameter(h!("s"), scroller)?;
        Ok(e)
    };
    let soft = clamped_soft(view, soft);
    // Nothing fades at an end that has been reached.
    let top = format!("Clamp(-s.Offset.Y, 0, {soft}) / {view}");
    let bottom = format!("1 - Clamp({total} - {view} + s.Offset.Y, 0, {soft}) / {view}");
    for (a, at) in [(0.0, None), (1.0, Some(top)), (1.0, Some(bottom)), (0.0, None)] {
        let last = g.ColorStops()?.Size()? == 3;
        let s = c.CreateColorGradientStopWithOffsetAndColor(last as u8 as f32, ui_color(Color::WHITE.alpha(a)))?;
        if let Some(e) = at {
            s.StartAnimation(h!("Offset"), &expr(e)?)?;
        }
        g.ColorStops()?.Append(&s)?;
    }
    g.StartAnimation(h!("Offset"), &expr(format!("Vector2(0, -s.Offset.Y - {y})"))?)?;
    let b = c.CreateMaskBrush()?;
    b.SetSource(strip.brush())?;
    b.SetMask(&g)?;
    strip.visual.SetBrush(&b)
}

pub(crate) fn marquee_stops(w: f32, soft: f32, white: Color) -> [(f32, Color); 4] {
    let lead = (soft / w.max(1.0)).min(0.89);
    [(0.0, white.alpha(0.0)), (lead, white), (0.9, white), (1.0, white.alpha(0.0))]
}

pub(crate) fn clamped_soft(view: f32, soft: f32) -> f32 {
    if view <= 0.0 || !view.is_finite() || !soft.is_finite() {
        return 0.0;
    }
    soft.clamp(0.0, view * 0.49)
}

/// Whether a caret going from `a` to `b` stays on its line. Lines are little more than a caret apart.
fn same_line(a: Rect, b: Rect) -> bool {
    (b.y - a.y).abs() < b.h.max(1.0) * 0.5
}

/// The gliding, organically breathing caret in a text field.
pub struct Caret {
    pub visual: SpriteVisual,
    prev: Cell<Option<Rect>>,
    slow_mo: Cell<bool>,
}
impl Caret {
    pub fn new(gfx: &Gfx, col: Color) -> Result<Caret> {
        let visual = gfx.compositor.CreateSpriteVisual()?;
        visual.SetBrush(&gfx.compositor.CreateColorBrushWithColor(ui_color(col))?)?;
        Ok(Caret { visual, prev: Cell::new(None), slow_mo: Cell::new(false) })
    }
    /// Last placed rectangle (used to detect same-line glide vs line jump).
    pub fn prev(&self) -> Option<Rect> {
        self.prev.get()
    }
    /// Forget the previous position so the next placement snaps cleanly without gliding.
    pub fn reset(&self) {
        self.prev.set(None);
    }
    /// Every move starts the breathing cycle over, gliding smoothly across the same line.
    pub fn place(&self, r: Rect) -> Result<()> {
        self.place_smooth(r, true)
    }
    /// Place the caret at `r`. When `smooth` is `true` and moving on the same line, glides `Offset.X/Y` on a critically damped spring
    /// (`omega=56.0, zeta=1.0`) instead of teleporting.
    pub fn place_smooth(&self, r: Rect, smooth: bool) -> Result<()> {
        self.place_spring(r, smooth.then_some(Spring::new(56.0, 1.0)), false)
    }
    /// Place the caret at `r` with explicit `spring` (pass `None` under reduced motion) and
    /// `slow_mo` breathing dilation (4× cycle duration when `true`). Unchanged rects on unrelated
    /// repaints are a complete no-op so neither `Offset` springs nor the breathing cycle restart.
    pub fn place_spring(&self, r: Rect, spring: Option<Spring>, slow_mo: bool) -> Result<()> {
        if !r.x.is_finite() || !r.y.is_finite() || !r.w.is_finite() || !r.h.is_finite() {
            return Ok(());
        }
        let prev = self.prev.get();
        let slow_changed = self.slow_mo.replace(slow_mo) != slow_mo;
        if prev == Some(r) && !slow_changed {
            return Ok(());
        }
        self.prev.set(Some(r));
        let (tx, ty) = (r.x.round(), r.y.round());
        let (tw, th) = (r.w.max(1.0).round(), r.h.max(1.0).round());
        let pos_changed = prev.is_none_or(|p| (p.x.round() - tx).abs() > 0.5 || (p.y.round() - ty).abs() > 0.5);
        if pos_changed {
            let same_line = prev.is_some_and(|p| same_line(p, r));
            match spring.filter(|_| same_line) {
                Some(s) => {
                    go(&self.visual, h!("Offset.X"), None, tx, Some(s), Duration::ZERO)?;
                    go(&self.visual, h!("Offset.Y"), None, ty, Some(s), Duration::ZERO)?;
                }
                None => {
                    self.visual.SetOffset(v3(tx, ty))?;
                    put(&self.visual, h!("Offset.X"), tx)?;
                    put(&self.visual, h!("Offset.Y"), ty)?;
                }
            }
        }
        self.visual.SetSize(v2(tw, th))?;
        let c = self.visual.Compositor()?;
        let a = c.CreateScalarKeyFrameAnimation()?;
        let linear = c.CreateLinearEasingFunction()?;
        let ease_out = c.CreateCubicBezierEasingFunction(v2(0.22, 0.61), v2(0.36, 1.0))?;
        let ease_in = c.CreateCubicBezierEasingFunction(v2(0.42, 0.0), v2(1.0, 1.0))?;
        // Organic breathing curve: solid 1.0 until 0.42, ease-out to 0.0 at 0.60,
        // hold 0.0 until 0.80, ease-in to 1.0 at 1.0 (~1060ms total, 4× in slow_mo).
        a.InsertKeyFrame(0.0, 1.0)?;
        a.InsertKeyFrameWithEasingFunction(0.42, 1.0, &linear)?;
        a.InsertKeyFrameWithEasingFunction(0.60, 0.0, &ease_out)?;
        a.InsertKeyFrameWithEasingFunction(0.80, 0.0, &linear)?;
        a.InsertKeyFrameWithEasingFunction(1.0, 1.0, &ease_in)?;
        let dur_ms = if slow_mo { 1060 * 4 } else { 1060 };
        a.SetDuration(span(Duration::from_millis(dur_ms)))?;
        a.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
        self.visual.StartAnimation(h!("Opacity"), &a)
    }
}

/// How far the pointer reaches: icons near it grow, and light falls on the glass around it. One per screen.
/// Tracks cursor coordinates 1:1 with zero latency (no COM animation churn at 500–1000 Hz mouse polling)
/// while smoothing magnification enter/exit via `strength_spring` and spotlight intensity via `shine`.
pub struct Lens {
    pub props: CompositionPropertySet,
    lit: Cell<bool>,
    strength_k: Cell<f32>,
}
impl Lens {
    pub fn new(gfx: &Gfx) -> Result<Lens> {
        let props = gfx.compositor.CreatePropertySet()?;
        props.InsertScalar(h!("x"), 0.0)?;
        props.InsertScalar(h!("k"), 0.0)?;
        for n in [h!("lx"), h!("ly"), h!("lk")] {
            props.InsertScalar(n, 0.0)?;
        }
        Ok(Lens { props, lit: Cell::new(false), strength_k: Cell::new(0.0) })
    }
    /// Let a visual centred at `x` (in the lens' coordinates) grow up to `max` times.
    pub fn attach(&self, v: &Visual, reach: f32, max: f32) -> Result<()> {
        let reach = if reach.is_finite() { reach.max(1.0) } else { 1.0 };
        let c = v.Compositor()?;
        let near = "Max(0, 1 - Abs(this.Target.Offset.X + this.Target.Size.X / 2 - l.x) / r)";
        let e = c.CreateExpressionAnimationWithExpression(&HSTRING::from(format!("Vector3(1 + l.k * m * {near} * {near} * (3 - 2 * {near}), 1 + l.k * m * {near} * {near} * (3 - 2 * {near}), 1)")))?;
        e.SetReferenceParameter(h!("l"), &self.props)?;
        e.SetScalarParameter(h!("r"), reach)?;
        e.SetScalarParameter(h!("m"), max - 1.0)?;
        v.StartAnimation(h!("Scale"), &e)
    }
    /// Whether dock magnification is currently active (`strength > 0`).
    pub fn is_warm(&self) -> bool {
        self.strength_k.get() > 1e-4
    }
    /// Current target dock magnification strength `k`.
    pub fn strength_value(&self) -> f32 {
        self.strength_k.get()
    }
    /// Whether the pointer light is currently lit.
    pub fn is_lit(&self) -> bool {
        self.lit.get()
    }
    /// Track pointer horizontal coordinate `x` with zero-latency 1:1 cursor coupling (no COM
    /// animation churn at 500–1000 Hz mouse polling; magnification enter/exit is smoothed by `strength_spring`).
    pub fn follow(&self, x: f32) -> Result<()> {
        if !x.is_finite() {
            return Ok(());
        }
        self.props.InsertScalar(h!("x"), x)
    }
    /// Snap pointer horizontal coordinate `x` immediately (alias of `follow`).
    pub fn follow_instant(&self, x: f32) -> Result<()> {
        self.follow(x)
    }
    /// The light is where the pointer is, in pixels of the overlay, and goes out without one.
    /// Tracks cursor coordinates 1:1 with zero latency (never restarting springs at 1000 Hz) while
    /// smoothly fading spotlight intensity `lk` in and out.
    pub fn shine(&self, at: Option<(f32, f32)>, time: Duration) -> Result<()> {
        if let Some((x, y)) = at {
            if x.is_finite() && y.is_finite() {
                self.props.InsertScalar(h!("lx"), x)?;
                self.props.InsertScalar(h!("ly"), y)?;
            }
        }
        if self.lit.replace(at.is_some()) == at.is_some() {
            return Ok(());
        }
        let c = self.props.Compositor()?;
        let a = c.CreateScalarKeyFrameAnimation()?;
        a.InsertKeyFrame(1.0, at.is_some() as u8 as f32)?;
        // Snappy entry so the glass answers immediately, lingering softly when the pointer leaves.
        let dur = if at.is_some() { time.mul_f32(0.65) } else { time * 3 };
        a.SetDuration(span(dur.max(Duration::from_millis(1))))?;
        self.props.StartAnimation(h!("lk"), &a)
    }
    /// 1 while the pointer is over the bar, 0 otherwise. Deduplicates repeated `k` values, snaps
    /// immediately when `spring` is `None` (WCAG reduced motion), and springs smoothly otherwise.
    pub fn strength_spring(&self, k: f32, spring: Option<Spring>) -> Result<()> {
        if !k.is_finite() {
            return Ok(());
        }
        let k = k.max(0.0);
        if (self.strength_k.get() - k).abs() <= 1e-4 {
            return Ok(());
        }
        self.strength_k.set(k);
        match spring {
            Some(s) => go(&self.props, h!("k"), None, k, Some(s), Duration::ZERO),
            None => {
                self.props.InsertScalar(h!("k"), k)?;
                put(&self.props, h!("k"), k)
            }
        }
    }
    /// 1 while the pointer is over the bar, 0 otherwise. Backward-compatible wrapper around
    /// `strength_spring` that deduplicates `k` and scales spring frequency to `time`.
    pub fn strength(&self, k: f32, time: Duration) -> Result<()> {
        let spring = if time.is_zero() {
            None
        } else {
            let scale = (0.14 / time.as_secs_f32().max(0.01)).clamp(0.15, 2.5);
            Some(if k > 0.5 { Spring::new(42.0 * scale, 0.82) } else { Spring::new(30.0 * scale, 1.0) })
        };
        self.strength_spring(k, spring)
    }
}

/// Classification of a per-character odometer update.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OdometerAction {
    Keep,
    Replace,
    RollUp,
    RollDown,
}

/// Pure character-slot diff for `Odometer`: unchanged slots are `Keep` (never repainted), changed
/// ASCII digit pairs `'0'..='9'` roll, and all other changes update in place.
/// The digits of one number all roll the same way, up when it grows and down when it shrinks, so
/// `09:59` turns into `10:00` in one movement. The first digit that differs says which it is.
pub(crate) fn odometer_diff(old: &[char], new: &[char], animate: bool) -> Vec<OdometerAction> {
    let mut way = None;
    new.iter()
        .enumerate()
        .map(|(i, &nc)| {
            if !(nc.is_ascii_digit() || matches!(nc, '.' | ',' | ':')) {
                way = None;
            }
            match old.get(i).copied() {
                Some(oc) if oc == nc => OdometerAction::Keep,
                Some(oc) if animate && oc.is_ascii_digit() && nc.is_ascii_digit() => *way.get_or_insert(if nc > oc { OdometerAction::RollUp } else { OdometerAction::RollDown }),
                _ => OdometerAction::Replace,
            }
        })
        .collect()
}

struct OdometerSlot {
    ch: char,
    container: ContainerVisual,
    current: Layer,
    outgoing: Option<(Layer, Instant)>,
    x: f32,
    w: f32,
    h: f32,
}

/// Zero-idle-cost rolling tabular odometer for short telemetry strings (Clock, Timer, CPU/RAM/HUD).
/// Maintains per-character slots so ONLY changed ASCII digits (`'0'..='9'`) animate vertically
/// through a soft top/bottom alpha mask on a crisp GPU spring; unchanged characters are never touched.
pub struct Odometer {
    pub visual: ContainerVisual,
    rect: Rect,
    scale: f32,
    dark_glass: bool,
    layout_dirty: bool,
    slots: Vec<OdometerSlot>,
    text: String,
    last_style: Option<TextStyle>,
    paint_count: u64,
    roll_count: u64,
}

impl Odometer {
    /// Default crisp odometer spring (`omega=30.0, zeta=0.92`).
    pub const SPRING: Spring = Spring::new(30.0, 0.92);

    /// Exact fractional DIP width used by `Odometer` for `text` in `style` (summing tabular
    /// digit width and exact per-character advances without per-char `.ceil()` bloat).
    pub fn measure_shared(sh: &crate::painter::Shared, text: &str, style: TextStyle) -> f32 {
        if text.is_empty() || !style.size.is_finite() || style.size <= 0.0 {
            return 0.0;
        }
        let digit_w = sh.measure("0", style.size, style.weight, None).0.max(1.0);
        let mut total = 0.0f32;
        let mut buf = [0u8; 4];
        for ch in text.chars() {
            total += if ch.is_ascii_digit() { digit_w } else { sh.measure(ch.encode_utf8(&mut buf), style.size, style.weight, None).0.max(1.0) };
        }
        total
    }

    /// Exact fractional DIP width used by `Odometer` for `text` in `style`.
    pub fn measure_width(gfx: &Gfx, text: &str, style: TextStyle) -> f32 {
        Self::measure_shared(&gfx.shared, text, style)
    }

    pub fn new(gfx: &Gfx, r: Rect, scale: f32) -> Result<Odometer> {
        let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
        let rw = if r.w.is_finite() { r.w.max(1.0) } else { 1.0 };
        let rh = if r.h.is_finite() { r.h.max(1.0) } else { 1.0 };
        let rx = if r.x.is_finite() { r.x } else { 0.0 };
        let ry = if r.y.is_finite() { r.y } else { 0.0 };
        let r = rect(rx, ry, rw, rh);
        let visual = gfx.compositor.CreateContainerVisual()?;
        visual.SetOffset(v3(r.x, r.y))?;
        visual.SetSize(v2(r.w, r.h))?;
        Ok(Odometer { visual, rect: r, scale, dark_glass: true, layout_dirty: false, slots: Vec::new(), text: String::new(), last_style: None, paint_count: 0, roll_count: 0 })
    }

    /// Configure DirectWrite text rendering gamma for dark glass (`true`, default) or light glass
    /// (`false`). Invalidates cached glyph surfaces on change.
    pub fn set_dark_glass(&mut self, dark: bool) {
        if self.dark_glass != dark {
            self.dark_glass = dark;
            self.last_style = None;
        }
    }

    /// Whether any live digit slot's backing surface was invalidated by a graphics device recovery.
    pub fn any_stale(&self) -> bool {
        self.slots.iter().any(|s| s.current.stale())
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Total number of per-slot glyph paints performed (diagnostic / test metric).
    pub fn paint_count(&self) -> u64 {
        self.paint_count
    }

    /// Total number of animated vertical digit rolls triggered (diagnostic / test metric).
    pub fn roll_count(&self) -> u64 {
        self.roll_count
    }

    /// Number of currently live outgoing digit layers awaiting cleanup.
    pub fn outgoing_count(&self) -> usize {
        self.slots.iter().filter(|s| s.outgoing.is_some()).count()
    }

    pub fn set_rect(&mut self, r: Rect, scale: f32) -> Result<()> {
        if !r.x.is_finite() || !r.y.is_finite() || !r.w.is_finite() || !r.h.is_finite() || r.w <= 0.0 || r.h <= 0.0 {
            return Ok(());
        }
        let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
        let height_or_scale = (self.rect.h - r.h).abs() > 0.5 || (self.scale - scale).abs() > 1e-3;
        let width_changed = (self.rect.w - r.w).abs() > 0.5;
        self.rect = r;
        self.scale = scale;
        self.visual.SetOffset(v3(r.x, r.y))?;
        self.visual.SetSize(v2(r.w, r.h))?;
        if height_or_scale {
            self.last_style = None;
            self.layout_dirty = true;
        } else if width_changed {
            self.layout_dirty = true;
        }
        Ok(())
    }

    /// Clean up any settled outgoing digit visuals immediately.
    pub fn gc(&mut self, now: Instant) -> Result<()> {
        for slot in &mut self.slots {
            if slot.outgoing.as_ref().is_some_and(|(_, until)| now >= *until) {
                if let Some((old_layer, _)) = slot.outgoing.take() {
                    let _ = slot.container.Children().and_then(|kids| kids.Remove(&old_layer.visual));
                }
                let _ = slot.current.visual.SetBrush(slot.current.brush());
            }
        }
        Ok(())
    }

    fn paint_glyph(layer: &Layer, ch: char, slot_w_px: f32, glyph_dip: (f32, f32), scale: f32, style: TextStyle, dark_glass: bool) -> Result<f32> {
        let (adv_dip, h_dip) = glyph_dip;
        let mut buf = [0u8; 4];
        let s = ch.encode_utf8(&mut buf);
        let glyph_style = TextStyle { align: Align::Center, wrap: false, ..style };
        // Ensure paint width has >= 1 DIP headroom above glyph advance so DirectWrite never
        // ellipsis-trims a glyph when fractional edge snapping rounds a slot 0.5px narrower.
        let paint_w_dip = (slot_w_px / scale).max(adv_dip + 1.0);
        layer.paint(paint_w_dip, h_dip, scale, |p| {
            p.set_dark_glass(dark_glass);
            p.text(s, rect(0.0, 0.0, paint_w_dip, h_dip), glyph_style);
        })?;
        let vis_w_px = (paint_w_dip * scale).ceil().max(1.0);
        let ox = ((slot_w_px - vis_w_px) * 0.5).round();
        Ok(ox)
    }

    fn apply_soft_mask(c: &Compositor, layer: &Layer, slot_h: f32, font_px: f32) -> Result<Option<CompositionBrush>> {
        if slot_h <= 2.0 {
            return Ok(None);
        }
        let max_soft = (slot_h * 0.12).max(1.0);
        let min_soft = 2.0f32.min(max_soft);
        let soft = clamped_soft(slot_h, ((slot_h - font_px).max(4.0) * 0.45).clamp(min_soft, max_soft));
        let top = soft / slot_h;
        let bot = 1.0 - top;
        let g = c.CreateLinearGradientBrush()?;
        g.SetMappingMode(CompositionMappingMode::Absolute)?;
        g.SetStartPoint(v2(0.0, 0.0))?;
        g.SetEndPoint(v2(0.0, slot_h))?;
        for (at, a) in [(0.0, 0.0), (top, 1.0), (bot, 1.0), (1.0, 0.0)] {
            g.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(at, ui_color(Color::WHITE.alpha(a)))?)?;
        }
        let expr = c.CreateExpressionAnimationWithExpression(h!("Vector2(0, -s.Offset.Y)"))?;
        expr.SetReferenceParameter(h!("s"), &layer.visual)?;
        g.StartAnimation(h!("Offset"), &expr)?;
        let mask = c.CreateMaskBrush()?;
        mask.SetSource(layer.brush())?;
        mask.SetMask(&g)?;
        let brush: CompositionBrush = mask.cast()?;
        layer.visual.SetBrush(&brush)?;
        Ok(Some(brush))
    }

    /// Update displayed telemetry string. Only changed ASCII digits (`'0'..='9'`) animate vertically
    /// through a soft top/bottom alpha mask using `spring` (e.g. `Some(Odometer::SPRING)`); unchanged
    /// characters are never repainted. When `reduced` is `true` or `spring` is `None`, updates in place.
    pub fn set_text(&mut self, gfx: &Rc<Gfx>, text: &str, style: TextStyle, reduced: bool, spring: Option<Spring>) -> Result<()> {
        let now = Instant::now();
        self.gc(now)?;

        let style_changed = self.last_style != Some(style);
        let any_stale = self.any_stale();
        if !style_changed && !self.layout_dirty && !any_stale && self.text == text {
            return Ok(());
        }

        let chars: Vec<char> = text.chars().collect();
        let old_chars: Vec<char> = self.slots.iter().map(|s| s.ch).collect();
        let active_spring = if reduced { None } else { spring };
        let can_roll = active_spring.is_some() && !style_changed && !any_stale && old_chars.len() == chars.len();
        let ops = odometer_diff(&old_chars, &chars, can_roll);

        let scale = self.scale;
        let h_px = self.rect.h.max(1.0);
        let h_dip = (h_px / scale).max(1.0);
        let font_px = (style.size * scale).max(1.0);
        let digit_w_dip = gfx.shared.measure("0", style.size, style.weight, None).0.max(1.0);
        let mut advs_dip: Vec<f32> = Vec::with_capacity(chars.len());
        let mut total_dip = 0.0f32;
        for &ch in &chars {
            let adv = if ch.is_ascii_digit() {
                digit_w_dip
            } else {
                let mut buf = [0u8; 4];
                let s = ch.encode_utf8(&mut buf);
                gfx.shared.measure(s, style.size, style.weight, None).0.max(1.0)
            };
            advs_dip.push(adv);
            total_dip += adv;
        }

        let total_px = (total_dip * scale).round();
        let start_x = match style.align {
            Align::Left => 0.0,
            Align::Center => ((self.rect.w - total_px) * 0.5).max(0.0).round(),
            Align::Right => (self.rect.w - total_px).max(0.0).round(),
        };

        let c = &gfx.compositor;
        let root_kids = self.visual.Children()?;

        // Shrink excess trailing slots cleanly.
        while self.slots.len() > chars.len() {
            if let Some(removed) = self.slots.pop() {
                let _ = root_kids.Remove(&removed.container);
            }
        }

        let mut acc_dip = 0.0f32;
        for i in 0..chars.len() {
            let ch = chars[i];
            let adv = advs_dip[i];
            let left_px = start_x + (acc_dip * scale).round();
            acc_dip += adv;
            let right_px = start_x + (acc_dip * scale).round();
            let slot_x = left_px;
            let wp = (right_px - left_px).max(1.0);

            if i >= self.slots.len() {
                let container = c.CreateContainerVisual()?;
                container.SetOffset(v3(slot_x, 0.0))?;
                container.SetSize(v2(wp, h_px))?;
                container.SetClip(&c.CreateInsetClip()?)?;
                let current = gfx.layer()?;
                let ox = Self::paint_glyph(&current, ch, wp, (adv, h_dip), scale, style, self.dark_glass)?;
                current.visual.SetOffset(v3(ox, 0.0))?;
                self.paint_count += 1;
                container.Children()?.InsertAtTop(&current.visual)?;
                root_kids.InsertAtTop(&container)?;
                self.slots.push(OdometerSlot { ch, container, current, outgoing: None, x: slot_x, w: wp, h: h_px });
                continue;
            }

            let slot = &mut self.slots[i];
            let pos_changed = (slot.x - slot_x).abs() > 0.5;
            let size_changed = (slot.w - wp).abs() > 0.5 || (slot.h - h_px).abs() > 0.5;
            if pos_changed {
                slot.x = slot_x;
                slot.container.SetOffset(v3(slot_x, 0.0))?;
            }
            if size_changed {
                slot.w = wp;
                slot.h = h_px;
                slot.container.SetSize(v2(wp, h_px))?;
            }

            let op = ops[i];
            if op == OdometerAction::Keep && !style_changed && !size_changed && !slot.current.stale() {
                continue;
            }

            match (op, active_spring) {
                (OdometerAction::RollUp | OdometerAction::RollDown, Some(s)) => {
                    // Remove any previous in-flight outgoing layer immediately before starting a new roll.
                    if let Some((prev_out, _)) = slot.outgoing.take() {
                        let _ = slot.container.Children().and_then(|kids| kids.Remove(&prev_out.visual));
                    }
                    let incoming = gfx.layer()?;
                    let ox = Self::paint_glyph(&incoming, ch, wp, (adv, h_dip), scale, style, self.dark_glass)?;
                    incoming.visual.SetOffset(v3(ox, 0.0))?;
                    self.paint_count += 1;
                    self.roll_count += 1;

                    let outgoing = std::mem::replace(&mut slot.current, incoming);
                    slot.ch = ch;
                    slot.container.Children()?.InsertAtTop(&slot.current.visual)?;

                    // Soft top/bottom alpha mask while rolling; detached when settled.
                    let _ = Self::apply_soft_mask(c, &outgoing, h_px, font_px);
                    let in_mask = Self::apply_soft_mask(c, &slot.current, h_px, font_px).ok().flatten();

                    // Up when new digit > old digit: old leaves upward (-h), new enters from below (+h -> 0).
                    // Down when new digit < old digit: old leaves downward (+h), new enters from above (-h -> 0).
                    let (out_to, in_from) = if op == OdometerAction::RollUp { (-h_px, h_px) } else { (h_px, -h_px) };
                    let settle_secs = s.settle(0.005).clamp(0.12, 4.0);
                    let out_fade = Duration::from_secs_f32((settle_secs * 0.80).clamp(0.08, 2.0));
                    let in_fade = Duration::from_secs_f32((settle_secs * 0.55).clamp(0.05, 1.5));
                    let until = now + Duration::from_secs_f32(settle_secs + 0.12);

                    let batch = c.CreateScopedBatch(CompositionBatchTypes::Animation).ok();
                    go(&outgoing.visual, h!("Offset.Y"), Some(0.0), out_to, Some(s), Duration::ZERO)?;
                    fade(&outgoing.visual, Some(1.0), 0.0, out_fade, Duration::ZERO)?;
                    go(&slot.current.visual, h!("Offset.Y"), Some(in_from), 0.0, Some(s), Duration::ZERO)?;
                    fade(&slot.current.visual, Some(0.0), 1.0, in_fade, Duration::ZERO)?;
                    if let Some(batch) = batch {
                        let parent = slot.container.clone();
                        let out_vis = outgoing.visual.clone();
                        let in_vis = slot.current.visual.clone();
                        let in_brush = slot.current.brush().clone();
                        let expected_mask = in_mask;
                        let _ = batch.Completed(&TypedEventHandler::new(move |_, _| {
                            let _ = parent.Children().and_then(|kids| kids.Remove(&out_vis));
                            if expected_mask.as_ref().is_some_and(|m| in_vis.Brush().ok().as_ref() == Some(m)) {
                                let _ = in_vis.SetBrush(&in_brush);
                            }
                            Ok(())
                        }));
                        let _ = batch.End();
                    }
                    slot.outgoing = Some((outgoing, until));
                }
                _ => {
                    // Instant / reduced-motion / non-digit / style-change update in place with zero motion.
                    if let Some((prev_out, _)) = slot.outgoing.take() {
                        let _ = slot.container.Children().and_then(|kids| kids.Remove(&prev_out.visual));
                    }
                    slot.ch = ch;
                    let ox = Self::paint_glyph(&slot.current, ch, wp, (adv, h_dip), scale, style, self.dark_glass)?;
                    self.paint_count += 1;
                    slot.current.visual.SetBrush(slot.current.brush())?;
                    slot.current.visual.SetOffset(v3(ox, 0.0))?;
                    put(&slot.current.visual, h!("Offset.Y"), 0.0)?;
                    fade(&slot.current.visual, None, 1.0, Duration::ZERO, Duration::ZERO)?;
                }
            }
        }

        self.text.clear();
        self.text.push_str(text);
        self.last_style = Some(style);
        self.layout_dirty = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sheen_shapes::color::rgb;
    use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT};

    fn with_gfx<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
        std::thread::spawn(move || {
            let opts = DispatcherQueueOptions { dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
            let _dq = unsafe { CreateDispatcherQueueController(opts) }.expect("dispatcher queue");
            f()
        })
        .join()
        .expect("parts test thread panicked")
    }

    #[test]
    fn odometer_diff_only_rolls_changed_digits_with_correct_direction() {
        let old: Vec<char> = "12:34".chars().collect();
        let up: Vec<char> = "12:35".chars().collect();
        assert_eq!(odometer_diff(&old, &up, true), vec![OdometerAction::Keep, OdometerAction::Keep, OdometerAction::Keep, OdometerAction::Keep, OdometerAction::RollUp]);

        let down: Vec<char> = "12:30".chars().collect();
        assert_eq!(odometer_diff(&old, &down, true), vec![OdometerAction::Keep, OdometerAction::Keep, OdometerAction::Keep, OdometerAction::Keep, OdometerAction::RollDown]);

        // Non-digits replace in place, never roll.
        let sym_old: Vec<char> = "12:34A".chars().collect();
        let sym_new: Vec<char> = "12.34P".chars().collect();
        assert_eq!(
            odometer_diff(&sym_old, &sym_new, true),
            vec![OdometerAction::Keep, OdometerAction::Keep, OdometerAction::Replace, OdometerAction::Keep, OdometerAction::Keep, OdometerAction::Replace]
        );

        // One number moves one way, whatever its single digits do.
        let ways = |a: &str, b: &str| -> String {
            let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
            odometer_diff(&a, &b, true)
                .into_iter()
                .map(|w| match w {
                    OdometerAction::Keep => '=',
                    OdometerAction::Replace => 'x',
                    OdometerAction::RollUp => '+',
                    OdometerAction::RollDown => '-',
                })
                .collect()
        };
        assert_eq!(ways("09:59", "10:00"), "++=++");
        assert_eq!(ways("10:00", "09:59"), "--=--");
        assert_eq!(ways("7.9 GB", "8.1 GB"), "+=+===");
        // Two numbers in one text each go their own way.
        assert_eq!(ways("↓1.9M ↑3.1M", "↓2.0M ↑2.9M"), "=+=+===-=-=");

        // Disabled animation replaces in place with zero rolling.
        assert_eq!(odometer_diff(&old, &up, false), vec![OdometerAction::Keep, OdometerAction::Keep, OdometerAction::Keep, OdometerAction::Keep, OdometerAction::Replace]);
    }

    #[test]
    fn odometer_live_slots_skip_unchanged_and_clean_outgoing() {
        with_gfx(|| {
            let gfx = Gfx::new().expect("gfx");
            let style = TextStyle { size: 14.0, weight: 600, align: Align::Right, color: Color::WHITE, wrap: false };
            let mut odo = Odometer::new(&gfx, rect(0.0, 0.0, 96.0, 24.0), 1.25).expect("odometer");

            // Initial text paints all 5 slots, 0 rolls.
            odo.set_text(&gfx, "12:34", style, false, Some(Odometer::SPRING)).expect("init");
            assert_eq!(odo.text(), "12:34");
            assert_eq!(odo.paint_count(), 5);
            assert_eq!(odo.roll_count(), 0);

            // Identical text is a complete no-op.
            odo.set_text(&gfx, "12:34", style, false, Some(Odometer::SPRING)).expect("same");
            assert_eq!(odo.paint_count(), 5);
            assert_eq!(odo.roll_count(), 0);

            // Single changed digit paints ONLY that 1 slot and rolls it up.
            odo.set_text(&gfx, "12:35", style, false, Some(Odometer::SPRING)).expect("inc");
            assert_eq!(odo.paint_count(), 6);
            assert_eq!(odo.roll_count(), 1);
            assert_eq!(odo.outgoing_count(), 1);

            // Rapid second change cleans up previous outgoing visual so count stays <= 1 per slot.
            odo.set_text(&gfx, "12:31", style, false, Some(Odometer::SPRING)).expect("dec");
            assert_eq!(odo.paint_count(), 7);
            assert_eq!(odo.roll_count(), 2);
            assert_eq!(odo.outgoing_count(), 1);

            // Settled gc detaches outgoing visual cleanly.
            odo.gc(Instant::now() + Duration::from_secs(2)).expect("gc");
            assert_eq!(odo.outgoing_count(), 0);

            // Reduced motion and spring=None update changed slot in place with zero rolls.
            odo.set_text(&gfx, "12:32", style, true, Some(Odometer::SPRING)).expect("reduced");
            assert_eq!(odo.paint_count(), 8);
            assert_eq!(odo.roll_count(), 2);
            odo.set_text(&gfx, "12:33", style, false, None).expect("no spring");
            assert_eq!(odo.paint_count(), 9);
            assert_eq!(odo.roll_count(), 2);

            // Height-only set_rect resize updates slot container heights cleanly (InsetClip stays aligned).
            odo.set_rect(rect(0.0, 0.0, 96.0, 40.0), 1.25).expect("resize height");
            odo.set_text(&gfx, "12:33", style, false, Some(Odometer::SPRING)).expect("repaint resized");
            assert!(odo.slots.iter().all(|s| (s.container.Size().expect("slot size").Y - 40.0).abs() < 0.5));

            // Length change (e.g. "9%" -> "100%" -> "9%") shrinks/grows cleanly without panic.
            odo.set_text(&gfx, "9%", style, false, Some(Odometer::SPRING)).expect("short");
            odo.set_text(&gfx, "100%", style, false, Some(Odometer::SPRING)).expect("grow");
            odo.set_text(&gfx, "9%", style, false, Some(Odometer::SPRING)).expect("shrink");
            assert_eq!(odo.text(), "9%");
        });
    }

    #[test]
    fn caret_gliding_same_line_line_jump_and_breathing_curve() {
        with_gfx(|| {
            let gfx = Gfx::new().expect("gfx");
            let caret = Caret::new(&gfx, rgb(0x3b82f6)).expect("caret");
            assert_eq!(caret.prev(), None);

            // First placement snaps cleanly and records prev rect.
            let r0 = rect(12.0, 20.0, 2.0, 18.0);
            caret.place(r0).expect("first place");
            assert_eq!(caret.prev(), Some(r0));

            // Unchanged rect on unrelated repaint is a complete no-op (must NOT restart Opacity or Offset).
            let sentinel = gfx.compositor.CreateScalarKeyFrameAnimation().expect("sentinel");
            sentinel.InsertKeyFrame(1.0, 12.0).expect("kf");
            sentinel.SetDuration(span(Duration::from_secs(5))).expect("dur");
            caret.visual.StartAnimation(h!("Offset.X"), &sentinel).expect("start sentinel");
            let off_ctrl = caret.visual.TryGetAnimationController(h!("Offset.X")).expect("offset ctrl");
            let op_ctrl = caret.visual.TryGetAnimationController(h!("Opacity")).expect("opacity ctrl");
            caret.place(r0).expect("repeat unchanged place");
            caret.place_spring(r0, Some(Spring::new(56.0, 1.0)), false).expect("repeat unchanged spring");
            assert_eq!(caret.visual.TryGetAnimationController(h!("Offset.X")).expect("offset ctrl after"), off_ctrl, "unchanged rect must not restart Offset.X");
            assert_eq!(caret.visual.TryGetAnimationController(h!("Opacity")).expect("opacity ctrl after"), op_ctrl, "unchanged rect must not restart Opacity breathing animation");

            // Same-line move glides smoothly on explicit spring (replacing Offset.X keyframe sentinel) and supports 4x slow_mo breathing.
            let r1 = rect(24.0, 20.0, 2.0, 18.0);
            caret.place_spring(r1, Some(Spring::new(14.0, 1.0)), true).expect("same line glide slow_mo");
            assert_eq!(caret.prev(), Some(r1));
            assert!(caret.visual.TryGetAnimationController(h!("Offset.X")).is_err(), "same-line glide should replace keyframe with SpringScalarAnimation");
            let op_ctrl_slow = caret.visual.TryGetAnimationController(h!("Opacity")).expect("slow_mo opacity ctrl");
            assert_ne!(op_ctrl, op_ctrl_slow, "slow_mo toggle/move should start fresh breathing animation");

            // The very next line is another line too, or the caret would sweep back across the text after Enter.
            assert!(same_line(r0, r1));
            assert!(!same_line(r1, rect(12.0, 40.0, 2.0, 18.0)));

            // Multi-line jump snaps instead of gliding across lines.
            let r2 = rect(24.0, 64.0, 2.0, 18.0);
            caret.place_smooth(r2, true).expect("line jump snap");
            assert_eq!(caret.prev(), Some(r2));

            // Reduced-motion spring=None snaps even on same line; NaN ignored safely.
            let r3 = rect(36.0, 64.0, 2.0, 18.0);
            caret.place_spring(r3, None, false).expect("non-smooth");
            caret.place_smooth(rect(f32::NAN, 0.0, 2.0, 18.0), true).expect("nan ignored");
            assert_eq!(caret.prev(), Some(r3));
            caret.reset();
            assert_eq!(caret.prev(), None);
        });
    }

    #[test]
    fn lens_strength_spring_dedup_reduced_motion_and_slow_mo() {
        with_gfx(|| {
            let gfx = Gfx::new().expect("gfx");
            let lens = Lens::new(&gfx).expect("lens");
            assert!(!lens.is_warm());
            assert!(!lens.is_lit());
            assert_eq!(lens.strength_value(), 0.0);

            // Follow updates horizontal coordinate 1:1 with zero animation churn.
            lens.follow(240.0).expect("first follow");
            lens.follow(245.0).expect("follow 2");
            lens.follow_instant(300.0).expect("instant follow");

            // Shine lights lk on first entry, deduplicates repeated lit updates, and cools on None.
            lens.shine(Some((400.0, 800.0)), Duration::from_millis(120)).expect("first shine");
            assert!(lens.is_lit());
            lens.shine(Some((412.0, 804.0)), Duration::from_millis(120)).expect("warm shine");
            lens.shine(None, Duration::from_millis(120)).expect("unshine");
            assert!(!lens.is_lit());

            // strength_spring with None snaps cleanly (WCAG reduced motion) and deduplicates repeated k.
            lens.strength_spring(1.0, None).expect("reduced on");
            assert!(lens.is_warm());
            assert_eq!(lens.strength_value(), 1.0);
            // Attach a sentinel KeyFrameAnimation on "k": duplicate k=1.0 must be a true no-op.
            let sentinel = gfx.compositor.CreateScalarKeyFrameAnimation().expect("sentinel");
            sentinel.InsertKeyFrame(1.0, 1.0).expect("kf");
            sentinel.SetDuration(span(Duration::from_secs(5))).expect("dur");
            lens.props.StartAnimation(h!("k"), &sentinel).expect("start sentinel");
            let ctrl1 = lens.props.TryGetAnimationController(h!("k")).expect("k ctrl");
            lens.strength_spring(1.0, Some(Spring::new(42.0, 0.82))).expect("dedup identical k");
            let ctrl2 = lens.props.TryGetAnimationController(h!("k")).expect("k ctrl after dedup");
            assert_eq!(ctrl1, ctrl2, "duplicate k must not restart Lens strength animation");

            // Changing k with a spring replaces the sentinel with a SpringScalarAnimation.
            lens.strength_spring(0.0, Some(Spring::new(10.5, 1.0))).expect("slow_mo off");
            assert!(!lens.is_warm());
            assert!(lens.props.TryGetAnimationController(h!("k")).is_err(), "changing k with spring should launch SpringScalarAnimation");

            // Backward-compatible strength(k, time) also works and deduplicates.
            lens.strength(1.0, Duration::from_millis(560)).expect("compat slow_mo on");
            assert!(lens.is_warm());
            lens.strength(0.0, Duration::ZERO).expect("compat instant off");
            assert!(!lens.is_warm());
        });
    }

    #[test]
    fn slider_padded_bounds_smooth_fill_and_pos_only_set_rect() {
        with_gfx(|| {
            let gfx = Gfx::new().expect("gfx");
            let r = rect(20.0, 40.0, 160.0, 34.0);
            let slider = SliderVisual::new(&gfx, r, 0.0, rgb(0x334155), rgb(0x3b82f6)).expect("slider");

            // ShapeVisuals are padded by (-16, -18) and (+32, +36) so breathing & overscroll never clip.
            for vis in [&slider.track_vis, &slider.fill_vis] {
                assert_eq!(vis.Offset().expect("vis off"), v3(-SLIDER_PAD_X, -SLIDER_PAD_Y));
                assert_eq!(vis.Size().expect("vis sz"), v2(r.w + SLIDER_PAD_X * 2.0, r.h + SLIDER_PAD_Y * 2.0));
            }

            // Zero dead-zone across 1%..21% on thick 34px slider: fill_w maps smoothly across [h, r.w].
            slider.set_value(0.0, None).expect("v0");
            assert_eq!(slider.layout_geometry().1.w, 0.0);
            slider.set_value(0.01, None).expect("v01");
            let w01 = slider.layout_geometry().1.w;
            slider.set_value(0.10, None).expect("v10");
            let w10 = slider.layout_geometry().1.w;
            slider.set_value(0.20, None).expect("v20");
            let w20 = slider.layout_geometry().1.w;
            slider.set_value(1.0, None).expect("v100");
            let w100 = slider.layout_geometry().1.w;
            assert!(w01 > r.h && w01 < w10 && w10 < w20 && w20 < w100 && (w100 - r.w).abs() < 1e-3, "smooth fill failed: {w01}, {w10}, {w20}, {w100}");

            // Press breathing + left/right overscroll stay strictly inside padded ShapeVisual [0..Size].
            slider.set_expand(16.0);
            slider.set_pressed(true, None).expect("press");
            for v in [-1.5f32, 2.5] {
                slider.set_value(v, None).expect("overscroll");
                let (tr, fr, _) = slider.layout_geometry();
                let vis_sz = slider.track_vis.Size().expect("vis sz");
                for g in [tr.offset(SLIDER_PAD_X, SLIDER_PAD_Y), fr.offset(SLIDER_PAD_X, SLIDER_PAD_Y)] {
                    assert!(g.x >= 0.0 && g.y >= 0.0, "clipped top/left: {g:?}");
                    assert!(g.right() <= vis_sz.X && g.bottom() <= vis_sz.Y, "clipped bottom/right: {g:?} vs {vis_sz:?}");
                }
            }

            // Narrow slider (r.w < h) clamps track corner radius to track_w * 0.5 without invalid geometry.
            let narrow = SliderVisual::new(&gfx, rect(0.0, 0.0, 10.0, 30.0), 0.5, rgb(0x334155), rgb(0x3b82f6)).expect("narrow");
            assert!(narrow.track_geo.CornerRadius().expect("rad").X <= 5.0 + 1e-3);

            // Position-only set_rect moves visual.Offset WITHOUT calling apply_layout(None) / killing in-flight animations.
            slider.set_pressed(false, None).expect("unpress");
            slider.set_value(0.2, None).expect("reset v");
            let sentinel = gfx.compositor.CreateScalarKeyFrameAnimation().expect("sentinel");
            sentinel.InsertKeyFrame(1.0, 120.0).expect("kf");
            sentinel.SetDuration(span(Duration::from_secs(5))).expect("dur");
            slider.fill_geo.StartAnimation(h!("Size.X"), &sentinel).expect("start sentinel");
            let fill_ctrl_before = slider.fill_geo.TryGetAnimationController(h!("Size.X")).expect("fill ctrl");
            slider.set_rect(rect(20.0, 102.0, r.w, r.h)).expect("shift y only");
            assert_eq!(slider.visual.Offset().expect("shifted off"), v3(20.0, 102.0));
            let fill_ctrl_after = slider.fill_geo.TryGetAnimationController(h!("Size.X")).expect("fill ctrl after shift");
            assert_eq!(fill_ctrl_before, fill_ctrl_after, "position-only set_rect must preserve in-flight slider animation");

            // Width-changing set_rect DOES update padded bounds and re-applies layout cleanly.
            slider.set_rect(rect(20.0, 102.0, 200.0, r.h)).expect("widen slider");
            assert_eq!(slider.track_vis.Size().expect("resized track vis"), v2(200.0 + SLIDER_PAD_X * 2.0, r.h + SLIDER_PAD_Y * 2.0));
            assert_ne!(slider.fill_geo.TryGetAnimationController(h!("Size.X")).expect("snapped ctrl"), fill_ctrl_before);
        });
    }

    #[test]
    fn toggle_right_edge_clamp_set_colors_and_set_rect_preservation() {
        // Pure clamping invariant: thumb stays strictly within [pad, tw - pad] even under extreme overshoot.
        let (tw, pad) = (42.0f32, 3.0f32);
        for cx in [-20.0f32, 0.0, 12.0, 21.0, 30.0, 42.0, 80.0] {
            for w in [0.0f32, 18.0, 23.04, 26.28, 36.0, 60.0] {
                let (left, w_eff) = toggle_thumb_clamped(cx, w, pad, tw);
                assert!(left >= pad - 1e-4, "left overflow: cx={cx} w={w} -> left={left}");
                assert!(left + w_eff <= tw - pad + 1e-4, "right overflow: cx={cx} w={w} -> right={}", left + w_eff);
            }
        }

        with_gfx(|| {
            let gfx = Gfx::new().expect("gfx");
            let on_col = rgb(0x3b82f6);
            let off_col = rgb(0x334155);
            let slow_spring = Some(Spring::new(6.25, 0.85));
            let toggle = ToggleVisual::new(&gfx, rect(10.0, 10.0, 42.0, 24.0), false, on_col, off_col, Color::WHITE).expect("toggle");

            // Trigger toggle animation (slow_mo spring scales track Color & thumb stretch "w" durations).
            toggle.set(true, slow_spring).expect("toggle on");
            let col_ctrl = toggle.track_brush.TryGetAnimationController(h!("Color")).expect("color anim ctrl");
            let w_ctrl = toggle.thumb_props.TryGetAnimationController(h!("w")).expect("stretch w anim ctrl");

            // Changing ONLY thumb_col (and/or inactive off_col) must NOT kill active track Color animation.
            toggle.set_colors(on_col, rgb(0x1e293b), Color::BLACK).expect("thumb-only color change");
            let col_ctrl_after = toggle.track_brush.TryGetAnimationController(h!("Color")).expect("color ctrl preserved");
            assert_eq!(col_ctrl, col_ctrl_after, "thumb-only set_colors must not terminate track Color animation");

            // Position-only set_rect must NOT kill active thumb stretch/glide animations (skips snap_thumb).
            toggle.set_rect(rect(10.0, 72.0, 42.0, 24.0)).expect("shift y only");
            assert_eq!(toggle.visual.Offset().expect("moved offset"), v3(10.0, 72.0));
            let w_ctrl_after = toggle.thumb_props.TryGetAnimationController(h!("w")).expect("w ctrl preserved");
            assert_eq!(w_ctrl, w_ctrl_after, "position-only set_rect must preserve in-flight toggle animations");

            // Changing the ACTIVE track color updates track_brush cleanly.
            toggle.set_colors(rgb(0x10b981), rgb(0x1e293b), Color::BLACK).expect("active track color change");
            assert_eq!(toggle.track_brush.Color().expect("track col"), ui_color(rgb(0x10b981)));

            // Size-changing set_rect updates track size and snaps thumb cleanly.
            toggle.set_rect(rect(10.0, 72.0, 48.0, 24.0)).expect("widen toggle");
            assert_eq!(toggle.track_vis.Size().expect("track vis resized"), v2(48.0, 24.0));
            assert_ne!(toggle.thumb_props.TryGetAnimationController(h!("w")).expect("snapped w ctrl"), w_ctrl);
        });
    }

    #[test]
    fn pill_indicator_squeeze_guard_and_marquee_controller_pause_resume() {
        with_gfx(|| {
            let gfx = Gfx::new().expect("gfx");
            let spring = Some(Spring::new(24.0, 0.85));
            let bounce = Some(Spring::new(18.0, 0.45));

            // PillIndicator::squeeze(0.0, bounce) when NOT squeezed must be a true no-op that never hijacks Offset.X.
            let pill = PillIndicator::new(&gfx, (240.0, 48.0), Color::WHITE.alpha(0.14), Color::WHITE.alpha(0.28)).expect("pill");
            pill.go(rect(4.0, 4.0, 56.0, 30.0), 12.0, None, Duration::ZERO).expect("pill init");
            let sentinel = gfx.compositor.CreateScalarKeyFrameAnimation().expect("sentinel");
            sentinel.InsertKeyFrame(1.0, 66.0).expect("kf");
            sentinel.SetDuration(span(Duration::from_secs(5))).expect("dur");
            pill.geo.StartAnimation(h!("Offset.X"), &sentinel).expect("start sentinel");
            let go_ctrl = pill.geo.TryGetAnimationController(h!("Offset.X")).expect("go ctrl");
            pill.squeeze(0.0, bounce).expect("noop unsqueezed release");
            let go_ctrl_after = pill.geo.TryGetAnimationController(h!("Offset.X")).expect("go ctrl preserved");
            assert_eq!(go_ctrl, go_ctrl_after, "squeeze(0.0) when unsqueezed must be a true no-op");

            // Squeezing and then releasing works cleanly (both animated and reduced-motion None).
            pill.squeeze(1.5, spring).expect("squeeze on");
            assert!(pill.squeezed.get());
            pill.squeeze(0.0, None).expect("squeeze release snap");
            assert!(!pill.squeezed.get());

            // Marquee::new_themed + AnimationController Pause/Resume preserves controller identity (no teleport to 0).
            let text_style = TextStyle { size: 13.0, weight: 400, align: Align::Left, color: Color::BLACK, wrap: false };
            let marquee = Marquee::new_themed(&gfx, rect(0.0, 0.0, 80.0, 20.0), 1.25, "A very long media track title for marquee", text_style, false).expect("marquee light");
            let ctrl_before = marquee.text.brush().TryGetAnimationController(h!("Offset.X")).expect("marquee ctrl");
            marquee.set_paused(true).expect("pause in place");
            assert!(marquee.is_paused());
            let ctrl_paused = marquee.text.brush().TryGetAnimationController(h!("Offset.X")).expect("marquee ctrl paused");
            assert_eq!(ctrl_before, ctrl_paused, "Pause must keep Offset.X AnimationController alive");
            marquee.set_paused(false).expect("resume in place");
            assert!(!marquee.is_paused());
            let ctrl_resumed = marquee.text.brush().TryGetAnimationController(h!("Offset.X")).expect("marquee ctrl resumed");
            assert_eq!(ctrl_before, ctrl_resumed, "Resume must continue existing AnimationController without restarting at 0");
        });
    }

    #[test]
    fn odometer_measure_width_recovery_resize_pos_split_and_rapid_ticks() {
        with_gfx(|| {
            let gfx = Gfx::new().expect("gfx");
            let style = TextStyle { size: 13.0, weight: 600, align: Align::Right, color: Color::WHITE, wrap: false };

            // Exact fractional DIP width never overflows caller rect across all DPI scales.
            for &scale in &[1.0f32, 1.25, 1.5, 1.75, 2.0, 2.5] {
                for &sample in &["12:34", "88.8 MB/s", "100%", "99.9 GB", "0:05"] {
                    let w_dip = Odometer::measure_width(&gfx, sample, style);
                    assert_eq!(w_dip, Odometer::measure_shared(&gfx.shared, sample, style));
                    let rect_w_px = (w_dip * scale).ceil() + 1.0;
                    let mut odo = Odometer::new(&gfx, rect(0.0, 0.0, rect_w_px, (22.0 * scale).round()), scale).expect("odo");
                    odo.set_text(&gfx, sample, style, false, Some(Odometer::SPRING)).expect("set sample");
                    let span_right = odo.slots.last().map(|s| s.x + s.w).unwrap_or(0.0);
                    assert!(span_right <= rect_w_px + 0.5, "overflow for '{sample}' at scale {scale}: span_right={span_right} > rect_w_px={rect_w_px}");
                }
            }

            // Gfx::force_recover() marks slots stale; set_text with IDENTICAL string repaints them!
            let mut odo = Odometer::new(&gfx, rect(0.0, 0.0, 110.0, 26.0), 1.25).expect("odo recover");
            odo.set_text(&gfx, "12:34", style, false, Some(Odometer::SPRING)).expect("init");
            assert!(!odo.any_stale());
            let paints_before_recover = odo.paint_count();
            gfx.force_recover().expect("force recover");
            assert!(odo.any_stale(), "slots must report stale after Gfx::force_recover");
            odo.set_text(&gfx, "12:34", style, false, Some(Odometer::SPRING)).expect("recover same text");
            assert!(!odo.any_stale(), "set_text must repaint stale slots even when text is unchanged");
            assert_eq!(odo.paint_count(), paints_before_recover + 5);

            // set_rect width change updates Align::Right slot x offsets WITHOUT repainting Keep slots!
            let first_x_before = odo.slots[0].x;
            let paints_before_w = odo.paint_count();
            odo.set_rect(rect(0.0, 0.0, 160.0, 26.0), 1.25).expect("widen rect");
            odo.set_text(&gfx, "12:34", style, false, Some(Odometer::SPRING)).expect("relayout width");
            assert!((odo.slots[0].x - first_x_before - 50.0).abs() <= 1.0, "Right-aligned slot x must shift by +50px");
            assert_eq!(odo.paint_count(), paints_before_w, "x-only shift must NOT repaint Keep slots");

            // Adjacent character width change ('.' -> '%') shifts trailing Keep slot '5' without repainting it.
            let left_style = TextStyle { align: Align::Left, ..style };
            odo.set_text(&gfx, "1.5", left_style, false, Some(Odometer::SPRING)).expect("1.5");
            let paints_before_shift = odo.paint_count();
            let x5_before = odo.slots[2].x;
            odo.set_text(&gfx, "1%5", left_style, false, Some(Odometer::SPRING)).expect("1%5");
            assert!(odo.slots[2].x > x5_before, "trailing slot '5' should shift right");
            assert_eq!(odo.paint_count(), paints_before_shift + 1, "only changed '%' should repaint, not shifted Keep slot '5'");

            // Rapid 1 -> 2 -> 3 ticks with slow_mo + Relaxed spring keep outgoing <= 1 and settle > 0.8s.
            let slow_relaxed = Spring::new(5.4, 0.92);
            let t0 = Instant::now();
            odo.set_text(&gfx, "1%1", left_style, false, Some(slow_relaxed)).expect("tick 1");
            odo.set_text(&gfx, "1%2", left_style, false, Some(slow_relaxed)).expect("tick 2");
            odo.set_text(&gfx, "1%3", left_style, false, Some(slow_relaxed)).expect("tick 3");
            assert_eq!(odo.outgoing_count(), 1);
            let (_, until) = odo.slots[2].outgoing.as_ref().expect("active outgoing");
            assert!(*until > t0 + Duration::from_millis(950), "slow_mo + Relaxed settle must not be capped at 0.8s");

            // Light-glass DirectWrite gamma switch invalidates and repaints cleanly.
            let paints_before_gamma = odo.paint_count();
            odo.set_dark_glass(false);
            odo.set_text(&gfx, "1%3", left_style, false, Some(Odometer::SPRING)).expect("light gamma repaint");
            assert_eq!(odo.paint_count(), paints_before_gamma + 3);
        });
    }

    #[test]
    fn toggle_slider_pill_sheen_wave_marquee_and_glide_vel() {
        // Slider rubber-band curve invariants: zero at 0, strictly monotonic, bounded < max_stretch.
        assert_eq!(slider_rubber_band(0.0, 10.0), 0.0);
        assert_eq!(slider_rubber_band(-0.5, 10.0), 0.0);
        assert_eq!(slider_rubber_band(f32::NAN, 10.0), 0.0);
        let s1 = slider_rubber_band(0.25, 10.0);
        let s2 = slider_rubber_band(1.0, 10.0);
        let s3 = slider_rubber_band(50.0, 10.0);
        assert!(s1 > 0.0 && s1 < s2 && s2 < s3 && s3 < 10.0);

        with_gfx(|| {
            let gfx = Gfx::new().expect("gfx");
            let spring = Some(Spring::new(28.0, 0.85));

            // ToggleVisual
            let toggle = ToggleVisual::new(&gfx, rect(10.0, 10.0, 44.0, 24.0), false, rgb(0x3b82f6), rgb(0x334155), Color::WHITE).expect("toggle");
            assert!(!toggle.is_on());
            toggle.set_pressed(true, spring).expect("toggle press");
            toggle.set(true, spring).expect("toggle on");
            assert!(toggle.is_on());
            toggle.set_pressed(false, spring).expect("toggle release");
            toggle.set(false, None).expect("toggle off instant");
            assert!(!toggle.is_on());

            // SliderVisual (normal + press breathing + overscroll rubber-band left & right)
            let slider = SliderVisual::new(&gfx, rect(10.0, 50.0, 160.0, 8.0), 0.5, rgb(0x334155), rgb(0x3b82f6)).expect("slider");
            assert!((slider.value() - 0.5).abs() < 1e-5);
            slider.set_pressed(true, spring).expect("slider press");
            slider.set_value(1.35, spring).expect("overscroll right");
            assert_eq!(slider.value(), 1.0);
            slider.set_value(-0.25, spring).expect("overscroll left");
            assert_eq!(slider.value(), 0.0);
            slider.set_value(0.75, spring).expect("return in-range");
            slider.set_pressed(false, spring).expect("slider release");

            // Frame::set_sheen and PillIndicator across uneven tabs
            let frame = Frame::new(&gfx, (240.0, 48.0), 0.0, rgb(0x2563eb)).expect("frame");
            frame.set_sheen(&gfx, Color::WHITE.alpha(0.25)).expect("sheen on");
            frame.go(rect(4.0, 4.0, 60.0, 32.0), 12.0, spring, Duration::from_millis(80)).expect("tab 1");
            frame.go(rect(70.0, 4.0, 110.0, 32.0), 12.0, spring, Duration::ZERO).expect("tab 2");
            frame.set_sheen(&gfx, Color::BLACK.alpha(0.0)).expect("sheen off");

            let pill = PillIndicator::new(&gfx, (240.0, 48.0), Color::WHITE.alpha(0.14), Color::WHITE.alpha(0.28)).expect("pill");
            pill.go(rect(4.0, 4.0, 56.0, 30.0), 12.0, spring, Duration::from_millis(80)).expect("pill 1");
            pill.go(rect(66.0, 4.0, 124.0, 30.0), 12.0, spring, Duration::ZERO).expect("pill 2");
            pill.squeeze(1.0, spring).expect("pill squeeze");
            pill.hide(Duration::from_millis(60)).expect("pill hide");

            // Asymmetric Wave + Smart Marquee pause/resume + glide_vel
            let wave = Wave::new(&gfx, rect(0.0, 0.0, 28.0, 16.0), Color::WHITE).expect("wave");
            wave.set(&[0.9, 0.5, 0.8, 0.3, 0.6], Duration::from_millis(80)).expect("wave attack");
            wave.set(&[0.1, 0.7, 0.2, 0.3, 0.0], Duration::from_millis(80)).expect("wave mixed");

            let text_style = TextStyle { size: 13.0, weight: 400, align: Align::Left, color: Color::WHITE, wrap: false };
            let marquee = Marquee::new(&gfx, rect(0.0, 0.0, 80.0, 20.0), 1.0, "A very long media track title for marquee", text_style).expect("marquee");
            assert!(!marquee.is_paused());
            marquee.set_paused(true).expect("pause");
            assert!(marquee.is_paused());
            marquee.set_paused(false).expect("resume");
            assert!(!marquee.is_paused());

            glide_vel(&toggle.visual, 24.0, 16.0, 280.0, -120.0, spring).expect("glide_vel");
        });
    }
}
