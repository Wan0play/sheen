//! The canvas of a whole window: Direct2D on the graphics card into a swap chain that the compositor lays over the glass.
//! Whatever takes time to make (laid out text, brushes, uploaded pictures) is kept for as long as it is used.
use sheen_apps::{rect, Align, Canvas, Color, Picture, Rect, Text};
use sheen_compose::gfx::Gfx;
use sheen_compose::painter;
use std::collections::{HashMap, VecDeque};
use std::hash::Hash;
use std::rc::Rc;
use std::sync::Arc;
use windows::core::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::WinRT::Composition::ICompositorInterop;
use windows::UI::Composition::*;
use windows_numerics::{Matrix3x2, Vector2};

/// How many frames something may go unused before it is let go.
const KEEP: u64 = 240;
const MAX_LINES: usize = 1024;
const MAX_LIGHTS: usize = 64;
const MAX_RAMPS: usize = 128;
const MAX_PICS: usize = 256;
const MAX_SHADOWS: usize = 32;
const SHADOW_PAD: u32 = 22;

type Line = (String, u32, u16, u8, bool, u32, u32);

enum Scope {
    Clip,
    Layer(bool),
}

struct LruCache<K, V> {
    cap: usize,
    map: HashMap<K, (V, u64)>,
    order: VecDeque<K>,
}
impl<K: Eq + Hash + Clone, V> LruCache<K, V> {
    fn new(cap: usize) -> Self {
        Self { cap, map: HashMap::new(), order: VecDeque::new() }
    }
    fn get_mut(&mut self, key: &K, frame: u64) -> Option<&mut V> {
        if !self.map.contains_key(key) {
            return None;
        }
        if self.order.back().is_none_or(|b| b != key) {
            if let Some(pos) = self.order.iter().position(|k| k == key) {
                self.order.remove(pos);
                self.order.push_back(key.clone());
            }
        }
        let e = self.map.get_mut(key)?;
        e.1 = frame;
        Some(&mut e.0)
    }
    fn insert(&mut self, key: K, val: V, frame: u64) -> &mut V {
        if self.map.contains_key(&key) {
            if let Some(pos) = self.order.iter().position(|k| k == &key) {
                self.order.remove(pos);
            }
        } else {
            while self.map.len() >= self.cap {
                if let Some(old) = self.order.pop_front() {
                    self.map.remove(&old);
                } else {
                    break;
                }
            }
        }
        self.order.push_back(key.clone());
        let e = self.map.entry(key).or_insert((val, frame));
        e.1 = frame;
        &mut e.0
    }
    fn prune_old(&mut self, min_frame: u64) {
        self.map.retain(|_, v| v.1 > min_frame);
        let map = &self.map;
        self.order.retain(|k| map.contains_key(k));
    }
    fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
    }
}

struct PicSlot {
    bitmap: ID2D1Bitmap1,
    brush: Option<ID2D1BitmapBrush1>,
}

pub struct Ink {
    gfx: Rc<Gfx>,
    dc: ID2D1DeviceContext,
    swap: Option<IDXGISwapChain1>,
    target: Option<ID2D1Bitmap1>,
    size: (u32, u32),
    brush: CompositionSurfaceBrush,
    solid: ID2D1SolidColorBrush,
    scale: f32,
    /// What can be seen, for each clip that is open.
    seen: Vec<Rect>,
    stack: Vec<Scope>,
    frame: u64,
    lines: LruCache<Line, IDWriteTextLayout>,
    lights: LruCache<[u8; 3], ID2D1RadialGradientBrush>,
    ramps: LruCache<Vec<u32>, ID2D1LinearGradientBrush>,
    pics: LruCache<u64, PicSlot>,
    shadows: LruCache<(u32, bool), ID2D1Bitmap1>,
}

