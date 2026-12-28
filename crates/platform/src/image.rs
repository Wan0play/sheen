//! Pictures in and out of memory: icons, files, bitmaps.
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Premultiplied BGRA.
#[derive(Clone, PartialEq)]
pub struct Pixels {
    pub w: u32,
    pub h: u32,
    pub bgra: Vec<u8>,
}
impl std::fmt::Debug for Pixels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}x{}", self.w, self.h)
    }
}

impl Pixels {
    pub fn rgba(&self) -> Vec<u8> {
        self.bgra.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0], p[3]]).collect()
    }
    /// Shrink by averaging; used for colour extraction and blurring.
    pub fn shrink(&self, w: u32, h: u32) -> Pixels {
        let expected = (self.w as usize).saturating_mul(self.h as usize).saturating_mul(4);
        if self.w == 0 || self.h == 0 || w == 0 || h == 0 || self.bgra.len() < expected {
            return Pixels { w: 0, h: 0, bgra: vec![] };
        }
        let (w, h) = (w.clamp(1, self.w), h.clamp(1, self.h));
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            let (y0, y1) = (y * self.h / h, ((y + 1) * self.h / h).max(y * self.h / h + 1));
            for x in 0..w {
                let (x0, x1) = (x * self.w / w, ((x + 1) * self.w / w).max(x * self.w / w + 1));
                let mut s = [0u32; 4];
                for yy in y0..y1 {
                    for p in self.bgra[((yy * self.w + x0) * 4) as usize..((yy * self.w + x1) * 4) as usize].as_chunks::<4>().0 {
                        for i in 0..4 {
                            s[i] += p[i] as u32;
                        }
                    }
                }
                let n = (y1 - y0) * (x1 - x0);
                out.extend(s.map(|v| (v / n) as u8));
            }
        }
        Pixels { w, h, bgra: out }
    }
    /// Three box passes: close to a Gaussian and fast.
    pub fn blur(&mut self, radius: usize) {
        let (w, h) = (self.w as usize, self.h as usize);
        let expected = w.saturating_mul(h).saturating_mul(4);
        if w == 0 || h == 0 || radius == 0 || self.bgra.len() < expected {
            return;
        }
        let mut tmp = vec![0u8; self.bgra.len()];
        let pass = |src: &[u8], dst: &mut [u8], n: usize, lines: usize, step: usize, line: usize| {
            for l in 0..lines {
                let at = |i: isize| l * line + (i.clamp(0, n as isize - 1) as usize) * step;
                for c in 0..4 {
                    let r = radius as isize;
                    let mut sum: u32 = (-r..=r).map(|i| src[at(i) + c] as u32).sum();
                    for i in 0..n as isize {
                        dst[at(i) + c] = (sum / (2 * r as u32 + 1)) as u8;
                        sum = sum + src[at(i + r + 1) + c] as u32 - src[at(i - r) + c] as u32;
                    }
                }
            }
        };
        for _ in 0..3 {
            pass(&self.bgra, &mut tmp, w, h, 4, w * 4);
            pass(&tmp, &mut self.bgra, h, w, w * 4, 4);
        }
    }
}

