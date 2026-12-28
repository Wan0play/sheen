//! Reading and writing the clipboard. Anything a password manager marks as secret is ignored.
use crate::image::Pixels;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::*;
use windows::Win32::UI::Shell::*;

#[derive(Clone, Debug, PartialEq)]
pub enum Clip {
    Text(String),
    Files(Vec<String>),
    Image(Pixels),
    /// A picture as a PNG file has it, with whatever is transparent in it.
    Png(Vec<u8>),
}

struct Open;
impl Open {
    fn new(owner: isize) -> Option<Open> {
        // Another program may be holding it for a moment.
        for _ in 0..8 {
            if unsafe { OpenClipboard(Some(crate::util::hwnd(owner))) }.is_ok() {
                return Some(Open);
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        None
    }
}
impl Drop for Open {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

/// The window that last put something in.
pub fn owner() -> isize {
    unsafe { GetClipboardOwner() }.map_or(0, crate::util::id)
}
/// The program that window belongs to, if it can be told.
pub fn owner_program() -> Option<String> {
    let h = unsafe { GetClipboardOwner() }.ok()?;
    crate::util::process_path(crate::wins::pid(h))
}
/// Ask to be told, through `WM_CLIPBOARDUPDATE`, when the clipboard changes.
pub fn watch(h: isize) {
    unsafe {
        let _ = AddClipboardFormatListener(crate::util::hwnd(h));
    }
}

/// More than this is not something to keep a note of.
const LONGEST: usize = 200_000;
/// The name under which programs leave a picture as a PNG file.
const PNG: PCWSTR = w!("PNG");

/// Text in a block of memory that another program filled, with or without a zero at its end.
/// # Safety
/// `g` must be a live handle.
pub unsafe fn text_in(g: HGLOBAL) -> Option<String> {
    let b = unsafe { copy(g) }?;
    let t = crate::util::text(&b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect::<Vec<_>>());
    (!t.trim().is_empty() && t.len() < LONGEST).then_some(t)
}
fn bytes(format: u32) -> Option<Vec<u8>> {
    unsafe { copy(HGLOBAL(GetClipboardData(format).ok()?.0)) }
}
unsafe fn copy(g: HGLOBAL) -> Option<Vec<u8>> {
    unsafe {
        let p = GlobalLock(g) as *const u8;
        if p.is_null() {
            return None;
        }
        let v = std::slice::from_raw_parts(p, GlobalSize(g)).to_vec();
        let _ = GlobalUnlock(g);
        Some(v)
    }
}

pub fn read(owner: isize) -> Option<Clip> {
    read_changed(owner, &mut 0)
}

/// Several notifications may refer to the same clipboard contents. Check while
/// open, before copying or decoding a potentially large bitmap. Zero is unknown.
pub fn read_changed(owner: isize, last: &mut u32) -> Option<Clip> {
    read_changed_inner(owner, last, false).map(|(clip, _)| clip)
}

/// Like `read_changed`, but also reads clipboard items marked with Windows privacy formats
/// (`ExcludeClipboardContentFromMonitorProcessing`, `Clipboard Viewer Ignore`, or
/// `CanIncludeInClipboardHistory == 0`), returning `(clip, is_private)` so callers can keep
/// sensitive clips ephemerally without persisting them to disk.
pub fn read_changed_with_privacy(owner: isize, last: &mut u32) -> Option<(Clip, bool)> {
    read_changed_inner(owner, last, true)
}

fn read_changed_inner(owner: isize, last: &mut u32, allow_private: bool) -> Option<(Clip, bool)> {
    unsafe {
        let _open = Open::new(owner)?;
        let sequence = GetClipboardSequenceNumber();
        if sequence != 0 && sequence == *last {
            return None;
        }
        let result = read_open(allow_private)?;
        *last = GetClipboardSequenceNumber();
        Some(result)
    }
}

fn is_history_disabled_bytes(b: &[u8]) -> bool {
    if b.len() >= 4 {
        u32::from_le_bytes([b[0], b[1], b[2], b[3]]) == 0
    } else {
        b.first() == Some(&0)
    }
}

fn read_open(allow_private: bool) -> Option<(Clip, bool)> {
    unsafe {
        let has = |f: u32| IsClipboardFormatAvailable(f).is_ok();
        let mut private = false;
        for name in [w!("ExcludeClipboardContentFromMonitorProcessing"), w!("Clipboard Viewer Ignore")] {
            if has(RegisterClipboardFormatW(name)) {
                private = true;
                break;
            }
        }
        if !private {
            let history = RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory"));
            if has(history) && bytes(history).is_some_and(|b| is_history_disabled_bytes(&b)) {
                private = true;
            }
        }
        if private && !allow_private {
            return None;
        }
        if has(CF_HDROP.0 as u32) {
            let d = HDROP(GetClipboardData(CF_HDROP.0 as u32).ok()?.0);
            return Some((Clip::Files(dropped(d)), private)).filter(|(c, _)| *c != Clip::Files(vec![]));
        }
        if has(CF_UNICODETEXT.0 as u32) {
            return text_in(HGLOBAL(GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?.0)).map(|t| (Clip::Text(t), private));
        }
        // The usual bitmap knows nothing of transparency.
        let png = RegisterClipboardFormatW(PNG);
        if let Some(b) = has(png).then(|| bytes(png)).flatten().filter(|b| b.starts_with(b"\x89PNG\r\n\x1a\n")) {
            return Some((Clip::Png(b), private));
        }
        if has(CF_DIB.0 as u32) {
            return dib(&bytes(CF_DIB.0 as u32)?).map(|p| (Clip::Image(p), private));
        }
        None
    }
}

/// Paths carried by a drag or a file copy.
pub fn dropped(d: HDROP) -> Vec<String> {
    unsafe {
        (0..DragQueryFileW(d, u32::MAX, None).min(500))
            .map(|i| {
                let mut b = vec![0u16; DragQueryFileW(d, i, None) as usize + 1];
                DragQueryFileW(d, i, Some(&mut b));
                crate::util::text(&b)
            })
            .collect()
    }
}

fn dib_layout(b: &[u8]) -> Option<(BITMAPINFOHEADER, usize)> {
    if b.len() < size_of::<BITMAPINFOHEADER>() {
        return None;
    }
    let h = unsafe { std::ptr::read_unaligned(b.as_ptr() as *const BITMAPINFOHEADER) };
    let (w, rows) = (h.biWidth, h.biHeight.unsigned_abs());
    if h.biSize < 40 || w <= 0 || rows == 0 || w > 20_000 || rows > 20_000 {
        return None;
    }
    let is_rle = matches!(h.biCompression, 1 | 2);
    let valid_bits = match h.biCompression {
        1 => h.biBitCount == 8,
        2 => h.biBitCount == 4,
        _ => matches!(h.biBitCount, 8 | 16 | 24 | 32),
    };
    if !valid_bits {
        return None;
    }
    let colors = if h.biBitCount <= 8 {
        if h.biClrUsed > 0 {
            h.biClrUsed.min(256)
        } else {
            1 << h.biBitCount
        }
    } else {
        h.biClrUsed.min(256)
    };
    let masks = if h.biCompression == BI_BITFIELDS.0 && h.biSize == 40 { 12 } else { 0 };
    let start = (h.biSize as usize).checked_add(masks)?.checked_add((colors as usize).checked_mul(4)?)?;
    let need = if is_rle {
        start.checked_add(h.biSizeImage as usize)?
    } else {
        let stride = (w as usize).checked_mul(h.biBitCount as usize)?.div_ceil(32).checked_mul(4)?;
        start.checked_add(stride.checked_mul(rows as usize)?)?
    };
    if b.len() < need || (is_rle && b.len() == start) {
        return None;
    }
    Some((h, start))
}

/// A device-independent bitmap. GDI converts every variant for us.
fn dib(b: &[u8]) -> Option<Pixels> {
    unsafe {
        let (h, start) = dib_layout(b)?;
        let dc = GetDC(None);
        let bmp = CreateDIBitmap(dc, Some(&h), CBM_INIT as u32, Some(b.as_ptr().add(start) as _), Some(b.as_ptr() as *const BITMAPINFO), DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        if bmp.is_invalid() {
            return None;
        }
        let p = crate::image::from_hbitmap(bmp);
        let _ = DeleteObject(bmp.into());
        let mut p = p?;
        p.bgra.as_chunks_mut::<4>().0.iter_mut().for_each(|q| q[3] = 255);
        Some(p)
    }
}

/// The picture on white paper, from the bottom row up.
fn as_dib(p: &Pixels) -> Vec<u8> {
    let h = BITMAPINFOHEADER { biSize: 40, biWidth: p.w as i32, biHeight: p.h as i32, biPlanes: 1, biBitCount: 32, ..Default::default() };
    let mut b = Vec::with_capacity(40 + p.bgra.len());
    b.extend_from_slice(unsafe { std::slice::from_raw_parts(&h as *const _ as *const u8, 40) });
    for row in p.bgra.chunks_exact(p.w as usize * 4).rev() {
        b.extend(row.as_chunks::<4>().0.iter().flat_map(|q| {
            let rest = 255 - q[3];
            [q[0].saturating_add(rest), q[1].saturating_add(rest), q[2].saturating_add(rest), 255]
        }));
    }
    b
}
fn put(format: u32, data: &[u8]) -> bool {
    unsafe {
        let Ok(g) = GlobalAlloc(GMEM_MOVEABLE, data.len()) else { return false };
        let p = GlobalLock(g) as *mut u8;
        if p.is_null() {
            let _ = GlobalFree(Some(g));
            return false;
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
        let _ = GlobalUnlock(g);
        if SetClipboardData(format, Some(HANDLE(g.0))).is_err() {
            let _ = GlobalFree(Some(g));
            return false;
        }
        true
    }
}
pub fn write(owner: isize, c: &Clip) -> bool {
    unsafe {
        let Some(_open) = Open::new(owner) else { return false };
        let _ = EmptyClipboard();
        match c {
            Clip::Text(t) => put(CF_UNICODETEXT.0 as u32, &t.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect::<Vec<_>>()),
            Clip::Files(f) => {
                // DROPFILES: offset 20, unicode names, a double zero at the end.
                let mut b = vec![0u8; 20];
                b[0] = 20;
                b[16] = 1;
                b.extend(f.iter().flat_map(|f| f.encode_utf16().chain([0])).chain([0]).flat_map(u16::to_le_bytes));
                put(CF_HDROP.0 as u32, &b)
            }
            Clip::Image(p) => put(CF_DIB.0 as u32, &as_dib(p)),
            // Both, because half of all programs know only one of them.
            Clip::Png(b) => {
                let plain = crate::image::decode(b, 0).is_ok_and(|p| put(CF_DIB.0 as u32, &as_dib(&p)));
                put(RegisterClipboardFormatW(PNG), b) || plain
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transparent_pictures_lie_on_white() {
        // Clear, half red (premultiplied), solid blue, above a row of black.
        let top = [[0, 0, 0, 0], [0, 0, 128, 128], [255, 0, 0, 255]];
        let p = Pixels { w: 3, h: 2, bgra: top.into_iter().chain([[0, 0, 0, 255]; 3]).flatten().collect() };
        let back = dib(&as_dib(&p)).unwrap();
        let want = [[255, 255, 255, 255], [127, 127, 255, 255], [255, 0, 0, 255]];
        assert_eq!((back.w, back.h), (3, 2));
        assert_eq!(back.bgra, want.into_iter().chain([[0, 0, 0, 255]; 3]).flatten().collect::<Vec<u8>>());
    }

    #[test]
    fn rle_dib_uses_bi_size_image_instead_of_uncompressed_stride() {
        let mut h = BITMAPINFOHEADER {
            biSize: 40,
            biWidth: 100,
            biHeight: 100,
            biPlanes: 1,
            biBitCount: 8,
            biCompression: 1, // BI_RLE8
            biSizeImage: 4,
            biClrUsed: 2,
            ..Default::default()
        };
        let mut buf = Vec::new();
        buf.extend_from_slice(unsafe { std::slice::from_raw_parts(&h as *const _ as *const u8, 40) });
        buf.extend_from_slice(&[0, 0, 0, 0, 255, 255, 255, 0]); // 2 palette entries
        buf.extend_from_slice(&[100, 1, 0, 1]); // compressed RLE8 payload smaller than 100*100
        assert!(dib_layout(&buf).is_some());

        h.biBitCount = 4;
        h.biCompression = 2; // BI_RLE4
        buf[..40].copy_from_slice(unsafe { std::slice::from_raw_parts(&h as *const _ as *const u8, 40) });
        assert!(dib_layout(&buf).is_some());

        buf.pop();
        assert!(dib_layout(&buf).is_none());
    }

    #[test]
    fn history_disabled_bytes_checks_dword_and_single_byte() {
        assert!(is_history_disabled_bytes(&[0, 0, 0, 0]));
        assert!(!is_history_disabled_bytes(&[1, 0, 0, 0]));
        assert!(!is_history_disabled_bytes(&[0, 1, 0, 0]));
        assert!(is_history_disabled_bytes(&[0]));
        assert!(!is_history_disabled_bytes(&[1]));
        assert!(!is_history_disabled_bytes(&[]));
    }
}
