//! Offline WinRT OCR and frozen-frame pixel sampling for region OCR and color eyedropper.
use crate::image::Pixels;
use crate::util::CoInitGuard;
use sheen_core::color::Color;
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, SRCCOPY,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OcrResult {
    pub text: String,
    pub lines: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColorCodes {
    pub hex: String,
    pub rgb: String,
    pub hsl: String,
    pub oklch: String,
}

fn create_ocr_engine() -> Result<OcrEngine, String> {
    if let Ok(engine) = OcrEngine::TryCreateFromUserProfileLanguages() {
        return Ok(engine);
    }
    if let Ok(langs) = OcrEngine::AvailableRecognizerLanguages() {
        for lang in langs {
            if let Ok(engine) = OcrEngine::TryCreateFromLanguage(&lang) {
                return Ok(engine);
            }
        }
    }
    Err("no Windows OCR language pack available".into())
}

/// Runs native offline WinRT OCR on a premultiplied BGRA pixel buffer.
pub fn recognize_pixels(pix: &Pixels) -> Result<OcrResult, String> {
    if pix.w == 0 || pix.h == 0 {
        return Err("image has zero dimensions".into());
    }
    let expected = (pix.w as usize).checked_mul(pix.h as usize).and_then(|n| n.checked_mul(4)).ok_or_else(|| "image dimensions overflow".to_string())?;
    if pix.bgra.len() < expected {
        return Err(format!("pixel buffer too small: got {} bytes, need {expected}", pix.bgra.len()));
    }

    let _com = CoInitGuard::mta();
    let engine = create_ocr_engine()?;
    let max_dim = OcrEngine::MaxImageDimension().unwrap_or(2600).max(1);
    let owned_scaled;
    let work: &Pixels = if pix.w > max_dim || pix.h > max_dim {
        let scale = max_dim as f64 / pix.w.max(pix.h) as f64;
        let nw = ((pix.w as f64 * scale).floor() as u32).clamp(1, max_dim);
        let nh = ((pix.h as f64 * scale).floor() as u32).clamp(1, max_dim);
        owned_scaled = pix.shrink(nw, nh);
        &owned_scaled
    } else {
        pix
    };
    let byte_len = (work.w as usize).checked_mul(work.h as usize).and_then(|n| n.checked_mul(4)).ok_or_else(|| "scaled image dimensions overflow".to_string())?;
    if work.bgra.len() < byte_len {
        return Err("scaled pixel buffer truncated".into());
    }

    let writer = DataWriter::new().map_err(|e| format!("DataWriter::new failed: {e}"))?;
    writer.WriteBytes(&work.bgra[..byte_len]).map_err(|e| format!("DataWriter::WriteBytes failed: {e}"))?;
    let buffer = writer.DetachBuffer().map_err(|e| format!("DataWriter::DetachBuffer failed: {e}"))?;

    let bitmap = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(&buffer, BitmapPixelFormat::Bgra8, work.w as i32, work.h as i32, BitmapAlphaMode::Premultiplied)
        .map_err(|e| format!("SoftwareBitmap::CreateCopyWithAlphaFromBuffer failed: {e}"))?;
    let async_op = engine.RecognizeAsync(&bitmap).map_err(|e| format!("OcrEngine::RecognizeAsync failed: {e}"))?;
    let result = async_op.join().map_err(|e| format!("OCR recognition failed: {e}"));
    let _ = bitmap.Close();
    let result = result?;

    let mut lines = Vec::new();
    if let Ok(win_lines) = result.Lines() {
        for line in win_lines {
            if let Ok(t) = line.Text() {
                let s = t.to_string();
                if !s.is_empty() {
                    lines.push(s);
                }
            }
        }
    }
    let text = if !lines.is_empty() { lines.join("\n") } else { result.Text().map(|s| s.to_string()).unwrap_or_default() };
    Ok(OcrResult { text, lines })
}

/// Decodes an image file via WIC and runs offline WinRT OCR on it.
pub fn recognize_file(path: &str) -> Result<OcrResult, String> {
    if path.trim().is_empty() {
        return Err("image path is empty".into());
    }
    let _com = CoInitGuard::mta();
    let pix = crate::image::load(path, 0).map_err(|e| format!("failed to load image: {e}"))?;
    recognize_pixels(&pix)
}

struct ScreenDcGuard(HDC);
impl Drop for ScreenDcGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = ReleaseDC(None, self.0);
            }
        }
    }
}

