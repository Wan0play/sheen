//! Live pictures of other windows, drawn by the window manager on top of everything else in ours.
use sheen_shapes::{rect, Rect};
use std::ffi::c_void;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::System::LibraryLoader::*;
use windows_numerics::Matrix3x2;

type Shared = unsafe extern "system" fn(HWND, HWND, u32, *const DWM_THUMBNAIL_PROPERTIES, *mut c_void, *mut *mut c_void, *mut isize) -> HRESULT;

/// Not in the documentation, but what the system's own window switcher is made of. Without it
/// the pictures still work, only their corners are square.
fn shared() -> Option<Shared> {
    unsafe {
        let f = GetProcAddress(GetModuleHandleW(w!("dwmapi.dll")).ok()?, PCSTR(147 as _))?;
        Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, Shared>(f))
    }
}

struct Tree {
    dev: IDCompositionDesktopDevice,
    host: IDCompositionVisual2,
    _target: IDCompositionTarget,
}

pub struct Thumbs {
    win: HWND,
    tree: Option<Tree>,
    shown: Vec<Pic>,
}

struct Pic {
    source: isize,
    src: (i32, i32),
    /// The place it was given, and the part of it that it fills.
    at: Rect,
    fills: Rect,
    k: f32,
    radius: f32,
    id: isize,
    /// Only with rounded corners.
    page: Option<IDCompositionVisual2>,
    clip: Option<IDCompositionRectangleClip>,
}

fn valid_rect(r: Rect) -> bool {
    r.x.is_finite() && r.y.is_finite() && r.w.is_finite() && r.h.is_finite() && r.w > 0.0 && r.h > 0.0
}

/// Compute the fitted thumbnail destination rectangle and scale factor in overlay pixels.
pub fn fit_rect(src: (i32, i32), at: Rect) -> Option<(Rect, f32)> {
    if src.0 <= 0 || src.1 <= 0 || !valid_rect(at) {
        return None;
    }
    let (w, h) = (src.0 as f32, src.1 as f32);
    let k = (at.w / w).min(at.h / h).min(1.0);
    if k <= 0.0 || !k.is_finite() {
        return None;
    }
    let fw = (w * k).round().max(1.0).min(at.w);
    let fh = (h * k).round().max(1.0).min(at.h);
    let q = at.center(fw, fh);
    Some((rect(q.x.round(), q.y.round(), q.w, q.h), k))
}

fn src_size(id: isize) -> Option<(i32, i32)> {
    let size = unsafe { DwmQueryThumbnailSourceSize(id) }.ok()?;
    (size.cx > 0 && size.cy > 0).then_some((size.cx, size.cy))
}

