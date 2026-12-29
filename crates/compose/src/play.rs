//! What makes the bar feel alive: coming out from under the pointer, icons that give way and hop,
//! light spreading from a click. All of it runs in the compositor. Sizes are physical pixels.
use crate::glass::{fade, go, go_vel, scale, single, span, ui_color, Glass};
use crate::{Bitmap, Gfx, Painter};
use sheen_motion::Spring;
use sheen_shapes::color::Color;
use sheen_shapes::Rect;
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

/// How far something is from its place, and how large.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Away {
    pub x: f32,
    pub y: f32,
    pub scale: f32,
}

/// Takes a piece of glass over the edge of the screen and back. What the glass does by itself
/// happens inside, so neither has to know about the other.
pub struct Carrier {
    pub visual: ContainerVisual,
    /// From when on nothing of it can be seen.
    gone: Cell<Option<Instant>>,
}

impl Carrier {
    pub fn new(gfx: &Gfx, glass: &Glass) -> Result<Carrier> {
        let visual = gfx.compositor.CreateContainerVisual()?;
        visual.Children()?.InsertAtTop(&glass.root)?;
        glass.rest(&visual.cast()?)?;
        Ok(Carrier { visual, gone: Cell::new(None) })
    }
    /// Out of sight, at once.
    pub fn stow(&self) -> Result<()> {
        self.gone.set(Some(Instant::now()));
        fade(&self.visual, None, 0.0, Duration::ZERO, Duration::ZERO)
    }
    /// Come from there to where it belongs. If it has not quite left yet, it just turns around.
    pub fn enter(&self, from: Away, on: Option<Spring>, after: Duration, time: Duration) -> Result<()> {
        let hidden = self.gone.take().is_some_and(|t| Instant::now() >= t);
        let start = |v| hidden.then_some(v);
        let after = if hidden { after } else { Duration::ZERO };
        go(&self.visual, h!("Offset.X"), start(from.x), 0.0, on, after)?;
        go(&self.visual, h!("Offset.Y"), start(from.y), 0.0, on, after)?;
        scale(&self.visual, start(from.scale), 1.0, on, after)?;
        fade(&self.visual, start(0.0), 1.0, time, after)
    }
    /// Go there, and disappear only on the last part of the way: fading starts fast, and would hide the rest.
    pub fn leave(&self, to: Away, on: Option<Spring>, after: Duration, time: Duration) -> Result<()> {
        self.gone.set(Some(Instant::now() + after + time));
        go(&self.visual, h!("Offset.X"), None, to.x, on, after)?;
        go(&self.visual, h!("Offset.Y"), None, to.y, on, after)?;
        scale(&self.visual, None, to.scale, on, after)?;
        let seen = time.mul_f32(0.45);
        let fade_time = (time - seen).max(if after.is_zero() { Duration::ZERO } else { Duration::from_millis(1) });
        fade(&self.visual, None, 0.0, fade_time, after + seen)
    }
}

/// Leave the ground and land again, `up` pixels high, squashed a little on both occasions.
/// The centre point of the visual is where it stands.
pub fn hop(v: &Visual, up: f32, time: Duration) -> Result<()> {
    if time.is_zero() {
        return Ok(());
    }
    let c = v.Compositor()?;
    let rise = c.CreateCubicBezierEasingFunction(Vector2 { X: 0.2, Y: 0.75 }, Vector2 { X: 0.45, Y: 1.0 })?;
    let fall = c.CreateCubicBezierEasingFunction(Vector2 { X: 0.55, Y: 0.0 }, Vector2 { X: 0.8, Y: 0.25 })?;
    let move_through = |name: &HSTRING, keys: &[(f32, f32, &CubicBezierEasingFunction)]| -> Result<()> {
        let a = c.CreateScalarKeyFrameAnimation()?;
        for (t, x, e) in keys {
            a.InsertKeyFrameWithEasingFunction(*t, *x, *e)?;
        }
        a.SetDuration(span(time))?;
        v.StartAnimation(name, &a)
    };
    move_through(h!("Offset.Y"), &[(0.08, 0.0, &fall), (0.36, -up, &rise), (0.64, 0.0, &fall), (0.80, -up * 0.16, &rise), (1.0, 0.0, &fall)])?;
    move_through(h!("Scale.X"), &[(0.08, 1.08, &fall), (0.24, 0.95, &rise), (0.60, 0.98, &fall), (0.70, 1.10, &rise), (1.0, 1.0, &rise)])?;
    move_through(h!("Scale.Y"), &[(0.08, 0.88, &fall), (0.24, 1.07, &rise), (0.60, 1.02, &fall), (0.70, 0.88, &rise), (1.0, 1.0, &rise)])
}
/// Sink by about `down` pixels and come back up: what it stands for went away.
pub fn dip(v: &Visual, down: f32, on: Option<Spring>) -> Result<()> {
    let Some(s) = on else { return Ok(()) };
    let a = v.Compositor()?.CreateSpringScalarAnimation()?;
    a.SetDampingRatio(s.zeta)?;
    a.SetPeriod(span(s.period()))?;
    a.SetFinalValue(&single(0.0)?)?;
    a.SetInitialVelocity(down * s.omega * 1.7)?;
    v.StartAnimation(h!("Offset.Y"), &a)?;
    scale(v, None, 1.0, on, Duration::ZERO)
}

