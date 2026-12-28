//! A small vocabulary for drawing interface: rounded boxes, text, icons, rings, charts.
//! All coordinates are device-independent pixels.
use crate::gfx::Gfx;
use sheen_shapes::color::Color;
use sheen_shapes::{rect, Rect};
use std::cell::RefCell;
use std::collections::hash_map::RandomState;
use std::collections::HashMap;
use std::hash::{BuildHasher, Hash};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use windows::core::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows_numerics::{Matrix3x2, Vector2};

const ICONS: &str = "Segoe Fluent Icons";
const ICONS_FALLBACK: &str = "Segoe MDL2 Assets";
const WIDTH_CACHE_CAP: usize = 2048;
const LAYOUT_CACHE_CAP: usize = 256;
const STACK_UTF16_LEN: usize = 256;
const NONE_IDX: u32 = u32::MAX;

static NEXT_BITMAP_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    pub weight: u16,
    pub align: Align,
    pub color: Color,
    /// Break into lines instead of ending with an ellipsis.
    pub wrap: bool,
}

/// Optional optical typography controls for `Painter::text_styled` and `Shared::measure_styled`.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct TextOpts {
    /// Attach OpenType tabular numerals (`tnum` / `DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES`).
    pub tabular: bool,
    /// Extra tracking in DIPs via `IDWriteTextLayout1::SetCharacterSpacing` (`0.0` = default).
    pub letter_spacing: f32,
}

impl TextOpts {
    pub const TABULAR: Self = Self { tabular: true, letter_spacing: 0.0 };

    pub const fn tracked(letter_spacing: f32) -> Self {
        Self { tabular: false, letter_spacing }
    }
}

/// Optical centroid nudge `(dx, dy)` in DIPs for visually asymmetric Fluent/MDL2 icon glyphs
/// so triangles and directional arrows read as centered inside circular or square hit targets.
pub fn optical_icon_offset(glyph: char, size: f32) -> (f32, f32) {
    if !size.is_finite() || size <= 0.0 {
        return (0.0, 0.0);
    }
    match glyph {
        // Play triangle (outline & solid): visual mass sits left of bounding-box center.
        '\u{E768}' | '\u{F5B0}' => (size * 0.08, 0.0),
        // Right chevron & forward arrow: open left edge shifts visual centroid slightly left.
        '\u{E76C}' | '\u{E72A}' => (size * 0.04, 0.0),
        // Left chevron & back arrow: mirror of right-pointing glyphs.
        '\u{E76B}' | '\u{E72B}' => (-size * 0.04, 0.0),
        _ => (0.0, 0.0),
    }
}

type Key = (u32, u16, Align, bool, bool);

struct Slot<K, V> {
    key: K,
    val: V,
    hash: u64,
    prev: u32,
    next: u32,
    next_bucket: u32,
}

/// Fixed-capacity O(1) LRU cache supporting borrowed lookup keys without heap allocation.
pub(crate) struct Lru<K, V> {
    cap: usize,
    entries: Vec<Slot<K, V>>,
    buckets: Vec<u32>,
    head: u32,
    tail: u32,
    hasher: RandomState,
}

impl<K, V> Lru<K, V> {
    pub(crate) fn new(cap: usize) -> Self {
        assert!(cap > 0, "LRU capacity must be positive");
        let bucket_count = (cap * 2).next_power_of_two();
        Self { cap, entries: Vec::with_capacity(cap.min(256)), buckets: vec![NONE_IDX; bucket_count], head: NONE_IDX, tail: NONE_IDX, hasher: RandomState::new() }
    }

    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn cap(&self) -> usize {
        self.cap
    }

    pub(crate) fn hash_key<Q: Hash + ?Sized>(&self, q: &Q) -> u64 {
        self.hasher.hash_one(q)
    }

    fn touch(&mut self, idx: u32) {
        if idx == self.head {
            return;
        }
        let prev = self.entries[idx as usize].prev;
        let next = self.entries[idx as usize].next;
        if prev != NONE_IDX {
            self.entries[prev as usize].next = next;
        }
        if next != NONE_IDX {
            self.entries[next as usize].prev = prev;
        } else {
            self.tail = prev;
        }
        self.entries[idx as usize].prev = NONE_IDX;
        self.entries[idx as usize].next = self.head;
        if self.head != NONE_IDX {
            self.entries[self.head as usize].prev = idx;
        }
        self.head = idx;
        if self.tail == NONE_IDX {
            self.tail = idx;
        }
    }

    fn unlink_bucket(&mut self, idx: u32) {
        let mask = self.buckets.len() - 1;
        let b = (self.entries[idx as usize].hash as usize) & mask;
        let mut prev_b: Option<u32> = None;
        let mut cur = self.buckets[b];
        while cur != NONE_IDX {
            if cur == idx {
                let next_b = self.entries[idx as usize].next_bucket;
                match prev_b {
                    Some(pb) => self.entries[pb as usize].next_bucket = next_b,
                    None => self.buckets[b] = next_b,
                }
                self.entries[idx as usize].next_bucket = NONE_IDX;
                return;
            }
            prev_b = Some(cur);
            cur = self.entries[cur as usize].next_bucket;
        }
    }

