//! Devices shared by the whole process, and surfaces to paint on.
use crate::painter::{Bitmap, Lru, Painter, Shared};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use windows::core::*;
use windows::Foundation::Size;
use windows::Graphics::DirectX::{DirectXAlphaMode, DirectXPixelFormat};
use windows::Win32::Foundation::{D2DERR_RECREATE_TARGET, E_INVALIDARG, HMODULE, POINT};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::WinRT::Composition::*;
use windows::UI::Composition::*;
use windows_numerics::{Matrix3x2, Vector2};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);
const BITMAP_CACHE_CAP: usize = 128;

pub(crate) struct BitmapEntry {
    pub(crate) bitmap: ID2D1Bitmap1,
    pub(crate) brush: Option<ID2D1BitmapBrush1>,
}

fn is_device_lost(e: &Error) -> bool {
    let code = e.code();
    code == D2DERR_RECREATE_TARGET || code == DXGI_ERROR_DEVICE_REMOVED || code == DXGI_ERROR_DEVICE_RESET || code == DXGI_ERROR_DEVICE_HUNG || code == DXGI_ERROR_DRIVER_INTERNAL_ERROR
}

pub struct Gfx {
    pub compositor: Compositor,
    pub factory: ID2D1Factory1,
    device: RefCell<ID2D1Device>,
    d3d: RefCell<ID3D11Device>,
    surfaces: RefCell<CompositionGraphicsDevice>,
    surfaces_gen: Cell<u64>,
    solid_brush: RefCell<Option<(u64, ID2D1SolidColorBrush)>>,
    bitmap_cache: RefCell<Lru<u64, BitmapEntry>>,
    pub shared: Rc<Shared>,
    /// On the graphics card instead of the processor.
    fast: bool,
    id: u64,
    /// Bumped when the graphics device is replaced; every surface must be painted again.
    generation: Cell<u64>,
    recreate: Cell<bool>,
}

/// Painting happens on the processor: a page is a few milliseconds of work, once, and every
/// movement after that belongs to the system compositor. A device on the graphics card paints no
/// faster and costs some 80 MB of driver memory, a dozen threads, and on laptops an awake card.
fn d3d_device(fast: bool) -> Result<ID3D11Device> {
    unsafe {
        let mut dev = None;
        let mut last = Error::empty();
        let mut kinds = [D3D_DRIVER_TYPE_WARP, D3D_DRIVER_TYPE_HARDWARE];
        if fast {
            kinds.reverse();
        }
        for kind in kinds {
            match D3D11CreateDevice(None, kind, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, None) {
                Ok(()) => break,
                Err(e) => last = e,
            }
        }
        dev.ok_or(last)
    }
}

