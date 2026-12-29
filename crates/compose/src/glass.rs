//! A piece of glass: backdrop, tint, rim, shadow and content that all follow one shape.
//!
//! The shape is five numbers in one property set. Springs run on those numbers inside the
//! compositor, and everything else is an expression of them, so no part can lag behind another.
use crate::effect::{blur_factory, Effect};
use crate::gfx::{Gfx, Layer};
use crate::parts::Lens;
use crate::play::light;
use sheen_motion::{Animated, Spring};
use sheen_shapes::color::{Color, Palette};
use sheen_shapes::{rect, Rect};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::{IReference, PropertyValue, TimeSpan, TypedEventHandler};
use windows::Graphics::Effects::IGraphicsEffectSource;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

pub fn ui_color(c: Color) -> windows::UI::Color {
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    windows::UI::Color { A: q(c.a), R: q(c.r), G: q(c.g), B: q(c.b) }
}
pub fn single(v: f32) -> Result<IReference<f32>> {
    PropertyValue::CreateSingle(v)?.cast()
}
pub fn span(d: Duration) -> TimeSpan {
    TimeSpan { Duration: (d.as_nanos() / 100) as i64 }
}

/// How the glass is made; shared by all pieces on one screen.
#[derive(Clone)]
pub enum Backdrop {
    /// What is behind the window, blurred live by the compositor.
    Live,
    /// The wallpaper, blurred once. Placed at the origin of the overlay.
    Wallpaper(CompositionBrush),
    /// Live, and that same picture in its place while the glass is `calm`.
    Mixed(CompositionBrush),
    /// Really see-through, with a haze of the wallpaper: for when Windows does not blur.
    Clear(Option<CompositionBrush>),
    Solid,
}

pub struct GlassStyle {
    pub backdrop: Backdrop,
    pub shadow: CompositionNineGridBrush,
    pub shadow_reach: f32,
    _shadow_layer: Layer,
    gfx: Rc<Gfx>,
    scale: f32,
    strength: f32,
    shadow_tint: Cell<Color>,
    top_edge: Cell<bool>,
    refraction: Cell<bool>,
    bevel_cache: RefCell<Option<(Layer, CompositionNineGridBrush)>>,
}

impl GlassStyle {
    pub fn new(gfx: &Rc<Gfx>, backdrop: Backdrop, scale: f32, strength: f32) -> Result<GlassStyle> {
        Self::new_styled(gfx, backdrop, scale, strength, Color::BLACK, false)
    }

    pub fn new_styled(gfx: &Rc<Gfx>, backdrop: Backdrop, scale: f32, strength: f32, shadow_tint: Color, top_edge: bool) -> Result<GlassStyle> {
        let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
        let strength = if strength.is_finite() { strength.clamp(0.0, 1.0) } else { 1.0 };
        let (reach, corner) = ((34.0 * scale).round(), (20.0 * scale).round());
        let inset = reach + corner;
        let n = (inset * 2.0) as u32 + 2;
        let px = shadow_pixels(n, reach, corner, strength, shadow_tint, top_edge);
        let layer = gfx.layer()?;
        layer.paint(n as f32, n as f32, 1.0, |p| p.raw(n, n, &px))?;
        layer.stretch()?;
        let nine = gfx.compositor.CreateNineGridBrush()?;
        nine.SetInsets(inset)?;
        nine.SetSource(layer.brush())?;
        Ok(GlassStyle {
            backdrop,
            shadow: nine,
            shadow_reach: reach,
            _shadow_layer: layer,
            gfx: gfx.clone(),
            scale,
            strength,
            shadow_tint: Cell::new(shadow_tint),
            top_edge: Cell::new(top_edge),
            refraction: Cell::new(false),
            bevel_cache: RefCell::new(None),
        })
    }

    pub fn with_tint(self, shadow_tint: Color) -> Self {
        self.shadow_tint.set(shadow_tint);
        let _ = self.repaint();
        self
    }

    pub fn with_top_edge(self, top_edge: bool) -> Self {
        self.top_edge.set(top_edge);
        let _ = self.repaint();
        self
    }

    /// Opt in to Liquid Glass curved-bezel edge refraction (defaults to `false`; normal map is baked lazily).
    pub fn with_refraction(self, on: bool) -> Self {
        self.set_refraction(on);
        self
    }

    /// Enable or disable Liquid Glass edge refraction. Disabling drops any cached bevel normal map immediately.
    pub fn set_refraction(&self, on: bool) {
        self.refraction.set(on);
        if !on {
            *self.bevel_cache.borrow_mut() = None;
        }
    }

    pub fn refraction(&self) -> bool {
        self.refraction.get()
    }

    /// Whether the lazy bevel normal map has been allocated in GPU/CPU memory.
    pub fn has_bevel_cache(&self) -> bool {
        self.bevel_cache.borrow().is_some()
    }

    pub fn shadow_tint(&self) -> Color {
        self.shadow_tint.get()
    }

    pub fn top_edge(&self) -> bool {
        self.top_edge.get()
    }

    pub fn shadow_layer(&self) -> &Layer {
        &self._shadow_layer
    }

    pub fn shadow_stale(&self) -> bool {
        self._shadow_layer.stale()
    }

    /// Lazily bake and cache the 9-grid rounded-bevel normal map ONLY when refraction is enabled
    /// AND the compositor actually supports `CLSID_D2D1DisplacementMap`.
    pub(crate) fn bevel_brush(&self) -> Result<Option<CompositionBrush>> {
        if !self.refraction.get() || !displace_supported(&self.gfx.compositor) {
            return Ok(None);
        }
        {
            let cache = self.bevel_cache.borrow();
            if let Some((layer, nine)) = cache.as_ref() {
                if !layer.stale() {
                    return Ok(Some(nine.cast()?));
                }
            }
        }
        let corner = (16.0 * self.scale).round().max(4.0);
        let bevel = (12.0 * self.scale).round().clamp(3.0, corner);
        let inset = corner.max(bevel) + 2.0;
        let n = (inset * 2.0) as u32 + 4;
        let px = bevel_normal_pixels(n, corner, bevel);
        let layer = self.gfx.layer()?;
        layer.paint(n as f32, n as f32, 1.0, |p| p.raw(n, n, &px))?;
        layer.stretch()?;
        let nine = self.gfx.compositor.CreateNineGridBrush()?;
        nine.SetInsets(inset)?;
        nine.SetSource(layer.brush())?;
        let out: CompositionBrush = nine.cast()?;
        *self.bevel_cache.borrow_mut() = Some((layer, nine));
        Ok(Some(out))
    }

    /// Repaint the retained shadow texture if the graphics device was recovered.
    pub fn recover(&self) -> Result<()> {
        if self.bevel_cache.borrow().as_ref().is_some_and(|(l, _)| l.stale()) {
            *self.bevel_cache.borrow_mut() = None;
        }
        if !self._shadow_layer.stale() {
            return Ok(());
        }
        self.repaint()
    }

    pub fn repaint(&self) -> Result<()> {
        let (reach, corner) = ((34.0 * self.scale).round(), (20.0 * self.scale).round());
        let inset = reach + corner;
        let n = (inset * 2.0) as u32 + 2;
        let px = shadow_pixels(n, reach, corner, self.strength, self.shadow_tint.get(), self.top_edge.get());
        self._shadow_layer.paint(n as f32, n as f32, 1.0, |p| p.raw(n, n, &px))?;
        self._shadow_layer.stretch()?;
        self.shadow.SetInsets(inset)?;
        self.shadow.SetSource(self._shadow_layer.brush())
    }
}

/// Complementary error function `erfc(x)` via Abramowitz & Stegun 7.1.26 (max error < 1.5e-7).
#[inline]
fn erfc(x: f32) -> f32 {
    let ax = x.abs();
    let t = 1.0 / (1.0 + 0.3275911 * ax);
    let poly = ((((1.0614054 * t - 1.453152) * t + 1.4214137) * t - 0.28449674) * t + 0.2548296) * t;
    let res = poly * (-ax * ax).exp();
    if x >= 0.0 {
        res
    } else {
        2.0 - res
    }
}

/// Interleaved-gradient noise in `[0, 1)` for deterministic blue-noise-spectrum dithering.
#[inline]
fn ign(x: u32, y: u32) -> f32 {
    let v = 0.06711056 * x as f32 + 0.00583715 * y as f32;
    (52.982_918 * v.fract()).fract()
}

/// The light comes from the open desktop side, so the shadow is offset opposite the edge (`drop > 0`
/// for bottom-docked, `drop < 0` for top-docked). Uses a circular (`p = 2`) rounded-rectangle SDF
/// matching `CompositionRoundedRectangleGeometry`, smooth analytical complementary-erf Gaussian
/// falloff, ambient tinting in premultiplied BGRA, and seam-safe static blue-noise dithering.
pub(crate) fn shadow_pixels(n: u32, reach: f32, corner: f32, strength: f32, tint: Color, top_edge: bool) -> Vec<u8> {
    let half = n as f32 / 2.0;
    let edge = half - reach;
    let away = |x: f32, y: f32| {
        let (qx, qy) = (x.abs() - edge + corner, y.abs() - edge + corner);
        qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - corner
    };
    let drop = if top_edge { -reach * 0.14 } else { reach * 0.18 };
    let max_r = (reach - drop.abs()).max(1.0);
    let mut out = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let (px, py) = (x as f32 + 0.5 - half, y as f32 + 0.5 - half);
            let outside = (away(px, py) + 0.5).clamp(0.0, 1.0);
            if outside <= 0.0 {
                out.extend_from_slice(&[0, 0, 0, 0]);
                continue;
            }
            let d = away(px, py - drop);
            let ambient = 0.5 * erfc(d / (max_r * 0.31)) * 0.50;
            let contact = 0.5 * erfc(d / (reach * 0.085)) * 0.24;
            let u = (d / (max_r * 0.90)).clamp(0.0, 1.0);
            let t = ((u - 0.65) / 0.35).clamp(0.0, 1.0);
            let window = 1.0 - t * t * (3.0 - 2.0 * t);
            let a = ((ambient + contact) * window * strength * outside).clamp(0.0, 1.0);
            if a <= 0.0 {
                out.extend_from_slice(&[0, 0, 0, 0]);
                continue;
            }
            // Keep NineGrid's 2 px center stretch seam and near-zero tail un-dithered so no
            // horizontal/vertical streak or speckled bounding box can ever appear around widgets.
            let seam_clear = px.abs() >= 2.0 && py.abs() >= 2.0;
            let dither = if seam_clear && a * 255.0 >= 2.0 { (ign(x, y) - ign(x.wrapping_add(17), y.wrapping_add(31))) * 0.45 } else { 0.0 };
            let a_u8 = (a * 255.0 + dither).round().clamp(0.0, 255.0) as u8;
            if a_u8 == 0 {
                out.extend_from_slice(&[0, 0, 0, 0]);
                continue;
            }
            let max_c = a_u8 as f32;
            let premul = |c: f32| -> u8 {
                let c = c.clamp(0.0, 1.0);
                if c <= 0.0 {
                    0
                } else {
                    (c * a * 255.0 + dither * c).round().clamp(0.0, max_c) as u8
                }
            };
            out.extend_from_slice(&[premul(tint.b), premul(tint.g), premul(tint.r), a_u8]);
        }
    }
    out
}