pub(crate) fn wic() -> Result<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}
fn copy_out(f: &IWICImagingFactory, src: &IWICBitmapSource, max: u32) -> Result<Pixels> {
    unsafe {
        let (mut w, mut h) = (0, 0);
        src.GetSize(&mut w, &mut h)?;
        if w == 0 || h == 0 {
            return Err(E_FAIL.into());
        }
        let mut src = src.clone();
        if max > 0 && w.max(h) > max {
            let k = max as f64 / w.max(h) as f64;
            (w, h) = (((w as f64 * k) as u32).max(1), ((h as f64 * k) as u32).max(1));
            let s = f.CreateBitmapScaler()?;
            s.Initialize(&src, w, h, WICBitmapInterpolationModeFant)?;
            src = s.cast()?;
        }
        let c = f.CreateFormatConverter()?;
        c.Initialize(&src, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let mut bgra = vec![0u8; w as usize * h as usize * 4];
        c.CopyPixels(std::ptr::null(), w * 4, &mut bgra)?;
        Ok(Pixels { w, h, bgra })
    }
}
/// Decode a picture file, scaled down so that its longer side is at most `max` (0: as it is).
pub fn load(path: &str, max: u32) -> Result<Pixels> {
    unsafe {
        let f = wic()?;
        let d = f.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
        // Icon files hold several sizes; take the biggest.
        let mut best: Option<(u32, IWICBitmapFrameDecode)> = None;
        for i in 0..d.GetFrameCount()?.min(16) {
            let fr = d.GetFrame(i)?;
            let (mut w, mut h) = (0, 0);
            fr.GetSize(&mut w, &mut h)?;
            if best.as_ref().is_none_or(|b| w > b.0) {
                best = Some((w, fr));
            }
        }
        let (_, fr) = best.ok_or(Error::from(E_FAIL))?;
        copy_out(&f, &fr.cast()?, max)
    }
}
pub fn decode(bytes: &[u8], max: u32) -> Result<Pixels> {
    unsafe {
        let f = wic()?;
        let s = f.CreateStream()?;
        s.InitializeFromMemory(bytes)?;
        let d = f.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        copy_out(&f, &d.GetFrame(0)?.cast()?, max)
    }
}
pub fn save_png(path: &std::path::Path, p: &Pixels) -> Result<()> {
    unsafe {
        let f = wic()?;
        let bmp = f.CreateBitmapFromMemory(p.w, p.h, &GUID_WICPixelFormat32bppPBGRA, p.w * 4, &p.bgra)?;
        let c = f.CreateFormatConverter()?;
        c.Initialize(&bmp, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let s = f.CreateStream()?;
        s.InitializeFromFilename(&HSTRING::from(path.as_os_str()), GENERIC_WRITE.0)?;
        let e = f.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        e.Initialize(&s, WICBitmapEncoderNoCache)?;
        let mut fr = None;
        e.CreateNewFrame(&mut fr, std::ptr::null_mut())?;
        let fr = fr.ok_or(Error::from(E_FAIL))?;
        fr.Initialize(None)?;
        fr.SetSize(p.w, p.h)?;
        let mut fmt = GUID_WICPixelFormat32bppBGRA;
        fr.SetPixelFormat(&mut fmt)?;
        fr.WriteSource(&c, std::ptr::null())?;
        fr.Commit()?;
        e.Commit()
    }
}

/// Pixels of a GDI bitmap. Frees nothing.
pub fn from_hbitmap(b: HBITMAP) -> Option<Pixels> {
    unsafe {
        let mut m = BITMAP::default();
        if GetObjectW(b.into(), size_of::<BITMAP>() as i32, Some(&mut m as *mut _ as _)) == 0 || m.bmWidth <= 0 || m.bmHeight == 0 {
            return None;
        }
        let (w, h) = (m.bmWidth, m.bmHeight.abs());
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() },
            ..Default::default()
        };
        let mut bgra = vec![0u8; w as usize * h as usize * 4];
        let dc = GetDC(None);
        let n = GetDIBits(dc, b, 0, h as u32, Some(bgra.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS);
        if !dc.is_invalid() {
            ReleaseDC(None, dc);
        }
        (n != 0).then_some(Pixels { w: w as u32, h: h as u32, bgra })
    }
}
fn premultiply(p: &mut Pixels) {
    for q in p.bgra.as_chunks_mut::<4>().0 {
        let a = q[3] as u32;
        for c in &mut q[..3] {
            *c = (*c as u32 * a / 255) as u8;
        }
    }
}
fn from_mono_mask(m: &Pixels) -> Option<Pixels> {
    if m.w == 0 || m.h < 2 || m.h % 2 != 0 {
        return None;
    }
    let h = m.h / 2;
    let half = (m.w as usize).checked_mul(h as usize)?.checked_mul(4)?;
    if m.bgra.len() < half.checked_mul(2)? {
        return None;
    }
    let (and_plane, xor_plane) = (&m.bgra[..half], &m.bgra[half..half * 2]);
    let mut bgra = Vec::with_capacity(half);
    for (and_px, xor_px) in and_plane.as_chunks::<4>().0.iter().zip(xor_plane.as_chunks::<4>().0) {
        if and_px[0] == 0 {
            bgra.extend_from_slice(&[xor_px[0], xor_px[1], xor_px[2], 255]);
        } else if xor_px[0] != 0 {
            bgra.extend_from_slice(&[255, 255, 255, 255]);
        } else {
            bgra.extend_from_slice(&[0, 0, 0, 0]);
        }
    }
    Some(Pixels { w: m.w, h, bgra })
}
pub fn from_hicon(icon: HICON) -> Option<Pixels> {
    unsafe {
        let mut i = ICONINFO::default();
        GetIconInfo(icon, &mut i).ok()?;
        let color = (!i.hbmColor.is_invalid()).then(|| from_hbitmap(i.hbmColor)).flatten();
        let mask = (!i.hbmMask.is_invalid()).then(|| from_hbitmap(i.hbmMask)).flatten();
        let _ = DeleteObject(i.hbmColor.into());
        let _ = DeleteObject(i.hbmMask.into());
        if i.hbmColor.is_invalid() {
            return from_mono_mask(&mask?);
        }
        let mut p = color?;
        if p.bgra.as_chunks::<4>().0.iter().all(|q| q[3] == 0) {
            // An old icon without alpha: the mask says what is transparent.
            let m = mask?;
            for (q, m) in p.bgra.as_chunks_mut::<4>().0.iter_mut().zip(m.bgra.as_chunks::<4>().0) {
                q[3] = if m[0] == 0 { 255 } else { 0 };
            }
        }
        premultiply(&mut p);
        Some(p)
    }
}
/// One of the icons in this program itself, by its number.
pub fn resource(n: u16, px: i32) -> Option<Pixels> {
    unsafe {
        let me = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).ok()?;
        let i = HICON(LoadImageW(Some(me.into()), PCWSTR(n as usize as *const u16), IMAGE_ICON, px, px, LR_DEFAULTCOLOR).ok()?.0);
        let p = from_hicon(i);
        let _ = DestroyIcon(i);
        p
    }
}
/// Trim transparent margins to a centred square and normalize full-bleed square icons optically.
pub fn trim(p: Pixels) -> Pixels {
    normalize_icon(trim_bounds(p))
}