impl Gfx {
    /// The calling thread needs a dispatcher queue.
    pub fn new() -> Result<Rc<Gfx>> {
        Self::on(false)
    }
    /// For whole windows, which are painted again with every frame while something moves in them.
    pub fn fast() -> Result<Rc<Gfx>> {
        Self::on(true)
    }
    /// What it draws with.
    pub fn devices(&self) -> (ID3D11Device, ID2D1Device) {
        (self.d3d.borrow().clone(), self.device.borrow().clone())
    }
    fn on(fast: bool) -> Result<Rc<Gfx>> {
        unsafe {
            let compositor = Compositor::new()?;
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let d3d = d3d_device(fast)?;
            let device = factory.CreateDevice(&d3d.cast::<IDXGIDevice>()?)?;
            let surfaces = compositor.cast::<ICompositorInterop>()?.CreateGraphicsDevice(&device)?;
            Ok(Rc::new(Gfx {
                compositor,
                shared: Rc::new(Shared::new(&factory)?),
                factory,
                device: RefCell::new(device),
                d3d: RefCell::new(d3d),
                surfaces: RefCell::new(surfaces),
                surfaces_gen: Cell::new(1),
                solid_brush: RefCell::new(None),
                bitmap_cache: RefCell::new(Lru::new(BITMAP_CACHE_CAP)),
                fast,
                id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
                generation: Cell::new(1),
                recreate: Cell::new(false),
            }))
        }
    }
    /// Only what is needed to measure text.
    pub fn fonts() -> Result<Shared> {
        unsafe { Shared::new(&D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?) }
    }
    pub fn id(&self) -> u64 {
        self.id
    }
    pub fn generation(&self) -> u64 {
        self.generation.get()
    }
    pub fn bitmap_cache_len(&self) -> usize {
        self.bitmap_cache.borrow().len()
    }
    pub fn bitmap_cache_cap(&self) -> usize {
        self.bitmap_cache.borrow().cap()
    }
    /// Mark the device as requiring recovery on the next `recover()` / `try_recover()`.
    pub fn invalidate(&self) {
        self.recreate.set(true);
    }
    pub fn needs_recover(&self) -> bool {
        self.recreate.get() || unsafe { self.d3d.borrow().GetDeviceRemovedReason().is_err() }
    }
    fn clear_caches(&self) {
        *self.solid_brush.borrow_mut() = None;
        self.bitmap_cache.borrow_mut().clear();
        crate::effect::clear_blur_factory_cache();
    }
    pub(crate) fn solid_brush(&self, dc: &ID2D1DeviceContext) -> Option<ID2D1SolidColorBrush> {
        let gen = self.generation.get();
        if let Some((g, b)) = self.solid_brush.borrow().as_ref() {
            if *g == gen {
                return Some(b.clone());
            }
        }
        let made = unsafe { dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }, None).ok()? };
        *self.solid_brush.borrow_mut() = Some((gen, made.clone()));
        Some(made)
    }
    pub(crate) fn cached_bitmap(&self, dc: &ID2D1DeviceContext, b: &Bitmap, with_brush: bool) -> Option<(ID2D1Bitmap1, Option<ID2D1BitmapBrush1>)> {
        if b.w == 0 || b.h == 0 {
            return None;
        }
        let need = (b.w as usize).checked_mul(b.h as usize)?.checked_mul(4)?;
        if b.bgra.len() < need {
            return None;
        }
        let pitch = b.w.checked_mul(4)?;
        let mut cache = self.bitmap_cache.borrow_mut();
        if let Some(entry) = cache.get_with(&b.id, |k, q| *k == *q) {
            if with_brush && entry.brush.is_none() {
                let props = D2D1_BITMAP_BRUSH_PROPERTIES1 { extendModeX: D2D1_EXTEND_MODE_CLAMP, extendModeY: D2D1_EXTEND_MODE_CLAMP, interpolationMode: D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC };
                entry.brush = unsafe { dc.CreateBitmapBrush(&entry.bitmap, Some(&props), None).ok() };
            }
            return Some((entry.bitmap.clone(), entry.brush.clone()));
        }
        let bitmap = unsafe {
            dc.CreateBitmap(
                D2D_SIZE_U { width: b.w, height: b.h },
                Some(b.bgra.as_ptr() as _),
                pitch,
                &D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    ..Default::default()
                },
            )
            .ok()?
        };
        let brush = if with_brush {
            let props = D2D1_BITMAP_BRUSH_PROPERTIES1 { extendModeX: D2D1_EXTEND_MODE_CLAMP, extendModeY: D2D1_EXTEND_MODE_CLAMP, interpolationMode: D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC };
            unsafe { dc.CreateBitmapBrush(&bitmap, Some(&props), None).ok() }
        } else {
            None
        };
        let h = cache.hash_key(&b.id);
        let entry = cache.insert(b.id, BitmapEntry { bitmap, brush }, h);
        Some((entry.bitmap.clone(), entry.brush.clone()))
    }
    /// Full D3D11 / DXGI / D2D1 / CompositionGraphicsDevice recovery when device loss is detected.
    /// Returns `Ok(true)` when devices were replaced and all surfaces must be repainted, `Ok(false)` when healthy.
    pub fn try_recover(&self) -> Result<bool> {
        unsafe {
            if !self.needs_recover() {
                return Ok(false);
            }
            self.clear_caches();
            let d3d = d3d_device(self.fast)?;
            let dxgi: IDXGIDevice = d3d.cast()?;
            let device = self.factory.CreateDevice(&dxgi)?;
            let set_ok = self.surfaces.borrow().cast::<ICompositionGraphicsDeviceInterop>()?.SetRenderingDevice(&device).is_ok();
            if !set_ok {
                let fresh_surfaces = self.compositor.cast::<ICompositorInterop>()?.CreateGraphicsDevice(&device)?;
                *self.surfaces.borrow_mut() = fresh_surfaces;
                self.surfaces_gen.set(self.surfaces_gen.get() + 1);
            }
            *self.d3d.borrow_mut() = d3d;
            *self.device.borrow_mut() = device;
            self.recreate.set(false);
            self.generation.set(self.generation.get() + 1);
            Ok(true)
        }
    }
    /// Force a full device rebuild and return the new monotonic generation.
    pub fn force_recover(&self) -> Result<u64> {
        self.recreate.set(true);
        let _ = self.try_recover()?;
        Ok(self.generation.get())
    }
    /// Call when the display changes or painting fails. Returns true when everything must be repainted.
    pub fn recover(&self) -> bool {
        self.try_recover().unwrap_or(false)
    }
    /// Give back memory kept for speed; called when nothing is open.
    pub fn trim(&self) {
        self.clear_caches();
        unsafe {
            self.device.borrow().ClearResources(0);
            if let Ok(d) = self.d3d.borrow().cast::<IDXGIDevice3>() {
                d.Trim();
            }
        }
    }
    pub fn layer(self: &Rc<Self>) -> Result<Layer> {
        Ok(Layer {
            visual: self.compositor.CreateSpriteVisual()?,
            brush: self.compositor.CreateSurfaceBrush()?,
            gfx: self.clone(),
            surface: RefCell::new(None),
            surfaces_gen: Cell::new(self.surfaces_gen.get()),
            size: Cell::new((0, 0)),
            painted: Cell::new(0),
        })
    }
    /// Paint into memory instead of on screen. Pixels are premultiplied BGRA.
    pub fn offscreen(&self, w: u32, h: u32, scale: f32, draw: impl FnOnce(&mut Painter)) -> Result<Vec<u8>> {
        if w == 0 || h == 0 {
            return Ok(Vec::new());
        }
        if w > D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION || h > D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION {
            return Err(Error::new(E_INVALIDARG, "offscreen dimensions exceed maximum texture size"));
        }
        let need_u32 = w.checked_mul(h).and_then(|n| n.checked_mul(4)).ok_or_else(|| Error::new(E_INVALIDARG, "offscreen dimensions overflow"))?;
        let need = need_u32 as usize;
        let row_bytes = (w as usize).checked_mul(4).ok_or_else(|| Error::new(E_INVALIDARG, "offscreen stride overflow"))?;
        let res = unsafe {
            (|| -> Result<Vec<u8>> {
                let dc = self.device.borrow().CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
                let max_dim = dc.GetMaximumBitmapSize();
                if w > max_dim || h > max_dim {
                    return Err(Error::new(E_INVALIDARG, "offscreen dimensions exceed device maximum bitmap size"));
                }
                let format = D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED };
                let mut props = D2D1_BITMAP_PROPERTIES1 { pixelFormat: format, dpiX: 96.0, dpiY: 96.0, bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET, ..Default::default() };
                let size = D2D_SIZE_U { width: w, height: h };
                let target = dc.CreateBitmap(size, None, 0, &props)?;
                props.bitmapOptions = D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW;
                let read = dc.CreateBitmap(size, None, 0, &props)?;
                dc.SetTarget(&target);
                dc.BeginDraw();
                dc.Clear(None);
                let base = Matrix3x2 { M11: scale, M12: 0.0, M21: 0.0, M22: scale, M31: 0.0, M32: 0.0 };
                draw(&mut Painter::new(&dc, self, base, scale, (w as f32 / scale, h as f32 / scale)));
                dc.EndDraw(None, None)?;
                read.CopyFromBitmap(None, &target, None)?;
                let m = read.Map(D2D1_MAP_OPTIONS_READ)?;
                let mut out = Vec::with_capacity(need);
                for y in 0..h as usize {
                    out.extend_from_slice(std::slice::from_raw_parts(m.bits.add(y * m.pitch as usize), row_bytes));
                }
                read.Unmap()?;
                Ok(out)
            })()
        };
        if let Err(ref e) = res {
            if is_device_lost(e) {
                self.recreate.set(true);
            }
        }
        res
    }
}