/// Pre-baked 9-grid rounded-bevel normal map in premultiplied BGRA (`A = 255`):
/// Red encodes horizontal (X) displacement and Green encodes vertical (Y) displacement.
/// The entire flat interior is exact neutral `(R=128, G=128)` so text stays razor sharp,
/// while the curved outer `bevel` ring encodes smooth outward surface normals.
pub fn bevel_normal_pixels(n: u32, corner: f32, bevel: f32) -> Vec<u8> {
    if n == 0 || n > 4096 {
        return Vec::new();
    }
    let Some(cap) = (n as usize).checked_mul(n as usize).and_then(|v| v.checked_mul(4)) else {
        return Vec::new();
    };
    let half = n as f32 * 0.5;
    let corner = if corner.is_finite() { corner.clamp(0.0, half) } else { 0.0 };
    let bevel = if bevel.is_finite() { bevel.clamp(0.0, half) } else { 0.0 };
    let mut out = Vec::with_capacity(cap);
    if bevel <= 1e-4 {
        for _ in 0..(n as usize * n as usize) {
            out.extend_from_slice(&[128, 128, 128, 255]);
        }
        return out;
    }
    let inner = (half - corner).max(0.0);
    for y in 0..n {
        let py = y as f32 + 0.5 - half;
        for x in 0..n {
            let px = x as f32 + 0.5 - half;
            let (qx, qy) = (px.abs() - inner, py.abs() - inner);
            let sdf = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - corner;
            let depth = -sdf;
            if depth >= bevel {
                out.extend_from_slice(&[128, 128, 128, 255]);
                continue;
            }
            let t = (1.0 - depth.max(0.0) / bevel).clamp(0.0, 1.0);
            let slope = t * t * (3.0 - 2.0 * t);
            let sx = if px >= 0.0 { 1.0 } else { -1.0 };
            let sy = if py >= 0.0 { 1.0 } else { -1.0 };
            let (nx, ny) = if qx > 0.0 && qy > 0.0 {
                let len = qx.hypot(qy).max(1e-6);
                (sx * qx / len, sy * qy / len)
            } else if qx > qy {
                (sx, 0.0)
            } else if qy > qx {
                (0.0, sy)
            } else {
                (sx * std::f32::consts::FRAC_1_SQRT_2, sy * std::f32::consts::FRAC_1_SQRT_2)
            };
            let r = (128.0 + nx * slope * 127.0).round().clamp(0.0, 255.0) as u8;
            let g = (128.0 + ny * slope * 127.0).round().clamp(0.0, 255.0) as u8;
            out.extend_from_slice(&[128, g, r, 255]);
        }
    }
    out
}

/// Where a piece of glass is, in physical pixels of its overlay. `ax`/`ay` say which point of it
/// stays put while it grows: `(0.5, 1.0)` is the middle of the bottom edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub rect: Rect,
    pub radius: f32,
}

pub struct Glass {
    gfx: Rc<Gfx>,
    pub root: ContainerVisual,
    props: CompositionPropertySet,
    backdrop: SpriteVisual,
    tint: SpriteVisual,
    shadow: SpriteVisual,
    /// The cut edge. It is a hair wider than everything above it, so only a line of it shows around the glass.
    edge: SpriteVisual,
    /// The light at the pointer, on the edge and in the glass.
    spark: SpriteVisual,
    sheen: SpriteVisual,
    /// Light caught by the round upper and lower border.
    bevel: [SpriteVisual; 2],
    /// Runs over the glass when it opens.
    gleam: SpriteVisual,
    /// Answers to music.
    aura: SpriteVisual,
    loud: Cell<f32>,
    lens: CompositionPropertySet,
    /// Only for glass one can really see through, which has nothing to hide the rest of `edge`.
    rim: ShapeVisual,
    body: ContainerVisual,
    /// Glass-rect-sized `LayerVisual` hosting transient pop-in/pop-out optical blur so DWM never
    /// flattens or blurs a full-monitor layer.
    pop_layer: ContainerVisual,
    /// Clipped to the shape; its origin is the overlay's origin.
    pub content: ContainerVisual,
    /// Not clipped; its origin is the overlay's origin too.
    pub above: ContainerVisual,
    anchor: Cell<(f32, f32)>,
    values: RefCell<[Animated; 5]>,
    visible: Cell<bool>,
    pressed: Cell<bool>,
    lifted: Cell<f32>,
    fade_until: Cell<Option<Instant>>,
    pop_in_until: Cell<Option<Instant>>,
    blur_until: Cell<Option<Instant>>,
    blur_anim: Cell<Option<(Instant, Duration, f32, f32)>>,
    blur_bridge: Cell<bool>,
    liquid_bezel: Cell<bool>,
    /// Optional custom aura colour set via `aura_color()` (preserved across `style()` calls).
    aura_col: Cell<Option<Color>>,
    /// Blurs what other glass of the same window shows underneath.
    frost: RefCell<Option<SpriteVisual>>,
    /// The wallpaper over the live backdrop, and what to blur live once it is gone.
    cover: RefCell<Option<(SpriteVisual, CompositionBrush)>>,
    static_backdrop: Cell<bool>,
    calm: Cell<bool>,
    /// When one of the two has covered the other, which can rest from then on.
    turned_at: Cell<Option<Instant>>,
    /// Base top/bottom tint stops set by `style()`, before any adaptive scrim boost.
    base_tint: Cell<Option<(Color, Color)>>,
    /// Adaptive contrast guard alpha offset applied to `base_tint` (clamped within `[0.05, 0.95]`).
    scrim_boost: Cell<f32>,
}

const NAMES: [&HSTRING; 5] = [h!("px"), h!("py"), h!("w"), h!("h"), h!("r")];

impl Glass {
    /// `line`: how thick the edge is, in pixels.
    pub fn new(gfx: &Rc<Gfx>, overlay: (f32, f32), lens: &Lens, line: f32) -> Result<Glass> {
        let c = &gfx.compositor;
        let props = c.CreatePropertySet()?;
        for n in NAMES.iter().chain(&[h!("ax"), h!("ay")]) {
            props.InsertScalar(n, 0.0)?;
        }
        let expr = |e: &HSTRING| -> Result<ExpressionAnimation> {
            let x = c.CreateExpressionAnimationWithExpression(e)?;
            x.SetReferenceParameter(h!("g"), &props)?;
            Ok(x)
        };
        const POS: &str = "Vector2(g.px - g.w * g.ax, g.py - g.h * g.ay)";
        let pos2 = expr(&HSTRING::from(POS))?;
        let pos3 = expr(&HSTRING::from("Vector3(g.px - g.w * g.ax, g.py - g.h * g.ay, 0)"))?;
        let size = expr(h!("Vector2(g.w, g.h)"))?;
        let radius = expr(h!("Vector2(Min(g.r, g.h / 2), Min(g.r, g.h / 2))"))?;

        let outer = c.CreateRoundedRectangleGeometry()?;
        outer.StartAnimation(h!("Offset"), &pos2)?;
        outer.StartAnimation(h!("Size"), &size)?;
        outer.StartAnimation(h!("CornerRadius"), &radius)?;
        let geo = c.CreateRoundedRectangleGeometry()?;
        geo.StartAnimation(h!("Offset"), &expr(&HSTRING::from(format!("Vector2(g.px - g.w * g.ax + {line}, g.py - g.h * g.ay + {line})")))?)?;
        geo.StartAnimation(h!("Size"), &expr(&HSTRING::from(format!("Vector2(Max(g.w - {0}, 0), Max(g.h - {0}, 0))", line * 2.0)))?)?;
        geo.StartAnimation(h!("CornerRadius"), &expr(&HSTRING::from(format!("Vector2(Max(Min(g.r, g.h / 2) - {line}, 0), Max(Min(g.r, g.h / 2) - {line}, 0))")))?)?;

        let cut = c.CreateContainerVisual()?;
        cut.SetSize(Vector2 { X: overlay.0, Y: overlay.1 })?;
        cut.SetClip(&c.CreateGeometricClipWithGeometry(&outer)?)?;
        let edge = c.CreateSpriteVisual()?;
        edge.StartAnimation(h!("Offset"), &pos3)?;
        edge.StartAnimation(h!("Size"), &size)?;
        let spark = c.CreateSpriteVisual()?;
        cut.Children()?.InsertAtTop(&edge)?;
        cut.Children()?.InsertAtTop(&spark)?;

        let root = c.CreateContainerVisual()?;
        let shadow = c.CreateSpriteVisual()?;
        let body = c.CreateContainerVisual()?;
        body.SetSize(Vector2 { X: overlay.0, Y: overlay.1 })?;
        body.SetClip(&c.CreateGeometricClipWithGeometry(&geo)?)?;
        let (backdrop, tint) = (c.CreateSpriteVisual()?, c.CreateSpriteVisual()?);
        for v in [&backdrop, &tint] {
            v.StartAnimation(h!("Offset"), &pos3)?;
            v.StartAnimation(h!("Size"), &size)?;
            body.Children()?.InsertAtTop(v)?;
        }
        let (aura, sheen, gleam) = (c.CreateSpriteVisual()?, c.CreateSpriteVisual()?, c.CreateSpriteVisual()?);
        let bevel = [c.CreateSpriteVisual()?, c.CreateSpriteVisual()?];
        for v in [&aura, &sheen, &bevel[0], &bevel[1], &gleam] {
            body.Children()?.InsertAtTop(v)?;
        }
        for v in [&aura, &gleam] {
            v.SetOpacity(0.0)?;
        }
        let pop_layer: ContainerVisual = match c.CreateLayerVisual() {
            Ok(lv) => lv.cast()?,
            Err(_) => c.CreateContainerVisual()?,
        };
        pop_layer.StartAnimation(h!("Offset"), &pos3)?;
        pop_layer.StartAnimation(h!("Size"), &expr(h!("Vector2(Max(g.w, 0), Max(g.h, 0))"))?)?;
        let content = c.CreateContainerVisual()?;
        content.SetSize(Vector2 { X: overlay.0, Y: overlay.1 })?;
        content.StartAnimation(h!("Offset"), &expr(h!("Vector3(-(g.px - g.w * g.ax), -(g.py - g.h * g.ay), 0)"))?)?;
        pop_layer.Children()?.InsertAtTop(&content)?;
        body.Children()?.InsertAtTop(&pop_layer)?;
        let above = c.CreateContainerVisual()?;

        let rim = c.CreateShapeVisual()?;
        rim.SetSize(Vector2 { X: overlay.0, Y: overlay.1 })?;
        let line = c.CreateRoundedRectangleGeometry()?;
        line.StartAnimation(h!("Offset"), &expr(h!("Vector2(g.px - g.w * g.ax + 0.5, g.py - g.h * g.ay + 0.5)"))?)?;
        line.StartAnimation(h!("Size"), &expr(h!("Vector2(Max(g.w - 1, 0), Max(g.h - 1, 0))"))?)?;
        line.StartAnimation(h!("CornerRadius"), &expr(h!("Vector2(Max(Min(g.r, g.h / 2) - 0.5, 0), Max(Min(g.r, g.h / 2) - 0.5, 0))"))?)?;
        let shape = c.CreateSpriteShapeWithGeometry(&line)?;
        shape.SetStrokeThickness(1.0)?;
        rim.Shapes()?.Append(&shape)?;

        let kids = root.Children()?;
        kids.InsertAtTop(&shadow)?;
        kids.InsertAtTop(&cut)?;
        kids.InsertAtTop(&body)?;
        kids.InsertAtTop(&rim)?;
        kids.InsertAtTop(&above)?;
        root.SetIsVisible(false)?;
        Ok(Glass {
            gfx: gfx.clone(),
            root,
            props,
            backdrop,
            tint,
            shadow,
            edge,
            spark,
            sheen,
            bevel,
            gleam,
            aura,
            loud: Cell::new(0.0),
            lens: lens.props.clone(),
            rim,
            body,
            pop_layer,
            content,
            above,
            anchor: Cell::new((0.0, 0.0)),
            values: RefCell::new([Animated::new(0.0); 5]),
            visible: Cell::new(false),
            pressed: Cell::new(false),
            lifted: Cell::new(0.0),
            fade_until: Cell::new(None),
            pop_in_until: Cell::new(None),
            blur_until: Cell::new(None),
            blur_anim: Cell::new(None),
            blur_bridge: Cell::new(false),
            liquid_bezel: Cell::new(false),
            aura_col: Cell::new(None),
            frost: RefCell::new(None),
            cover: RefCell::new(None),
            static_backdrop: Cell::new(false),
            calm: Cell::new(false),
            turned_at: Cell::new(None),
            base_tint: Cell::new(None),
            scrim_boost: Cell::new(0.0),
        })
    }