impl Thumbs {
    pub fn new(win: isize) -> Thumbs {
        Thumbs { win: HWND(win as _), tree: None, shown: vec![] }
    }
    pub fn len(&self) -> usize {
        self.shown.len()
    }
    pub fn is_empty(&self) -> bool {
        self.shown.is_empty()
    }
    pub fn has_tree(&self) -> bool {
        self.tree.is_some()
    }
    fn tree(&mut self) -> Option<&Tree> {
        if self.tree.is_none() {
            self.tree = unsafe {
                (|| -> Result<Tree> {
                    let dev: IDCompositionDesktopDevice = DCompositionCreateDevice2(None)?;
                    let _target = dev.CreateTargetForHwnd(self.win, true)?;
                    let host = dev.CreateVisual()?;
                    _target.SetRoot(&host)?;
                    Ok(Tree { dev, host, _target })
                })()
                .ok()
            };
        }
        self.tree.as_ref()
    }
    /// Show exactly these windows at these places, in pixels of our window. Each is fitted inside its place.
    pub fn show(&mut self, list: &[(isize, Rect)], radius: f32) {
        if self.shown.is_empty() && list.iter().all(|(_, r)| !valid_rect(*r)) {
            return;
        }
        if self.shown.len() == list.len() && self.shown.iter().zip(list).all(|(a, b)| a.source == b.0 && a.at == b.1 && (a.radius - radius).abs() < 0.01 && src_size(a.id) == Some(a.src)) {
            return;
        }
        let mut old = std::mem::take(&mut self.shown);
        for (source, at) in list {
            if !valid_rect(*at) {
                continue;
            }
            // Reuse existing thumbnail handles whenever possible, dynamically adapting to
            // destination moves, resizes, radius changes, and `DwmQueryThumbnailSourceSize` deltas.
            let pic = match old.iter().position(|p| p.source == *source) {
                Some(i) => {
                    let mut p = old.remove(i);
                    match src_size(p.id) {
                        Some(cur_src) if cur_src == p.src && (p.at.w - at.w).abs() < 1.5 && (p.at.h - at.h).abs() < 1.5 && (p.radius - radius).abs() < 0.01 => {
                            if p.moved(*at) {
                                Some(p)
                            } else {
                                self.drop_pic(p);
                                self.add(*source, *at, radius)
                            }
                        }
                        Some(cur_src) => {
                            if p.update(cur_src, *at, radius) {
                                Some(p)
                            } else {
                                self.drop_pic(p);
                                self.add(*source, *at, radius)
                            }
                        }
                        None => {
                            self.drop_pic(p);
                            self.add(*source, *at, radius)
                        }
                    }
                }
                None => self.add(*source, *at, radius),
            };
            self.shown.extend(pic);
        }
        for p in old {
            self.drop_pic(p);
        }
        if let Some(t) = &self.tree {
            if unsafe { t.dev.Commit().is_err() } {
                self.reset_tree();
                // Attempt one clean visual-tree recovery and re-population.
                if self.tree().is_some() {
                    for (source, at) in list {
                        if let Some(pic) = self.add(*source, *at, radius) {
                            self.shown.push(pic);
                        }
                    }
                    if let Some(t2) = &self.tree {
                        if unsafe { t2.dev.Commit().is_err() } {
                            self.reset_tree();
                        }
                    }
                }
            }
        }
    }
    fn reset_tree(&mut self) {
        self.tree = None;
        for p in std::mem::take(&mut self.shown) {
            unsafe {
                let _ = DwmUnregisterThumbnail(p.id);
            }
        }
    }
    /// Whether any of these windows is on show.
    pub fn any(&self, list: &[(isize, Rect)]) -> bool {
        self.shown.iter().any(|p| list.iter().any(|l| l.0 == p.source))
    }
    pub fn clear(&mut self) {
        if self.shown.is_empty() {
            return;
        }
        for p in std::mem::take(&mut self.shown) {
            self.drop_pic(p);
        }
        if let Some(t) = &self.tree {
            if unsafe { t.dev.Commit().is_err() } {
                self.tree = None;
            }
        }
    }
    fn drop_pic(&self, p: Pic) {
        unsafe {
            let _ = DwmUnregisterThumbnail(p.id);
            if let (Some(v), Some(t)) = (p.page, &self.tree) {
                let _ = t.host.RemoveVisual(&v);
            }
        }
    }
    fn add(&mut self, src: isize, at: Rect, radius: f32) -> Option<Pic> {
        if !valid_rect(at) {
            return None;
        }
        let win = self.win;
        let source = HWND(src as _);
        unsafe {
            let plain = DwmRegisterThumbnail(win, source).ok()?;
            let size = DwmQueryThumbnailSourceSize(plain).unwrap_or_default();
            let Some((q, k)) = fit_rect((size.cx, size.cy), at) else {
                let _ = DwmUnregisterThumbnail(plain);
                return None;
            };
            let (w, h) = (size.cx as f32, size.cy as f32);
            let whole = RECT { left: 0, top: 0, right: size.cx, bottom: size.cy };
            if let (Some(f), Some(t)) = (shared(), self.tree()) {
                const ENABLE_3D: u32 = 0x400_0000;
                let p = DWM_THUMBNAIL_PROPERTIES {
                    dwFlags: DWM_TNP_VISIBLE | DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE | DWM_TNP_OPACITY | ENABLE_3D,
                    rcDestination: whole,
                    rcSource: whole,
                    opacity: 255,
                    fVisible: true.into(),
                    ..Default::default()
                };
                let (mut v, mut id) = (std::ptr::null_mut(), 0isize);
                if f(win, source, 2, &p, t.dev.as_raw(), &mut v, &mut id).is_ok() && !v.is_null() {
                    let v = IUnknown::from_raw(v);
                    if let Ok((page, clip)) = place(t, &v, q, k, (w, h), radius) {
                        let _ = DwmUnregisterThumbnail(plain);
                        return Some(Pic { source: src, src: (size.cx, size.cy), at, fills: q, k, radius, id, page: Some(page), clip: Some(clip) });
                    }
                    let _ = DwmUnregisterThumbnail(id);
                }
            }
            let p = Pic { source: src, src: (size.cx, size.cy), at, fills: q, k, radius, id: plain, page: None, clip: None };
            if p.put() {
                Some(p)
            } else {
                let _ = DwmUnregisterThumbnail(plain);
                None
            }
        }
    }
}