struct MemDcGuard(HDC);
impl Drop for MemDcGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = DeleteDC(self.0);
            }
        }
    }
}

struct BitmapGuard(HBITMAP);
impl Drop for BitmapGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = DeleteObject(self.0.into());
            }
        }
    }
}

struct SelectGuard {
    dc: HDC,
    old: HGDIOBJ,
}
impl Drop for SelectGuard {
    fn drop(&mut self) {
        if !self.dc.is_invalid() && !self.old.is_invalid() {
            unsafe {
                let _ = SelectObject(self.dc, self.old);
            }
        }
    }
}

/// Captures a screen rectangle via GDI `BitBlt` into an opaque premultiplied BGRA `Pixels` buffer.
pub fn capture_screen_region(x: i32, y: i32, w: i32, h: i32) -> Result<Pixels, String> {
    if w <= 0 || h <= 0 {
        return Err(format!("invalid capture region dimensions: {w}x{h}"));
    }
    if w > 32_768 || h > 32_768 {
        return Err(format!("capture region too large: {w}x{h}"));
    }
    let byte_len = (w as usize).checked_mul(h as usize).and_then(|n| n.checked_mul(4)).ok_or_else(|| "capture buffer size overflow".to_string())?;

    unsafe {
        let screen_dc = ScreenDcGuard(GetDC(None));
        if screen_dc.0.is_invalid() {
            return Err("GetDC(NULL) failed".into());
        }
        let mem_dc = MemDcGuard(CreateCompatibleDC(Some(screen_dc.0)));
        if mem_dc.0.is_invalid() {
            return Err("CreateCompatibleDC failed".into());
        }
        let bmp = BitmapGuard(CreateCompatibleBitmap(screen_dc.0, w, h));
        if bmp.0.is_invalid() {
            return Err("CreateCompatibleBitmap failed".into());
        }
        {
            let old = SelectObject(mem_dc.0, bmp.0.into());
            if old.is_invalid() {
                return Err("SelectObject failed".into());
            }
            let _sel = SelectGuard { dc: mem_dc.0, old };
            BitBlt(mem_dc.0, 0, 0, w, h, Some(screen_dc.0), x, y, SRCCOPY).map_err(|e| format!("BitBlt failed: {e}"))?;
        }
        // `bmp` is now deselected from `mem_dc`, satisfying `GetDIBits` requirements.
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() },
            ..Default::default()
        };
        let mut bgra = vec![0u8; byte_len];
        let rows = GetDIBits(screen_dc.0, bmp.0, 0, h as u32, Some(bgra.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS);
        if rows == 0 {
            return Err("GetDIBits failed".into());
        }
        // Screen DC captures produce BGRX (alpha = 0); force opaque alpha for WinRT/D2D consumers.
        for px in bgra.as_chunks_mut::<4>().0 {
            px[3] = 255;
        }
        Ok(Pixels { w: w as u32, h: h as u32, bgra })
    }
}

/// Samples the sRGB `(r, g, b)` color of a pixel in a premultiplied BGRA `Pixels` buffer.
pub fn sample_pixel(pix: &Pixels, x: u32, y: u32) -> Option<(u8, u8, u8)> {
    if x >= pix.w || y >= pix.h {
        return None;
    }
    let idx = (y as usize).checked_mul(pix.w as usize)?.checked_add(x as usize)?.checked_mul(4)?;
    let px = pix.bgra.get(idx..idx + 4)?;
    let (b, g, r, a) = (px[0], px[1], px[2], px[3]);
    if a == 255 {
        Some((r, g, b))
    } else if a == 0 {
        Some((0, 0, 0))
    } else {
        let unpremul = |c: u8| -> u8 { ((c as u16 * 255 + (a as u16 / 2)) / a as u16).min(255) as u8 };
        Some((unpremul(r), unpremul(g), unpremul(b)))
    }
}