    /// For glass that lies on other glass. The live backdrop only knows what is behind the window, so
    /// without this the text underneath would shine through. Call it before `style`.
    pub fn over(&self) -> Result<()> {
        let v = self.gfx.compositor.CreateSpriteVisual()?;
        v.StartAnimation(h!("Offset"), &self.expr(h!("Vector3(g.px - g.w * g.ax, g.py - g.h * g.ay, 0)"))?)?;
        v.StartAnimation(h!("Size"), &self.expr(h!("Vector2(g.w, g.h)"))?)?;
        self.backdrop.Parent()?.Children()?.InsertAbove(&v, &self.backdrop)?;
        self.frost.replace(Some(v));
        Ok(())
    }
    /// A formula in which `g` is the shape.
    fn expr(&self, e: &HSTRING) -> Result<ExpressionAnimation> {
        let x = self.gfx.compositor.CreateExpressionAnimationWithExpression(e)?;
        x.SetReferenceParameter(h!("g"), &self.props)?;
        Ok(x)
    }

    pub fn has_frost(&self) -> bool {
        self.frost.borrow().is_some()
    }
    pub fn frost_active(&self) -> bool {
        self.frost.borrow().as_ref().is_some_and(|f| f.IsVisible().unwrap_or(false) && f.Brush().is_ok())
    }
    /// Opt in to transient GPU optical blur dissolve on panel transitions (default `false`).
    /// Disabling immediately detaches any in-flight layer blur effect.
    pub fn set_blur_bridge(&self, on: bool) {
        // Asked for again with every look at the battery, so what is off already is left alone.
        if self.blur_bridge.replace(on) && !on {
            self.clear_blur();
        }
    }
    /// Whether transient optical blur transitions are enabled on this glass surface.
    pub fn blur_bridge(&self) -> bool {
        self.blur_bridge.get()
    }
    /// Whether the native Liquid Glass optical bezel enhancement is currently active.
    pub fn liquid_bezel_active(&self) -> bool {
        self.liquid_bezel.get()
    }
    /// Restore shadow and glass visuals after `Gfx::recover()`.
    pub fn recover(&self, s: &GlassStyle, p: &Palette) -> Result<()> {
        s.recover()?;
        self.style(s, p)
    }
    pub fn style(&self, s: &GlassStyle, p: &Palette) -> Result<()> {
        s.recover()?;
        let c = &self.gfx.compositor;
        // Opt-in curved-bezel refraction: only active when enabled AND on Live/Mixed/Wallpaper (never Solid/Clear).
        let liquid_bezel = s.refraction() && matches!(s.backdrop, Backdrop::Live | Backdrop::Mixed(_) | Backdrop::Wallpaper(_));
        self.liquid_bezel.set(liquid_bezel);
        let refract_map = if liquid_bezel { s.bevel_brush().ok().flatten() } else { None };
        let s_scale = s.scale.clamp(0.25, 8.0);
        let refract_scale = (7.5 * s_scale).clamp(6.0 * s_scale, 9.0 * s_scale);
        let refract = refract_map.as_ref().map(|b| (b, refract_scale));

        // How much body the glass needs at least to be read on, where the brightest is not held back.
        let mut body = 0.0f32;
        match &s.backdrop {
            Backdrop::Live | Backdrop::Mixed(_) => {
                let (brush, tamed) = self.live_styled(p, refract)?;
                self.backdrop.SetBrush(&brush)?;
                body = if tamed { 0.0 } else { 0.55 };
            }
            Backdrop::Wallpaper(b) => {
                let (brush, tamed) = lively_styled(c, b, p, refract)?;
                self.backdrop.SetBrush(&brush)?;
                body = if tamed { 0.0 } else { 0.55 };
            }
            Backdrop::Clear(Some(b)) => {
                let (brush, tamed) = lively(c, b, p)?;
                self.backdrop.SetBrush(&brush)?;
                body = if tamed { 0.0 } else { 0.55 };
            }
            Backdrop::Clear(None) => self.backdrop.SetBrush(None)?,
            Backdrop::Solid => self.backdrop.SetBrush(&c.CreateColorBrushWithColor(ui_color(p.solid))?)?,
        }
        if let Some(f) = &*self.frost.borrow() {
            let live = matches!(s.backdrop, Backdrop::Live | Backdrop::Mixed(_));
            if live {
                let src = CompositionEffectSourceParameter::Create(h!("below"))?;
                let brush = c.CreateEffectFactory(&Effect::blur(src.cast::<IGraphicsEffectSource>()?, s.shadow_reach * 0.6))?.CreateBrush()?;
                brush.SetSourceParameter(h!("below"), &c.CreateBackdropBrush()?)?;
                f.SetBrush(&brush)?;
            } else {
                f.SetBrush(None)?;
            }
            f.SetIsVisible(live)?;
        }
        // The wallpaper is drawn as if the sprite were the whole screen.
        let expr = |e: &HSTRING| self.expr(e);
        let static_bg = matches!(s.backdrop, Backdrop::Wallpaper(_) | Backdrop::Clear(Some(_)));
        self.static_backdrop.set(static_bg);
        if static_bg {
            self.backdrop.StopAnimation(h!("Offset"))?;
            self.backdrop.StopAnimation(h!("Size"))?;
            self.backdrop.SetOffset(Vector3::default())?;
            put(&self.backdrop, h!("Offset.X"), 0.0)?;
            put(&self.backdrop, h!("Offset.Y"), 0.0)?;
            self.backdrop.SetSize(self.rim.Size()?)?;
        } else {
            self.backdrop.StartAnimation(h!("Offset"), &expr(h!("Vector3(g.px - g.w * g.ax, g.py - g.h * g.ay, 0)"))?)?;
            self.backdrop.StartAnimation(h!("Size"), &expr(h!("Vector2(g.w, g.h)"))?)?;
        }
        self.cover(if let Backdrop::Mixed(b) = &s.backdrop { Some(lively_styled(c, b, p, refract)?.0) } else { None })?;
        let clear = match &s.backdrop {
            Backdrop::Clear(haze) => {
                body = if haze.is_some() { 0.28 } else { 0.52 };
                true
            }
            _ => false,
        };
        self.backdrop.SetOpacity(if clear { 0.64 } else { 1.0 })?;
        let base_stops = (p.tint.0.alpha(p.tint.0.a.max(body)), p.tint.1.alpha(p.tint.1.a.max(body)));
        self.base_tint.set(Some(base_stops));
        self.apply_tint()?;

        let top_edge = s.top_edge.get();
        let edge_stops: Vec<(f32, Color)> = if liquid_bezel {
            let mut stops = liquid_prismatic_edge(&p.edge(), p.dark);
            if top_edge {
                stops = stops.into_iter().rev().map(|(at, col)| (1.0 - at, col)).collect();
            }
            stops
        } else {
            let mut stops = p.edge();
            if top_edge {
                stops = stops.map(|(at, col)| (1.0 - at, col));
                stops.reverse();
            }
            stops.to_vec()
        };
        let rim = c.CreateLinearGradientBrush()?;
        rim.SetStartPoint(Vector2 { X: 0.0, Y: 0.0 })?;
        rim.SetEndPoint(Vector2 { X: 0.0, Y: 1.0 })?;
        for &(at, col) in &edge_stops {
            rim.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(at, ui_color(col))?)?;
        }
        self.rim.SetIsVisible(clear)?;
        self.edge.SetIsVisible(!clear)?;
        self.edge.SetBrush(&down(c, &edge_stops)?)?;
        self.catch_light(s.scale, clear, top_edge, liquid_bezel, p)?;
        self.rim.Shapes()?.GetAt(0)?.cast::<CompositionSpriteShape>()?.SetStrokeBrush(&rim)?;