impl Pic {
    fn moved(&mut self, at: Rect) -> bool {
        self.fills = self.fills.offset(at.x - self.at.x, at.y - self.at.y);
        self.at = at;
        self.put()
    }
    fn update(&mut self, src: (i32, i32), at: Rect, radius: f32) -> bool {
        let Some((q, k)) = fit_rect(src, at) else {
            return false;
        };
        let (w, h) = (src.0 as f32, src.1 as f32);
        let whole = RECT { left: 0, top: 0, right: src.0, bottom: src.1 };
        if src != self.src && self.page.is_some() {
            let p = DWM_THUMBNAIL_PROPERTIES { dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE, rcDestination: whole, rcSource: whole, ..Default::default() };
            if unsafe { DwmUpdateThumbnailProperties(self.id, &p) }.is_err() {
                return false;
            }
        }
        let prev = (self.src, self.at, self.fills, self.k, self.radius);
        self.src = src;
        self.at = at;
        self.fills = q;
        self.k = k;
        self.radius = radius;
        if let (Some(page), Some(clip)) = (&self.page, &self.clip) {
            let ok = unsafe {
                (|| -> Result<()> {
                    clip.SetRight2(w)?;
                    clip.SetBottom2(h)?;
                    let r = if k > 0.0 { radius / k } else { 0.0 };
                    clip.SetTopLeftRadiusX2(r)?;
                    clip.SetTopLeftRadiusY2(r)?;
                    clip.SetTopRightRadiusX2(r)?;
                    clip.SetTopRightRadiusY2(r)?;
                    clip.SetBottomLeftRadiusX2(r)?;
                    clip.SetBottomLeftRadiusY2(r)?;
                    clip.SetBottomRightRadiusX2(r)?;
                    clip.SetBottomRightRadiusY2(r)?;
                    page.SetTransform2(&Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: q.x, M32: q.y })
                })()
                .is_ok()
            };
            if !ok {
                (self.src, self.at, self.fills, self.k, self.radius) = prev;
                return false;
            }
            true
        } else {
            let to = RECT { left: q.x.round() as i32, top: q.y.round() as i32, right: q.right().round() as i32, bottom: q.bottom().round() as i32 };
            let p =
                DWM_THUMBNAIL_PROPERTIES { dwFlags: DWM_TNP_VISIBLE | DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE, rcDestination: to, rcSource: whole, fVisible: true.into(), ..Default::default() };
            unsafe { DwmUpdateThumbnailProperties(self.id, &p).is_ok() }
        }
    }
    fn put(&self) -> bool {
        let q = self.fills;
        unsafe {
            match &self.page {
                Some(v) => v.SetTransform2(&Matrix3x2 { M11: self.k, M12: 0.0, M21: 0.0, M22: self.k, M31: q.x, M32: q.y }).is_ok(),
                None => {
                    let to = RECT { left: q.x.round() as i32, top: q.y.round() as i32, right: q.right().round() as i32, bottom: q.bottom().round() as i32 };
                    let p = DWM_THUMBNAIL_PROPERTIES { dwFlags: DWM_TNP_VISIBLE | DWM_TNP_RECTDESTINATION, rcDestination: to, fVisible: true.into(), ..Default::default() };
                    DwmUpdateThumbnailProperties(self.id, &p).is_ok()
                }
            }
        }
    }
}

fn place(t: &Tree, v: &IUnknown, at: Rect, k: f32, size: (f32, f32), radius: f32) -> Result<(IDCompositionVisual2, IDCompositionRectangleClip)> {
    unsafe {
        let v: IDCompositionVisual2 = v.cast()?;
        let clip = t.dev.CreateRectangleClip()?;
        clip.SetLeft2(0.0)?;
        clip.SetTop2(0.0)?;
        clip.SetRight2(size.0)?;
        clip.SetBottom2(size.1)?;
        let q = if k > 0.0 { radius / k } else { 0.0 };
        clip.SetTopLeftRadiusX2(q)?;
        clip.SetTopLeftRadiusY2(q)?;
        clip.SetTopRightRadiusX2(q)?;
        clip.SetTopRightRadiusY2(q)?;
        clip.SetBottomLeftRadiusX2(q)?;
        clip.SetBottomLeftRadiusY2(q)?;
        clip.SetBottomRightRadiusX2(q)?;
        clip.SetBottomRightRadiusY2(q)?;
        let page = t.dev.CreateVisual()?;
        page.SetTransform2(&Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: at.x, M32: at.y })?;
        page.SetClip(&clip)?;
        page.AddVisual(&v, false, None)?;
        t.host.AddVisual(&page, false, None)?;
        Ok((page, clip))
    }
}

impl Drop for Thumbs {
    fn drop(&mut self) {
        self.clear();
    }
}