    pub(crate) fn get_with<Q: Hash + ?Sized>(&mut self, q: &Q, eq: impl Fn(&K, &Q) -> bool) -> Option<&mut V> {
        let h = self.hash_key(q);
        let mask = self.buckets.len() - 1;
        let mut cur = self.buckets[(h as usize) & mask];
        while cur != NONE_IDX {
            let slot = &self.entries[cur as usize];
            if slot.hash == h && eq(&slot.key, q) {
                self.touch(cur);
                return Some(&mut self.entries[cur as usize].val);
            }
            cur = slot.next_bucket;
        }
        None
    }

    pub(crate) fn insert(&mut self, key: K, val: V, hash: u64) -> &mut V {
        let mask = self.buckets.len() - 1;
        let b = (hash as usize) & mask;
        if self.entries.len() < self.cap {
            let idx = self.entries.len() as u32;
            let next_bucket = self.buckets[b];
            self.buckets[b] = idx;
            self.entries.push(Slot { key, val, hash, prev: NONE_IDX, next: self.head, next_bucket });
            if self.head != NONE_IDX {
                self.entries[self.head as usize].prev = idx;
            }
            self.head = idx;
            if self.tail == NONE_IDX {
                self.tail = idx;
            }
            &mut self.entries[idx as usize].val
        } else {
            let idx = self.tail;
            self.unlink_bucket(idx);
            let next_bucket = self.buckets[b];
            self.buckets[b] = idx;
            let slot = &mut self.entries[idx as usize];
            slot.key = key;
            slot.val = val;
            slot.hash = hash;
            slot.next_bucket = next_bucket;
            self.touch(idx);
            &mut self.entries[idx as usize].val
        }
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.buckets.fill(NONE_IDX);
        self.head = NONE_IDX;
        self.tail = NONE_IDX;
    }
}

struct WidthKey {
    text: Box<str>,
    size_q: u32,
    weight: u16,
    tabular: bool,
    spacing_bits: u32,
}

struct LayoutKey {
    text: Box<str>,
    size_q: u32,
    weight: u16,
    align: Align,
    wrap: bool,
    max_w_bits: u32,
    max_h_bits: u32,
    tabular: bool,
    spacing_bits: u32,
}

#[inline]
fn f32_bits(v: f32) -> u32 {
    if v == 0.0 {
        0.0f32.to_bits()
    } else {
        v.to_bits()
    }
}

fn with_utf16<R>(s: &str, f: impl FnOnce(&[u16]) -> R) -> R {
    let mut stack = [0u16; STACK_UTF16_LEN];
    let mut len = 0usize;
    let mut overflow = false;
    for u in s.encode_utf16() {
        if len < stack.len() {
            stack[len] = u;
            len += 1;
        } else {
            overflow = true;
            break;
        }
    }
    if !overflow {
        f(&stack[..len])
    } else {
        let mut heap = Vec::with_capacity(s.len());
        heap.extend(s.encode_utf16());
        f(&heap)
    }
}

/// Fonts; the same for every device.
pub struct Shared {
    pub dwrite: IDWriteFactory,
    formats: RefCell<HashMap<Key, IDWriteTextFormat>>,
    family: RefCell<(HSTRING, HSTRING)>,
    pub round: ID2D1StrokeStyle,
    /// Figures of equal width, so clocks and percentages do not wobble.
    pub tabular: IDWriteTypography,
    /// Cached DirectWrite rendering params: `text_dark` for light text on dark glass,
    /// `text_light` for dark text on light glass.
    pub(crate) text_dark: IDWriteRenderingParams,
    pub(crate) text_light: IDWriteRenderingParams,
    widths: RefCell<Lru<WidthKey, (f32, f32)>>,
    layouts: RefCell<Lru<LayoutKey, IDWriteTextLayout>>,
}