        self.shadow.SetBrush(&s.shadow)?;
        let r = s.shadow_reach;
        self.shadow.StartAnimation(h!("Offset"), &expr(&HSTRING::from(format!("Vector3(g.px - g.w * g.ax - {r}, g.py - g.h * g.ay - {r}, 0)")))?)?;
        self.shadow.StartAnimation(h!("Size"), &expr(&HSTRING::from(format!("Vector2(g.w + {}, g.h + {})", r * 2.0, r * 2.0)))?)
    }

    /// Apply `base_tint` modulated by `scrim_boost` to the compositor tint brush.
    fn apply_tint(&self) -> Result<()> {
        let Some((top, bot)) = self.base_tint.get() else {
            return Ok(());
        };
        let delta = self.scrim_boost.get();
        let modulate = |col: Color| -> Color {
            if delta.abs() <= 1e-4 {
                col
            } else {
                col.alpha((col.a + delta).clamp(0.05, 0.95))
            }
        };
        let c = &self.gfx.compositor;
        let tint = c.CreateLinearGradientBrush()?;
        tint.SetStartPoint(Vector2 { X: 0.0, Y: 0.0 })?;
        tint.SetEndPoint(Vector2 { X: 0.0, Y: 1.0 })?;
        for (at, col) in [(0.0, modulate(top)), (1.0, modulate(bot))] {
            tint.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(at, ui_color(col))?)?;
        }
        self.tint.SetBrush(&tint)
    }

    /// Modulate the glass scrim tint alpha by `delta`, clamping resulting tint alpha within
    /// `[0.05, 0.95]` when the adaptive contrast guard responds to bright/dark backdrops.
    /// Returns without touching the compositor when `delta` is unchanged.
    pub fn set_scrim_boost(&self, delta: f32) -> Result<()> {
        let delta = if delta.is_finite() { delta.clamp(-0.90, 0.90) } else { 0.0 };
        if (self.scrim_boost.get() - delta).abs() <= 1e-4 {
            return Ok(());
        }
        self.scrim_boost.set(delta);
        self.apply_tint()
    }

    /// Current adaptive scrim alpha boost offset.
    pub fn scrim_boost(&self) -> f32 {
        self.scrim_boost.get()
    }

    /// What is behind the window, blurred (with optional curved-bezel refraction).
    fn live_styled(&self, p: &Palette, refract: Option<(&CompositionBrush, f32)>) -> Result<(CompositionBrush, bool)> {
        let c = &self.gfx.compositor;
        match c.CreateHostBackdropBrush() {
            Ok(behind) => lively_styled(c, &behind.cast()?, p, refract),
            Err(_) => Ok((c.CreateColorBrushWithColor(ui_color(p.solid))?.cast()?, true)),
        }
    }
    /// What makes it look like glass and not like a dark plate: light in the borders, and light that follows the pointer.
    /// When `liquid_bezel` is `true` (opt-in on Live/Mixed/Wallpaper), elevates the curved top/bottom caustics with
    /// cool-ice upper Fresnel dispersion, warm-ivory lower lens bounce, and subtle inner specular lift at 0% idle CPU.
    fn catch_light(&self, k: f32, clear: bool, top_edge: bool, liquid_bezel: bool, p: &Palette) -> Result<()> {
        let c = &self.gfx.compositor;
        let white = |a: f32| Color::WHITE.alpha(a);
        let cool_ice = |a: f32| Color { r: 0.88, g: 0.96, b: 1.0, a };
        let warm_ivory = |a: f32| Color { r: 1.0, g: 0.95, b: 0.87, a };
        let (strong, weak) = if liquid_bezel {
            if p.dark {
                (0.26, 0.13)
            } else {
                (0.76, 0.36)
            }
        } else if p.dark {
            (0.105, 0.040)
        } else {
            (0.42, 0.16)
        };
        let (tall, short) = if liquid_bezel { (28.0 * k, 18.0 * k) } else { (20.0 * k, 12.0 * k) };
        let ((up, up_h), (low, low_h)) = if top_edge { ((weak, short), (strong, tall)) } else { ((strong, tall), (weak, short)) };
        let up_stops: Vec<(f32, Color)> = if liquid_bezel {
            let tint = if top_edge { warm_ivory } else { cool_ice };
            vec![(0.0, tint(up)), (0.16, tint(up * 0.58)), (0.45, white(up * 0.20)), (1.0, white(0.0))]
        } else {
            vec![(0.0, white(up)), (0.35, white(up * 0.38)), (1.0, white(0.0))]
        };
        let low_stops: Vec<(f32, Color)> = if liquid_bezel {
            let tint = if top_edge { cool_ice } else { warm_ivory };
            vec![(0.0, white(0.0)), (0.55, white(low * 0.20)), (0.84, tint(low * 0.58)), (1.0, tint(low))]
        } else {
            vec![(0.0, white(0.0)), (0.65, white(low * 0.38)), (1.0, white(low))]
        };
        // As thick on a large panel as on the bar; bevel dominance mirrors when docked at top edge.
        for (v, h, y, stops) in [(&self.bevel[0], up_h, "", &up_stops), (&self.bevel[1], low_h, "+ Max(g.h - b, 0)", &low_stops)] {
            let place = |e: String| -> Result<ExpressionAnimation> {
                let e = self.expr(&HSTRING::from(e))?;
                e.SetScalarParameter(h!("b"), h)?;
                Ok(e)
            };
            v.StartAnimation(h!("Offset"), &place(format!("Vector3(g.px - g.w * g.ax, g.py - g.h * g.ay {y}, 0)"))?)?;
            v.StartAnimation(h!("Size"), &place("Vector2(g.w, Min(b, g.h))".into())?)?;
            v.SetBrush(&down(c, stops)?)?;
        }
        let sheen_boost = if liquid_bezel { 1.25 } else { 1.0 };
        for (v, reach, strength) in [(&self.spark, 190.0 * k, if clear { 0.30 } else { 0.95 }), (&self.sheen, 300.0 * k, (if p.dark { 0.13 } else { 0.30 }) * sheen_boost)] {
            v.SetSize(Vector2 { X: reach * 2.0, Y: reach * 2.0 })?;
            v.SetBrush(&light(c, p.spark())?)?;
            for (name, e) in [(h!("Offset"), format!("Vector3(l.lx - {reach}, l.ly - {reach}, 0)")), (h!("Opacity"), format!("l.lk * {}", strength * p.lit))] {
                let e = c.CreateExpressionAnimationWithExpression(&HSTRING::from(e))?;
                e.SetReferenceParameter(h!("l"), &self.lens)?;
                v.StartAnimation(name, &e)?;
            }
        }
        // A band of light, leaning, with one soft and one sharper side.
        let band = c.CreateLinearGradientBrush()?;
        band.SetStartPoint(Vector2 { X: 0.0, Y: 0.0 })?;
        band.SetEndPoint(Vector2 { X: 1.0, Y: 0.0 })?;
        let bright = if p.dark { 0.15 } else { 0.50 } * p.lit;
        for (at, a) in [(0.0, 0.0), (0.55, bright * 0.35), (0.80, bright), (0.90, bright * 0.25), (1.0, 0.0)] {
            band.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(at, ui_color(white(a)))?)?;
        }
        self.gleam.SetBrush(&band)?;
        self.gleam.SetRotationAngleInDegrees(18.0)?;
        let aura_c = self.aura_col.get().unwrap_or(p.accent);
        self.aura.SetBrush(&light(c, aura_c.alpha(1.0))?)?;
        let aura_h = 130.0 * k;
        let off = self.expr(h!("Vector3(g.px - g.w * g.ax - g.w * 0.1, g.py - g.h * g.ay + g.h - Min(g.h, m) * 0.75, 0)"))?;
        off.SetScalarParameter(h!("m"), aura_h)?;
        self.aura.StartAnimation(h!("Offset"), &off)?;
        let sz = self.expr(h!("Vector2(g.w * 1.2, Min(g.h, m) * 1.5)"))?;
        sz.SetScalarParameter(h!("m"), aura_h)?;
        self.aura.StartAnimation(h!("Size"), &sz)
    }
    /// The colour of what plays. Preserved across subsequent `style()` calls until updated or cleared.
    pub fn aura_color(&self, col: Color) -> Result<()> {
        self.aura_col.set(Some(col));
        self.aura.SetBrush(&light(&self.gfx.compositor, col.alpha(1.0))?)
    }
    /// Clear any custom aura override so future `style()` calls follow the palette accent again.
    pub fn reset_aura_color(&self) {
        self.aura_col.set(None);
    }
    /// Light from below in time with the music, `0` for none.
    /// Uses asymmetric studio audio physics: punchy fast attack on rise, smooth gravitational release on fall.
    pub fn pulse(&self, loud: f32, time: Duration) -> Result<()> {
        let loud = if loud.is_finite() { loud.clamp(0.0, 1.0) } else { 0.0 };
        let prev = self.loud.replace(loud);
        if (prev - loud).abs() < 1e-4 {
            return Ok(());
        }
        let c = &self.gfx.compositor;
        let a = c.CreateScalarKeyFrameAnimation()?;
        let (dur, rising) = audio_envelope(prev, loud, time);
        if time.is_zero() {
            a.InsertKeyFrameWithEasingFunction(1.0, loud * 0.30, &c.CreateLinearEasingFunction()?)?;
        } else {
            let ease = if rising {
                c.CreateCubicBezierEasingFunction(Vector2 { X: 0.12, Y: 0.92 }, Vector2 { X: 0.22, Y: 1.0 })?
            } else {
                c.CreateCubicBezierEasingFunction(Vector2 { X: 0.25, Y: 0.1 }, Vector2 { X: 0.25, Y: 1.0 })?
            };
            a.InsertKeyFrameWithEasingFunction(1.0, loud * 0.30, &ease)?;
        }
        a.SetDuration(span(dur))?;
        self.aura.StartAnimation(h!("Opacity"), &a)
    }
    /// Light runs once over the glass, from the left to the right of where it is heading.
    pub fn gleam(&self, k: f32, time: Duration, after: Duration) -> Result<()> {
        self.gleam_from(k, 0.0, time, after)
    }
    /// Origin-aware opening gleam sweeping dynamically from the trigger's horizontal side (`origin_x_frac` in `0.0..=1.0`).
    /// Values `<= 0.5` sweep left-to-right; values `> 0.5` sweep right-to-left with mirrored lean angle.
    pub fn gleam_from(&self, k: f32, origin_x_frac: f32, time: Duration, after: Duration) -> Result<()> {
        let r = self.target().rect;
        if time.is_zero() || r.w < 1.0 {
            return Ok(());
        }
        let k = if k.is_finite() && k > 0.0 { k } else { 1.0 };
        let origin = if origin_x_frac.is_finite() { origin_x_frac.clamp(0.0, 1.0) } else { 0.0 };
        let c = &self.gfx.compositor;
        // Leaning, it has to be longer than the glass is high.
        let (w, h) = ((r.w * 0.34).clamp(90.0 * k, 260.0 * k), r.h * 1.2 + 240.0 * k);
        let lean = h * 0.5 * 18f32.to_radians().sin();
        let (start_x, end_x, angle) =
            if origin <= 0.5 { ((r.x - w - lean) + origin * (r.w * 0.45), r.right() + lean, 18.0) } else { ((r.right() + lean) - (1.0 - origin) * (r.w * 0.45), r.x - w - lean, -18.0) };
        self.gleam.SetRotationAngleInDegrees(angle)?;
        self.gleam.SetSize(Vector2 { X: w, Y: h })?;
        self.gleam.SetCenterPoint(Vector3 { X: w / 2.0, Y: h / 2.0, Z: 0.0 })?;
        self.gleam.SetOffset(Vector3 { X: start_x, Y: r.cy() - h / 2.0, Z: 0.0 })?;
        let run = c.CreateScalarKeyFrameAnimation()?;
        run.InsertKeyFrame(0.0, start_x)?;
        run.InsertKeyFrameWithEasingFunction(1.0, end_x, &c.CreateCubicBezierEasingFunction(Vector2 { X: 0.35, Y: 0.0 }, Vector2 { X: 0.25, Y: 1.0 })?)?;
        let show = c.CreateScalarKeyFrameAnimation()?;
        [(0.0, 0.0), (0.12, 1.0), (0.75, 1.0), (1.0, 0.0)].iter().try_for_each(|(t, o)| show.InsertKeyFrame(*t, *o))?;
        for (name, a) in [(h!("Offset.X"), &run), (h!("Opacity"), &show)] {
            a.SetDuration(span(time))?;
            if !after.is_zero() {
                a.SetDelayTime(span(after))?;
                a.SetDelayBehavior(AnimationDelayBehavior::SetInitialValueBeforeDelay)?;
            }
            self.gleam.StartAnimation(name, a)?;
        }
        Ok(())
    }
    /// Have a picture ready to take the place of the live backdrop.
    fn cover(&self, picture: Option<CompositionBrush>) -> Result<()> {
        self.turned_at.set(None);
        self.backdrop.SetIsVisible(true)?;
        let was = self.cover.take();
        let Some(picture) = picture else {
            self.calm.set(false);
            if let Some((v, _)) = was {
                v.Parent()?.Children()?.Remove(&v)?;
            }
            return Ok(());
        };
        let v = match was {
            Some((v, _)) => v,
            None => {
                let v = self.gfx.compositor.CreateSpriteVisual()?;
                self.backdrop.Parent()?.Children()?.InsertAbove(&v, &self.backdrop)?;
                v
            }
        };
        v.SetBrush(&picture)?;
        v.SetSize(self.rim.Size()?)?;
        let calm = self.calm.get();
        fade(&v, None, if calm { 1.0 } else { 0.0 }, Duration::ZERO, Duration::ZERO)?;
        self.cover.replace(Some((v, self.backdrop.Brush()?)));
        self.rest_one()
    }
    /// Nothing is behind it but the wallpaper, so a picture of that will do: the live backdrop costs the compositor
    /// work with every frame of the screen, whatever is behind. Only for `Backdrop::Mixed`.
    pub fn calm(&self, on: bool, time: Duration) -> Result<()> {
        let cover = self.cover.borrow();
        let Some((v, live)) = cover.as_ref().filter(|_| self.calm.get() != on) else { return Ok(()) };
        self.calm.set(on);
        self.backdrop.SetBrush(live)?;
        self.backdrop.SetIsVisible(true)?;
        v.SetIsVisible(true)?;
        let to = if on { 1.0 } else { 0.0 };
        // From wherever it is if it was still turning.
        let from = self.turned_at.get().is_none().then_some(1.0 - to);
        fade(v, from, to, time, Duration::ZERO)?;
        self.turned_at.set(Some(Instant::now() + time));
        Ok(())
    }
    /// Let the one that is not to be seen rest.
    fn rest_one(&self) -> Result<()> {
        let cover = self.cover.borrow();
        let Some((v, _)) = cover.as_ref() else { return Ok(()) };
        let calm = self.calm.get();
        v.SetIsVisible(calm)?;
        self.backdrop.SetIsVisible(!calm)?;
        if calm {
            self.backdrop.SetBrush(None)?;
        }
        Ok(())
    }

    pub fn resize_overlay(&self, w: f32, h: f32) -> Result<()> {
        let s = Vector2 { X: w, Y: h };
        self.rim.SetSize(s)?;
        self.edge.Parent()?.cast::<Visual>()?.SetSize(s)?;
        self.body.SetSize(s)?;
        self.content.SetSize(s)?;
        if let Some((v, _)) = &*self.cover.borrow() {
            v.SetSize(s)?;
        }
        if self.static_backdrop.get() {
            self.backdrop.SetSize(s)?;
        }
        Ok(())
    }

    /// Tie content of size `w`×`h` to the resting point: while the glass grows from its bottom
    /// edge the content stays on that edge and is only uncovered.
    pub fn pin(&self, v: &ContainerVisual, w: f32, h: f32) -> Result<()> {
        v.SetSize(Vector2 { X: w, Y: h })?;
        let x = self.gfx.compositor.CreateExpressionAnimationWithExpression(&HSTRING::from(format!("Vector3(g.px - {w} * g.ax, g.py - {h} * g.ay, 0)")))?;
        x.SetReferenceParameter(h!("g"), &self.props)?;
        v.StartAnimation(h!("Offset"), &x)
    }

    fn numbers(&self, s: Shape) -> [f32; 5] {
        let (ax, ay) = self.anchor.get();
        [s.rect.x + s.rect.w * ax, s.rect.y + s.rect.h * ay, s.rect.w, s.rect.h, s.radius]
    }

    /// Change the resting point without moving anything.
    pub fn set_anchor(&self, ax: f32, ay: f32) -> Result<()> {
        if self.anchor.get() == (ax, ay) {
            return Ok(());
        }
        let now = Instant::now();
        let shape = self.shape(now);
        self.anchor.set((ax, ay));
        self.props.InsertScalar(h!("ax"), ax)?;
        self.props.InsertScalar(h!("ay"), ay)?;
        self.move_to(shape, None)
    }

    /// Head for a shape. `None` jumps there.
    pub fn move_to(&self, s: Shape, spring: Option<Spring>) -> Result<()> {
        if !s.rect.x.is_finite() || !s.rect.y.is_finite() || !s.rect.w.is_finite() || !s.rect.h.is_finite() || !s.radius.is_finite() {
            return Ok(());
        }
        let now = Instant::now();
        let target = self.numbers(s);
        let mut vals = self.values.borrow_mut();
        for (i, a) in vals.iter_mut().enumerate() {
            if a.target() == target[i] && (spring.is_some() || a.settled(now)) {
                continue;
            }
            drive(&self.gfx.compositor, &self.props, NAMES[i], a, target[i], spring, now)?;
        }
        Ok(())
    }
    /// Where it is on screen right now.
    pub fn shape(&self, now: Instant) -> Shape {
        let v = self.values.borrow();
        let [px, py, w, h, r] = [0, 1, 2, 3, 4].map(|i| v[i].value(now));
        let (ax, ay) = self.anchor.get();
        Shape { rect: rect(px - w * ax, py - h * ay, w, h), radius: r }
    }
    pub fn target(&self) -> Shape {
        let v = self.values.borrow();
        let [px, py, w, h, r] = [0, 1, 2, 3, 4].map(|i| v[i].target());
        let (ax, ay) = self.anchor.get();
        Shape { rect: rect(px - w * ax, py - h * ay, w, h), radius: r }
    }
    /// How long until nothing of it is more than a pixel from where it belongs.
    pub fn left(&self, now: Instant) -> Duration {
        self.values.borrow().iter().map(|v| v.left(now, 1.0)).max().unwrap_or_default()
    }
    pub fn settled(&self, now: Instant) -> bool {
        self.values.borrow().iter().all(|v| v.settled(now))
    }
    pub fn visible(&self) -> bool {
        self.visible.get()
    }
    /// Whether a transient GPU optical blur effect is currently attached to this glass's pop layer.
    pub fn blur_active(&self) -> bool {
        self.pop_layer.cast::<LayerVisual>().ok().and_then(|lv| lv.Effect().ok()).is_some()
    }
    fn current_blur_sigma(&self, now: Instant) -> f32 {
        if !self.blur_active() {
            return 0.0;
        }
        let Some((started, dur, from, to)) = self.blur_anim.get() else {
            return 0.0;
        };
        if dur.is_zero() {
            return to;
        }
        let t = (now.saturating_duration_since(started).as_secs_f32() / dur.as_secs_f32()).clamp(0.0, 1.0);
        // Smooth fast-out estimate matching `ease()` cubic-bezier(0.16, 1.0, 0.3, 1.0).
        let u = 1.0 - (1.0 - t).powi(3);
        (from + (to - from) * u).clamp(0.0, 5.0)
    }
    fn clear_blur(&self) {
        self.blur_until.set(None);
        self.blur_anim.set(None);
        if let Ok(lv) = self.pop_layer.cast::<LayerVisual>() {
            let _ = lv.SetEffect(None);
        }
    }
    pub fn show(&self) -> Result<()> {
        self.visible.set(true);
        self.fade_until.set(None);
        self.pop_in_until.set(None);
        self.clear_blur();
        self.root.SetIsVisible(true)?;
        fade(&self.root, None, 1.0, Duration::ZERO, Duration::ZERO)?;
        scale(&self.root, None, 1.0, None, Duration::ZERO)
    }
    pub fn hide(&self) -> Result<()> {
        self.visible.set(false);
        self.fade_until.set(None);
        self.pop_in_until.set(None);
        self.clear_blur();
        self.root.SetIsVisible(false)
    }
    /// Give way a little under the finger.
    pub fn press(&self, down: bool, on: Option<Spring>) -> Result<()> {
        if self.pressed.replace(down) == down {
            return Ok(());
        }
        let popping = self.pop_in_until.get().is_some_and(|t| {
            if Instant::now() < t {
                true
            } else {
                self.pop_in_until.set(None);
                false
            }
        });
        if !popping {
            let r = self.target().rect;
            self.root.SetCenterPoint(Vector3 { X: r.cx(), Y: r.cy(), Z: 0.0 })?;
        }
        scale(&self.root, None, if down { 0.955 } else { 1.0 }, on, Duration::ZERO)
    }
    /// Rise towards the pointer by `dy` pixels; 0 to lie down again.
    pub fn lift(&self, dy: f32, on: Option<Spring>) -> Result<()> {
        if self.lifted.replace(dy) == dy {
            return Ok(());
        }
        go(&self.root, h!("Offset.Y"), None, dy, on, Duration::ZERO)
    }
    /// The point that stays while the glass grows, for expressions about it.
    pub(crate) fn rest(&self, v: &Visual) -> Result<()> {
        let x = self.gfx.compositor.CreateExpressionAnimationWithExpression(h!("Vector3(g.px, g.py, 0)"))?;
        x.SetReferenceParameter(h!("g"), &self.props)?;
        v.StartAnimation(h!("CenterPoint"), &x)
    }
    pub fn anchor(&self) -> (f32, f32) {
        self.anchor.get()
    }
    /// Fade and scale in from the point nearest its owner.
    pub fn pop_in(&self, from: (f32, f32), time: Duration) -> Result<()> {
        self.pop_in_opts(from, time, false)
    }
    /// Fade and scale in, with optional transient GPU optical blur dissolve (`blur_bridge: false` by default).
    pub fn pop_in_opts(&self, from: (f32, f32), time: Duration, blur_bridge: bool) -> Result<()> {
        self.show()?;
        if time.is_zero() {
            return Ok(());
        }
        let now = Instant::now();
        self.pop_in_until.set(Some(now + time));
        self.root.SetCenterPoint(Vector3 { X: from.0, Y: from.1, Z: 0.0 })?;
        fade(&self.root, Some(0.0), 1.0, time, Duration::ZERO)?;
        zoom(&self.root, Some(0.93), 1.0, time)?;
        if blur_bridge {
            let vis: Visual = self.pop_layer.cast()?;
            if blur_dissolve(&vis, 4.2, 0.0, time, Duration::ZERO).unwrap_or(false) {
                self.blur_anim.set(Some((now, time, 4.2, 0.0)));
                // Watchdog slack (+120 ms) lets `ScopedBatch::Completed` detach cleanly on exact GPU finish.
                self.blur_until.set(Some(now + time + Duration::from_millis(120)));
            }
        }
        Ok(())
    }
    pub fn pop_out(&self, time: Duration) -> Result<()> {
        self.pop_out_opts(time, false)
    }
    /// Fade and scale out, with optional transient GPU optical blur dissolve (`blur_bridge: false` by default).
    pub fn pop_out_opts(&self, time: Duration, blur_bridge: bool) -> Result<()> {
        if time.is_zero() {
            return self.hide();
        }
        if !self.visible() {
            return if self.fade_until.get().is_some() { Ok(()) } else { self.hide() };
        }
        let now = Instant::now();
        let start_sigma = self.current_blur_sigma(now);
        self.visible.set(false);
        self.pop_in_until.set(None);
        self.blur_until.set(None);
        self.fade_until.set(Some(now + time));
        fade(&self.root, None, 0.0, time, Duration::ZERO)?;
        zoom(&self.root, None, 0.96, time)?;
        if blur_bridge {
            let vis: Visual = self.pop_layer.cast()?;
            if blur_dissolve(&vis, start_sigma, 3.8, time, Duration::ZERO).unwrap_or(false) {
                self.blur_anim.set(Some((now, time, start_sigma, 3.8)));
            } else {
                self.clear_blur();
            }
        } else {
            self.clear_blur();
        }
        Ok(())
    }
    /// On its way out, but still to be seen.
    pub fn leaving(&self) -> bool {
        self.fade_until.get().is_some()
    }
    /// Finish a `pop_out`, `calm`, and any transient optical blur bridge. Returns when to call again.
    pub fn tick(&self, now: Instant) -> Result<Option<Instant>> {
        if self.turned_at.get().is_some_and(|t| now >= t) {
            self.turned_at.set(None);
            self.rest_one()?;
        }
        if self.blur_until.get().is_some_and(|t| now >= t) {
            self.clear_blur();
        }
        if self.fade_until.get().is_some_and(|t| now >= t) {
            self.hide()?;
        }
        Ok(self.fade_until.get().into_iter().chain(self.turned_at.get()).chain(self.blur_until.get()).min())
    }
}

