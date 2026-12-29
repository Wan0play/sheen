//! Minimal effect graph nodes for `CompositionEffectFactory`: the compositor only needs to be
//! told which Direct2D effect it is and what its properties are.
use std::cell::RefCell;
use windows::core::*;
use windows::Foundation::{IPropertyValue, PropertyValue};
use windows::Graphics::Effects::{IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectSource_Impl, IGraphicsEffect_Impl};
use windows::Storage::Search::QueryOptions;
use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::System::WinRT::Graphics::Direct2D::*;
use windows::UI::Composition::{CompositionEffectFactory, CompositionEffectFactoryLoadStatus, CompositionEffectSourceParameter, Compositor};

pub enum Value {
    F32(f32),
    U32(u32),
    Bool(bool),
}

#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
pub struct Effect {
    name: RefCell<HSTRING>,
    id: GUID,
    values: Vec<Value>,
    sources: Vec<IGraphicsEffectSource>,
    mappings: Vec<(&'static str, u32)>,
}

impl Effect {
    pub fn saturation(source: IGraphicsEffectSource, amount: f32) -> IGraphicsEffect {
        let amount = if amount.is_finite() { amount.clamp(0.0, 4.0) } else { 1.0 };
        Effect { name: RefCell::new(HSTRING::from("Saturation")), id: CLSID_D2D1Saturation, values: vec![Value::F32(amount)], sources: vec![source], mappings: Vec::new() }.into()
    }
    /// Every colour channel becomes `most * x ^ bend + least`; the alpha channel stays. With a `bend` below one, dark
    /// things are let through nearly as they are, and bright ones are held back.
    pub fn curve(source: IGraphicsEffectSource, most: f32, bend: f32, least: f32) -> IGraphicsEffect {
        let mut values = vec![];
        for on in [true, true, true, false] {
            // Amplitude, exponent, offset, and whether to leave the channel alone.
            let (a, e, o) = if on { (most, bend, least) } else { (1.0, 1.0, 0.0) };
            values.extend([Value::F32(a), Value::F32(e), Value::F32(o), Value::Bool(!on)]);
        }
        values.push(Value::Bool(true));
        Effect { name: RefCell::new(HSTRING::from("Curve")), id: CLSID_D2D1GammaTransfer, values, sources: vec![source], mappings: Vec::new() }.into()
    }
    /// Gaussian blur node named `"Blur"` exposing `"Blur.BlurAmount"` (and `"Blur.StandardDeviation"`)
    /// so `CompositionEffectBrush` can animate blur sigma smoothly on the GPU thread.
    pub fn blur(source: IGraphicsEffectSource, sigma: f32) -> IGraphicsEffect {
        let sigma = if sigma.is_finite() { sigma.max(0.0) } else { 0.0 };
        // Deviation, optimisation (balanced), border (hard: no transparent edge creeping in).
        Effect {
            name: RefCell::new(HSTRING::from("Blur")),
            id: CLSID_D2D1GaussianBlur,
            values: vec![Value::F32(sigma), Value::U32(1), Value::U32(1)],
            sources: vec![source],
            mappings: vec![("BlurAmount", D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32), ("StandardDeviation", D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32)],
        }
        .into()
    }
    /// Direct2D DisplacementMap effect bending `source` pixels using `map`'s Red (X) and Green (Y) channels.
    /// Neutral `(128, 128)` causes zero displacement; curved bezel edges produce subtle optical refraction.
    pub fn displace(source: IGraphicsEffectSource, map: IGraphicsEffectSource, scale: f32) -> IGraphicsEffect {
        let scale = if scale.is_finite() { scale } else { 0.0 };
        Effect {
            name: RefCell::new(HSTRING::from("Displace")),
            id: CLSID_D2D1DisplacementMap,
            values: vec![
                // D2D1_DISPLACEMENTMAP_PROP_SCALE = 0
                Value::F32(scale),
                // D2D1_DISPLACEMENTMAP_PROP_X_CHANNEL_SELECT = 1 (Red = 0)
                Value::U32(D2D1_CHANNEL_SELECTOR_R.0 as u32),
                // D2D1_DISPLACEMENTMAP_PROP_Y_CHANNEL_SELECT = 2 (Green = 1)
                Value::U32(D2D1_CHANNEL_SELECTOR_G.0 as u32),
            ],
            sources: vec![source, map],
            mappings: vec![("Scale", D2D1_DISPLACEMENTMAP_PROP_SCALE.0 as u32)],
        }
        .into()
    }
}

thread_local! {
    static BLUR_FACTORY_CACHE: RefCell<Vec<CompositionEffectFactory>> = const { RefCell::new(Vec::new()) };
}

/// Drop any thread-local cached blur effect factories (called on `Gfx` cache clear / device recovery).
pub(crate) fn clear_blur_factory_cache() {
    BLUR_FACTORY_CACHE.with(|cell| cell.borrow_mut().clear());
}

/// Build (or return the cached per-`Compositor`) animatable Gaussian blur `CompositionEffectFactory`
/// exposing `"Blur.BlurAmount"`. Callers set each brush's initial sigma via
/// `brush.Properties()?.InsertScalar(h!("Blur.BlurAmount"), sigma)`.
/// Returns `Err` cleanly if the compositor or GPU driver rejects the effect graph.
pub fn blur_factory(c: &Compositor, initial_sigma: f32) -> Result<CompositionEffectFactory> {
    if let Some(cached) = BLUR_FACTORY_CACHE.with(|cell| cell.borrow().iter().find(|f| f.Compositor().ok().as_ref() == Some(c)).cloned()) {
        return Ok(cached);
    }
    let src: IGraphicsEffectSource = CompositionEffectSourceParameter::Create(h!("source"))?.cast()?;
    let fx = Effect::blur(src, initial_sigma);
    let opts = QueryOptions::new()?;
    let props = opts.StorageProviderIdFilter()?;
    props.Append(h!("Blur.BlurAmount"))?;
    let factory = c.CreateEffectFactoryWithProperties(&fx, &props)?;
    if matches!(factory.LoadStatus()?, CompositionEffectFactoryLoadStatus::EffectTooComplex | CompositionEffectFactoryLoadStatus::Other) {
        return Err(factory.ExtendedError().map(Error::from).unwrap_or_else(|_| Error::empty()));
    }
    BLUR_FACTORY_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if cache.len() >= 4 {
            cache.remove(0);
        }
        cache.push(factory.clone());
    });
    Ok(factory)
}