impl Shared {
    pub(crate) fn new(factory: &ID2D1Factory1) -> Result<Self> {
        unsafe {
            let cap = D2D1_STROKE_STYLE_PROPERTIES { startCap: D2D1_CAP_STYLE_ROUND, endCap: D2D1_CAP_STYLE_ROUND, lineJoin: D2D1_LINE_JOIN_ROUND, miterLimit: 1.0, ..Default::default() };
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let tabular = dwrite.CreateTypography()?;
            tabular.AddFontFeature(DWRITE_FONT_FEATURE { nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, parameter: 1 })?;
            let text_dark = dwrite.CreateCustomRenderingParams(1.4, 0.5, 0.0, DWRITE_PIXEL_GEOMETRY_FLAT, DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC)?;
            let text_light = dwrite.CreateCustomRenderingParams(1.9, 0.75, 0.0, DWRITE_PIXEL_GEOMETRY_FLAT, DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC)?;
            Ok(Self {
                dwrite,
                tabular,
                text_dark,
                text_light,
                widths: RefCell::new(Lru::new(WIDTH_CACHE_CAP)),
                layouts: RefCell::new(Lru::new(LAYOUT_CACHE_CAP)),
                formats: Default::default(),
                family: RefCell::new(("Segoe UI Variable Text".into(), "Segoe UI Variable Display".into())),
                round: factory.cast::<ID2D1Factory>()?.CreateStrokeStyle(&cap, None)?,
            })
        }
    }
    /// Empty name: the system's own typeface.
    pub fn set_family(&self, name: &str) {
        let sys = name.is_empty() || !self.has_family(name);
        *self.family.borrow_mut() = if sys { ("Segoe UI Variable Text".into(), "Segoe UI Variable Display".into()) } else { (name.into(), name.into()) };
        self.formats.borrow_mut().clear();
        self.widths.borrow_mut().clear();
        self.layouts.borrow_mut().clear();
    }
    pub fn width_cache_len(&self) -> usize {
        self.widths.borrow().len()
    }
    pub fn width_cache_cap(&self) -> usize {
        self.widths.borrow().cap()
    }
    pub fn layout_cache_len(&self) -> usize {
        self.layouts.borrow().len()
    }
    pub fn layout_cache_cap(&self) -> usize {
        self.layouts.borrow().cap()
    }
    pub fn has_family(&self, name: &str) -> bool {
        unsafe {
            let mut c = None;
            let (mut i, mut ok) = (0, BOOL(0));
            self.dwrite.GetSystemFontCollection(&mut c, false).is_ok() && c.is_some_and(|c: IDWriteFontCollection| c.FindFamilyName(&HSTRING::from(name), &mut i, &mut ok).is_ok()) && ok.as_bool()
        }
    }
    pub fn format(&self, size: f32, weight: u16, align: Align, wrap: bool, icon: bool) -> Result<IDWriteTextFormat> {
        let key = ((size * 100.0) as u32, weight, align, wrap, icon);
        if let Some(f) = self.formats.borrow().get(&key) {
            return Ok(f.clone());
        }
        unsafe {
            let fam = self.family.borrow();
            let name = if icon {
                HSTRING::from(if self.has_family(ICONS) { ICONS } else { ICONS_FALLBACK })
            } else if size >= 18.0 {
                fam.1.clone()
            } else {
                fam.0.clone()
            };
            let f = self.dwrite.CreateTextFormat(&name, None, DWRITE_FONT_WEIGHT(weight as i32), DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!(""))?;
            f.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            })?;
            f.SetParagraphAlignment(if wrap { DWRITE_PARAGRAPH_ALIGNMENT_NEAR } else { DWRITE_PARAGRAPH_ALIGNMENT_CENTER })?;
            f.SetWordWrapping(if wrap { DWRITE_WORD_WRAPPING_WRAP } else { DWRITE_WORD_WRAPPING_NO_WRAP })?;
            if !icon {
                let dots = self.dwrite.CreateEllipsisTrimmingSign(&f)?;
                f.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() }, &dots)?;
            }
            self.formats.borrow_mut().insert(key, f.clone());
            Ok(f)
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn text_layout_ex(&self, text: &str, size: f32, weight: u16, align: Align, wrap: bool, bounds: (f32, f32), opts: TextOpts) -> Result<IDWriteTextLayout> {
        let size_q = (size * 100.0) as u32;
        let (max_w, max_h) = bounds;
        let (max_w_bits, max_h_bits) = (f32_bits(max_w), f32_bits(max_h));
        let letter_spacing = if opts.letter_spacing.is_finite() { opts.letter_spacing.clamp(-16.0, 64.0) } else { 0.0 };
        let spacing_bits = f32_bits(letter_spacing);
        let q = (text, size_q, weight, align, wrap, max_w_bits, max_h_bits, opts.tabular, spacing_bits);
        if let Some(l) = self.layouts.borrow_mut().get_with(&q, |k, q| {
            k.size_q == q.1 && k.weight == q.2 && k.align == q.3 && k.wrap == q.4 && k.max_w_bits == q.5 && k.max_h_bits == q.6 && k.tabular == q.7 && k.spacing_bits == q.8 && k.text.as_ref() == q.0
        }) {
            return Ok(l.clone());
        }
        unsafe {
            let f = self.format(size, weight, align, wrap, false)?;
            let l = with_utf16(text, |utf| -> Result<IDWriteTextLayout> {
                let l = self.dwrite.CreateTextLayout(utf, &f, max_w, max_h)?;
                let range = DWRITE_TEXT_RANGE { startPosition: 0, length: utf.len() as u32 };
                if opts.tabular {
                    l.SetTypography(&self.tabular, range)?;
                }
                if letter_spacing != 0.0 {
                    if let Ok(l1) = l.cast::<IDWriteTextLayout1>() {
                        let _ = l1.SetCharacterSpacing(0.0, letter_spacing, 0.0, range);
                    }
                }
                Ok(l)
            })?;
            let mut layouts = self.layouts.borrow_mut();
            let h = layouts.hash_key(&q);
            layouts.insert(LayoutKey { text: text.into(), size_q, weight, align, wrap, max_w_bits, max_h_bits, tabular: opts.tabular, spacing_bits }, l.clone(), h);
            Ok(l)
        }
    }
    fn text_layout(&self, text: &str, size: f32, weight: u16, align: Align, wrap: bool, bounds: (f32, f32)) -> Result<IDWriteTextLayout> {
        self.text_layout_ex(text, size, weight, align, wrap, bounds, TextOpts::TABULAR)
    }
    fn layout(&self, text: &str, size: f32, weight: u16, wrap: Option<f32>) -> Result<IDWriteTextLayout> {
        self.text_layout(text, size, weight, Align::Left, wrap.is_some(), (wrap.unwrap_or(1e5), 1e5))
    }
    /// Width and height of one line, or of a wrapped paragraph, with optional tabular/tracking settings.
    pub fn measure_styled(&self, text: &str, size: f32, weight: u16, wrap: Option<f32>, opts: TextOpts) -> (f32, f32) {
        let size_q = (size * 100.0) as u32;
        let letter_spacing = if opts.letter_spacing.is_finite() { opts.letter_spacing.clamp(-16.0, 64.0) } else { 0.0 };
        let spacing_bits = f32_bits(letter_spacing);
        if wrap.is_none() {
            let q = (text, size_q, weight, opts.tabular, spacing_bits);
            if let Some(m) = self.widths.borrow_mut().get_with(&q, |k, q| k.size_q == q.1 && k.weight == q.2 && k.tabular == q.3 && k.spacing_bits == q.4 && k.text.as_ref() == q.0) {
                return *m;
            }
        }
        let mut m = DWRITE_TEXT_METRICS::default();
        let Ok(()) = self.text_layout_ex(text, size, weight, Align::Left, wrap.is_some(), (wrap.unwrap_or(1e5), 1e5), opts).and_then(|l| unsafe { l.GetMetrics(&mut m) }) else {
            return (0.0, 0.0);
        };
        let out = (m.widthIncludingTrailingWhitespace, m.height);
        if wrap.is_none() {
            let q = (text, size_q, weight, opts.tabular, spacing_bits);
            let mut w = self.widths.borrow_mut();
            let h = w.hash_key(&q);
            w.insert(WidthKey { text: text.into(), size_q, weight, tabular: opts.tabular, spacing_bits }, out, h);
        }
        out
    }
    /// Width and height of one line, or of a wrapped paragraph.
    pub fn measure(&self, text: &str, size: f32, weight: u16, wrap: Option<f32>) -> (f32, f32) {
        self.measure_styled(text, size, weight, wrap, TextOpts::TABULAR)
    }
    /// Which character is at `x`.
    pub fn char_at(&self, text: &str, size: f32, weight: u16, x: f32) -> usize {
        unsafe {
            let (mut trail, mut inside, mut m) = (BOOL(0), BOOL(0), DWRITE_HIT_TEST_METRICS::default());
            let Ok(l) = self.layout(text, size, weight, None) else { return 0 };
            if l.HitTestPoint(x, 1.0, &mut trail, &mut inside, &mut m).is_err() {
                return 0;
            }
            let u16s = m.textPosition as usize + if trail.as_bool() { m.length as usize } else { 0 };
            let mut n = 0;
            text.chars()
                .take_while(|c| {
                    n += c.len_utf16();
                    n <= u16s
                })
                .count()
        }
    }
}

