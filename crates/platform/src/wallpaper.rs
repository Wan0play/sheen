//! The desktop picture: which it is, what it looks like, and changing it.
use crate::image::{self, Pixels};
use crate::util::take;
use windows::core::*;
use windows::Win32::Foundation::RECT;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;

fn desktop() -> Result<IDesktopWallpaper> {
    unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL) }
}

/// The picture shown at a point of the desktop, or a plain colour if there is none.
pub enum Picture {
    File(String),
    Colour(u8, u8, u8),
}
pub fn current(x: i32, y: i32) -> Picture {
    let read = || -> Result<Picture> {
        unsafe {
            let d = desktop()?;
            let mut path = String::new();
            for i in 0..d.GetMonitorDevicePathCount()? {
                let m = d.GetMonitorDevicePathAt(i)?;
                let r: RECT = d.GetMonitorRECT(PCWSTR(m.0)).unwrap_or_default();
                let here = x >= r.left && x < r.right && y >= r.top && y < r.bottom;
                let p = if here { d.GetWallpaper(PCWSTR(m.0)).map(take).unwrap_or_default() } else { String::new() };
                CoTaskMemFree(Some(m.0 as _));
                if here {
                    path = p;
                    break;
                }
            }
            if path.is_empty() {
                path = d.GetWallpaper(PCWSTR::null()).map(take).unwrap_or_default();
            }
            if !path.is_empty() && std::path::Path::new(&path).is_file() {
                return Ok(Picture::File(path));
            }
            // Live wallpapers leave a copy of a frame here, and so does Windows itself.
            if let Some(a) = std::env::var_os("APPDATA") {
                let p = std::path::Path::new(&a).join(r"Microsoft\Windows\Themes\TranscodedWallpaper");
                if !path.is_empty() && p.is_file() {
                    return Ok(Picture::File(p.to_string_lossy().into_owned()));
                }
            }
            let c = d.GetBackgroundColor()?.0;
            Ok(Picture::Colour(c as u8, (c >> 8) as u8, (c >> 16) as u8))
        }
    };
    read().unwrap_or(Picture::Colour(20, 22, 30))
}

/// Does Windows show it the way `pixels` crops it?
fn fills() -> bool {
    unsafe { desktop().and_then(|d| d.GetPosition()).is_ok_and(|p| p == DWPOS_FILL) }
}

/// The desktop at `w`×`h`, cropped the way Windows fills the screen.
pub fn pixels(p: &Picture, w: u32, h: u32) -> Pixels {
    read(p, w, h).unwrap_or_else(|| plain((20, 22, 30), w, h))
}
/// The same, but none if it would differ from what is on screen.
pub fn exact(p: &Picture, w: u32, h: u32) -> Option<Pixels> {
    (matches!(p, Picture::Colour(..)) || fills()).then(|| read(p, w, h)).flatten()
}

/// Interleaved gradient noise in `[0, 1)` for deterministic spatial blue-noise dithering.
#[inline]
fn ign(x: u32, y: u32) -> f32 {
    (52.982_918_f32 * (0.067_110_56_f32 * x as f32 + 0.005_837_15_f32 * y as f32).fract()).fract()
}

/// Bake deterministic ±1-LSB interleaved-gradient dithering directly into a premultiplied BGRA
/// bitmap once at generation time so 8-bit gradient banding vanishes with zero per-frame cost.
pub fn dither(p: &mut Pixels) {
    let expected = (p.w as usize).saturating_mul(p.h as usize).saturating_mul(4);
    if p.w == 0 || p.h == 0 || p.bgra.len() < expected {
        return;
    }
    let w = p.w as usize;
    for y in 0..p.h {
        let row = (y as usize) * w * 4;
        for x in 0..p.w {
            let n = ign(x, y);
            let delta = if n < 0.25 {
                -1i16
            } else if n >= 0.75 {
                1i16
            } else {
                0i16
            };
            if delta == 0 {
                continue;
            }
            let at = row + (x as usize) * 4;
            let max_c = p.bgra[at + 3] as i16;
            for c in 0..3 {
                p.bgra[at + c] = (p.bgra[at + c] as i16 + delta).clamp(0, max_c) as u8;
            }
        }
    }
}