fn c(v: Color) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: v.r, g: v.g, b: v.b, a: v.a }
}
fn r(v: Rect) -> D2D_RECT_F {
    D2D_RECT_F { left: v.x, top: v.y, right: v.right(), bottom: v.bottom() }
}
fn v2(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}
fn round(a: Rect, q: f32) -> D2D1_ROUNDED_RECT {
    let q = q.min(a.w / 2.0).min(a.h / 2.0).max(0.0);
    D2D1_ROUNDED_RECT { rect: r(a), radiusX: q, radiusY: q }
}
fn align(a: Align) -> painter::Align {
    match a {
        Align::Left => painter::Align::Left,
        Align::Center => painter::Align::Center,
        Align::Right => painter::Align::Right,
    }
}
const FORMAT: D2D1_PIXEL_FORMAT = D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED };

impl Ink {
    pub fn new(gfx: &Rc<Gfx>) -> Result<Ink> {
        unsafe {
            let (_, device) = gfx.devices();
            let dc = device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            dc.SetDpi(96.0, 96.0);
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = gfx.compositor.CreateSurfaceBrush()?;
            brush.SetStretch(CompositionStretch::None)?;
            brush.SetHorizontalAlignmentRatio(0.0)?;
            brush.SetVerticalAlignmentRatio(0.0)?;
            let solid = dc.CreateSolidColorBrush(&c(Color::WHITE), None)?;
            Ok(Ink {
                gfx: gfx.clone(),
                dc,
                swap: None,
                target: None,
                size: (0, 0),
                brush,
                solid,
                scale: 1.0,
                seen: vec![],
                stack: vec![],
                frame: 0,
                lines: LruCache::new(MAX_LINES),
                lights: LruCache::new(MAX_LIGHTS),
                ramps: LruCache::new(MAX_RAMPS),
                pics: LruCache::new(MAX_PICS),
                shadows: LruCache::new(MAX_SHADOWS),
            })
        }
    }
    /// What the visual with the content is painted with.
    pub fn brush(&self) -> &CompositionSurfaceBrush {
        &self.brush
    }
    /// Have room for so many pixels. There is always a little more, so that dragging an edge does not make a new
    /// surface with every step.
    fn room(&mut self, w: u32, h: u32) -> Result<()> {
        let fits = |have: u32, want: u32| have >= want && have <= want * 2 + 512;
        if self.target.is_some() && fits(self.size.0, w) && fits(self.size.1, h) {
            return Ok(());
        }
        let size = (w.max(1).next_multiple_of(256), h.max(1).next_multiple_of(256));
        unsafe {
            self.dc.SetTarget(None);
            self.target = None;
            match &self.swap {
                Some(s) => s.ResizeBuffers(0, size.0, size.1, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?,
                None => {
                    let (d3d, _) = self.gfx.devices();
                    let device: IDXGIDevice1 = d3d.cast()?;
                    let _ = device.SetMaximumFrameLatency(1);
                    let factory: IDXGIFactory2 = device.GetAdapter()?.GetParent()?;
                    let desc = DXGI_SWAP_CHAIN_DESC1 {
                        Width: size.0,
                        Height: size.1,
                        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                        BufferCount: 2,
                        Scaling: DXGI_SCALING_STRETCH,
                        SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                        AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                        ..Default::default()
                    };
                    let swap = factory.CreateSwapChainForComposition(&device, &desc, None)?;
                    let surface = self.gfx.compositor.cast::<ICompositorInterop>()?.CreateCompositionSurfaceForSwapChain(&swap)?;
                    self.brush.SetSurface(&surface)?;
                    self.swap = Some(swap);
                }
            }
            let swap = self.swap.as_ref().ok_or(Error::empty())?;
            let back: IDXGISurface = swap.GetBuffer(0)?;
            let props = D2D1_BITMAP_PROPERTIES1 { pixelFormat: FORMAT, dpiX: 96.0, dpiY: 96.0, bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW, ..Default::default() };
            self.target = Some(self.dc.CreateBitmapFromDxgiSurface(&back, Some(&props))?);
            self.size = size;
        }
        Ok(())
    }
    /// Draw one frame of `w`×`h` pixels. It is on the screen with the next picture; until then this waits, unless `hurry`.
    pub fn draw(&mut self, w: u32, h: u32, scale: f32, hurry: bool, f: impl FnOnce(&mut Ink)) -> Result<()> {
        self.room(w, h)?;
        self.scale = scale;
        self.frame += 1;
        self.seen = vec![rect(0.0, 0.0, w as f32 / scale, h as f32 / scale)];
        self.stack.clear();
        unsafe {
            let target = self.target.clone().ok_or(Error::empty())?;
            self.dc.SetTarget(&target);
            self.dc.BeginDraw();
            self.dc.SetTransform(&Matrix3x2 { M11: scale, M12: 0.0, M21: 0.0, M22: scale, M31: 0.0, M32: 0.0 });
            self.dc.Clear(None);
            f(self);
            self.unwind();
            self.dc.EndDraw(None, None)?;
            self.dc.SetTarget(None);
            if let Some(s) = &self.swap {
                s.Present(if hurry { 0 } else { 1 }, DXGI_PRESENT(0)).ok()?;
            }
        }
        if self.frame.is_multiple_of(KEEP) {
            let old = self.frame - KEEP;
            self.lines.prune_old(old);
            self.ramps.prune_old(old);
            self.pics.prune_old(old);
            self.shadows.prune_old(old);
        }
        Ok(())
    }
    /// Draw into a picture instead; `read` whether it is wanted back.
    #[cfg(feature = "check")]
    pub fn shoot(&mut self, w: u32, h: u32, scale: f32, read: bool, f: impl FnOnce(&mut Ink)) -> Result<sheen_platform::image::Pixels> {
        self.scale = scale;
        self.frame += 1;
        self.seen = vec![rect(0.0, 0.0, w as f32 / scale, h as f32 / scale)];
        self.stack.clear();
        unsafe {
            let mut props = D2D1_BITMAP_PROPERTIES1 { pixelFormat: FORMAT, dpiX: 96.0, dpiY: 96.0, bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET, ..Default::default() };
            let size = D2D_SIZE_U { width: w, height: h };
            let target = self.dc.CreateBitmap(size, None, 0, &props)?;
            self.dc.SetTarget(&target);
            self.dc.BeginDraw();
            self.dc.SetTransform(&Matrix3x2 { M11: scale, M12: 0.0, M21: 0.0, M22: scale, M31: 0.0, M32: 0.0 });
            self.dc.Clear(None);
            f(self);
            self.unwind();
            self.dc.EndDraw(None, None)?;
            let mut out = sheen_platform::image::Pixels { w, h, bgra: vec![] };
            if read {
                props.bitmapOptions = D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW;
                let copy = self.dc.CreateBitmap(size, None, 0, &props)?;
                copy.CopyFromBitmap(None, &target, None)?;
                let m = copy.Map(D2D1_MAP_OPTIONS_READ)?;
                for y in 0..h as usize {
                    out.bgra.extend_from_slice(std::slice::from_raw_parts(m.bits.add(y * m.pitch as usize), w as usize * 4));
                }
                copy.Unmap()?;
            }
            Ok(out)
        }
    }
    /// Let go of what is only kept for speed, when the window is out of sight.
    pub fn rest(&mut self) {
        self.lines.clear();
        self.ramps.clear();
        self.lights.clear();
        self.pics.clear();
        self.shadows.clear();
        self.gfx.trim();
    }

    fn sees(&self, a: Rect) -> bool {
        self.seen.last().is_none_or(|s| a.x < s.right() && a.right() > s.x && a.y < s.bottom() && a.bottom() > s.y)
    }
    fn with(&self, col: Color) -> &ID2D1SolidColorBrush {
        unsafe { self.solid.SetColor(&c(col)) };
        &self.solid
    }
    fn stops(&self, stops: &[(f32, Color)]) -> Result<ID2D1GradientStopCollection> {
        let s: Vec<_> = stops.iter().map(|s| D2D1_GRADIENT_STOP { position: s.0, color: c(s.1) }).collect();
        unsafe { self.dc.cast::<ID2D1RenderTarget>()?.CreateGradientStopCollection(&s, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) }
    }
    fn ramp(&mut self, stops: &[(f32, Color)], a: Vector2, b: Vector2) -> Option<ID2D1LinearGradientBrush> {
        let q = |v: f32| (v.clamp(0.0, 1.0) * 1023.0) as u32;
        let key: Vec<u32> = stops.iter().flat_map(|(t, c)| [q(*t) << 20 | q(c.a), q(c.r) << 20 | q(c.g) << 10 | q(c.b)]).collect();
        let frame = self.frame;
        if let Some(brush) = self.ramps.get_mut(&key, frame) {
            unsafe {
                brush.SetStartPoint(a);
                brush.SetEndPoint(b);
            }
            return Some(brush.clone());
        }
        let made = unsafe { self.dc.CreateLinearGradientBrush(&D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: a, endPoint: b }, None, &self.stops(stops).ok()?).ok()? };
        let brush = self.ramps.insert(key, made, frame);
        Some(brush.clone())
    }
    fn path(&self, build: impl FnOnce(&ID2D1GeometrySink)) -> Option<ID2D1PathGeometry1> {
        unsafe {
            let g = self.gfx.factory.CreatePathGeometry().ok()?;
            let s = g.Open().ok()?;
            build(&s);
            s.Close().ok()?;
            Some(g)
        }
    }
    fn line(&mut self, s: &str, a: Rect, t: Text, wrap: bool) -> Option<IDWriteTextLayout> {
        let q = |v: f32| (v * 8.0) as u32;
        let key = (s.to_string(), (t.size * 100.0) as u32, t.weight, t.align as u8, wrap, q(a.w), q(a.h));
        let frame = self.frame;
        if let Some(l) = self.lines.get_mut(&key, frame) {
            return Some(l.clone());
        }
        let sh = &self.gfx.shared;
        let made = unsafe {
            let f = sh.format(t.size, t.weight, align(t.align), wrap, false).ok()?;
            let mut stack = [0u16; 256];
            let mut heap = Vec::new();
            let utf: &[u16] = if s.len() <= stack.len() {
                let mut n = 0;
                for u in s.encode_utf16() {
                    stack[n] = u;
                    n += 1;
                }
                &stack[..n]
            } else {
                heap.extend(s.encode_utf16());
                &heap
            };
            let l = sh.dwrite.CreateTextLayout(utf, &f, a.w, a.h).ok()?;
            let _ = l.SetTypography(&sh.tabular, DWRITE_TEXT_RANGE { startPosition: 0, length: utf.len() as u32 });
            l
        };
        let inserted = self.lines.insert(key, made, frame);
        Some(inserted.clone())
    }
    fn write(&mut self, s: &str, a: Rect, t: Text, wrap: bool) {
        if s.is_empty() || a.w <= 0.0 || a.h <= 0.0 || t.color.a <= 0.0 || !self.sees(a) {
            return;
        }
        if let Some(l) = self.line(s, a, t, wrap) {
            // On whole pixels, or letters get soft while they rest.
            let on = |v: f32| (v * self.scale).round() / self.scale;
            unsafe { self.dc.DrawTextLayout(v2(on(a.x), on(a.y)), &l, self.with(t.color), D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT | D2D1_DRAW_TEXT_OPTIONS_CLIP) }
        }
    }
    fn upload(&mut self, p: &Picture, with_brush: bool) -> Option<(ID2D1Bitmap1, Option<ID2D1BitmapBrush1>)> {
        let frame = self.frame;
        if let Some(slot) = self.pics.get_mut(&p.id, frame) {
            if with_brush && slot.brush.is_none() {
                let props = D2D1_BITMAP_BRUSH_PROPERTIES1 { extendModeX: D2D1_EXTEND_MODE_CLAMP, extendModeY: D2D1_EXTEND_MODE_CLAMP, interpolationMode: D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC };
                slot.brush = unsafe { self.dc.CreateBitmapBrush(&slot.bitmap, Some(&props), None).ok() };
            }
            return Some((slot.bitmap.clone(), slot.brush.clone()));
        }
        if p.w == 0 || p.h == 0 {
            return None;
        }
        let stride = u32::try_from((p.w as usize).checked_mul(4)?).ok()?;
        let need = (p.w as usize).checked_mul(p.h as usize)?.checked_mul(4)?;
        if p.bgra.len() < need {
            return None;
        }
        let props = D2D1_BITMAP_PROPERTIES1 { pixelFormat: FORMAT, dpiX: 96.0, dpiY: 96.0, ..Default::default() };
        let bitmap = unsafe { self.dc.CreateBitmap(D2D_SIZE_U { width: p.w, height: p.h }, Some(p.bgra.as_ptr() as _), stride, &props).ok()? };
        let brush = if with_brush {
            let props = D2D1_BITMAP_BRUSH_PROPERTIES1 { extendModeX: D2D1_EXTEND_MODE_CLAMP, extendModeY: D2D1_EXTEND_MODE_CLAMP, interpolationMode: D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC };
            unsafe { self.dc.CreateBitmapBrush(&bitmap, Some(&props), None).ok() }
        } else {
            None
        };
        let slot = self.pics.insert(p.id, PicSlot { bitmap, brush }, frame);
        Some((slot.bitmap.clone(), slot.brush.clone()))
    }
    fn shadow_bitmap(&mut self, radius_tenths: u32, dark: bool) -> Option<(ID2D1Bitmap1, u32)> {
        let rad = radius_tenths as f32 / 10.0;
        let inner = ((rad.ceil() as u32) * 2 + 8).max(16);
        let side = inner + SHADOW_PAD * 2;
        let frame = self.frame;
        let key = (radius_tenths, dark);
        if let Some(bmp) = self.shadows.get_mut(&key, frame) {
            return Some((bmp.clone(), side));
        }
        let max_alpha = if dark { 0.36f32 } else { 0.145f32 };
        let pad_f = SHADOW_PAD as f32;
        let half = inner as f32 * 0.5;
        let hx = (half - rad).max(0.0);
        let hy = (half - rad).max(0.0);
        let center = pad_f + half;
        let mut bgra = vec![0u8; (side * side * 4) as usize];
        for py in 0..side {
            for px in 0..side {
                let cx = (px as f32 + 0.5 - center).abs();
                let cy = (py as f32 + 0.5 - center).abs();
                let qx = cx - hx;
                let qy = cy - hy;
                // p = 4.0 superellipse / squircle SDF for smooth corner curvature continuity.
                let sx = qx.max(0.0);
                let sy = qy.max(0.0);
                let s2 = sx * sx;
                let t2 = sy * sy;
                let dist = (s2 * s2 + t2 * t2).powf(0.25) + qx.max(qy).min(0.0) - rad;
                let base = if dist <= 0.0 {
                    max_alpha
                } else if dist < pad_f {
                    let t = dist / pad_f;
                    // Smooth Gaussian falloff with zeroed edge boundary + subtle deterministic IGN dither.
                    let g = (-4.5 * t * t).exp() * (1.0 - t * t);
                    let ign = ((px as f32 * 0.06711056 + py as f32 * 0.00583715).fract() * 52.982_918).fract() - 0.5;
                    (max_alpha * g + ign / 255.0).max(0.0)
                } else {
                    0.0
                };
                let idx = ((py * side + px) * 4) as usize;
                bgra[idx + 3] = (base * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
        let props = D2D1_BITMAP_PROPERTIES1 { pixelFormat: FORMAT, dpiX: 96.0, dpiY: 96.0, ..Default::default() };
        let bmp = unsafe { self.dc.CreateBitmap(D2D_SIZE_U { width: side, height: side }, Some(bgra.as_ptr() as _), side * 4, &props).ok()? };
        let cached = self.shadows.insert(key, bmp, frame);
        Some((cached.clone(), side))
    }
    fn unwind(&mut self) {
        while let Some(s) = self.stack.pop() {
            match s {
                Scope::Clip => {
                    if self.seen.len() > 1 {
                        self.seen.pop();
                        unsafe { self.dc.PopAxisAlignedClip() }
                    }
                }
                Scope::Layer(real) => {
                    if real {
                        unsafe { self.dc.PopLayer() }
                    }
                }
            }
        }
    }
}

impl Canvas for Ink {
    fn fill(&mut self, a: Rect, radius: f32, col: Color) {
        if col.a > 0.0 && a.w > 0.0 && a.h > 0.0 && self.sees(a) {
            unsafe {
                if radius <= 0.0 {
                    self.dc.FillRectangle(&r(a), self.with(col));
                } else {
                    self.dc.FillRoundedRectangle(&round(a, radius), self.with(col));
                }
            }
        }
    }
    fn gradient(&mut self, a: Rect, radius: f32, stops: &[(f32, Color)], sideways: bool) {
        if a.w <= 0.0 || a.h <= 0.0 || !self.sees(a) {
            return;
        }
        let end = if sideways { v2(a.right(), a.y) } else { v2(a.x, a.bottom()) };
        if let Some(b) = self.ramp(stops, v2(a.x, a.y), end) {
            unsafe { self.dc.FillRoundedRectangle(&round(a, radius), &b) }
        }
    }
    fn stroke(&mut self, a: Rect, radius: f32, width: f32, col: Color) {
        if col.a > 0.0 && a.w > width && a.h > width && self.sees(a) {
            unsafe { self.dc.DrawRoundedRectangle(&round(a.inset(width / 2.0, width / 2.0), radius - width / 2.0), self.with(col), width, None) }
        }
    }
    fn rim(&mut self, a: Rect, radius: f32, width: f32, stops: &[(f32, Color)]) {
        if a.w > width && a.h > width {
            if let Some(b) = self.ramp(stops, v2(a.x, a.y), v2(a.x, a.bottom())) {
                unsafe { self.dc.DrawRoundedRectangle(&round(a.inset(width / 2.0, width / 2.0), radius - width / 2.0), &b, width, None) }
            }
        }
    }
    fn light(&mut self, a: Rect, radius: f32, at: (f32, f32), reach: f32, col: Color, line: f32) {
        // Too far away to be seen in it.
        let near = (at.0.clamp(a.x, a.right()) - at.0).hypot(at.1.clamp(a.y, a.bottom()) - at.1);
        if col.a <= 0.0 || near >= reach || a.w <= line || a.h <= line || !self.sees(a) {
            return;
        }
        let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0) as u8;
        let key = [q(col.r), q(col.g), q(col.b)];
        let frame = self.frame;
        let b = if let Some(b) = self.lights.get_mut(&key, frame) {
            b.clone()
        } else {
            let made = self
                .stops(&[(0.0, col.alpha(1.0)), (0.45, col.alpha(0.35)), (1.0, col.alpha(0.0))])
                .and_then(|s| unsafe { self.dc.CreateRadialGradientBrush(&D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES::default(), None, &s) });
            let Ok(b) = made else { return };
            self.lights.insert(key, b, frame).clone()
        };
        unsafe {
            b.SetCenter(v2(at.0, at.1));
            b.SetRadiusX(reach);
            b.SetRadiusY(reach);
            b.SetOpacity(col.a);
            if line > 0.0 {
                self.dc.DrawRoundedRectangle(&round(a.inset(line / 2.0, line / 2.0), radius - line / 2.0), &b, line, None);
            } else {
                self.dc.FillRoundedRectangle(&round(a, radius), &b);
            }
        }
    }
    fn circle(&mut self, x: f32, y: f32, radius: f32, col: Color) {
        unsafe { self.dc.FillEllipse(&D2D1_ELLIPSE { point: v2(x, y), radiusX: radius, radiusY: radius }, self.with(col)) }
    }
    fn arc(&mut self, x: f32, y: f32, radius: f32, width: f32, ends: (f32, f32), col: Color) {
        let len = (ends.1 - ends.0).clamp(0.0, 1.0);
        if len <= 0.002 || !self.sees(rect(x - radius - width, y - radius - width, 2.0 * (radius + width), 2.0 * (radius + width))) {
            return;
        }
        if len >= 0.999 {
            unsafe { self.dc.DrawEllipse(&D2D1_ELLIPSE { point: v2(x, y), radiusX: radius, radiusY: radius }, self.with(col), width, None) }
            return;
        }
        let at = |t: f32| {
            let (s, c) = (t * std::f32::consts::TAU).sin_cos();
            v2(x + radius * s, y - radius * c)
        };
        let g = self.path(|s| unsafe {
            s.BeginFigure(at(ends.0), D2D1_FIGURE_BEGIN_HOLLOW);
            s.AddArc(&D2D1_ARC_SEGMENT {
                point: at(ends.0 + len),
                size: D2D_SIZE_F { width: radius, height: radius },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: if len > 0.5 { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
            });
            s.EndFigure(D2D1_FIGURE_END_OPEN);
        });
        if let Some(g) = g {
            unsafe { self.dc.DrawGeometry(&g, self.with(col), width, &self.gfx.shared.round) }
        }
    }
    fn chart(&mut self, a: Rect, values: &[f32], width: f32, col: Color, fill: bool) {
        if values.len() < 2 || !self.sees(a) {
            return;
        }
        let step = a.w / (values.len() - 1) as f32;
        let p = |i: usize| (a.x + i as f32 * step, a.bottom() - values[i].clamp(0.0, 1.0) * a.h);
        let curve = |s: &ID2D1GeometrySink| unsafe {
            for i in 1..values.len() {
                let (p0, p1) = (p(i - 1), p(i));
                let mx = (p0.0 + p1.0) / 2.0;
                s.AddBezier(&D2D1_BEZIER_SEGMENT { point1: v2(mx, p0.1), point2: v2(mx, p1.1), point3: v2(p1.0, p1.1) });
            }
        };
        if fill {
            let g = self.path(|s| unsafe {
                s.BeginFigure(v2(a.x, a.bottom() + 1.0), D2D1_FIGURE_BEGIN_FILLED);
                s.AddLine(v2(p(0).0, p(0).1));
                curve(s);
                s.AddLine(v2(a.right(), a.bottom() + 1.0));
                s.EndFigure(D2D1_FIGURE_END_CLOSED);
            });
            if let (Some(g), Some(b)) = (g, self.ramp(&[(0.0, col.alpha(col.a * 0.42)), (1.0, col.alpha(col.a * 0.04))], v2(a.x, a.y), v2(a.x, a.bottom()))) {
                unsafe { self.dc.FillGeometry(&g, &b, None) }
            }
        }
        let g = self.path(|s| unsafe {
            s.BeginFigure(v2(p(0).0, p(0).1), D2D1_FIGURE_BEGIN_HOLLOW);
            curve(s);
            s.EndFigure(D2D1_FIGURE_END_OPEN);
        });
        if let Some(g) = g {
            unsafe { self.dc.DrawGeometry(&g, self.with(col), width, &self.gfx.shared.round) }
        }
    }
    fn text(&mut self, s: &str, a: Rect, t: Text) {
        self.write(s, a, t, false);
    }
    fn paragraph(&mut self, s: &str, a: Rect, t: Text) {
        self.write(s, a, t, true);
    }
    fn measure(&self, s: &str, size: f32, weight: u16) -> f32 {
        self.gfx.shared.measure(s, size, weight, None).0
    }
    fn char_at(&self, s: &str, size: f32, weight: u16, x: f32) -> usize {
        self.gfx.shared.char_at(s, size, weight, x)
    }
    fn icon(&mut self, glyph: char, a: Rect, size: f32, col: Color) {
        if glyph == ' ' || col.a <= 0.0 || !self.sees(a) {
            return;
        }
        unsafe {
            let Ok(f) = self.gfx.shared.format(size, 400, painter::Align::Center, false, true) else { return };
            let mut buf = [0u16; 2];
            self.dc.DrawText(glyph.encode_utf16(&mut buf), &f, &r(a.inset(-size, -size)), self.with(col), D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
        }
    }
    fn picture(&mut self, p: &Arc<Picture>, a: Rect, radius: f32, opacity: f32, cover: bool) {
        if a.w <= 0.0 || a.h <= 0.0 || opacity <= 0.0 || !self.sees(a) {
            return;
        }
        let (kx, ky) = (a.w / p.w.max(1) as f32, a.h / p.h.max(1) as f32);
        let k = if cover { kx.max(ky) } else { kx.min(ky) };
        let (w, h) = (p.w as f32 * k, p.h as f32 * k);
        let simple = !cover || (radius <= 0.0 && (w - a.w).abs() < 0.5 && (h - a.h).abs() < 0.5);
        let Some((img, brush)) = self.upload(p, !simple) else { return };
        unsafe {
            if simple {
                self.dc.DrawBitmap(&img, Some(&r(a.center(w, h))), opacity, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, None, None);
                return;
            }
            if let Some(b) = brush {
                b.SetOpacity(opacity);
                b.SetTransform(&Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: a.cx() - w / 2.0, M32: a.cy() - h / 2.0 });
                self.dc.FillRoundedRectangle(&round(a, radius), &b);
            }
        }
    }
    fn shadow(&mut self, a: Rect, radius: f32, dark: bool) {
        if a.w <= 0.0 || a.h <= 0.0 {
            return;
        }
        let pad = SHADOW_PAD as f32;
        let dst = rect(a.x - pad, a.y - pad + 7.0, a.w + 2.0 * pad, a.h + 2.0 * pad);
        if !self.sees(dst) {
            return;
        }
        let rad = radius.clamp(0.0, (a.w.min(a.h) * 0.5).min(64.0));
        let radius_tenths = (rad * 10.0).round() as u32;
        let Some((bmp, side)) = self.shadow_bitmap(radius_tenths, dark) else { return };
        let side_f = side as f32;
        let sc = pad + (radius_tenths as f32 / 10.0);
        let dc_x = sc.min(dst.w * 0.5);
        let dc_y = sc.min(dst.h * 0.5);
        let sx = [0.0, sc, side_f - sc, side_f];
        let sy = [0.0, sc, side_f - sc, side_f];
        let dx = [dst.x, dst.x + dc_x, dst.right() - dc_x, dst.right()];
        let dy = [dst.y, dst.y + dc_y, dst.bottom() - dc_y, dst.bottom()];
        unsafe {
            for row in 0..3 {
                if dy[row + 1] <= dy[row] || sy[row + 1] <= sy[row] {
                    continue;
                }
                for col in 0..3 {
                    if dx[col + 1] <= dx[col] || sx[col + 1] <= sx[col] {
                        continue;
                    }
                    let src_r = D2D_RECT_F { left: sx[col], top: sy[row], right: sx[col + 1], bottom: sy[row + 1] };
                    let dst_r = D2D_RECT_F { left: dx[col], top: dy[row], right: dx[col + 1], bottom: dy[row + 1] };
                    self.dc.DrawBitmap(&bmp, Some(&dst_r), 1.0, D2D1_INTERPOLATION_MODE_LINEAR, Some(&src_r), None);
                }
            }
        }
    }
    fn clip(&mut self, a: Rect) {
        let s = self.seen.last().copied().unwrap_or(a);
        let (x, y) = (s.x.max(a.x), s.y.max(a.y));
        self.seen.push(rect(x, y, (s.right().min(a.right()) - x).max(0.0), (s.bottom().min(a.bottom()) - y).max(0.0)));
        self.stack.push(Scope::Clip);
        unsafe { self.dc.PushAxisAlignedClip(&r(a), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) }
    }
    fn unclip(&mut self) {
        if matches!(self.stack.last(), Some(Scope::Clip)) && self.seen.len() > 1 {
            self.stack.pop();
            self.seen.pop();
            unsafe { self.dc.PopAxisAlignedClip() }
        }
    }
    fn layer(&mut self, opacity: f32) {
        // One that hides nothing would only cost time.
        let real = opacity < 0.999;
        if real {
            let s = self.seen.last().copied().unwrap_or_default();
            let p = D2D1_LAYER_PARAMETERS1 {
                contentBounds: r(s),
                geometricMask: Default::default(),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: 0.0, M32: 0.0 },
                opacity: opacity.max(0.0),
                opacityBrush: Default::default(),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            };
            unsafe { self.dc.PushLayer(&p, None) }
        }
        self.stack.push(Scope::Layer(real));
    }
    fn unlayer(&mut self) {
        if matches!(self.stack.last(), Some(Scope::Layer(_))) {
            if let Some(Scope::Layer(real)) = self.stack.pop() {
                if real {
                    unsafe { self.dc.PopLayer() }
                }
            }
        }
    }
}