/// An image in main memory; uploaded once per device.
pub struct Bitmap {
    pub w: u32,
    pub h: u32,
    /// Premultiplied BGRA.
    pub bgra: Vec<u8>,
    pub(crate) id: u64,
}

impl Bitmap {
    pub fn new(w: u32, h: u32, bgra: Vec<u8>) -> Rc<Bitmap> {
        let need = (w as usize).checked_mul(h as usize).and_then(|n| n.checked_mul(4)).expect("bitmap dimensions overflow");
        assert_eq!(bgra.len(), need);
        Rc::new(Bitmap { w, h, bgra, id: NEXT_BITMAP_ID.fetch_add(1, Ordering::Relaxed) })
    }
}

pub struct Painter<'a> {
    dc: &'a ID2D1DeviceContext,
    gfx: &'a Gfx,
    base: Matrix3x2,
    pub scale: f32,
    pub size: (f32, f32),
    /// What can be seen of the area; anything outside is not worth drawing.
    seen: Rect,
    clips: Vec<Rect>,
    solid: Option<ID2D1SolidColorBrush>,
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

impl<'a> Painter<'a> {
    pub(crate) fn new(dc: &'a ID2D1DeviceContext, gfx: &'a Gfx, base: Matrix3x2, scale: f32, size: (f32, f32)) -> Self {
        unsafe {
            dc.SetTransform(&base);
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            dc.SetTextRenderingParams(&gfx.shared.text_dark);
        }
        let solid = gfx.solid_brush(dc);
        Self { dc, gfx, base, scale, size, seen: rect(0.0, 0.0, size.0, size.1), clips: vec![], solid }
    }
    /// Apply cached DirectWrite rendering parameters tuned for light text on dark glass (`true`)
    /// or dark text on light glass (`false`) with zero allocations.
    pub fn set_dark_glass(&self, dark: bool) {
        let params = if dark { &self.gfx.shared.text_dark } else { &self.gfx.shared.text_light };
        unsafe { self.dc.SetTextRenderingParams(params) }
    }
    /// Snap a DIP coordinate to the nearest physical pixel boundary.
    #[inline]
    pub fn snap_px(v: f32, scale: f32) -> f32 {
        let s = if scale.is_finite() && scale > 0.0 { scale.max(1.0) } else { 1.0 };
        (v * s).round() / s
    }
    /// Snap a hairline / stroke thickness in DIPs to whole physical pixels (at least 1 px when positive).
    #[inline]
    pub fn snap_stroke(w: f32, scale: f32) -> f32 {
        if !w.is_finite() || w <= 0.0 {
            return 0.0;
        }
        let s = if scale.is_finite() && scale > 0.0 { scale.max(1.0) } else { 1.0 };
        (w * s).round().max(1.0) / s
    }
    pub fn shared(&self) -> &'a Shared {
        &self.gfx.shared
    }
    pub fn area(&self) -> Rect {
        rect(0.0, 0.0, self.size.0, self.size.1)
    }
    /// Whether any of `a` shows.
    pub fn sees(&self, a: Rect) -> bool {
        a.w > 0.0 && a.h > 0.0 && a.x < self.seen.right() && a.right() > self.seen.x && a.y < self.seen.bottom() && a.bottom() > self.seen.y
    }
    fn brush(&self, col: Color) -> Option<&ID2D1SolidColorBrush> {
        let b = self.solid.as_ref()?;
        unsafe { b.SetColor(&c(col)) };
        Some(b)
    }
    fn gradient(&self, stops: &[(f32, Color)], a: (f32, f32), b: (f32, f32)) -> Option<ID2D1LinearGradientBrush> {
        unsafe {
            let s: Vec<_> = stops.iter().map(|s| D2D1_GRADIENT_STOP { position: s.0, color: c(s.1) }).collect();
            let col = self.dc.cast::<ID2D1RenderTarget>().ok()?.CreateGradientStopCollection(&s, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP).ok()?;
            self.dc.CreateLinearGradientBrush(&D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: v2(a.0, a.1), endPoint: v2(b.0, b.1) }, None, &col).ok()
        }
    }
    pub fn fill(&self, mut a: Rect, radius: f32, col: Color) {
        if col.a <= 0.0 || a.w <= 0.0 || a.h <= 0.0 || !self.sees(a) {
            return;
        }
        if a.w <= 1.5 {
            a.x = Self::snap_px(a.x, self.scale);
            a.w = Self::snap_stroke(a.w, self.scale);
        }
        if a.h <= 1.5 {
            a.y = Self::snap_px(a.y, self.scale);
            a.h = Self::snap_stroke(a.h, self.scale);
        }
        let r_clamp = if radius.is_finite() { radius.max(0.0) } else { 0.0 };
        let q = r_clamp.min(a.w / 2.0).min(a.h / 2.0);
        if let Some(b) = self.brush(col) {
            unsafe { self.dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r(a), radiusX: q, radiusY: q }, b) }
        }
    }
    pub fn fill_gradient(&self, a: Rect, radius: f32, stops: &[(f32, Color)], horizontal: bool) {
        if stops.is_empty() || a.w <= 0.0 || a.h <= 0.0 || !self.sees(a) {
            return;
        }
        let r_clamp = if radius.is_finite() { radius.max(0.0) } else { 0.0 };
        let q = r_clamp.min(a.w / 2.0).min(a.h / 2.0);
        let end = if horizontal { (a.right(), a.y) } else { (a.x, a.bottom()) };
        if let Some(b) = self.gradient(stops, (a.x, a.y), end) {
            unsafe { self.dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r(a), radiusX: q, radiusY: q }, &b) }
        }
    }
    pub fn stroke(&self, a: Rect, radius: f32, width: f32, col: Color) {
        if col.a <= 0.0 || a.w <= 0.0 || a.h <= 0.0 || !self.sees(a) {
            return;
        }
        let width = Self::snap_stroke(width, self.scale);
        if width <= 0.0 {
            return;
        }
        let l = Self::snap_px(a.x, self.scale);
        let t = Self::snap_px(a.y, self.scale);
        let r_edge = Self::snap_px(a.right(), self.scale);
        let b_edge = Self::snap_px(a.bottom(), self.scale);
        let snapped = rect(l, t, (r_edge - l).max(width), (b_edge - t).max(width)).inset(width / 2.0, width / 2.0);
        let r_clamp = if radius.is_finite() { (radius - width / 2.0).max(0.0) } else { 0.0 };
        let q = r_clamp.min(snapped.w / 2.0).min(snapped.h / 2.0);
        if let Some(b) = self.brush(col) {
            unsafe { self.dc.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r(snapped), radiusX: q, radiusY: q }, b, width, None) }
        }
    }
    pub fn circle(&self, x: f32, y: f32, radius: f32, col: Color) {
        if col.a <= 0.0 || !radius.is_finite() || radius <= 0.0 || !self.sees(rect(x - radius, y - radius, radius * 2.0, radius * 2.0)) {
            return;
        }
        if let Some(b) = self.brush(col) {
            unsafe { self.dc.FillEllipse(&D2D1_ELLIPSE { point: v2(x, y), radiusX: radius, radiusY: radius }, b) }
        }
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
    /// An arc from twelve o'clock, clockwise; `from` and `to` in 0..=1.
    #[allow(clippy::too_many_arguments)]
    pub fn arc(&self, x: f32, y: f32, radius: f32, width: f32, from: f32, to: f32, col: Color) {
        if !from.is_finite() || !to.is_finite() || !radius.is_finite() || !width.is_finite() || width <= 0.0 {
            return;
        }
        let len = (to - from).clamp(0.0, 1.0);
        let ext = radius + width;
        if len <= 0.002 || col.a <= 0.0 || radius <= 0.0 || !self.sees(rect(x - ext, y - ext, ext * 2.0, ext * 2.0)) {
            return;
        }
        if len >= 0.999 {
            if let Some(b) = self.brush(col) {
                unsafe { self.dc.DrawEllipse(&D2D1_ELLIPSE { point: v2(x, y), radiusX: radius, radiusY: radius }, b, width, None) }
            }
            return;
        }
        let at = |t: f32| {
            let (s, c) = (t * std::f32::consts::TAU).sin_cos();
            v2(x + radius * s, y - radius * c)
        };
        let g = self.path(|s| unsafe {
            s.BeginFigure(at(from), D2D1_FIGURE_BEGIN_HOLLOW);
            s.AddArc(&D2D1_ARC_SEGMENT {
                point: at(from + len),
                size: D2D_SIZE_F { width: radius, height: radius },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: if len > 0.5 { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
            });
            s.EndFigure(D2D1_FIGURE_END_OPEN);
        });
        if let (Some(g), Some(b)) = (g, self.brush(col)) {
            unsafe { self.dc.DrawGeometry(&g, b, width, &self.gfx.shared.round) }
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub fn ring(&self, x: f32, y: f32, radius: f32, width: f32, value: f32, col: Color, track: Color) {
        let value = if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 };
        self.arc(x, y, radius, width, 0.0, 1.0, track);
        self.arc(x, y, radius, width, 0.0, value, col);
    }
    /// A smooth line through `values` (0..=1, left to right), optionally with a soft fill below.
    pub fn chart(&self, a: Rect, values: &[f32], width: f32, col: Color, fill: bool) {
        if values.len() < 2 || a.w <= 0.0 || a.h <= 0.0 {
            return;
        }
        let step = a.w / (values.len() - 1) as f32;
        let p = |i: usize| {
            let v = values[i];
            let norm = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
            (a.x + i as f32 * step, a.bottom() - norm * a.h)
        };
        let curve = |s: &ID2D1GeometrySink| unsafe {
            for i in 1..values.len() {
                let (p0, p1) = (p(i - 1), p(i));
                let mx = (p0.0 + p1.0) / 2.0;
                s.AddBezier(&D2D1_BEZIER_SEGMENT { point1: v2(mx, p0.1), point2: v2(mx, p1.1), point3: v2(p1.0, p1.1) });
            }
        };
        if fill {
            let g = self.path(|s| unsafe {
                s.BeginFigure(v2(a.x, a.bottom()), D2D1_FIGURE_BEGIN_FILLED);
                s.AddLine(v2(p(0).0, p(0).1));
                curve(s);
                s.AddLine(v2(a.right(), a.bottom()));
                s.EndFigure(D2D1_FIGURE_END_CLOSED);
            });
            if let (Some(g), Some(b)) = (g, self.gradient(&[(0.0, col.alpha(col.a * 0.35)), (1.0, col.alpha(0.0))], (a.x, a.y), (a.x, a.bottom()))) {
                unsafe { self.dc.FillGeometry(&g, &b, None) }
            }
        }
        let g = self.path(|s| unsafe {
            s.BeginFigure(v2(p(0).0, p(0).1), D2D1_FIGURE_BEGIN_HOLLOW);
            curve(s);
            s.EndFigure(D2D1_FIGURE_END_OPEN);
        });
        if let (Some(g), Some(b)) = (g, self.brush(col)) {
            unsafe { self.dc.DrawGeometry(&g, b, width, &self.gfx.shared.round) }
        }
    }
    /// One line, vertically centred in `a`, ending with an ellipsis when it does not fit.
    pub fn text(&self, s: &str, a: Rect, t: TextStyle) {
        self.text_styled(s, a, t, TextOpts::TABULAR);
    }
    /// Draw text with explicit optical typography options (tabular numerals and letter tracking).
    pub fn text_styled(&self, s: &str, a: Rect, t: TextStyle, opts: TextOpts) {
        if s.is_empty() || t.color.a <= 0.0 || a.w <= 0.0 || a.h <= 0.0 || !self.sees(a) {
            return;
        }
        let Some(b) = self.brush(t.color) else { return };
        let Ok(l) = self.gfx.shared.text_layout_ex(s, t.size, t.weight, t.align, t.wrap, (a.w, a.h), opts) else { return };
        unsafe {
            self.dc.DrawTextLayout(v2(a.x, a.y), &l, b, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT | D2D1_DRAW_TEXT_OPTIONS_CLIP);
        }
    }
    pub fn measure(&self, s: &str, size: f32, weight: u16) -> f32 {
        self.gfx.shared.measure(s, size, weight, None).0
    }
    pub fn measure_styled(&self, s: &str, size: f32, weight: u16, opts: TextOpts) -> f32 {
        self.gfx.shared.measure_styled(s, size, weight, None, opts).0
    }
    /// How high the text gets when it is broken into lines of this width.
    pub fn height(&self, s: &str, size: f32, weight: u16, w: f32) -> f32 {
        self.gfx.shared.measure(s, size, weight, Some(w)).1
    }
    /// A glyph from the system icon font, optically centred in `a`.
    pub fn icon(&self, glyph: char, a: Rect, size: f32, col: Color) {
        if !self.sees(a) || col.a <= 0.0 || !size.is_finite() || size <= 0.0 {
            return;
        }
        let Some(b) = self.brush(col) else { return };
        let (ox, oy) = optical_icon_offset(glyph, size);
        unsafe {
            let Ok(f) = self.gfx.shared.format(size, 400, Align::Center, false, true) else { return };
            let mut buf = [0u16; 2];
            let grow = a.offset(ox, oy).inset(-size, -size);
            self.dc.DrawText(glyph.encode_utf16(&mut buf), &f, &r(grow), b, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
        }
    }
    /// The image covering `a` (cropped, never stretched), with rounded corners.
    pub fn image(&self, b: &Bitmap, a: Rect, radius: f32, opacity: f32) {
        if b.w == 0 || b.h == 0 || !opacity.is_finite() || opacity <= 0.0 || !self.sees(a) {
            return;
        }
        let Some((_, Some(br))) = self.gfx.cached_bitmap(self.dc, b, true) else { return };
        let k = (a.w / b.w as f32).max(a.h / b.h as f32);
        let (w, h) = (b.w as f32 * k, b.h as f32 * k);
        let q = if radius.is_finite() { radius.max(0.0) } else { 0.0 }.min(a.w / 2.0).min(a.h / 2.0);
        let m = Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: a.cx() - w / 2.0, M32: a.cy() - h / 2.0 };
        unsafe {
            br.SetOpacity(opacity);
            br.SetTransform(&m);
            self.dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r(a), radiusX: q, radiusY: q }, &br);
        }
    }
    /// The whole image inside `a`, keeping its shape.
    pub fn image_fit(&self, b: &Bitmap, a: Rect, opacity: f32) {
        if b.w == 0 || b.h == 0 || !opacity.is_finite() || opacity <= 0.0 || !self.sees(a) {
            return;
        }
        let Some((img, _)) = self.gfx.cached_bitmap(self.dc, b, false) else { return };
        let k = (a.w / b.w as f32).min(a.h / b.h as f32);
        let to = r(a.center(b.w as f32 * k, b.h as f32 * k));
        unsafe { self.dc.DrawBitmap(&img, Some(&to), opacity, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, None, None) }
    }
    /// Draw inside `r` as if it were a painter of its own.
    pub fn inner(&mut self, r: Rect, draw: impl FnOnce(&mut Painter)) {
        let base = Matrix3x2 { M31: self.base.M31 + r.x * self.scale, M32: self.base.M32 + r.y * self.scale, ..self.base };
        let mut p = Painter { dc: self.dc, gfx: self.gfx, base, scale: self.scale, size: (r.w, r.h), seen: self.seen.offset(-r.x, -r.y), clips: vec![], solid: self.solid.clone() };
        unsafe { self.dc.SetTransform(&base) };
        draw(&mut p);
        drop(p);
        unsafe { self.dc.SetTransform(&self.base) }
    }
    pub fn clip(&mut self, a: Rect) {
        unsafe { self.dc.PushAxisAlignedClip(&r(a), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) }
        self.clips.push(self.seen);
        let s = self.seen;
        let (x, y) = (s.x.max(a.x), s.y.max(a.y));
        self.seen = rect(x, y, (s.right().min(a.right()) - x).max(0.0), (s.bottom().min(a.bottom()) - y).max(0.0));
    }
    pub fn unclip(&mut self) {
        if let Some(s) = self.clips.pop() {
            self.seen = s;
            unsafe { self.dc.PopAxisAlignedClip() }
        }
    }
    /// Black pixels of a rounded, blurred box: the shadow texture.
    pub(crate) fn raw(&self, w: u32, h: u32, bgra: &[u8]) {
        if w == 0 || h == 0 || self.scale <= 0.0 {
            return;
        }
        let Some(need) = (w as usize).checked_mul(h as usize).and_then(|n| n.checked_mul(4)) else {
            return;
        };
        let Some(pitch) = w.checked_mul(4) else {
            return;
        };
        if bgra.len() < need {
            return;
        }
        let props =
            D2D1_BITMAP_PROPERTIES1 { pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, dpiX: 96.0, dpiY: 96.0, ..Default::default() };
        if let Ok(img) = unsafe { self.dc.CreateBitmap(D2D_SIZE_U { width: w, height: h }, Some(bgra.as_ptr() as _), pitch, &props) } {
            unsafe { self.dc.DrawBitmap(&img, Some(&r(rect(0.0, 0.0, w as f32 / self.scale, h as f32 / self.scale))), 1.0, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, None, None) }
        }
    }
}