/// Round light, fading towards its rim.
pub(crate) fn light(c: &Compositor, col: Color) -> Result<CompositionRadialGradientBrush> {
    let b = c.CreateRadialGradientBrush()?;
    for (at, k) in [(0.0, 1.0), (0.35, 0.62), (0.7, 0.18), (1.0, 0.0)] {
        b.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(at, ui_color(col.alpha(col.a * k)))?)?;
    }
    Ok(b)
}

/// Something in the air above everything else, with its shadow. `w` and `h` as they are on the screen.
fn afloat_layer(gfx: &Rc<Gfx>, w: f32, h: f32, k: f32, draw: impl Fn(&mut Painter)) -> Result<(ContainerVisual, crate::gfx::Layer)> {
    let c = &gfx.compositor;
    let l = gfx.layer()?;
    l.paint(w / k, h / k, k, draw)?;
    let shadow = c.CreateDropShadow()?;
    shadow.SetMask(l.brush())?;
    shadow.SetBlurRadius(26.0 * k)?;
    shadow.SetOffset(Vector3 { X: 0.0, Y: 8.0 * k, Z: 0.0 })?;
    shadow.SetOpacity(0.45)?;
    l.visual.SetShadow(&shadow)?;
    let v = c.CreateContainerVisual()?;
    v.Children()?.InsertAtTop(&l.visual)?;
    Ok((v, l))
}

fn afloat(gfx: &Rc<Gfx>, w: f32, h: f32, k: f32, draw: impl Fn(&mut Painter)) -> Result<ContainerVisual> {
    afloat_layer(gfx, w, h, k, draw).map(|(v, _)| v)
}