/// A piece of painted content: one visual, one surface.
pub struct Layer {
    pub visual: SpriteVisual,
    brush: CompositionSurfaceBrush,
    gfx: Rc<Gfx>,
    surface: RefCell<Option<CompositionDrawingSurface>>,
    surfaces_gen: Cell<u64>,
    size: Cell<(i32, i32)>,
    painted: Cell<u64>,
}

impl Layer {
    /// Paint `w`×`h` DIPs at `scale`. The surface is reused while the size stays the same.
    pub fn paint(&self, w: f32, h: f32, scale: f32, draw: impl FnOnce(&mut Painter)) -> Result<()> {
        let px = ((w * scale).ceil().max(1.0) as i32, (h * scale).ceil().max(1.0) as i32);
        let res = unsafe {
            (|| -> Result<()> {
                let mut slot = self.surface.borrow_mut();
                let current_surfaces = self.gfx.surfaces_gen.get();
                if self.surfaces_gen.get() != current_surfaces {
                    *slot = None;
                    self.surfaces_gen.set(current_surfaces);
                }
                if slot.is_none() {
                    let s = self.gfx.surfaces.borrow().CreateDrawingSurface(
                        Size { Width: px.0 as f32, Height: px.1 as f32 },
                        DirectXPixelFormat::B8G8R8A8UIntNormalized,
                        DirectXAlphaMode::Premultiplied,
                    )?;
                    self.brush.SetSurface(&s)?;
                    self.brush.SetStretch(CompositionStretch::None)?;
                    self.brush.SetHorizontalAlignmentRatio(0.0)?;
                    self.brush.SetVerticalAlignmentRatio(0.0)?;
                    self.visual.SetBrush(&self.brush)?;
                    *slot = Some(s);
                    self.size.set(px);
                }
                let interop: ICompositionDrawingSurfaceInterop = slot.as_ref().unwrap().cast()?;
                if self.size.get() != px {
                    interop.Resize(windows::Win32::Foundation::SIZE { cx: px.0, cy: px.1 })?;
                    self.size.set(px);
                }
                self.visual.SetSize(Vector2 { X: px.0 as f32, Y: px.1 as f32 })?;
                let mut at = POINT::default();
                let dc: ID2D1DeviceContext = interop.BeginDraw(None, &mut at)?;
                dc.SetDpi(96.0, 96.0);
                let base = Matrix3x2 { M11: scale, M12: 0.0, M21: 0.0, M22: scale, M31: at.x as f32, M32: at.y as f32 };
                dc.SetTransform(&base);
                dc.Clear(None);
                draw(&mut Painter::new(&dc, &self.gfx, base, scale, (w, h)));
                interop.EndDraw()?;
                self.painted.set(self.gfx.generation());
                Ok(())
            })()
        };
        if let Err(ref e) = res {
            if is_device_lost(e) {
                self.gfx.recreate.set(true);
            }
        }
        res
    }
    /// Pixels that scale with the visual, for things that get magnified.
    pub fn stretch(&self) -> Result<()> {
        self.brush.SetStretch(CompositionStretch::Fill)
    }
    /// The device was replaced since this was painted.
    pub fn stale(&self) -> bool {
        self.painted.get() != self.gfx.generation()
    }
    pub fn brush(&self) -> &CompositionSurfaceBrush {
        &self.brush
    }
}