fn trim_bounds(p: Pixels) -> Pixels {
    let (w, h) = (p.w as usize, p.h as usize);
    if w == 0 || h == 0 || p.bgra.len() < w.saturating_mul(h).saturating_mul(4) {
        return p;
    }
    let on = |x: usize, y: usize| p.bgra[(y * w + x) * 4 + 3] > 12;
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for y in 0..h {
        for x in 0..w {
            if on(x, y) {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
            }
        }
    }
    if x1 <= x0 {
        return p;
    }
    // Keep it square and centred.
    let s = (x1 - x0).max(y1 - y0);
    if s * 100 >= w.max(h) * 92 {
        return p;
    }
    let (cx, cy) = (x0 + x1, y0 + y1);
    let mut out = vec![0u8; s * s * 4];
    for y in 0..s {
        for x in 0..s {
            let (sx, sy) = ((cx + 2 * x) as isize - s as isize, (cy + 2 * y) as isize - s as isize);
            let (sx, sy) = (sx.div_euclid(2), sy.div_euclid(2));
            if sx >= 0 && sy >= 0 && (sx as usize) < w && (sy as usize) < h {
                let i = (sy as usize * w + sx as usize) * 4;
                out[(y * s + x) * 4..][..4].copy_from_slice(&p.bgra[i..i + 4]);
            }
        }
    }
    Pixels { w: s as u32, h: s as u32, bgra: out }
}

/// Compute opaque fill ratio (`0.0..=1.0`) inside the trimmed square bounding box of `p`.
pub fn icon_fill_ratio(p: &Pixels) -> f32 {
    icon_metrics(p).0
}