impl IGraphicsEffect_Impl for Effect_Impl {
    fn Name(&self) -> Result<HSTRING> {
        Ok(self.name.borrow().clone())
    }
    fn SetName(&self, name: &HSTRING) -> Result<()> {
        *self.name.borrow_mut() = name.clone();
        Ok(())
    }
}
impl IGraphicsEffectSource_Impl for Effect_Impl {}
impl IGraphicsEffectD2D1Interop_Impl for Effect_Impl {
    fn GetEffectId(&self) -> Result<GUID> {
        Ok(self.id)
    }
    #[allow(clippy::not_unsafe_ptr_arg_deref)]
    fn GetNamedPropertyMapping(&self, name: &PCWSTR, index: *mut u32, mapping: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING) -> Result<()> {
        if index.is_null() || mapping.is_null() {
            return Err(E_INVALIDARG.into());
        }
        let key = unsafe { name.to_string() }.map_err(|_| Error::from(E_INVALIDARG))?;
        for &(prop, idx) in &self.mappings {
            if key == prop {
                unsafe {
                    *index = idx;
                    *mapping = GRAPHICS_EFFECT_PROPERTY_MAPPING_DIRECT;
                }
                return Ok(());
            }
        }
        Err(E_INVALIDARG.into())
    }
    fn GetPropertyCount(&self) -> Result<u32> {
        Ok(self.values.len() as u32)
    }
    fn GetProperty(&self, i: u32) -> Result<IPropertyValue> {
        match self.values.get(i as usize) {
            Some(Value::F32(v)) => PropertyValue::CreateSingle(*v)?.cast(),
            Some(Value::U32(v)) => PropertyValue::CreateUInt32(*v)?.cast(),
            Some(Value::Bool(v)) => PropertyValue::CreateBoolean(*v)?.cast(),
            None => Err(E_INVALIDARG.into()),
        }
    }
    fn GetSource(&self, i: u32) -> Result<IGraphicsEffectSource> {
        self.sources.get(i as usize).cloned().ok_or_else(|| E_INVALIDARG.into())
    }
    fn GetSourceCount(&self) -> Result<u32> {
        Ok(self.sources.len() as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::Gfx;
    use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT};

    fn with_gfx<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
        std::thread::spawn(move || {
            let opts = DispatcherQueueOptions { dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
            let _dq = unsafe { CreateDispatcherQueueController(opts) }.expect("dispatcher queue");
            f()
        })
        .join()
        .expect("effect test thread panicked")
    }

    #[test]
    fn displace_and_animatable_gaussian_blur_dcomp_creation() {
        with_gfx(|| {
            let gfx = Gfx::new().expect("gfx");
            let c = &gfx.compositor;

            // Multi-source Effect::displace verifies CLSID, properties, sources, and safe DComp factory handling.
            let s0: IGraphicsEffectSource = CompositionEffectSourceParameter::Create(h!("blurred")).expect("s0").cast().expect("cast s0");
            let s1: IGraphicsEffectSource = CompositionEffectSourceParameter::Create(h!("bevel")).expect("s1").cast().expect("cast s1");
            let disp = Effect::displace(s0, s1, 7.5);
            let interop: IGraphicsEffectD2D1Interop = disp.cast().expect("interop");
            unsafe {
                assert_eq!(interop.GetEffectId().expect("id"), CLSID_D2D1DisplacementMap);
                assert_eq!(interop.GetSourceCount().expect("sources"), 2);
                assert_eq!(interop.GetPropertyCount().expect("props"), 3);
                assert!((interop.GetProperty(0).expect("scale").GetSingle().expect("f32") - 7.5).abs() < 1e-5);
                assert_eq!(interop.GetProperty(1).expect("x_chan").GetUInt32().expect("u32"), D2D1_CHANNEL_SELECTOR_R.0 as u32);
                assert_eq!(interop.GetProperty(2).expect("y_chan").GetUInt32().expect("u32"), D2D1_CHANNEL_SELECTOR_G.0 as u32);
                assert!(interop.GetSource(0).is_ok());
                assert!(interop.GetSource(1).is_ok());
                assert!(interop.GetSource(2).is_err());
            }
            // Windows.UI.Composition marks DisplacementMap [NoComposition] on Win10/11 (returning E_INVALIDARG);
            // accept either Success or clean rejection (Glass::style falls back safely when rejected).
            if let Ok(disp_factory) = c.CreateEffectFactory(&disp) {
                let disp_status = disp_factory.LoadStatus().expect("displace status");
                assert_ne!(disp_status, CompositionEffectFactoryLoadStatus::Other, "unexpected displacement load failure");
            }

            // GaussianBlur named property mapping + animatable "Blur.BlurAmount" factory creation.
            let bsrc: IGraphicsEffectSource = CompositionEffectSourceParameter::Create(h!("source")).expect("bsrc").cast().expect("cast bsrc");
            let blur_fx = Effect::blur(bsrc, 2.5);
            assert_eq!(blur_fx.Name().expect("name"), "Blur");
            let blur_interop: IGraphicsEffectD2D1Interop = blur_fx.cast().expect("blur interop");
            let mut idx = 99u32;
            let mut mapping = GRAPHICS_EFFECT_PROPERTY_MAPPING(0);
            unsafe {
                blur_interop.GetNamedPropertyMapping(w!("BlurAmount"), &mut idx, &mut mapping).expect("BlurAmount mapping");
                assert_eq!(idx, D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32);
                assert_eq!(mapping, GRAPHICS_EFFECT_PROPERTY_MAPPING_DIRECT);
                assert!(blur_interop.GetNamedPropertyMapping(w!("UnknownProp"), &mut idx, &mut mapping).is_err());
            }

            let factory = blur_factory(c, 2.0).expect("animatable blur factory");
            assert!(matches!(factory.LoadStatus().expect("blur status"), CompositionEffectFactoryLoadStatus::Success | CompositionEffectFactoryLoadStatus::Pending));
            // Subsequent calls on the same Compositor reuse the exact cached factory without recompiling.
            let factory2 = blur_factory(c, 4.2).expect("cached blur factory");
            assert_eq!(factory, factory2, "blur_factory must cache per Compositor");
            let brush = factory2.CreateBrush().expect("blur brush");
            brush.Properties().expect("props").InsertScalar(h!("Blur.BlurAmount"), 4.2).expect("insert initial sigma");
            let anim = c.CreateScalarKeyFrameAnimation().expect("anim");
            anim.InsertKeyFrame(0.0, 4.2).expect("k0");
            anim.InsertKeyFrame(1.0, 0.0).expect("k1");
            anim.SetDuration(crate::glass::span(std::time::Duration::from_millis(80))).expect("dur");
            brush.StartAnimation(h!("Blur.BlurAmount"), &anim).expect("animate Blur.BlurAmount");

            // Device cache clear drops the cached factory cleanly.
            clear_blur_factory_cache();
            let factory3 = blur_factory(c, 1.0).expect("rebuilt blur factory");
            assert_ne!(factory, factory3);
        });
    }
}
