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

/// A thumbnail placement request, optionally cropped to a source sub-rectangle for Live Glass PiP.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThumbRequest {
    pub source: isize,
    pub dest: Rect,
    /// Optional source crop `(left, top, right, bottom)` in source window pixels for Live Glass PiP.
    pub src_crop: Option<(i32, i32, i32, i32)>,
}

pub struct Thumbs {
    win: HWND,
    tree: Option<Tree>,
    shown: Vec<Pic>,
}

struct Pic {
    source: isize,
    src: (i32, i32),
    src_crop: Option<(i32, i32, i32, i32)>,
    resolved_crop: (i32, i32, i32, i32),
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

/// Source crop rectangle `(left, top, right, bottom)` in source window pixels.
pub type SrcCrop = (i32, i32, i32, i32);

/// Compute the clamped source crop `(left, top, right, bottom)`, fitted destination rectangle,
/// and scale factor for a live window thumbnail or cropped PiP region.
pub fn fit_rect_cropped(src: (i32, i32), crop: Option<SrcCrop>, at: Rect) -> Option<(SrcCrop, Rect, f32)> {
    if src.0 <= 0 || src.1 <= 0 || !valid_rect(at) {
        return None;
    }
    let rc = match crop {
        None => (0, 0, src.0, src.1),
        Some((l, t, r, b)) => {
            let cl = l.clamp(0, src.0);
            let ct = t.clamp(0, src.1);
            let cr = r.clamp(0, src.0);
            let cb = b.clamp(0, src.1);
            if cr <= cl || cb <= ct {
                return None;
            }
            (cl, ct, cr, cb)
        }
    };
    let (q, k) = fit_rect((rc.2 - rc.0, rc.3 - rc.1), at)?;
    Some((rc, q, k))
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
        if self.shown.len() == list.len()
            && self.shown.iter().zip(list).all(|(a, b)| a.source == b.0 && a.src_crop.is_none() && a.at == b.1 && (a.radius - radius).abs() < 0.01 && src_size(a.id) == Some(a.src))
        {
            return;
        }
        let reqs: Vec<ThumbRequest> = list.iter().map(|&(source, dest)| ThumbRequest { source, dest, src_crop: None }).collect();
        self.show_cropped(&reqs, radius);
    }
    /// Show live window thumbnails with optional source-pixel crops (`DWM_TNP_RECTSOURCE`) while
    /// preserving DirectComposition rounded-rectangle clipping.
    pub fn show_cropped(&mut self, list: &[ThumbRequest], radius: f32) {
        if self.shown.is_empty() && list.iter().all(|r| !valid_rect(r.dest)) {
            return;
        }
        if self.shown.len() == list.len()
            && self.shown.iter().zip(list).all(|(a, b)| a.source == b.source && a.src_crop == b.src_crop && a.at == b.dest && (a.radius - radius).abs() < 0.01 && src_size(a.id) == Some(a.src))
        {
            return;
        }
        let mut old = std::mem::take(&mut self.shown);
        for req in list {
            if !valid_rect(req.dest) {
                continue;
            }
            // Reuse existing thumbnail handles whenever possible, dynamically adapting to
            // destination moves, resizes, crop changes, radius changes, and source-size deltas.
            let existing = old.iter().position(|p| p.source == req.source && p.src_crop == req.src_crop).or_else(|| old.iter().position(|p| p.source == req.source));
            let pic = match existing {
                Some(i) => {
                    let mut p = old.remove(i);
                    match src_size(p.id) {
                        Some(cur_src)
                            if cur_src == p.src && req.src_crop == p.src_crop && (p.at.w - req.dest.w).abs() < 1.5 && (p.at.h - req.dest.h).abs() < 1.5 && (p.radius - radius).abs() < 0.01 =>
                        {
                            if p.moved(req.dest) {
                                Some(p)
                            } else {
                                self.drop_pic(p);
                                self.add(req.source, req.dest, req.src_crop, radius)
                            }
                        }
                        Some(cur_src) => {
                            if p.update(cur_src, req.src_crop, req.dest, radius) {
                                Some(p)
                            } else {
                                self.drop_pic(p);
                                self.add(req.source, req.dest, req.src_crop, radius)
                            }
                        }
                        None => {
                            self.drop_pic(p);
                            self.add(req.source, req.dest, req.src_crop, radius)
                        }
                    }
                }
                None => self.add(req.source, req.dest, req.src_crop, radius),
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
                    for req in list {
                        if let Some(pic) = self.add(req.source, req.dest, req.src_crop, radius) {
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
    fn add(&mut self, src: isize, at: Rect, src_crop: Option<(i32, i32, i32, i32)>, radius: f32) -> Option<Pic> {
        if !valid_rect(at) {
            return None;
        }
        let win = self.win;
        let source = HWND(src as _);
        unsafe {
            let plain = DwmRegisterThumbnail(win, source).ok()?;
            let size = DwmQueryThumbnailSourceSize(plain).unwrap_or_default();
            let Some((resolved_crop, q, k)) = fit_rect_cropped((size.cx, size.cy), src_crop, at) else {
                let _ = DwmUnregisterThumbnail(plain);
                return None;
            };
            let (cw, ch) = (resolved_crop.2 - resolved_crop.0, resolved_crop.3 - resolved_crop.1);
            let (w, h) = (cw as f32, ch as f32);
            let rc_dest = RECT { left: 0, top: 0, right: cw, bottom: ch };
            let rc_src = RECT { left: resolved_crop.0, top: resolved_crop.1, right: resolved_crop.2, bottom: resolved_crop.3 };
            if let (Some(f), Some(t)) = (shared(), self.tree()) {
                const ENABLE_3D: u32 = 0x400_0000;
                let p = DWM_THUMBNAIL_PROPERTIES {
                    dwFlags: DWM_TNP_VISIBLE | DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE | DWM_TNP_OPACITY | ENABLE_3D,
                    rcDestination: rc_dest,
                    rcSource: rc_src,
                    opacity: 255,
                    fVisible: true.into(),
                    ..Default::default()
                };
                let (mut v, mut id) = (std::ptr::null_mut(), 0isize);
                if f(win, source, 2, &p, t.dev.as_raw(), &mut v, &mut id).is_ok() && !v.is_null() {
                    let v = IUnknown::from_raw(v);
                    if let Ok((page, clip)) = place(t, &v, q, k, (w, h), radius) {
                        let _ = DwmUnregisterThumbnail(plain);
                        return Some(Pic { source: src, src: (size.cx, size.cy), src_crop, resolved_crop, at, fills: q, k, radius, id, page: Some(page), clip: Some(clip) });
                    }
                    let _ = DwmUnregisterThumbnail(id);
                }
            }
            let p = Pic { source: src, src: (size.cx, size.cy), src_crop, resolved_crop, at, fills: q, k, radius, id: plain, page: None, clip: None };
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
    fn update(&mut self, src: (i32, i32), src_crop: Option<(i32, i32, i32, i32)>, at: Rect, radius: f32) -> bool {
        let Some((resolved_crop, q, k)) = fit_rect_cropped(src, src_crop, at) else {
            return false;
        };
        let (cw, ch) = (resolved_crop.2 - resolved_crop.0, resolved_crop.3 - resolved_crop.1);
        let (w, h) = (cw as f32, ch as f32);
        let rc_dest = RECT { left: 0, top: 0, right: cw, bottom: ch };
        let rc_src = RECT { left: resolved_crop.0, top: resolved_crop.1, right: resolved_crop.2, bottom: resolved_crop.3 };
        if (src != self.src || resolved_crop != self.resolved_crop) && self.page.is_some() {
            let p = DWM_THUMBNAIL_PROPERTIES { dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE, rcDestination: rc_dest, rcSource: rc_src, ..Default::default() };
            if unsafe { DwmUpdateThumbnailProperties(self.id, &p) }.is_err() {
                return false;
            }
        }
        let prev = (self.src, self.src_crop, self.resolved_crop, self.at, self.fills, self.k, self.radius);
        self.src = src;
        self.src_crop = src_crop;
        self.resolved_crop = resolved_crop;
        self.at = at;
        self.fills = q;
        self.k = k;
        self.radius = radius;
        if let (Some(page), Some(clip)) = (&self.page, &self.clip) {
            let ok = unsafe {
                (|| -> Result<()> {
                    clip.SetRight2(w)?;
                    clip.SetBottom2(h)?;
                    let r = if k > 0.0 && radius.is_finite() { (radius / k).max(0.0) } else { 0.0 };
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
                (self.src, self.src_crop, self.resolved_crop, self.at, self.fills, self.k, self.radius) = prev;
                return false;
            }
            true
        } else {
            let to = RECT { left: q.x.round() as i32, top: q.y.round() as i32, right: q.right().round() as i32, bottom: q.bottom().round() as i32 };
            let p =
                DWM_THUMBNAIL_PROPERTIES { dwFlags: DWM_TNP_VISIBLE | DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE, rcDestination: to, rcSource: rc_src, fVisible: true.into(), ..Default::default() };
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
                    let mut flags = DWM_TNP_VISIBLE | DWM_TNP_RECTDESTINATION;
                    let mut rc_source = RECT::default();
                    if self.src_crop.is_some() {
                        flags |= DWM_TNP_RECTSOURCE;
                        rc_source = RECT { left: self.resolved_crop.0, top: self.resolved_crop.1, right: self.resolved_crop.2, bottom: self.resolved_crop.3 };
                    }
                    let p = DWM_THUMBNAIL_PROPERTIES { dwFlags: flags, rcDestination: to, rcSource: rc_source, fVisible: true.into(), ..Default::default() };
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
        let q = if k > 0.0 && radius.is_finite() { (radius / k).max(0.0) } else { 0.0 };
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_rect_cropped_valid_crop_preserves_aspect_and_scale() {
        let dest = rect(20.0, 40.0, 320.0, 200.0);
        // Uncropped matches fit_rect identically.
        let (rc_full, q_full, k_full) = fit_rect_cropped((1920, 1080), None, dest).expect("full");
        assert_eq!(rc_full, (0, 0, 1920, 1080));
        assert_eq!((q_full, k_full), fit_rect((1920, 1080), dest).expect("fit_rect"));

        // 800x400 crop inside 1920x1080 fitted into 320x200 -> scale 0.4, 320x160 centered vertically.
        let (rc, q, k) = fit_rect_cropped((1920, 1080), Some((100, 200, 900, 600)), dest).expect("valid crop");
        assert_eq!(rc, (100, 200, 900, 600));
        assert!((k - 0.4).abs() < 1e-5);
        assert_eq!(q, rect(20.0, 60.0, 320.0, 160.0));
    }

    #[test]
    fn fit_rect_cropped_clamps_out_of_bounds_crop() {
        let dest = rect(0.0, 0.0, 400.0, 400.0);
        let (rc, q, k) = fit_rect_cropped((1000, 600), Some((-50, -20, 1500, 800)), dest).expect("clamped");
        assert_eq!(rc, (0, 0, 1000, 600));
        assert!((k - 0.4).abs() < 1e-5);
        assert_eq!(q, rect(0.0, 80.0, 400.0, 240.0));

        // Partial overhang on one side clamps cleanly to the valid overlap.
        let (rc2, q2, k2) = fit_rect_cropped((1000, 600), Some((800, 400, 1200, 900)), dest).expect("partial clamp");
        assert_eq!(rc2, (800, 400, 1000, 600));
        assert_eq!(k2, 1.0);
        assert_eq!(q2, rect(100.0, 100.0, 200.0, 200.0));
    }

    #[test]
    fn fit_rect_cropped_rejects_zero_inverted_and_disjoint_crops() {
        let dest = rect(0.0, 0.0, 320.0, 240.0);
        assert!(fit_rect_cropped((1000, 600), Some((100, 100, 100, 300)), dest).is_none());
        assert!(fit_rect_cropped((1000, 600), Some((100, 200, 300, 200)), dest).is_none());
        assert!(fit_rect_cropped((1000, 600), Some((400, 100, 200, 300)), dest).is_none());
        assert!(fit_rect_cropped((1000, 600), Some((1200, 100, 1400, 300)), dest).is_none());
        assert!(fit_rect_cropped((1000, 600), Some((-300, -200, -10, -5)), dest).is_none());
        assert!(fit_rect_cropped((0, 600), Some((0, 0, 100, 100)), dest).is_none());
        assert!(fit_rect_cropped((1000, 600), Some((0, 0, 100, 100)), rect(0.0, 0.0, 0.0, 100.0)).is_none());
    }

    #[test]
    fn show_cropped_ignores_zero_size_dest_rects() {
        let mut t = Thumbs::new(0);
        t.show_cropped(
            &[ThumbRequest { source: 1, dest: rect(0.0, 0.0, 0.0, 100.0), src_crop: Some((0, 0, 100, 100)) }, ThumbRequest { source: 2, dest: rect(0.0, 0.0, 100.0, 0.0), src_crop: None }],
            8.0,
        );
        assert!(t.is_empty());
    }
}