/// Formats an sRGB `(r, g, b)` color into HEX, RGB, HSL, and OKLCH strings using `sheen_core::color::Color`.
pub fn format_color_codes(r: u8, g: u8, b: u8) -> ColorCodes {
    let color = Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a: 1.0 };
    let hex = color.hex();
    let rgb = format!("rgb({r}, {g}, {b})");
    let (h, sat, l) = color.hsl();
    let h_deg = h.rem_euclid(360.0).round() as i32 % 360;
    let hsl = format!("hsl({h_deg}, {}%, {}%)", (sat * 100.0).round() as i32, (l * 100.0).round() as i32);
    let lch = color.to_oklch();
    let oklch = format!("oklch({:.3} {:.3} {:.1})", lch.l.clamp(0.0, 1.0), lch.c.max(0.0), lch.h.rem_euclid(360.0));
    ColorCodes { hex, rgb, hsl, oklch }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_pixel_handles_bounds_opaque_and_premultiplied() {
        // 2x2 BGRA image:
        // (0,0): opaque RGB(255, 128, 64) -> BGRA(64, 128, 255, 255)
        // (1,0): 50% translucent pure red -> premultiplied BGRA(0, 0, 128, 128)
        // (0,1): fully transparent -> BGRA(0, 0, 0, 0)
        // (1,1): opaque RGB(10, 20, 30) -> BGRA(30, 20, 10, 255)
        let pix = Pixels { w: 2, h: 2, bgra: vec![64, 128, 255, 255, 0, 0, 128, 128, 0, 0, 0, 0, 30, 20, 10, 255] };
        assert_eq!(sample_pixel(&pix, 0, 0), Some((255, 128, 64)));
        assert_eq!(sample_pixel(&pix, 1, 0), Some((255, 0, 0)));
        assert_eq!(sample_pixel(&pix, 0, 1), Some((0, 0, 0)));
        assert_eq!(sample_pixel(&pix, 1, 1), Some((10, 20, 30)));
        assert_eq!(sample_pixel(&pix, 2, 0), None);
        assert_eq!(sample_pixel(&pix, 0, 2), None);

        // Truncated buffer returns None safely
        let short = Pixels { w: 4, h: 4, bgra: vec![0; 4] };
        assert_eq!(sample_pixel(&short, 3, 3), None);
    }

    #[test]
    fn format_color_codes_produces_valid_css_strings() {
        let blue = format_color_codes(59, 130, 246);
        assert_eq!(blue.hex, "#3b82f6");
        assert_eq!(blue.rgb, "rgb(59, 130, 246)");
        assert!(blue.hsl.starts_with("hsl(") && blue.hsl.ends_with(')'));
        assert!(blue.oklch.starts_with("oklch(") && blue.oklch.ends_with(')'));

        let black = format_color_codes(0, 0, 0);
        assert_eq!(black.hex, "#000000");
        assert_eq!(black.rgb, "rgb(0, 0, 0)");
        assert_eq!(black.hsl, "hsl(0, 0%, 0%)");
        assert_eq!(black.oklch, "oklch(0.000 0.000 0.0)");

        let white = format_color_codes(255, 255, 255);
        assert_eq!(white.hex, "#ffffff");
        assert_eq!(white.rgb, "rgb(255, 255, 255)");
        assert_eq!(white.hsl, "hsl(0, 0%, 100%)");
        assert_eq!(white.oklch, "oklch(1.000 0.000 0.0)");
    }

    #[test]
    fn recognize_pixels_and_capture_reject_invalid_inputs() {
        assert!(recognize_pixels(&Pixels { w: 0, h: 10, bgra: vec![] }).is_err());
        assert!(recognize_pixels(&Pixels { w: 10, h: 0, bgra: vec![] }).is_err());
        assert!(recognize_pixels(&Pixels { w: 10, h: 10, bgra: vec![0; 16] }).is_err());
        assert!(recognize_file("").is_err());
        assert!(capture_screen_region(0, 0, 0, 10).is_err());
        assert!(capture_screen_region(0, 0, 10, -5).is_err());

        // Blank valid buffer must either return empty OCR result or clean language-pack error (never panic).
        let blank = Pixels { w: 32, h: 32, bgra: vec![255; 32 * 32 * 4] };
        if let Ok(res) = recognize_pixels(&blank) {
            assert!(res.text.trim().is_empty());
        }

        // Small screen capture returns opaque 4x4 premultiplied BGRA pixels when a desktop DC is available.
        if let Ok(cap) = capture_screen_region(0, 0, 4, 4) {
            assert_eq!((cap.w, cap.h, cap.bgra.len()), (4, 4, 64));
            assert!(cap.bgra.as_chunks::<4>().0.iter().all(|px| px[3] == 255));
        }
    }
}