impl Drop for Painter<'_> {
    fn drop(&mut self) {
        while !self.clips.is_empty() {
            self.unclip();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT};

    #[test]
    fn optical_icon_offset_nudges_asymmetric_glyphs() {
        let play = optical_icon_offset('\u{E768}', 16.0);
        let chevron_r = optical_icon_offset('\u{E76C}', 16.0);
        let forward = optical_icon_offset('\u{E72A}', 16.0);
        let chevron_l = optical_icon_offset('\u{E76B}', 16.0);
        let back = optical_icon_offset('\u{E72B}', 16.0);

        assert!(play.0 > 0.5 && play.0 < 2.5 && play.1 == 0.0, "play={play:?}");
        assert!(chevron_r.0 > 0.2 && chevron_r.0 < play.0 && chevron_r.1 == 0.0);
        assert!(forward.0 > 0.2 && forward.0 < play.0 && forward.1 == 0.0);
        assert_eq!(chevron_l, (-chevron_r.0, 0.0));
        assert_eq!(back, (-forward.0, 0.0));
        assert_eq!(optical_icon_offset('\u{E713}', 16.0), (0.0, 0.0)); // Settings gear is symmetric
        assert_eq!(optical_icon_offset('\u{E768}', 0.0), (0.0, 0.0));
        assert_eq!(optical_icon_offset('\u{E768}', -4.0), (0.0, 0.0));
        assert_eq!(optical_icon_offset('\u{E768}', f32::NAN), (0.0, 0.0));
    }

    #[test]
    fn text_opts_tabular_and_letter_spacing_render_and_measure() {
        assert_eq!(TextOpts::default(), TextOpts { tabular: false, letter_spacing: 0.0 });
        assert_eq!(TextOpts::TABULAR, TextOpts { tabular: true, letter_spacing: 0.0 });

        std::thread::spawn(|| {
            let opts = DispatcherQueueOptions { dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
            let _dq = unsafe { CreateDispatcherQueueController(opts) }.expect("dispatcher queue");

            let gfx = Gfx::new().expect("gfx");
            let sh = &gfx.shared;

            // Tabular numerals keep narrow and wide digit strings equal width.
            let w1 = sh.measure_styled("1111", 14.0, 400, None, TextOpts::TABULAR).0;
            let w8 = sh.measure_styled("8888", 14.0, 400, None, TextOpts::TABULAR).0;
            assert!((w1 - w8).abs() < 0.5, "tabular widths should match: 1111={w1} vs 8888={w8}");

            // Positive letter_spacing widens layout predictably via IDWriteTextLayout1::SetCharacterSpacing.
            let base_w = sh.measure_styled("SETTINGS", 11.0, 600, None, TextOpts::default()).0;
            let tracked_w = sh.measure_styled("SETTINGS", 11.0, 600, None, TextOpts::tracked(1.5)).0;
            assert!(tracked_w > base_w + 8.0, "expected tracked width ({tracked_w}) > base ({base_w}) + 8");

            let style = TextStyle { size: 12.0, weight: 600, align: Align::Left, color: Color::WHITE, wrap: false };
            let px = gfx
                .offscreen(180, 48, 1.0, |p| {
                    p.text_styled("12:34:56", rect(4.0, 4.0, 160.0, 18.0), style, TextOpts::TABULAR);
                    p.text_styled("SECTION", rect(4.0, 24.0, 160.0, 18.0), style, TextOpts::tracked(1.2));
                })
                .expect("styled text offscreen");
            assert!(px.as_chunks::<4>().0.iter().any(|c| c[3] > 0));
        })
        .join()
        .expect("painter styled test thread");
    }
}