/// Generate a blurred and dithered static wallpaper bitmap once at generation time.
pub fn blurred(p: &Picture, w: u32, h: u32, radius: usize, exact_only: bool) -> Option<Pixels> {
    let mut pix = if exact_only { exact(p, w, h)? } else { pixels(p, w, h) };
    pix.blur(radius);
    dither(&mut pix);
    Some(pix)
}
fn read(p: &Picture, w: u32, h: u32) -> Option<Pixels> {
    match p {
        Picture::Colour(r, g, b) => Some(plain((*r, *g, *b), w, h)),
        Picture::File(f) => image::load(f, w.max(h) * 2).ok().and_then(|i| crop(&i, w, h)),
    }
}
fn plain((r, g, b): (u8, u8, u8), w: u32, h: u32) -> Pixels {
    Pixels { w, h, bgra: [b, g, r, 255].repeat((w * h) as usize) }
}
fn crop(i: &Pixels, w: u32, h: u32) -> Option<Pixels> {
    let expected = (i.w as usize).saturating_mul(i.h as usize).saturating_mul(4);
    if i.w == 0 || i.h == 0 || w == 0 || h == 0 || i.bgra.len() < expected {
        return None;
    }
    let k = (w as f32 / i.w as f32).max(h as f32 / i.h as f32);
    let (sw, sh) = ((w as f32 / k) as u32, (h as f32 / k) as u32);
    let (x, y) = ((i.w - sw.min(i.w)) / 2, (i.h - sh.min(i.h)) / 2);
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for r in 0..h {
        let sy = (y + (r as f32 / k) as u32).min(i.h - 1);
        for c in 0..w {
            let sx = (x + (c as f32 / k) as u32).min(i.w - 1);
            let at = ((sy * i.w + sx) * 4) as usize;
            out.extend_from_slice(&i.bgra[at..at + 4]);
        }
    }
    Some(Pixels { w, h, bgra: out })
}

pub fn set(path: &str) -> bool {
    unsafe { desktop().and_then(|d| d.SetWallpaper(PCWSTR::null(), &HSTRING::from(path))).is_ok() }
}

/// Pictures to choose from: next to the current one, in Pictures\Wallpapers, and the ones that come with Windows.
pub fn choices(max: usize) -> Vec<String> {
    let mut dirs = vec![];
    if let Picture::File(f) = current(0, 0) {
        dirs.extend(std::path::Path::new(&f).parent().filter(|p| !p.ends_with("Themes")).map(|p| p.to_path_buf()));
    }
    if let Some(h) = std::env::var_os("USERPROFILE") {
        dirs.push(std::path::Path::new(&h).join(r"Pictures\Wallpapers"));
    }
    if let Some(w) = std::env::var_os("WINDIR") {
        let web = std::path::Path::new(&w).join(r"Web\Wallpaper");
        dirs.extend(std::fs::read_dir(web).into_iter().flatten().flatten().map(|d| d.path()));
    }
    let mut out: Vec<String> = vec![];
    for d in dirs {
        let mut v: Vec<_> = std::fs::read_dir(d)
            .into_iter()
            .flatten()
            .flatten()
            .map(|f| f.path())
            .filter(|p| p.extension().is_some_and(|e| ["jpg", "jpeg", "png", "bmp", "webp", "jxl"].contains(&e.to_string_lossy().to_lowercase().as_str())))
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        v.sort();
        for p in v {
            if !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out.truncate(max);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_that_cannot_be_read_is_never_exact() {
        let gone = Picture::File(r"C:\no\such\picture.jpg".into());
        assert_eq!(exact(&gone, 4, 2), None);
        assert_eq!(pixels(&gone, 4, 2).bgra.len(), 32, "but there is something to show");
        assert_eq!(exact(&Picture::Colour(1, 2, 3), 1, 1).unwrap().bgra, [3, 2, 1, 255]);
    }

    #[test]
    fn crop_rejects_zero_dimensions() {
        assert_eq!(crop(&Pixels { w: 0, h: 10, bgra: vec![] }, 4, 4), None);
        assert_eq!(crop(&Pixels { w: 10, h: 0, bgra: vec![] }, 4, 4), None);
        assert_eq!(crop(&Pixels { w: 2, h: 2, bgra: vec![0; 16] }, 0, 4), None);
        assert_eq!(crop(&Pixels { w: 2, h: 2, bgra: vec![0; 16] }, 4, 0), None);
    }

    #[test]
    fn dither_is_deterministic_within_one_lsb_and_preserves_alpha() {
        let mut a = Pixels { w: 16, h: 16, bgra: (0..256).flat_map(|i| [(i / 2) as u8, (i / 3) as u8, 128, if i < 16 { 128 } else { 255 }]).collect() };
        let orig = a.clone();
        let mut b = a.clone();
        dither(&mut a);
        dither(&mut b);
        assert_eq!(a, b, "dithering must be deterministic");
        assert_ne!(a.bgra, orig.bgra, "dithering must perturb pixels");
        for (before, after) in orig.bgra.as_chunks::<4>().0.iter().zip(a.bgra.as_chunks::<4>().0) {
            assert_eq!(before[3], after[3], "alpha must remain unchanged");
            for c in 0..3 {
                assert!((after[c] as i16 - before[c] as i16).abs() <= 1, "at most +/-1 LSB");
                assert!(after[c] <= after[3], "premultiplied BGRA bound respected");
            }
        }
        let g = blurred(&Picture::Colour(40, 80, 120), 16, 16, 3, true).unwrap();
        assert_eq!((g.w, g.h), (16, 16));
    }
}