fn icon_metrics(p: &Pixels) -> (f32, usize, bool) {
    let (w, h) = (p.w as usize, p.h as usize);
    if w == 0 || h == 0 || p.bgra.len() < w.saturating_mul(h).saturating_mul(4) {
        return (0.0, 0, false);
    }
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for y in 0..h {
        for x in 0..w {
            if p.bgra[(y * w + x) * 4 + 3] > 12 {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
            }
        }
    }
    if x1 <= x0 || y1 <= y0 {
        return (0.0, 0, false);
    }
    let s = (x1 - x0).max(y1 - y0);
    let mut alpha_sum = 0.0f64;
    for y in y0..y1 {
        for x in x0..x1 {
            alpha_sum += p.bgra[(y * w + x) * 4 + 3] as f64 / 255.0;
        }
    }
    let ratio = (alpha_sum / (s * s) as f64).clamp(0.0, 1.0) as f32;
    let empty_corners = (x1 - x0) >= 6 && (y1 - y0) >= 6 && [(x0, y0), (x1 - 1, y0), (x0, y1 - 1), (x1 - 1, y1 - 1)].iter().all(|&(x, y)| p.bgra[(y * w + x) * 4 + 3] <= 12);
    (ratio, s, empty_corners)
}

/// Optically normalize app icons once at load time: full-bleed high-fill square icons
/// (`fill_ratio >= 0.78`, excluding circular silhouettes) are scaled gently down to ~86%
/// inside their square canvas while circular/irregular silhouettes remain at full size.
pub fn normalize_icon(p: Pixels) -> Pixels {
    const HIGH_FILL: f32 = 0.78;
    const OPTICAL_SCALE: f32 = 0.86;
    let (w, h) = (p.w as usize, p.h as usize);
    if w < 4 || h < 4 || p.bgra.len() < w.saturating_mul(h).saturating_mul(4) {
        return p;
    }
    let (ratio, s, empty_corners) = icon_metrics(&p);
    if (s as f32) <= (w.max(h) as f32 * 0.90) || ratio < HIGH_FILL || (ratio < 0.84 && empty_corners) {
        return p;
    }
    let (wf, hf) = (w as f32, h as f32);
    let cx = (wf - 1.0) * 0.5;
    let cy = (hf - 1.0) * 0.5;
    let inv = 1.0 / OPTICAL_SCALE;
    let mut out = vec![0u8; w * h * 4];
    let sample = |ix: isize, iy: isize| -> [f32; 4] {
        if ix < 0 || iy < 0 || ix >= w as isize || iy >= h as isize {
            [0.0; 4]
        } else {
            let at = (iy as usize * w + ix as usize) * 4;
            [p.bgra[at] as f32, p.bgra[at + 1] as f32, p.bgra[at + 2] as f32, p.bgra[at + 3] as f32]
        }
    };
    for y in 0..h {
        let sy = (y as f32 - cy) * inv + cy;
        let y0 = sy.floor() as isize;
        let fy = sy - y0 as f32;
        for x in 0..w {
            let sx = (x as f32 - cx) * inv + cx;
            let x0 = sx.floor() as isize;
            let fx = sx - x0 as f32;
            let p00 = sample(x0, y0);
            let p10 = sample(x0 + 1, y0);
            let p01 = sample(x0, y0 + 1);
            let p11 = sample(x0 + 1, y0 + 1);
            let at = (y * w + x) * 4;
            for c in 0..4 {
                let top = p00[c] * (1.0 - fx) + p10[c] * fx;
                let bot = p01[c] * (1.0 - fx) + p11[c] * fx;
                out[at + c] = (top * (1.0 - fy) + bot * fy).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    Pixels { w: p.w, h: p.h, bgra: out }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trimming_keeps_the_drawing() {
        let mut p = Pixels { w: 32, h: 32, bgra: vec![0; 32 * 32 * 4] };
        for y in 12..20 {
            for x in 8..24 {
                p.bgra[(y * 32 + x) * 4 + 3] = 255;
            }
        }
        let t = trim(p);
        assert_eq!((t.w, t.h), (16, 16));
        assert_eq!(t.bgra.as_chunks::<4>().0.iter().filter(|q| q[3] == 255).count(), 8 * 16);
    }
    #[test]
    fn blur_keeps_brightness() {
        let mut p = Pixels { w: 40, h: 20, bgra: vec![100; 40 * 20 * 4] };
        p.blur(6);
        assert!(p.bgra.iter().all(|v| *v == 100));
        assert_eq!(p.shrink(4, 4).bgra, vec![100; 64]);

        let mut truncated = Pixels { w: 10, h: 10, bgra: vec![0; 4] };
        truncated.blur(2);
    }

    #[test]
    fn zero_dim_shrink_mono_mask_and_trim_edge() {
        let empty = Pixels { w: 0, h: 0, bgra: vec![] };
        assert_eq!(empty.shrink(4, 4), empty);
        let one = Pixels { w: 2, h: 2, bgra: vec![255; 16] };
        assert_eq!(one.shrink(0, 2), empty);
        assert_eq!(one.shrink(2, 0), empty);

        // 2x1 monochrome icon mask (height = 2 rows: top AND, bottom XOR).
        let mask = Pixels {
            w: 2,
            h: 2,
            bgra: vec![
                0, 0, 0, 0, 255, 255, 255, 0, // AND: (0=opaque, 255=transparent)
                255, 255, 255, 0, 0, 0, 0, 0, // XOR: (255=white, 0=transparent)
            ],
        };
        let mono = from_mono_mask(&mask).unwrap();
        assert_eq!((mono.w, mono.h), (2, 1));
        assert_eq!(mono.bgra, [255, 255, 255, 255, 0, 0, 0, 0]);

        // Odd-width content (1x3) at x=0..1 inside 8x8 -> s=3, sx=-1 on x=0 must stay transparent (not duplicate col 0).
        let mut p = Pixels { w: 8, h: 8, bgra: vec![0; 8 * 8 * 4] };
        for y in 2..5 {
            p.bgra[(y * 8) * 4..][..4].copy_from_slice(&[10, 20, 30, 255]);
        }
        let t = trim(p);
        assert_eq!((t.w, t.h), (3, 3));
        assert_eq!(t.bgra[3], 0, "left padding outside source must remain transparent");
        assert_eq!(&t.bgra[4..8], &[10, 20, 30, 255]);
    }

    #[test]
    fn optical_normalization_scales_high_fill_square_but_keeps_circle_full_size() {
        // Full-bleed 64x64 solid square: fill_ratio = 1.0 >= 0.78 -> scaled down to ~86% (~0.74 area).
        let square = Pixels { w: 64, h: 64, bgra: [200, 120, 40, 255].repeat(64 * 64) };
        assert!((icon_fill_ratio(&square) - 1.0).abs() < 1e-3);
        let norm_sq = trim(square.clone());
        assert_eq!((norm_sq.w, norm_sq.h), (64, 64));
        assert_eq!(norm_sq.bgra[3], 0, "outer margin of scaled square must be transparent");
        let after_ratio = icon_fill_ratio(&Pixels { w: norm_sq.w, h: norm_sq.h, bgra: norm_sq.bgra.clone() });
        // Scaled content occupies ~0.86 of width/height -> ~0.74 of full canvas (and idempotent on second call).
        let opaque_frac = norm_sq.bgra.as_chunks::<4>().0.iter().filter(|q| q[3] > 128).count() as f32 / (64.0 * 64.0);
        assert!((0.68..=0.79).contains(&opaque_frac), "expected ~0.74 area, got {opaque_frac}");
        assert_eq!(normalize_icon(norm_sq.clone()), norm_sq, "normalization must be idempotent");
        let _ = after_ratio;

        // Circular silhouette in 64x64: stays at full size (not scaled down).
        let mut circle = Pixels { w: 64, h: 64, bgra: vec![0; 64 * 64 * 4] };
        let (cx, cy, r) = (31.5f32, 31.5f32, 30.0f32);
        for y in 0..64 {
            for x in 0..64 {
                let d = (x as f32 - cx).hypot(y as f32 - cy);
                let a = ((r + 0.5 - d).clamp(0.0, 1.0) * 255.0).round() as u8;
                let at = (y * 64 + x) * 4;
                circle.bgra[at..at + 4].copy_from_slice(&[a, a, a, a]);
            }
        }
        assert!(icon_fill_ratio(&circle) < 0.80, "circle fill ratio was {}", icon_fill_ratio(&circle));
        let norm_circle = trim(circle.clone());
        assert_eq!(norm_circle, circle, "circular silhouette must remain at full size");
    }
}