/// What hangs on the pointer while it is dragged. It leans back from the way it goes,
/// with a subtle tilt-reactive specular sheen gliding across its alpha-masked face.
pub struct Held {
    /// Its origin is the pointer.
    pub root: ContainerVisual,
    body: ContainerVisual,
    grip: (f32, f32),
}
impl Held {
    /// `grip` is the place in the picture the pointer has it by.
    pub fn new(gfx: &Rc<Gfx>, b: &Bitmap, (w, h): (f32, f32), grip: (f32, f32), k: f32, spring: Option<Spring>) -> Result<Held> {
        let c = &gfx.compositor;
        let (body, layer) = afloat_layer(gfx, w, h, k, |p| p.image(b, p.area(), 0.0, 1.0))?;
        body.SetCenterPoint(Vector3 { X: grip.0, Y: grip.1, Z: 0.0 })?;
        body.SetOffset(Vector3 { X: -grip.0, Y: -grip.1, Z: 0.0 })?;
        // The place below it can still be made out.
        body.SetOpacity(0.92)?;

        // Alpha-masked tilt-reactive specular sheen driven purely on the GPU thread via ExpressionAnimation.
        // Masking with `layer.brush()` ensures specular light never shines across transparent PNG/icon corners.
        if w.is_finite() && h.is_finite() && w >= 2.0 && h >= 2.0 {
            let sheen = c.CreateSpriteVisual()?;
            let vis_size = layer.visual.Size()?;
            sheen.SetSize(vis_size)?;
            let sheen_w = (w * 0.65).max(24.0);
            let band = c.CreateLinearGradientBrush()?;
            band.SetMappingMode(CompositionMappingMode::Absolute)?;
            band.SetStartPoint(Vector2 { X: 0.0, Y: 0.0 })?;
            band.SetEndPoint(Vector2 { X: sheen_w, Y: sheen_w * 0.25 })?;
            for (at, a) in [(0.0, 0.0), (0.32, 0.04), (0.50, 0.18), (0.68, 0.04), (1.0, 0.0)] {
                band.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(at, ui_color(Color::WHITE.alpha(a)))?)?;
            }
            let center_x = (w - sheen_w) * 0.5;
            band.SetOffset(Vector2 { X: center_x, Y: 0.0 })?;
            let travel = w * 0.045;
            let slide = c.CreateExpressionAnimationWithExpression(&HSTRING::from(format!("Vector2({center_x} + b.RotationAngleInDegrees * {travel}, 0)")))?;
            slide.SetReferenceParameter(h!("b"), &body)?;
            band.StartAnimation(h!("Offset"), &slide)?;

            let mask_brush = c.CreateMaskBrush()?;
            mask_brush.SetSource(&band)?;
            mask_brush.SetMask(layer.brush())?;
            sheen.SetBrush(&mask_brush)?;

            let glow = c.CreateExpressionAnimationWithExpression(h!("Clamp(Abs(b.RotationAngleInDegrees) / 8.0, 0.0, 1.0)"))?;
            glow.SetReferenceParameter(h!("b"), &body)?;
            sheen.StartAnimation(h!("Opacity"), &glow)?;
            body.Children()?.InsertAtTop(&sheen)?;
        }

        if spring.is_some() {
            scale(&body, Some(1.18), 1.0, spring, Duration::ZERO)?;
        }
        let root = c.CreateContainerVisual()?;
        root.Children()?.InsertAtTop(&body)?;
        Ok(Held { root, body, grip })
    }
    pub fn at(&self, x: f32, y: f32) -> Result<()> {
        self.root.SetOffset(Vector3 { X: x, Y: y, Z: 0.0 })
    }
    pub fn lean(&self, degrees: f32, spring: Option<Spring>) -> Result<()> {
        go(&self.body, h!("RotationAngleInDegrees"), None, degrees, spring, Duration::ZERO)
    }
    /// It goes into what it was dropped on.
    pub fn leave(&self, spring: Option<Spring>, time: Duration) -> Result<()> {
        scale(&self.body, None, 0.35, spring, Duration::ZERO)?;
        fade(&self.body, None, 0.0, time, Duration::ZERO)
    }
    /// Release with pointer velocity handoff `(vx, vy)` px/s: smoothly coasts a clamped projection
    /// (`(v * 0.08).clamp(-110.0, 110.0)`) while scaling down and fading out.
    pub fn leave_vel(&self, vx: f32, vy: f32, spring: Option<Spring>, time: Duration) -> Result<()> {
        let vx = if vx.is_finite() { vx } else { 0.0 };
        let vy = if vy.is_finite() { vy } else { 0.0 };
        let dx = (vx * 0.08).clamp(-110.0, 110.0);
        let dy = (vy * 0.08).clamp(-110.0, 110.0);
        if spring.is_some() && (dx.abs() > 0.5 || dy.abs() > 0.5) {
            let cvx = vx.clamp(-1375.0, 1375.0);
            let cvy = vy.clamp(-1375.0, 1375.0);
            go_vel(&self.body, h!("Offset.X"), None, -self.grip.0 + dx, cvx, spring, Duration::ZERO)?;
            go_vel(&self.body, h!("Offset.Y"), None, -self.grip.1 + dy, cvy, spring, Duration::ZERO)?;
        }
        self.leave(spring, time)
    }
}