/// Colours from top to bottom.
fn down(c: &Compositor, stops: &[(f32, Color)]) -> Result<CompositionLinearGradientBrush> {
    let b = c.CreateLinearGradientBrush()?;
    b.SetStartPoint(Vector2 { X: 0.0, Y: 0.0 })?;
    b.SetEndPoint(Vector2 { X: 0.0, Y: 1.0 })?;
    for (at, col) in stops {
        b.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(*at, ui_color(*col))?)?;
    }
    Ok(b)
}

/// Dual-tone subtle prismatic edge gradient for the native Liquid Glass optical bezel:
/// cool-cyan specular lip on top, crisp translucent body through the middle, warm-ivory internal lens bounce below.
fn liquid_prismatic_edge(base: &[(f32, Color)], dark: bool) -> Vec<(f32, Color)> {
    let top_base = base.first().map(|s| s.1).unwrap_or(Color::WHITE.alpha(0.25));
    let mid_base = base.get(base.len() / 2).map(|s| s.1).unwrap_or(Color::WHITE.alpha(0.10));
    let bot_base = base.last().map(|s| s.1).unwrap_or(Color::WHITE.alpha(0.12));
    let mix = |a: Color, b: Color, t: f32, da: f32, max_a: f32| Color {
        r: (a.r * (1.0 - t) + b.r * t).clamp(0.0, 1.0),
        g: (a.g * (1.0 - t) + b.g * t).clamp(0.0, 1.0),
        b: (a.b * (1.0 - t) + b.b * t).clamp(0.0, 1.0),
        a: (a.a + da).clamp(0.0, max_a),
    };
    let cool = Color { r: 0.56, g: 0.90, b: 1.0, a: 1.0 };
    let warm = Color { r: 1.0, g: 0.89, b: 0.72, a: 1.0 };
    let (top_da, top_max, bot_da, bot_max) = if dark { (0.28, 0.88, 0.18, 0.62) } else { (0.20, 0.98, 0.16, 0.85) };
    vec![
        (0.0, mix(top_base, cool, 0.55, top_da, top_max)),
        (0.18, mix(top_base, Color::WHITE, 0.32, top_da * 0.42, top_max)),
        (0.52, mid_base),
        (0.84, mix(bot_base, warm, 0.38, bot_da * 0.48, bot_max)),
        (1.0, mix(bot_base, warm, 0.60, bot_da, bot_max)),
    ]
}

