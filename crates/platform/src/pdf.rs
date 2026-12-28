//! Native WinRT PDF page rendering and WIC image conversion / EXIF stripping pipeline.
use crate::image::{self, Pixels};
use crate::util::CoInitGuard;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use windows::core::*;
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Storage::StorageFile;
use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
use windows::Win32::Foundation::GENERIC_WRITE;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::{IPropertyBag2, PROPBAG2};
use windows::Win32::System::Com::{CoCreateInstance, CoFreeUnusedLibrariesEx, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

struct RoInitGuard(bool);
impl RoInitGuard {
    fn mta() -> Self {
        Self(unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok())
    }
}
impl Drop for RoInitGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { RoUninitialize() };
        }
    }
}

fn err_str(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Normalize a path into a WinRT-compatible absolute Windows path (backslashes, no `\\?\` prefix).
fn winrt_abs_path(path: &str) -> std::result::Result<String, String> {
    let trimmed = path.trim().trim_matches('"');
    if trimmed.is_empty() {
        return Err("Empty path".into());
    }
    let clean = strip_extended_prefix(trimmed);
    let p = Path::new(&clean);
    let abs = if p.is_absolute() {
        clean
    } else {
        let canon = std::fs::canonicalize(p).map_err(err_str)?;
        strip_extended_prefix(&canon.to_string_lossy())
    };
    if !Path::new(&abs).is_file() {
        return Err(format!("File not found: {abs}"));
    }
    Ok(abs)
}

fn strip_extended_prefix(path: &str) -> String {
    let p = path.replace('/', "\\");
    let lower = p.to_ascii_lowercase();
    if lower.starts_with(r"\\?\unc\") {
        format!(r"\\{}", &p[8..])
    } else if let Some(rest) = p.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        p
    }
}

fn load_pdf(path: &str) -> std::result::Result<PdfDocument, String> {
    let abs = winrt_abs_path(path)?;
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(&abs)).map_err(err_str)?.join().map_err(err_str)?;
    PdfDocument::LoadFromFileAsync(&file).map_err(err_str)?.join().map_err(err_str)
}

/// Return the number of pages in a PDF file using Windows' native `Windows.Data.Pdf` WinRT engine.
pub fn page_count(path: &str) -> std::result::Result<u32, String> {
    let _ro = RoInitGuard::mta();
    let doc = load_pdf(path)?;
    doc.PageCount().map_err(err_str)
}

/// Render a 0-based page of a PDF file into premultiplied BGRA `Pixels` scaled to at most `max_width`.
pub fn render_page(path: &str, page_index: u32, max_width: u32) -> std::result::Result<Pixels, String> {
    let _ro = RoInitGuard::mta();
    let doc = load_pdf(path)?;
    let count = doc.PageCount().map_err(err_str)?;
    if page_index >= count {
        return Err(format!("PDF page {page_index} out of range (pages: {count})"));
    }
    let page = doc.GetPage(page_index).map_err(err_str)?;
    let stream = InMemoryRandomAccessStream::new().map_err(err_str)?;

    let render_res = (|| -> std::result::Result<Pixels, String> {
        let sz = page.Size().map_err(err_str)?;
        if max_width > 0 && sz.Width > 0.0 && sz.Height > 0.0 {
            let target_w = max_width.clamp(16, 4096);
            let target_h = ((sz.Height as f64 / sz.Width as f64) * target_w as f64).round().clamp(16.0, 8192.0) as u32;
            let opts = PdfPageRenderOptions::new().map_err(err_str)?;
            opts.SetDestinationWidth(target_w).map_err(err_str)?;
            opts.SetDestinationHeight(target_h).map_err(err_str)?;
            page.RenderWithOptionsToStreamAsync(&stream, &opts).map_err(err_str)?.join().map_err(err_str)?;
        } else {
            page.RenderToStreamAsync(&stream).map_err(err_str)?.join().map_err(err_str)?;
        }

        let size = stream.Size().map_err(err_str)?;
        if size == 0 || size > 64_000_000 {
            return Err("Rendered PDF page stream is empty or too large".into());
        }
        let input = stream.GetInputStreamAt(0).map_err(err_str)?;
        let reader = DataReader::CreateDataReader(&input).map_err(err_str)?;
        reader.LoadAsync(size as u32).map_err(err_str)?.join().map_err(err_str)?;
        let mut bytes = vec![0u8; size as usize];
        reader.ReadBytes(&mut bytes).map_err(err_str)?;
        image::decode(&bytes, 0).map_err(err_str)
    })();

    let _ = stream.Close();
    let _ = page.Close();
    drop(stream);
    drop(page);
    drop(doc);
    // Two-pass MTA sweep lets `Windows.Data.Pdf.dll` tear down its cached D3D11/D2D1 renderer
    // while GPU driver worker threads are still alive, avoiding AMD driver crashes on ExitProcess.
    unsafe {
        CoFreeUnusedLibrariesEx(0, Some(0));
        CoFreeUnusedLibrariesEx(0, Some(0));
    }
    render_res
}

/// Output container format for the WIC image convert/resize/EXIF-strip pipeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImgFmt {
    Png,
    Jpg,
    Bmp,
}

/// Flatten premultiplied BGRA onto an opaque white matte for formats without alpha (JPEG/BMP).
fn composite_on_white_bgr(p: &Pixels) -> Vec<u8> {
    let mut bgr = Vec::with_capacity(p.w as usize * p.h as usize * 3);
    for px in p.bgra.as_chunks::<4>().0 {
        let inv_a = 255u16.saturating_sub(px[3] as u16);
        let b = (px[0] as u16 + inv_a).min(255) as u8;
        let g = (px[1] as u16 + inv_a).min(255) as u8;
        let r = (px[2] as u16 + inv_a).min(255) as u8;
        bgr.extend_from_slice(&[b, g, r]);
    }
    bgr
}

/// Decode `src` via WIC (`image::load`), optionally downscale so its longer edge is at most `max_edge`,
/// and encode freshly to `dst` in `fmt` (using `CLSID_WICPngEncoder` / `CLSID_WICJpegEncoder` / `CLSID_WICBmpEncoder`).
/// Because pixels are re-encoded from scratch without copying metadata blocks, all EXIF/GPS/XMP metadata is stripped.
pub fn convert_image(src: &Path, dst: &Path, fmt: ImgFmt, max_edge: Option<u32>, quality: f32) -> std::result::Result<(), String> {
    let _com = CoInitGuard::mta();
    let max_px = max_edge.unwrap_or(0);
    let pixels = image::load(&src.to_string_lossy(), max_px).map_err(err_str)?;
    if pixels.w == 0 || pixels.h == 0 {
        return Err("Source image has zero dimensions".into());
    }
    if let Some(parent) = dst.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(err_str)?;
        }
    }

    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = PathBuf::from(format!("{}.sheen-img-{}-{seq}.tmp", dst.to_string_lossy(), std::process::id()));

    let encode_res = encode_pixels_to_path(&pixels, &tmp, fmt, quality);
    if let Err(e) = encode_res {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }

    if let Err(e) = std::fs::rename(&tmp, dst) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    Ok(())
}

fn encode_pixels_to_path(pixels: &Pixels, out_path: &Path, fmt: ImgFmt, quality: f32) -> std::result::Result<(), String> {
    unsafe {
        let factory = image::wic().map_err(err_str)?;
        let clsid = match fmt {
            ImgFmt::Png => &CLSID_WICPngEncoder,
            ImgFmt::Jpg => &CLSID_WICJpegEncoder,
            ImgFmt::Bmp => &CLSID_WICBmpEncoder,
        };
        let encoder: IWICBitmapEncoder = CoCreateInstance(clsid, None, CLSCTX_INPROC_SERVER).map_err(err_str)?;
        let stream = factory.CreateStream().map_err(err_str)?;
        stream.InitializeFromFilename(&HSTRING::from(out_path.as_os_str()), GENERIC_WRITE.0).map_err(err_str)?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache).map_err(err_str)?;

        let mut frame: Option<IWICBitmapFrameEncode> = None;
        let mut props: Option<IPropertyBag2> = None;
        encoder.CreateNewFrame(&mut frame, &mut props).map_err(err_str)?;
        let frame = frame.ok_or_else(|| "WIC encoder returned no frame".to_string())?;

        if fmt == ImgFmt::Jpg {
            if let Some(bag) = &props {
                let mut name: Vec<u16> = "ImageQuality\0".encode_utf16().collect();
                let prop = PROPBAG2 { pstrName: PWSTR(name.as_mut_ptr()), ..Default::default() };
                let q = if quality.is_finite() { quality.clamp(0.1, 1.0) } else { 0.88 };
                let val = VARIANT::from(q);
                let _ = bag.Write(1, &prop, &val);
            }
        }

        frame.Initialize(props.as_ref()).map_err(err_str)?;
        frame.SetSize(pixels.w, pixels.h).map_err(err_str)?;

        match fmt {
            ImgFmt::Png => {
                let bmp = factory.CreateBitmapFromMemory(pixels.w, pixels.h, &GUID_WICPixelFormat32bppPBGRA, pixels.w * 4, &pixels.bgra).map_err(err_str)?;
                let mut target_fmt = GUID_WICPixelFormat32bppBGRA;
                frame.SetPixelFormat(&mut target_fmt).map_err(err_str)?;
                let conv = factory.CreateFormatConverter().map_err(err_str)?;
                conv.Initialize(&bmp, &target_fmt, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).map_err(err_str)?;
                frame.WriteSource(&conv, std::ptr::null()).map_err(err_str)?;
            }
            ImgFmt::Jpg | ImgFmt::Bmp => {
                let bgr = composite_on_white_bgr(pixels);
                let stride = pixels.w * 3;
                let bmp = factory.CreateBitmapFromMemory(pixels.w, pixels.h, &GUID_WICPixelFormat24bppBGR, stride, &bgr).map_err(err_str)?;
                let mut target_fmt = GUID_WICPixelFormat24bppBGR;
                frame.SetPixelFormat(&mut target_fmt).map_err(err_str)?;
                if target_fmt == GUID_WICPixelFormat24bppBGR {
                    frame.WriteSource(&bmp, std::ptr::null()).map_err(err_str)?;
                } else {
                    let conv = factory.CreateFormatConverter().map_err(err_str)?;
                    conv.Initialize(&bmp, &target_fmt, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).map_err(err_str)?;
                    frame.WriteSource(&conv, std::ptr::null()).map_err(err_str)?;
                }
            }
        }

        frame.Commit().map_err(err_str)?;
        encoder.Commit().map_err(err_str)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn convert_image_roundtrips_png_jpg_bmp_and_resizes() {
        let _com = CoInitGuard::mta();
        let d = std::env::temp_dir().join(format!("sheen-wic-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();

        // Build a synthetic 64x32 gradient PNG (premultiplied BGRA).
        let (w, h) = (64u32, 32u32);
        let mut bgra = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                bgra.extend_from_slice(&[((x * 4) as u8), ((y * 8) as u8), 180, 255]);
            }
        }
        let src_png = d.join("src.png");
        image::save_png(&src_png, &Pixels { w, h, bgra }).unwrap();

        // PNG -> JPG (full size, fresh encoding strips any EXIF).
        let mid_jpg = d.join("mid.jpg");
        convert_image(&src_png, &mid_jpg, ImgFmt::Jpg, None, 0.9).unwrap();
        let jpg_bytes = fs::read(&mid_jpg).unwrap();
        assert!(jpg_bytes.starts_with(&[0xFF, 0xD8, 0xFF]), "output must be a valid JPEG");
        let loaded_jpg = image::load(&mid_jpg.to_string_lossy(), 0).unwrap();
        assert_eq!((loaded_jpg.w, loaded_jpg.h), (64, 32));

        // JPG -> resized PNG (max_edge = 32 -> 32x16).
        let out_png = d.join("resized.png");
        convert_image(&mid_jpg, &out_png, ImgFmt::Png, Some(32), 0.9).unwrap();
        let png_bytes = fs::read(&out_png).unwrap();
        assert!(png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "output must be a valid PNG");
        let loaded_png = image::load(&out_png.to_string_lossy(), 0).unwrap();
        assert_eq!((loaded_png.w, loaded_png.h), (32, 16));

        // PNG -> BMP.
        let out_bmp = d.join("out.bmp");
        convert_image(&out_png, &out_bmp, ImgFmt::Bmp, None, 1.0).unwrap();
        let bmp_bytes = fs::read(&out_bmp).unwrap();
        assert!(bmp_bytes.starts_with(b"BM"), "output must be a valid BMP");

        // Missing PDF path returns clean error without panicking.
        assert!(page_count(&d.join("missing.pdf").to_string_lossy()).is_err());

        fs::remove_dir_all(&d).unwrap();
    }

    fn minimal_one_page_pdf() -> Vec<u8> {
        let mut pdf = Vec::new();
        pdf.extend_from_slice(b"%PDF-1.4\n");
        let o1 = pdf.len();
        pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        let o2 = pdf.len();
        pdf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
        let o3 = pdf.len();
        pdf.extend_from_slice(b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R >>\nendobj\n");
        let o4 = pdf.len();
        let stream = b"0.2 0.4 0.8 rg 10 10 180 80 re f\n";
        pdf.extend_from_slice(format!("4 0 obj\n<< /Length {} >>\nstream\n", stream.len()).as_bytes());
        pdf.extend_from_slice(stream);
        pdf.extend_from_slice(b"endstream\nendobj\n");
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
        for off in [o1, o2, o3, o4] {
            pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes());
        pdf
    }

    #[test]
    fn winrt_pdf_page_count_and_render_page() {
        let d = std::env::temp_dir().join(format!("sheen-pdf-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let pdf_path = d.join("sample.pdf");
        fs::write(&pdf_path, minimal_one_page_pdf()).unwrap();
        let path_str = pdf_path.to_string_lossy().into_owned();

        assert_eq!(page_count(&path_str).unwrap(), 1);
        let px = render_page(&path_str, 0, 200).unwrap();
        assert_eq!(px.w, 200);
        assert_eq!(px.h, 100);
        assert_eq!(px.bgra.len(), (px.w * px.h * 4) as usize);
        assert!(render_page(&path_str, 1, 200).is_err());

        fs::remove_dir_all(&d).unwrap();
    }
}