/// A picture that flies from one place to another and shrinks on the way. `from` and `to` have the
/// same shape. A `fresh` one pops up where it starts. It is gone when `time` is over.
#[allow(clippy::too_many_arguments)]
pub fn fly(gfx: &Rc<Gfx>, b: &Bitmap, k: f32, from: Rect, to: Rect, radius: f32, fresh: bool, time: Duration) -> Result<ContainerVisual> {
    let c = &gfx.compositor;
    let time = time.max(Duration::from_millis(1));
    // It lands with the corners of the place it lands on.
    let q = radius * from.w / to.w.max(1.0);
    let v = afloat(gfx, from.w, from.h, k, |p| {
        let a = p.area();
        p.image(b, a, q / k, 1.0);
        p.stroke(a, q / k, 1.0, Color::WHITE.alpha(0.28));
    })?;
    // The way starts slowly and ends fast on one axis, the other way round on the other: a curve.
    let ease = |a: (f32, f32), b: (f32, f32)| c.CreateCubicBezierEasingFunction(Vector2 { X: a.0, Y: a.1 }, Vector2 { X: b.0, Y: b.1 });
    let (pop, side, down) = (ease((0.2, 0.9), (0.3, 1.0))?, ease((0.5, 0.0), (0.3, 1.0))?, ease((0.6, -0.12), (0.45, 1.0))?);
    let (sx, sy) = (to.w / from.w.max(1.0), to.h / from.h.max(1.0));
    let keys = |name: &HSTRING, start: f32, there: f32, end: f32, on: &CubicBezierEasingFunction| -> Result<()> {
        let a = c.CreateScalarKeyFrameAnimation()?;
        if fresh {
            a.InsertKeyFrame(0.0, start)?;
            a.InsertKeyFrameWithEasingFunction(0.24, there, &pop)?;
        } else {
            a.InsertKeyFrame(0.0, there)?;
        }
        a.InsertKeyFrameWithEasingFunction(1.0, end, on)?;
        a.SetDuration(span(time))?;
        v.StartAnimation(name, &a)
    };
    let (x, y) = (from.cx() - from.w * 0.35, from.cy() - from.h * 0.35);
    keys(h!("Offset.X"), x, from.x, to.x, &side)?;
    keys(h!("Offset.Y"), y, from.y, to.y, &down)?;
    keys(h!("Scale.X"), 0.7, 1.0, sx, &side)?;
    keys(h!("Scale.Y"), 0.7, 1.0, sy, &side)?;
    if fresh {
        let a = c.CreateScalarKeyFrameAnimation()?;
        [(0.0, 0.0), (0.12, 1.0), (1.0, 1.0)].iter().try_for_each(|(t, o)| a.InsertKeyFrame(*t, *o))?;
        a.SetDuration(span(time))?;
        v.StartAnimation(h!("Opacity"), &a)?;
    }
    Ok(v)
}

/// Light that spreads from the point of a click inside a rounded place. Stays for `time`.
pub fn bloom(gfx: &Gfx, r: Rect, radius: f32, at: (f32, f32), col: Color, time: Duration) -> Result<ContainerVisual> {
    let rw = if r.w.is_finite() { r.w.max(0.0) } else { 0.0 };
    let rh = if r.h.is_finite() { r.h.max(0.0) } else { 0.0 };
    let c = &gfx.compositor;
    let spot = c.CreateContainerVisual()?;
    spot.SetOffset(Vector3 { X: r.x, Y: r.y, Z: 0.0 })?;
    spot.SetSize(Vector2 { X: rw, Y: rh })?;
    let geo = c.CreateRoundedRectangleGeometry()?;
    geo.SetSize(Vector2 { X: rw, Y: rh })?;
    let r_clamp = if radius.is_finite() { radius.max(0.0) } else { 0.0 };
    let q = r_clamp.min(rw / 2.0).min(rh / 2.0);
    geo.SetCornerRadius(Vector2 { X: q, Y: q })?;
    spot.SetClip(&c.CreateGeometricClipWithGeometry(&geo)?)?;
    let (x, y) = (at.0 - r.x, at.1 - r.y);
    // As far as the furthest corner.
    let reach = x.max(rw - x).hypot(y.max(rh - y)).max(1.0) * 1.35;
    let v = c.CreateSpriteVisual()?;
    v.SetSize(Vector2 { X: reach * 2.0, Y: reach * 2.0 })?;
    v.SetOffset(Vector3 { X: x - reach, Y: y - reach, Z: 0.0 })?;
    v.SetCenterPoint(Vector3 { X: reach, Y: reach, Z: 0.0 })?;
    v.SetBrush(&light(c, col)?)?;
    spot.Children()?.InsertAtTop(&v)?;
    crate::glass::zoom(&v, Some(0.12), 1.0, time)?;
    shine(&v, &[(0.0, 0.7), (0.15, 1.0), (0.4, 0.75), (1.0, 0.0)], time)?;
    Ok(spot)
}
/// Brightness over time.
fn shine(v: &SpriteVisual, keys: &[(f32, f32)], time: Duration) -> Result<()> {
    let a = v.Compositor()?.CreateScalarKeyFrameAnimation()?;
    keys.iter().try_for_each(|(t, k)| a.InsertKeyFrame(*t, *k))?;
    a.SetDuration(span(time.max(Duration::from_millis(1))))?;
    v.StartAnimation(h!("Opacity"), &a)
}