/// Whether glass was last made with the curve that holds back what is bright: 0 not yet, 1 with, 2 without.
pub static TAMED: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// One-time probe cache for `CLSID_D2D1DisplacementMap` support in `Windows.UI.Composition`
/// (`0` = unprobed, `1` = supported, `2` = unsupported).
static DISPLACE_SUPPORT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Probe `Effect::displace` support at most once per process so unsupported platforms (Win10/11
/// `[NoComposition]` `E_INVALIDARG`) skip allocating `bevel_cache` and failing `CreateEffectFactory`
/// on every `Glass::style` call while still activating the native prismatic `liquid_bezel`.
pub(crate) fn displace_supported(c: &Compositor) -> bool {
    match DISPLACE_SUPPORT.load(std::sync::atomic::Ordering::Relaxed) {
        1 => return true,
        2 => return false,
        _ => {}
    }
    let ok = (|| -> Result<bool> {
        let s0: IGraphicsEffectSource = CompositionEffectSourceParameter::Create(h!("blurred"))?.cast()?;
        let s1: IGraphicsEffectSource = CompositionEffectSourceParameter::Create(h!("bevel"))?.cast()?;
        let factory = c.CreateEffectFactory(&Effect::displace(s0, s1, 1.0))?;
        Ok(!matches!(factory.LoadStatus()?, CompositionEffectFactoryLoadStatus::EffectTooComplex | CompositionEffectFactoryLoadStatus::Other))
    })()
    .unwrap_or(false);
    DISPLACE_SUPPORT.store(if ok { 1 } else { 2 }, std::sync::atomic::Ordering::Relaxed);
    ok
}

/// Asymmetric studio audio envelope: fast punchy attack (`<= 38ms`, scaling up to `152ms` when
/// `time > 150ms` under `slow_mo`) on rise, smooth gravitational release (`>= 170ms`) on fall.
/// Instant (`1ms`) when `time` is zero.
pub(crate) fn audio_envelope(prev: f32, next: f32, time: Duration) -> (Duration, bool) {
    let rising = next > prev;
    if time.is_zero() {
        return (Duration::from_millis(1), rising);
    }
    if rising {
        let cap = if time > Duration::from_millis(150) { Duration::from_millis(152) } else { Duration::from_millis(38) };
        (time.min(cap).max(Duration::from_millis(1)), true)
    } else {
        (time.max(Duration::from_millis(170)), false)
    }
}

/// Let what is dark behind the glass through as it is, hold back what is bright, so that there is no need for much tint to read
/// what is on it. Raw blur also washes colours out; put some life back. The answer says whether the curve worked.
fn lively(c: &Compositor, blurred: &CompositionBrush, p: &Palette) -> Result<(CompositionBrush, bool)> {
    lively_styled(c, blurred, p, None)
}
fn lively_styled(c: &Compositor, blurred: &CompositionBrush, p: &Palette, refract: Option<(&CompositionBrush, f32)>) -> Result<(CompositionBrush, bool)> {
    toned_styled(c, blurred, p, if p.dark { (2.0, 1.55) } else { (1.45, 1.35) }, refract)
}
/// The glass of a whole window: the same tone, with only a breath of the colours behind it.
pub fn quiet(c: &Compositor, blurred: &CompositionBrush, p: &Palette) -> Result<(CompositionBrush, bool)> {
    toned_styled(c, blurred, p, (0.50, 0.45), None)
}
/// `strong`: how much colour with the tone curve, and without it.
/// When `refract` is `Some`, composes `Effect::displace` over the blurred backdrop and falls back
/// silently to the non-refractive brush if `CreateEffectFactory` fails or reports `EffectTooComplex`.
fn toned_styled(c: &Compositor, blurred: &CompositionBrush, p: &Palette, strong: (f32, f32), refract: Option<(&CompositionBrush, f32)>) -> Result<(CompositionBrush, bool)> {
    let make = |tame: bool, disp: Option<(&CompositionBrush, f32)>| -> Result<CompositionBrush> {
        let mut src: IGraphicsEffectSource = CompositionEffectSourceParameter::Create(h!("blurred"))?.cast()?;
        if let Some((_, disp_scale)) = disp {
            let map_src: IGraphicsEffectSource = CompositionEffectSourceParameter::Create(h!("bevel"))?.cast()?;
            src = Effect::displace(src, map_src, disp_scale).cast()?;
        }
        if tame {
            let (most, bend, least) = p.curve();
            src = Effect::curve(src, most, bend, least).cast()?;
        }
        let factory = c.CreateEffectFactory(&Effect::saturation(src, if tame { strong.0 } else { strong.1 }))?;
        if matches!(factory.LoadStatus()?, CompositionEffectFactoryLoadStatus::EffectTooComplex | CompositionEffectFactoryLoadStatus::Other) {
            return Err(factory.ExtendedError().map(Error::from).unwrap_or_else(|_| Error::empty()));
        }
        let brush = factory.CreateBrush()?;
        brush.SetSourceParameter(h!("blurred"), blurred)?;
        if let Some((map_brush, _)) = disp {
            brush.SetSourceParameter(h!("bevel"), map_brush)?;
        }
        brush.cast()
    };
    if let Some(disp) = refract {
        if let Ok(b) = make(true, Some(disp)) {
            TAMED.store(1, std::sync::atomic::Ordering::Relaxed);
            return Ok((b, true));
        }
    }
    let tamed = make(true, None);
    TAMED.store(if tamed.is_ok() { 1 } else { 2 }, std::sync::atomic::Ordering::Relaxed);
    match tamed {
        Ok(b) => Ok((b, true)),
        Err(_) => Ok((make(false, None)?, false)),
    }
}

/// Safe, opt-in GPU-thread transient optical blur dissolve for a `LayerVisual` (e.g. `Glass`'s pop layer).
/// Clamps blur sigma to `<= 5.0 px`, animates `"Blur.BlurAmount"` smoothly on the compositor thread,
/// detaches the layer effect automatically when dissolving to `0.0` so text is never left blurry at rest,
/// and returns `Ok(false)` gracefully if `v` is not a `LayerVisual` or the GPU/driver rejects the effect.
pub fn blur_dissolve(v: &Visual, from_sigma: f32, to_sigma: f32, time: Duration, delay: Duration) -> Result<bool> {
    let Ok(layer) = v.cast::<LayerVisual>() else {
        return Ok(false);
    };
    if !from_sigma.is_finite() || !to_sigma.is_finite() {
        let _ = layer.SetEffect(None);
        return Ok(false);
    }
    let from = from_sigma.clamp(0.0, 5.0);
    let to = to_sigma.clamp(0.0, 5.0);
    if time.is_zero() || (from <= 1e-3 && to <= 1e-3) {
        let _ = layer.SetEffect(None);
        return Ok(false);
    }
    let Ok(c) = v.Compositor() else {
        return Ok(false);
    };
    let Ok(factory) = blur_factory(&c, from) else {
        return Ok(false);
    };
    let Ok(brush) = factory.CreateBrush() else {
        return Ok(false);
    };
    let _ = brush.Properties().and_then(|p| p.InsertScalar(h!("Blur.BlurAmount"), from));
    let Ok(anim) = c.CreateScalarKeyFrameAnimation() else {
        return Ok(false);
    };
    if anim.InsertKeyFrame(0.0, from).is_err() || ease(&c).and_then(|e| anim.InsertKeyFrameWithEasingFunction(1.0, to, &e)).is_err() || anim.SetDuration(span(time)).is_err() {
        return Ok(false);
    }
    if !delay.is_zero() && (anim.SetDelayTime(span(delay)).is_err() || anim.SetDelayBehavior(AnimationDelayBehavior::SetInitialValueBeforeDelay).is_err()) {
        return Ok(false);
    }
    if layer.SetEffect(&brush).is_err() {
        return Ok(false);
    }
    let batch = if to <= 1e-3 { c.CreateScopedBatch(CompositionBatchTypes::Animation).ok() } else { None };
    if brush.StartAnimation(h!("Blur.BlurAmount"), &anim).is_err() {
        if let Some(b) = batch {
            let _ = b.End();
        }
        let _ = layer.SetEffect(None);
        return Ok(false);
    }
    if let Some(batch) = batch {
        let layer_done = layer.clone();
        let brush_done = brush.clone();
        let _ = batch.Completed(&TypedEventHandler::new(move |_, _| {
            if layer_done.Effect().ok().as_ref() == Some(&brush_done) {
                let _ = layer_done.SetEffect(None);
            }
            Ok(())
        }));
        let _ = batch.End();
    }
    Ok(true)
}

/// Run one number on a spring in the compositor, starting from where it is and how fast it moves.
pub fn drive(c: &Compositor, props: &CompositionPropertySet, name: &HSTRING, a: &mut Animated, target: f32, spring: Option<Spring>, now: Instant) -> Result<()> {
    let from = a.value(now);
    let v = a.go(now, target, spring);
    match spring {
        Some(s) if !a.settled(now) => {
            let x = c.CreateSpringScalarAnimation()?;
            x.SetDampingRatio(s.zeta)?;
            x.SetPeriod(span(s.period()))?;
            x.SetInitialValue(&single(from)?)?;
            x.SetInitialVelocity(v)?;
            x.SetFinalValue(&single(target)?)?;
            props.StartAnimation(name, &x)
        }
        _ => {
            props.InsertScalar(name, target)?;
            put(props, name, target)
        }
    }
}

pub fn fade(v: &impl Interface, from: Option<f32>, to: f32, time: Duration, delay: Duration) -> Result<()> {
    let v: Visual = v.cast()?;
    if time.is_zero() {
        v.SetOpacity(to)?;
        return put(&v, h!("Opacity"), to);
    }
    let c = v.Compositor()?;
    let a = c.CreateScalarKeyFrameAnimation()?;
    if let Some(f) = from {
        a.InsertKeyFrame(0.0, f)?;
    }
    a.InsertKeyFrameWithEasingFunction(1.0, to, &ease(&c)?)?;
    a.SetDuration(span(time))?;
    if !delay.is_zero() {
        a.SetDelayTime(span(delay))?;
        a.SetDelayBehavior(AnimationDelayBehavior::SetInitialValueBeforeDelay)?;
    }
    v.StartAnimation(h!("Opacity"), &a)
}

/// Both sides of a visual's size, each animated on its own: other movements touch only one of them.
const SIDES: [&HSTRING; 2] = [h!("Scale.X"), h!("Scale.Y")];

pub fn zoom(v: &impl Interface, from: Option<f32>, to: f32, time: Duration) -> Result<()> {
    let v: Visual = v.cast()?;
    let c = v.Compositor()?;
    let a = c.CreateScalarKeyFrameAnimation()?;
    if let Some(f) = from {
        a.InsertKeyFrame(0.0, f)?;
    }
    a.InsertKeyFrameWithEasingFunction(1.0, to, &ease(&c)?)?;
    a.SetDuration(span(time.max(Duration::from_millis(1))))?;
    SIDES.iter().try_for_each(|n| v.StartAnimation(n, &a))
}

/// Set one number of something that may be moving, at once. An animation surely takes the place of
/// the one before. A value set after stopping that one can get lost, because the compositor skips
/// what it believes to be there already and does not know where the animation has got to.
pub fn put(o: &impl Interface, name: &HSTRING, v: f32) -> Result<()> {
    let o: CompositionObject = o.cast()?;
    let a = o.Compositor()?.CreateScalarKeyFrameAnimation()?;
    a.InsertKeyFrame(0.0, v)?;
    a.InsertKeyFrame(1.0, v)?;
    a.SetDuration(span(Duration::from_millis(1)))?;
    o.StartAnimation(name, &a)
}

/// Send one number of something to a value: on a spring that starts from where it is, as fast as it
/// moves, or from `from`; without a spring at once. It sets out `after` a while.
pub fn go(o: &impl Interface, name: &HSTRING, from: Option<f32>, to: f32, on: Option<Spring>, after: Duration) -> Result<()> {
    go_vel(o, name, from, to, 0.0, on, after)
}

/// Send one number of something to a value on a spring with an explicit initial `velocity` (units/sec)
/// for seamless drag/gesture momentum handoff.
pub fn go_vel(o: &impl Interface, name: &HSTRING, from: Option<f32>, to: f32, velocity: f32, on: Option<Spring>, after: Duration) -> Result<()> {
    if !to.is_finite() {
        return Ok(());
    }
    let o: CompositionObject = o.cast()?;
    let c = o.Compositor()?;
    let has_vel = velocity.is_finite() && velocity.abs() > 1e-3;
    let from = from.filter(|v| v.is_finite());
    // A spring without a way to go (and without velocity) would not even start, and leave everything as it is.
    let Some(s) = on.filter(|_| from != Some(to) || has_vel) else {
        return put(&o, name, to);
    };
    let a = c.CreateSpringScalarAnimation()?;
    a.SetDampingRatio(s.zeta)?;
    a.SetPeriod(span(s.period()))?;
    a.SetFinalValue(&single(to)?)?;
    if let Some(f) = from {
        a.SetInitialValue(&single(f)?)?;
    }
    if has_vel {
        a.SetInitialVelocity(velocity)?;
    }
    if !after.is_zero() {
        a.SetDelayTime(span(after))?;
        a.SetDelayBehavior(AnimationDelayBehavior::SetInitialValueBeforeDelay)?;
    }
    o.StartAnimation(name, &a)
}
pub fn scale(v: &impl Interface, from: Option<f32>, to: f32, on: Option<Spring>, after: Duration) -> Result<()> {
    SIDES.iter().try_for_each(|n| go(v, n, from, to, on, after))
}

/// Quick start, long soft landing.
pub fn ease(c: &Compositor) -> Result<CubicBezierEasingFunction> {
    c.CreateCubicBezierEasingFunction(Vector2 { X: 0.16, Y: 1.0 }, Vector2 { X: 0.3, Y: 1.0 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sheen_shapes::color::rgb;
    use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT};

    #[test]
    fn scrim_boost_clamps_deduplicates_and_updates_tint_safely() {
        std::thread::spawn(|| {
            let opts = DispatcherQueueOptions { dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
            let _dq = unsafe { CreateDispatcherQueueController(opts) }.expect("dispatcher queue");

            let gfx = Gfx::new().expect("gfx");
            let lens = Lens::new(&gfx).expect("lens");
            let glass = Glass::new(&gfx, (320.0, 120.0), &lens, 1.0).expect("glass");

            // Safe before style() is called, and NaN resets cleanly to 0.0.
            assert_eq!(glass.scrim_boost(), 0.0);
            glass.set_scrim_boost(f32::NAN).expect("nan no-op");
            assert_eq!(glass.scrim_boost(), 0.0);

            let style = GlassStyle::new(&gfx, Backdrop::Solid, 1.0, 0.8).expect("style");
            let pal = Palette::new(true, rgb(0x3b82f6), 0.35);
            glass.style(&style, &pal).expect("apply style");

            // Boost up, verify no-op repeat, clamp extreme positive & negative, then reset.
            glass.set_scrim_boost(0.25).expect("boost +0.25");
            assert!((glass.scrim_boost() - 0.25).abs() < 1e-5);
            glass.set_scrim_boost(0.25).expect("repeat no-op");

            glass.set_scrim_boost(5.0).expect("clamp high");
            assert!((glass.scrim_boost() - 0.90).abs() < 1e-5);
            let brush: CompositionLinearGradientBrush = glass.tint.Brush().expect("tint brush").cast().expect("linear gradient");
            let stops = brush.ColorStops().expect("stops");
            let top_a = stops.GetAt(0).expect("stop 0").Color().expect("color 0").A;
            let bot_a = stops.GetAt(1).expect("stop 1").Color().expect("color 1").A;
            let max_u8 = (0.95f32 * 255.0).round() as u8;
            assert!(top_a <= max_u8 && bot_a <= max_u8, "top_a={top_a} bot_a={bot_a} max={max_u8}");

            glass.set_scrim_boost(-5.0).expect("clamp low");
            let brush_low: CompositionLinearGradientBrush = glass.tint.Brush().expect("tint brush").cast().expect("linear gradient");
            let stops_low = brush_low.ColorStops().expect("stops");
            let low_top_a = stops_low.GetAt(0).expect("stop 0").Color().expect("color 0").A;
            let min_u8 = (0.05f32 * 255.0).round() as u8;
            assert!(low_top_a >= min_u8, "low_top_a={low_top_a} min={min_u8}");

            glass.set_scrim_boost(0.0).expect("reset");
            assert_eq!(glass.scrim_boost(), 0.0);
        })
        .join()
        .expect("scrim boost test thread");
    }

    #[test]
    fn bevel_normal_pixels_neutral_center_curved_edges_and_zero_panic() {
        // Edge-case guards: zero panic on zero, negative, NaN, and oversized parameters.
        assert!(bevel_normal_pixels(0, 12.0, 8.0).is_empty());
        assert!(bevel_normal_pixels(5000, 12.0, 8.0).is_empty());
        let flat = bevel_normal_pixels(16, f32::NAN, -3.0);
        assert_eq!(flat.len(), 16 * 16 * 4);
        assert!(flat.as_chunks::<4>().0.iter().all(|p| *p == [128, 128, 128, 255]));

        let n = 40u32;
        let px = bevel_normal_pixels(n, 14.0, 10.0);
        assert_eq!(px.len(), (n * n * 4) as usize);
        let at = |x: u32, y: u32| -> [u8; 4] {
            let i = ((y * n + x) * 4) as usize;
            [px[i], px[i + 1], px[i + 2], px[i + 3]]
        };

        // Premultiplied alpha invariant: full alpha everywhere.
        assert!(px.as_chunks::<4>().0.iter().all(|p| p[3] == 255));

        // Flat central interior (where text renders) is exact neutral (R=128, G=128).
        for y in 14..26 {
            for x in 14..26 {
                let [_, g, r, a] = at(x, y);
                assert_eq!((r, g, a), (128, 128, 255), "interior pixel ({x},{y}) must be neutral");
            }
        }

        // Outer edges bend symmetrically along outward normals (BGRA -> idx 2 = R = X, idx 1 = G = Y).
        let right = at(n - 1, n / 2);
        let left = at(0, n / 2);
        let bottom = at(n / 2, n - 1);
        let top = at(n / 2, 0);
        assert!(right[2] > 180 && right[1] == 128, "right edge R>128 G==128: {right:?}");
        assert!(left[2] < 76 && left[1] == 128, "left edge R<128 G==128: {left:?}");
        assert!(bottom[1] > 180 && bottom[2] == 128, "bottom edge G>128 R==128: {bottom:?}");
        assert!(top[1] < 76 && top[2] == 128, "top edge G<128 R==128: {top:?}");

        // Curved corners bend along both X and Y simultaneously.
        let br_corner = at(n - 4, n - 4);
        let tl_corner = at(3, 3);
        assert!(br_corner[2] > 128 && br_corner[1] > 128, "bottom-right corner: {br_corner:?}");
        assert!(tl_corner[2] < 128 && tl_corner[1] < 128, "top-left corner: {tl_corner:?}");
    }

    #[test]
    fn opt_in_refraction_lazy_cache_blur_bridge_gleam_and_audio_physics() {
        // Asymmetric studio audio envelope: fast attack <= 38ms (<= 152ms in slow_mo), gravitational release >= 170ms.
        let (atk_dur, atk) = audio_envelope(0.1, 0.8, Duration::from_millis(90));
        let (rel_dur, rel) = audio_envelope(0.8, 0.1, Duration::from_millis(90));
        assert!(atk && atk_dur <= Duration::from_millis(38));
        assert!(!rel && rel_dur >= Duration::from_millis(170));
        let (slow_atk_dur, slow_atk) = audio_envelope(0.1, 0.8, Duration::from_millis(360));
        assert!(slow_atk && slow_atk_dur == Duration::from_millis(152), "slow_mo rising attack must scale to 152ms, got {slow_atk_dur:?}");
        let (zero_dur, _) = audio_envelope(0.0, 1.0, Duration::ZERO);
        assert_eq!(zero_dur, Duration::from_millis(1));

        std::thread::spawn(|| {
            let opts = DispatcherQueueOptions { dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
            let _dq = unsafe { CreateDispatcherQueueController(opts) }.expect("dispatcher queue");

            let gfx = Gfx::new().expect("gfx");
            let lens = Lens::new(&gfx).expect("lens");
            let pal = Palette::new(true, rgb(0x3b82f6), 0.7);
            let glass = Glass::new(&gfx, (360.0, 180.0), &lens, 1.0).expect("glass");

            // Refraction defaults to false and allocates ZERO bevel cache until opted in on a live/wallpaper backdrop.
            let style = GlassStyle::new(&gfx, Backdrop::Live, 1.25, 1.0).expect("style");
            assert!(!style.refraction());
            assert!(!style.has_bevel_cache());
            assert!(!glass.blur_bridge());
            assert!(!glass.liquid_bezel_active());
            glass.style(&style, &pal).expect("non-refractive style");
            assert!(!style.has_bevel_cache(), "disabled refraction must never allocate bevel cache");
            assert!(!glass.liquid_bezel_active());
            let base_edge_stops = glass.edge.Brush().expect("base edge").cast::<CompositionLinearGradientBrush>().expect("grad").ColorStops().expect("stops").Size().expect("size");

            // Solid and Clear backdrops never bake refraction or activate liquid bezel even when flag is set.
            let solid = GlassStyle::new(&gfx, Backdrop::Solid, 1.0, 1.0).expect("solid").with_refraction(true);
            assert!(solid.refraction());
            glass.style(&solid, &pal).expect("solid ignores refraction");
            assert!(!solid.has_bevel_cache(), "solid backdrop must never bake refraction normal map");
            assert!(!glass.liquid_bezel_active());

            let clear = GlassStyle::new(&gfx, Backdrop::Clear(None), 1.0, 1.0).expect("clear").with_refraction(true);
            glass.style(&clear, &pal).expect("clear ignores refraction");
            assert!(!clear.has_bevel_cache(), "clear backdrop must never bake refraction normal map");
            assert!(!glass.liquid_bezel_active());

            // Live backdrop with opt-in refraction activates native prismatic Liquid Glass bezel;
            // bevel_cache is ONLY allocated when DComp supports DisplacementMap (skipped on Win11!).
            style.set_refraction(true);
            glass.style(&style, &pal).expect("refractive live style");
            assert_eq!(style.has_bevel_cache(), displace_supported(&gfx.compositor));
            assert!(glass.liquid_bezel_active());
            let liq_edge_stops = glass.edge.Brush().expect("liq edge").cast::<CompositionLinearGradientBrush>().expect("grad").ColorStops().expect("stops").Size().expect("size");
            assert_eq!(liq_edge_stops, 5, "prismatic liquid bezel rim has 5 dual-tone stops");
            let small_scale = GlassStyle::new(&gfx, Backdrop::Live, 0.5, 1.0).expect("small scale").with_refraction(true);
            glass.style(&small_scale, &pal).expect("small scale refractive style");
            style.set_refraction(false);
            assert!(!style.has_bevel_cache(), "disabling refraction must release bevel cache");
            glass.style(&style, &pal).expect("revert non-refractive");
            assert!(!glass.liquid_bezel_active());
            let reverted_stops = glass.edge.Brush().expect("rev edge").cast::<CompositionLinearGradientBrush>().expect("grad").ColorStops().expect("stops").Size().expect("size");
            assert_eq!(reverted_stops, base_edge_stops, "disabling refraction restores exact original edge stops");

            // Glass::aura_color preserves custom album-art aura across Glass::style() calls.
            let custom_aura = rgb(0xff4488);
            glass.aura_color(custom_aura).expect("custom aura");
            glass.style(&style, &pal).expect("restyle preserves custom aura");
            let aura_brush: CompositionRadialGradientBrush = glass.aura.Brush().expect("aura brush").cast().expect("radial");
            let aura_c0 = aura_brush.ColorStops().expect("stops").GetAt(0).expect("stop 0").Color().expect("col 0");
            assert_eq!((aura_c0.R, aura_c0.G, aura_c0.B), (0xff, 0x44, 0x88), "style() must preserve custom aura_color");
            glass.reset_aura_color();
            glass.style(&style, &pal).expect("restyle after reset follows accent");
            let reset_brush: CompositionRadialGradientBrush = glass.aura.Brush().expect("aura brush").cast().expect("radial");
            let reset_c0 = reset_brush.ColorStops().expect("stops").GetAt(0).expect("stop 0").Color().expect("col 0");
            let acc_ui = ui_color(pal.accent);
            assert_eq!((reset_c0.R, reset_c0.G, reset_c0.B), (acc_ui.R, acc_ui.G, acc_ui.B));

            // pop_layer is glass-rect-sized (NOT full 4K overlay-sized) and survives resize_overlay().
            glass.move_to(Shape { rect: rect(10.0, 10.0, 200.0, 80.0), radius: 14.0 }, None).expect("shape");
            glass.resize_overlay(3840.0, 2160.0).expect("resize overlay 4K");
            assert_eq!(glass.body.Size().expect("body size"), Vector2 { X: 3840.0, Y: 2160.0 });
            assert_eq!(glass.content.Size().expect("content size"), Vector2 { X: 3840.0, Y: 2160.0 });
            assert_ne!(glass.pop_layer.Size().expect("pop_layer size"), Vector2 { X: 3840.0, Y: 2160.0 }, "pop_layer must never be forced to 4K overlay size");
            assert!(glass.pop_layer.cast::<LayerVisual>().is_ok(), "pop_layer must be a LayerVisual");
            assert!(glass.content.Parent().expect("content parent") == glass.pop_layer);
            assert!(glass.pop_layer.Parent().expect("pop parent") == glass.body);

            // Glass::set_blur_bridge flag coordination (default false; disabling clears any active layer blur).
            glass.set_blur_bridge(true);
            assert!(glass.blur_bridge());
            glass.pop_in_opts((110.0, 90.0), Duration::from_millis(100), glass.blur_bridge()).expect("pop_in with blur_bridge");
            assert!(glass.blur_active());
            glass.set_blur_bridge(false);
            assert!(!glass.blur_bridge());
            assert!(!glass.blur_active(), "disabling blur_bridge must immediately detach layer blur");

            // Opt-in blur_dissolve: works on LayerVisual (pop_layer), returns false safely on SpriteVisual.
            let sprite = gfx.compositor.CreateSpriteVisual().expect("sprite");
            let sprite_vis: Visual = sprite.cast().expect("vis");
            assert!(!blur_dissolve(&sprite_vis, 2.5, 0.0, Duration::from_millis(120), Duration::ZERO).expect("sprite ok"));
            let pop_vis: Visual = glass.pop_layer.cast().expect("pop vis");
            assert!(blur_dissolve(&pop_vis, 2.5, 0.0, Duration::from_millis(120), Duration::ZERO).expect("layer blur ok"));
            assert!(!blur_dissolve(&pop_vis, f32::NAN, 0.0, Duration::from_millis(120), Duration::ZERO).expect("nan blur ok"));

            // pop_in_opts sets +120ms watchdog slack; interrupting with pop_out_opts clears blur_until
            // and starts from estimated active sigma (never snapping off mid-exit).
            let t0 = Instant::now();
            glass.pop_in_opts((110.0, 90.0), Duration::from_millis(100), true).expect("pop_in blur");
            let watchdog = glass.blur_until.get().expect("blur watchdog set");
            assert!(watchdog >= t0 + Duration::from_millis(200), "blur_until must include +120ms watchdog slack");
            // Interrupting with pop_out_opts clears pop_in's blur_until and preserves non-zero start sigma.
            let est_before = glass.current_blur_sigma(Instant::now());
            assert!(est_before > 0.5, "active pop_in blur sigma should be > 0.5, got {est_before}");
            glass.pop_out_opts(Duration::from_millis(140), true).expect("interrupt pop_out blur");
            assert!(glass.blur_until.get().is_none(), "pop_out_opts must clear stale pop_in blur_until");
            assert!(glass.blur_active(), "outgoing blur must remain attached during exit");
            let (_, _, out_from, out_to) = glass.blur_anim.get().expect("out blur_anim");
            assert!(out_from > 0.5 && (out_to - 3.8).abs() < 1e-4, "pop_out_opts must start from active sigma, got {out_from} -> {out_to}");
            // Ticking at t0 + 110ms (past old pop_in time, before fade_until) must NOT clear outgoing blur.
            glass.tick(t0 + Duration::from_millis(110)).expect("mid-exit tick");
            assert!(glass.blur_active(), "mid-exit tick must not strip outgoing blur");
            glass.hide().expect("hide clears blur");
            assert!(!glass.blur_active());

            // Normal pop_in_opts settles cleanly via watchdog tick.
            glass.pop_in_opts((110.0, 90.0), Duration::from_millis(80), true).expect("pop_in settle");
            glass.tick(Instant::now() + Duration::from_secs(1)).expect("tick clears blur");
            assert!(!glass.blur_active(), "blur effect must be detached after settling");

            // Origin-aware gleam from left and right trigger sides + go_vel + asymmetric pulse.
            glass.gleam_from(1.0, 0.1, Duration::from_millis(400), Duration::ZERO).expect("gleam left");
            glass.gleam_from(1.0, 0.9, Duration::from_millis(400), Duration::ZERO).expect("gleam right");
            glass.pulse(0.85, Duration::from_millis(80)).expect("pulse rise");
            glass.pulse(0.10, Duration::from_millis(80)).expect("pulse fall");
            go_vel(&glass.root, h!("Offset.X"), Some(0.0), 40.0, 320.0, Some(Spring::new(22.0, 0.85)), Duration::ZERO).expect("go_vel");
            go_vel(&glass.root, h!("Offset.X"), Some(40.0), 40.0, 200.0, Some(Spring::new(22.0, 0.85)), Duration::ZERO).expect("go_vel impulse");
        })
        .join()
        .expect("opt-in optics test thread");
    }
}