/// A glow on the edge of the screen where the pointer touches it.
pub struct Touch {
    pub visual: SpriteVisual,
    size: (f32, f32),
}
impl Touch {
    pub fn new(gfx: &Gfx, size: (f32, f32), col: Color) -> Result<Touch> {
        let c = &gfx.compositor;
        let visual = c.CreateSpriteVisual()?;
        visual.SetSize(Vector2 { X: size.0, Y: size.1 })?;
        visual.SetCenterPoint(Vector3 { X: size.0 / 2.0, Y: size.1 / 2.0, Z: 0.0 })?;
        visual.SetBrush(&light(c, col)?)?;
        visual.SetOpacity(0.0)?;
        Ok(Touch { visual, size })
    }
    /// Light up around a point and go out again.
    pub fn at(&self, x: f32, y: f32, time: Duration) -> Result<()> {
        if time.is_zero() {
            return Ok(());
        }
        self.visual.SetOffset(Vector3 { X: x - self.size.0 / 2.0, Y: y - self.size.1 / 2.0, Z: 0.0 })?;
        shine(&self.visual, &[(0.0, 0.0), (0.16, 1.0), (1.0, 0.0)], time)?;
        crate::glass::zoom(&self.visual, Some(0.35), 1.0, time)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT};

    #[test]
    fn held_specular_sheen_and_velocity_coast_release() {
        std::thread::spawn(|| {
            let opts = DispatcherQueueOptions { dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
            let _dq = unsafe { CreateDispatcherQueueController(opts) }.expect("dispatcher queue");

            let gfx = Gfx::new().expect("gfx");
            let bmp = Bitmap::new(16, 16, vec![255; 16 * 16 * 4]);
            let spring = Some(Spring::new(22.0, 0.85));
            let held = Held::new(&gfx, &bmp, (64.0, 64.0), (32.0, 50.0), 1.0, spring).expect("held");
            // Verify sheen is alpha-masked via CompositionMaskBrush using the bitmap's SurfaceBrush.
            let children = held.body.Children().expect("body children");
            assert_eq!(children.Count().expect("count"), 2);
            let it = children.First().expect("first");
            let img_vis: SpriteVisual = it.Current().expect("img").cast().expect("img sprite");
            assert!(it.MoveNext().expect("next"));
            let sheen_vis: SpriteVisual = it.Current().expect("sheen").cast().expect("sheen sprite");
            let mask_brush: CompositionMaskBrush = sheen_vis.Brush().expect("sheen brush").cast().expect("mask brush");
            assert_eq!(mask_brush.Mask().expect("mask"), img_vis.Brush().expect("img brush"), "sheen mask must match bitmap alpha brush");
            assert!(mask_brush.Source().expect("source").cast::<CompositionLinearGradientBrush>().is_ok(), "sheen source must be linear gradient");

            held.at(120.0, 200.0).expect("at");
            held.lean(10.0, spring).expect("lean right");
            held.lean(-8.0, spring).expect("lean left");
            held.leave_vel(950.0, -400.0, spring, Duration::from_millis(140)).expect("leave_vel");
            // NaN velocity and reduced-motion (None spring) must never fail.
            let held2 = Held::new(&gfx, &bmp, (64.0, 64.0), (32.0, 32.0), 1.0, None).expect("held2");
            held2.leave_vel(f32::NAN, f32::INFINITY, None, Duration::from_millis(90)).expect("leave_vel nan");
        })
        .join()
        .expect("play test thread");
    }
}
