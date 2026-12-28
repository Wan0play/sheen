//! Full-screen frozen-frame overlay for region OCR and 12x magnified color eyedropper.
use sheen_core::i18n::tr;
use sheen_platform::image::Pixels;
use sheen_platform::ocr::{self, ColorCodes};
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Once;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen, CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, EndPaint, FillRect, FrameRect, GetDC, GetStockObject,
    InvalidateRect, ReleaseDC, RoundRect, SelectObject, SetBkMode, SetDIBits, SetDIBitsToDevice, SetTextColor, BITMAPINFO, BITMAPINFOHEADER, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH,
    DIB_RGB_COLORS, DT_CENTER, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, FF_DONTCARE, FW_NORMAL, FW_SEMIBOLD, HBITMAP, HBRUSH, HDC, HFONT, HGDIOBJ, HPEN, NULL_BRUSH, OUT_DEFAULT_PRECIS,
    PAINTSTRUCT, PROOF_QUALITY, PS_SOLID, SRCCOPY, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemServices::MK_SHIFT;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, ReleaseCapture, SetCapture, SetFocus, VK_ESCAPE, VK_SHIFT};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, GetSystemMetrics, GetWindowLongPtrW, IsWindow, LoadCursorW, PostQuitMessage, RegisterClassW,
    SetForegroundWindow, SetWindowLongPtrW, TranslateMessage, CREATESTRUCTW, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, IDC_CROSS, MSG, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN, WM_CAPTURECHANGED, WM_CLOSE, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCCREATE, WM_NCDESTROY, WM_PAINT, WM_RBUTTONDOWN,
    WM_RBUTTONUP, WM_SYSKEYDOWN, WM_SYSKEYUP, WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
};

/// Mode of the full-screen frozen-frame capture overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)] // Constructed by Stage 3 hub integration
pub enum CaptureMode {
    Ocr,
    Eyedropper,
}

/// Outcome returned when the user completes or cancels a capture session.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(dead_code)] // Consumed by Stage 3 hub integration
pub enum CaptureOutcome {
    OcrText(String),
    Color(ColorCodes, bool /* oklch */),
    Cancelled,
}

/// Integer pixel rectangle in frozen-frame coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PixelRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// Normalizes drag start/end points in any direction into a non-negative pixel rectangle.
pub fn normalize_selection(start: (i32, i32), end: (i32, i32)) -> PixelRect {
    let x0 = start.0.min(end.0);
    let y0 = start.1.min(end.1);
    let w = start.0.abs_diff(end.0).min(i32::MAX as u32) as i32;
    let h = start.1.abs_diff(end.1).min(i32::MAX as u32) as i32;
    PixelRect { x: x0, y: y0, w, h }
}

/// Clamps `sel` to `[0..frame_w, 0..frame_h]`, returning `None` if empty.
pub fn clamp_crop_bounds(sel: PixelRect, frame_w: u32, frame_h: u32) -> Option<PixelRect> {
    if frame_w == 0 || frame_h == 0 || sel.w <= 0 || sel.h <= 0 {
        return None;
    }
    let fw = frame_w.min(i32::MAX as u32) as i32;
    let fh = frame_h.min(i32::MAX as u32) as i32;
    let x0 = sel.x.clamp(0, fw);
    let y0 = sel.y.clamp(0, fh);
    let x1 = sel.x.saturating_add(sel.w).clamp(0, fw);
    let y1 = sel.y.saturating_add(sel.h).clamp(0, fh);
    let w = x1 - x0;
    let h = y1 - y0;
    (w > 0 && h > 0).then_some(PixelRect { x: x0, y: y0, w, h })
}

/// Crops a sub-rectangle from a premultiplied BGRA `Pixels` frame.
pub fn crop_pixels(frame: &Pixels, sel: PixelRect) -> Option<Pixels> {
    let b = clamp_crop_bounds(sel, frame.w, frame.h)?;
    let src_stride = (frame.w as usize).checked_mul(4)?;
    let expected = src_stride.checked_mul(frame.h as usize)?;
    if frame.bgra.len() < expected {
        return None;
    }
    let dst_w = b.w as usize;
    let dst_h = b.h as usize;
    let dst_stride = dst_w.checked_mul(4)?;
    let mut bgra = vec![0u8; dst_stride.checked_mul(dst_h)?];
    for row in 0..dst_h {
        let sy = (b.y as usize) + row;
        let src_off = sy * src_stride + (b.x as usize) * 4;
        let dst_off = row * dst_stride;
        bgra[dst_off..dst_off + dst_stride].copy_from_slice(&frame.bgra[src_off..src_off + dst_stride]);
    }
    Some(Pixels { w: b.w as u32, h: b.h as u32, bgra })
}

/// Positions the eyedropper loupe panel near the cursor while flipping and clamping inside screen bounds.
#[allow(clippy::too_many_arguments)]
pub fn clamp_loupe_origin(cursor_x: i32, cursor_y: i32, panel_w: i32, panel_h: i32, screen_w: i32, screen_h: i32, offset: i32, margin: i32) -> (i32, i32) {
    let safe_margin = margin.max(0);
    let max_x = screen_w.saturating_sub(panel_w).saturating_sub(safe_margin);
    let max_y = screen_h.saturating_sub(panel_h).saturating_sub(safe_margin);

    let mut x = cursor_x.saturating_add(offset);
    if x > max_x {
        x = cursor_x.saturating_sub(offset).saturating_sub(panel_w);
    }
    let mut y = cursor_y.saturating_add(offset);
    if y > max_y {
        y = cursor_y.saturating_sub(offset).saturating_sub(panel_h);
    }

    let clamped_x = if max_x < safe_margin { 0 } else { x.clamp(safe_margin, max_x) };
    let clamped_y = if max_y < safe_margin { 0 } else { y.clamp(safe_margin, max_y) };
    (clamped_x, clamped_y)
}

/// Builds a ~45%-brightness dimmed BGRA copy of `frame` for zero-flicker OCR backdrop blitting.
pub fn build_dimmed_bgra(frame: &Pixels) -> Vec<u8> {
    let mut out = frame.bgra.clone();
    for px in out.as_chunks_mut::<4>().0 {
        px[0] = ((px[0] as u16 * 116) >> 8) as u8;
        px[1] = ((px[1] as u16 * 116) >> 8) as u8;
        px[2] = ((px[2] as u16 * 116) >> 8) as u8;
        px[3] = 255;
    }
    out
}

const LOUPE_RADIUS: i32 = 7;
const LOUPE_CELLS: i32 = LOUPE_RADIUS * 2 + 1; // 15x15 source pixels
const LOUPE_MAG: i32 = 12; // 12x nearest-neighbor magnification
const LOUPE_PX: i32 = LOUPE_CELLS * LOUPE_MAG; // 180x180 pixels
const PANEL_W: i32 = 256;
const PANEL_H: i32 = 278;
const OCR_MIN_DRAG: i32 = 4;

/// Renders a crisp 12x nearest-neighbor magnified `180x180` BGRA loupe grid centered on `(cx, cy)`
/// with 1px pixel grid hairlines and a high-contrast dual-stroke center crosshair.
pub fn build_loupe_bgra(frame: &Pixels, cx: i32, cy: i32) -> Vec<u8> {
    let dim = LOUPE_PX as usize;
    let mut out = vec![255u8; dim * dim * 4];
    for gy in 0..LOUPE_CELLS {
        let sy = cy + gy - LOUPE_RADIUS;
        for gx in 0..LOUPE_CELLS {
            let sx = cx + gx - LOUPE_RADIUS;
            let (r, g, b) = if sx >= 0 && sy >= 0 { ocr::sample_pixel(frame, sx as u32, sy as u32).unwrap_or_else(|| checker_rgb(gx, gy)) } else { checker_rgb(gx, gy) };
            // Subtle pixel grid line tone contrasting with the cell color.
            let luma = (r as u16 * 77 + g as u16 * 150 + b as u16 * 29) >> 8;
            let grid_rgb = if luma > 128 { (r.saturating_sub(28), g.saturating_sub(28), b.saturating_sub(28)) } else { (r.saturating_add(24), g.saturating_add(24), b.saturating_add(24)) };

            let base_x = (gx * LOUPE_MAG) as usize;
            let base_y = (gy * LOUPE_MAG) as usize;
            let is_center = gx == LOUPE_RADIUS && gy == LOUPE_RADIUS;
            for py in 0..LOUPE_MAG as usize {
                let row_off = (base_y + py) * dim;
                for px in 0..LOUPE_MAG as usize {
                    let (cr, cg, cb) = if is_center && (px == 0 || py == 0 || px == (LOUPE_MAG as usize - 1) || py == (LOUPE_MAG as usize - 1)) {
                        (18, 18, 22)
                    } else if is_center && (px == 1 || py == 1 || px == (LOUPE_MAG as usize - 2) || py == (LOUPE_MAG as usize - 2)) {
                        (255, 255, 255)
                    } else if px == 0 || py == 0 {
                        grid_rgb
                    } else {
                        (r, g, b)
                    };
                    let idx = (row_off + base_x + px) * 4;
                    out[idx] = cb;
                    out[idx + 1] = cg;
                    out[idx + 2] = cr;
                    out[idx + 3] = 255;
                }
            }
        }
    }
    out
}

fn checker_rgb(gx: i32, gy: i32) -> (u8, u8, u8) {
    if (gx + gy) & 1 == 0 {
        (36, 39, 46)
    } else {
        (26, 28, 34)
    }
}

#[inline]
fn rgb_ref(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF((r as u32) | ((g as u32) << 8) | ((b as u32) << 16))
}

#[inline]
fn lparam_xy(l: LPARAM) -> (i32, i32) {
    ((l.0 & 0xFFFF) as i16 as i32, ((l.0 >> 16) & 0xFFFF) as i16 as i32)
}

fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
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

struct BrushGuard(HBRUSH);
impl Drop for BrushGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = DeleteObject(self.0.into());
            }
        }
    }
}

struct PenGuard(HPEN);
impl Drop for PenGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = DeleteObject(self.0.into());
            }
        }
    }
}

struct FontGuard(HFONT);
impl Drop for FontGuard {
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

struct WindowGuard(HWND);
impl Drop for WindowGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() && unsafe { IsWindow(Some(self.0)).as_bool() } {
            unsafe {
                let _ = DestroyWindow(self.0);
            }
        }
    }
}

static CAPTURE_ACTIVE: AtomicBool = AtomicBool::new(false);
static CLASS_ONCE: Once = Once::new();
const CLASS_NAME: PCWSTR = w!("SheenCaptureOverlay");

struct ActiveGuard;
impl Drop for ActiveGuard {
    fn drop(&mut self) {
        CAPTURE_ACTIVE.store(false, Ordering::SeqCst);
    }
}

fn create_ddb(screen_dc: HDC, w: i32, h: i32, bgra: &[u8]) -> Option<BitmapGuard> {
    unsafe {
        let bmp = BitmapGuard(CreateCompatibleBitmap(screen_dc, w, h));
        if bmp.0.is_invalid() {
            return None;
        }
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() },
            ..Default::default()
        };
        let rows = SetDIBits(Some(screen_dc), bmp.0, 0, h as u32, bgra.as_ptr() as *const c_void, &bi, DIB_RGB_COLORS);
        (rows > 0).then_some(bmp)
    }
}

fn create_ui_font(height: i32, bold: bool, mono: bool) -> FontGuard {
    let face = if mono { w!("Consolas") } else { w!("Segoe UI") };
    unsafe {
        FontGuard(CreateFontW(
            -height,
            0,
            0,
            0,
            if bold { FW_SEMIBOLD.0 as i32 } else { FW_NORMAL.0 as i32 },
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            PROOF_QUALITY,
            (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
            face,
        ))
    }
}

enum OverlayResult {
    Cancelled,
    OcrRect(PixelRect),
    Picked(ColorCodes, bool),
}

struct OverlayState {
    mode: CaptureMode,
    frame: Pixels,
    vw: i32,
    vh: i32,
    // Drop order: SelectGuard restores the previous bitmap BEFORE BitmapGuard/MemDcGuard drop.
    _orig_sel: SelectGuard,
    _orig_bmp: BitmapGuard,
    orig_dc: MemDcGuard,
    dim_dc: Option<(SelectGuard, BitmapGuard, MemDcGuard)>,
    _back_sel: SelectGuard,
    _back_bmp: BitmapGuard,
    back_dc: MemDcGuard,
    font_bold: FontGuard,
    font_mono: FontGuard,
    font_small: FontGuard,
    cursor: (i32, i32),
    drag_start: Option<(i32, i32)>,
    shift_held: bool,
    result: OverlayResult,
    finished: bool,
}

impl OverlayState {
    fn finish(&mut self, hwnd: HWND, res: OverlayResult) {
        if self.finished {
            return;
        }
        self.finished = true;
        self.result = res;
        unsafe {
            let _ = ReleaseCapture();
            let _ = DestroyWindow(hwnd);
            PostQuitMessage(0);
        }
    }

    fn paint(&mut self, hwnd: HWND) {
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let paint_dc = BeginPaint(hwnd, &mut ps);
            if paint_dc.is_invalid() {
                return;
            }
            let dc = self.back_dc.0;

            match self.mode {
                CaptureMode::Ocr => self.paint_ocr(dc),
                CaptureMode::Eyedropper => self.paint_eyedropper(dc),
            }

            let _ = BitBlt(paint_dc, 0, 0, self.vw, self.vh, Some(dc), 0, 0, SRCCOPY);
            let _ = EndPaint(hwnd, &ps);
        }
    }

    unsafe fn paint_ocr(&self, dc: HDC) {
        if let Some((_, _, dim_dc)) = &self.dim_dc {
            let _ = BitBlt(dc, 0, 0, self.vw, self.vh, Some(dim_dc.0), 0, 0, SRCCOPY);
        } else {
            let _ = BitBlt(dc, 0, 0, self.vw, self.vh, Some(self.orig_dc.0), 0, 0, SRCCOPY);
        }

        if let Some(start) = self.drag_start {
            let sel = normalize_selection(start, self.cursor);
            if let Some(b) = clamp_crop_bounds(sel, self.frame.w, self.frame.h) {
                let _ = BitBlt(dc, b.x, b.y, b.w, b.h, Some(self.orig_dc.0), b.x, b.y, SRCCOPY);
                let pen = PenGuard(CreatePen(PS_SOLID, 2, rgb_ref(122, 162, 247)));
                let _p = SelectGuard { dc, old: SelectObject(dc, pen.0.into()) };
                let _b = SelectGuard { dc, old: SelectObject(dc, GetStockObject(NULL_BRUSH)) };
                let _ = RoundRect(dc, b.x, b.y, b.x + b.w, b.y + b.h, 4, 4);

                // Size badge above or below selection.
                let badge = format!("{} × {}", b.w, b.h);
                let bw = 96;
                let bh = 24;
                let bx = b.x.clamp(12, (self.vw - bw - 12).max(12));
                let by = if b.y >= bh + 12 { b.y - bh - 6 } else { (b.y + b.h + 6).min(self.vh - bh - 12).max(12) };
                self.draw_pill_text(dc, PixelRect { x: bx, y: by, w: bw, h: bh }, &badge, self.font_mono.0, rgb_ref(240, 244, 255));
            }
        }

        let hint = tr("Drag to capture text · Esc to cancel");
        let hw = 310.min((self.vw - 24).max(160));
        let hx = (self.vw - hw) / 2;
        self.draw_pill_text(dc, PixelRect { x: hx, y: 18, w: hw, h: 32 }, hint, self.font_bold.0, rgb_ref(236, 240, 248));
    }

    unsafe fn paint_eyedropper(&self, dc: HDC) {
        let _ = BitBlt(dc, 0, 0, self.vw, self.vh, Some(self.orig_dc.0), 0, 0, SRCCOPY);

        let cx = self.cursor.0.clamp(0, (self.vw - 1).max(0));
        let cy = self.cursor.1.clamp(0, (self.vh - 1).max(0));
        let (r, g, b) = ocr::sample_pixel(&self.frame, cx as u32, cy as u32).unwrap_or((0, 0, 0));
        let codes = ocr::format_color_codes(r, g, b);

        let (px, py) = clamp_loupe_origin(cx, cy, PANEL_W, PANEL_H, self.vw, self.vh, 22, 12);

        // Dark floating card with subtle rim.
        let card_bg = BrushGuard(CreateSolidBrush(rgb_ref(20, 22, 28)));
        let card_pen = PenGuard(CreatePen(PS_SOLID, 1, rgb_ref(72, 78, 94)));
        {
            let _b = SelectGuard { dc, old: SelectObject(dc, card_bg.0.into()) };
            let _p = SelectGuard { dc, old: SelectObject(dc, card_pen.0.into()) };
            let _ = RoundRect(dc, px, py, px + PANEL_W, py + PANEL_H, 16, 16);
        }

        // 12x nearest-neighbor magnified pixel grid loupe (15x15 cells * 12 = 180x180).
        let lx = px + (PANEL_W - LOUPE_PX) / 2;
        let ly = py + 12;
        let loupe_bgra = build_loupe_bgra(&self.frame, cx, cy);
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: LOUPE_PX, biHeight: -LOUPE_PX, biPlanes: 1, biBitCount: 32, ..Default::default() },
            ..Default::default()
        };
        let _ = SetDIBitsToDevice(dc, lx, ly, LOUPE_PX as u32, LOUPE_PX as u32, 0, 0, 0, LOUPE_PX as u32, loupe_bgra.as_ptr() as *const c_void, &bi, DIB_RGB_COLORS);
        let frame_br = BrushGuard(CreateSolidBrush(rgb_ref(92, 98, 118)));
        let lrc = RECT { left: lx - 1, top: ly - 1, right: lx + LOUPE_PX + 1, bottom: ly + LOUPE_PX + 1 };
        let _ = FrameRect(dc, &lrc, frame_br.0);

        // Swatch + HEX / RGB / OKLCH readouts.
        let info_y = ly + LOUPE_PX + 10;
        let sw_rc = RECT { left: px + 14, top: info_y + 2, right: px + 54, bottom: info_y + 42 };
        let sw_br = BrushGuard(CreateSolidBrush(rgb_ref(r, g, b)));
        let _ = FillRect(dc, &sw_rc, sw_br.0);
        let _ = FrameRect(dc, &sw_rc, frame_br.0);

        let tx = px + 64;
        let tw = PANEL_W - 76;
        SetBkMode(dc, TRANSPARENT);

        let hex_line = if self.shift_held { format!("{} · OKLCH", codes.hex) } else { codes.hex };
        self.draw_text(dc, PixelRect { x: tx, y: info_y, w: tw, h: 18 }, &hex_line, self.font_bold.0, rgb_ref(244, 246, 252), DT_LEFT);
        self.draw_text(dc, PixelRect { x: tx, y: info_y + 18, w: tw, h: 16 }, &codes.rgb, self.font_mono.0, rgb_ref(180, 188, 206), DT_LEFT);
        self.draw_text(dc, PixelRect { x: tx, y: info_y + 34, w: tw, h: 16 }, &codes.oklch, self.font_mono.0, rgb_ref(128, 172, 248), DT_LEFT);

        let hint = tr("Click HEX · Shift+Click OKLCH · Esc");
        self.draw_text(dc, PixelRect { x: px + 10, y: py + PANEL_H - 22, w: PANEL_W - 20, h: 16 }, hint, self.font_small.0, rgb_ref(138, 146, 166), DT_CENTER);
    }

    unsafe fn draw_pill_text(&self, dc: HDC, r: PixelRect, text: &str, font: HFONT, fg: COLORREF) {
        let bg = BrushGuard(CreateSolidBrush(rgb_ref(20, 22, 28)));
        let pen = PenGuard(CreatePen(PS_SOLID, 1, rgb_ref(76, 82, 98)));
        {
            let _b = SelectGuard { dc, old: SelectObject(dc, bg.0.into()) };
            let _p = SelectGuard { dc, old: SelectObject(dc, pen.0.into()) };
            let _ = RoundRect(dc, r.x, r.y, r.x + r.w, r.y + r.h, 14, 14);
        }
        SetBkMode(dc, TRANSPARENT);
        self.draw_text(dc, PixelRect { x: r.x + 8, y: r.y, w: r.w - 16, h: r.h }, text, font, fg, DT_CENTER);
    }

    unsafe fn draw_text(&self, dc: HDC, r: PixelRect, text: &str, font: HFONT, fg: COLORREF, align: windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT) {
        let _f = SelectGuard { dc, old: SelectObject(dc, font.into()) };
        SetTextColor(dc, fg);
        let mut wide = utf16(text);
        let mut rc = RECT { left: r.x, top: r.y, right: r.x + r.w, bottom: r.y + r.h };
        let _ = DrawTextW(dc, &mut wide, &mut rc, align | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = lparam.0 as *const CREATESTRUCTW;
        if !cs.is_null() {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, (*cs).lpCreateParams as isize);
        }
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut OverlayState;
    if msg == WM_NCDESTROY {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let st = &mut *ptr;
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            st.paint(hwnd);
            LRESULT(0)
        }
        WM_CLOSE => {
            st.finish(hwnd, OverlayResult::Cancelled);
            LRESULT(0)
        }
        WM_DESTROY => {
            if !st.finished {
                st.finished = true;
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            if st.drag_start.take().is_some() {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            if wparam.0 as u16 == VK_ESCAPE.0 {
                st.finish(hwnd, OverlayResult::Cancelled);
                return LRESULT(0);
            }
            if wparam.0 as u16 == VK_SHIFT.0 && !st.shift_held {
                st.shift_held = true;
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_KEYUP | WM_SYSKEYUP => {
            if wparam.0 as u16 == VK_SHIFT.0 {
                let down = GetKeyState(VK_SHIFT.0 as i32) < 0;
                if st.shift_held != down {
                    st.shift_held = down;
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_RBUTTONDOWN | WM_RBUTTONUP => {
            st.finish(hwnd, OverlayResult::Cancelled);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            st.cursor = lparam_xy(lparam);
            st.shift_held = (wparam.0 & MK_SHIFT.0 as usize) != 0 || GetKeyState(VK_SHIFT.0 as i32) < 0;
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let pt = lparam_xy(lparam);
            st.cursor = pt;
            let shift = (wparam.0 & MK_SHIFT.0 as usize) != 0 || GetKeyState(VK_SHIFT.0 as i32) < 0;
            st.shift_held = shift;
            match st.mode {
                CaptureMode::Ocr => {
                    st.drag_start = Some(pt);
                    SetCapture(hwnd);
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                CaptureMode::Eyedropper => {
                    let cx = pt.0.clamp(0, (st.vw - 1).max(0)) as u32;
                    let cy = pt.1.clamp(0, (st.vh - 1).max(0)) as u32;
                    if let Some((r, g, b)) = ocr::sample_pixel(&st.frame, cx, cy) {
                        st.finish(hwnd, OverlayResult::Picked(ocr::format_color_codes(r, g, b), shift));
                    } else {
                        st.finish(hwnd, OverlayResult::Cancelled);
                    }
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if st.mode == CaptureMode::Ocr {
                if let Some(start) = st.drag_start.take() {
                    let _ = ReleaseCapture();
                    let sel = normalize_selection(start, lparam_xy(lparam));
                    if sel.w >= OCR_MIN_DRAG && sel.h >= OCR_MIN_DRAG {
                        st.finish(hwnd, OverlayResult::OcrRect(sel));
                    } else {
                        st.finish(hwnd, OverlayResult::Cancelled);
                    }
                }
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Captures the virtual desktop into a frozen frame and runs an interactive topmost GDI overlay.
///
/// Designed to run on a dedicated worker thread so the main UI loop never blocks.
#[allow(dead_code)] // Invoked by Stage 3 hub integration
pub fn run_capture(mode: CaptureMode) -> CaptureOutcome {
    if CAPTURE_ACTIVE.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() {
        return CaptureOutcome::Cancelled;
    }
    let _active = ActiveGuard;

    let (vx, vy, vw, vh) = unsafe { (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN), GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN)) };
    if vw <= 0 || vh <= 0 {
        return CaptureOutcome::Cancelled;
    }

    let Ok(frame) = ocr::capture_screen_region(vx, vy, vw, vh) else {
        return CaptureOutcome::Cancelled;
    };

    let (orig_dc, orig_bmp, orig_sel, dim_dc, back_dc, back_bmp, back_sel) = unsafe {
        let screen_dc = ScreenDcGuard(GetDC(None));
        if screen_dc.0.is_invalid() {
            return CaptureOutcome::Cancelled;
        }
        let Some(orig_bmp) = create_ddb(screen_dc.0, vw, vh, &frame.bgra) else {
            return CaptureOutcome::Cancelled;
        };
        let orig_dc = MemDcGuard(CreateCompatibleDC(Some(screen_dc.0)));
        if orig_dc.0.is_invalid() {
            return CaptureOutcome::Cancelled;
        }
        let orig_old = SelectObject(orig_dc.0, orig_bmp.0.into());
        if orig_old.is_invalid() {
            return CaptureOutcome::Cancelled;
        }
        let orig_sel = SelectGuard { dc: orig_dc.0, old: orig_old };

        let dim_dc = if mode == CaptureMode::Ocr {
            let dimmed = build_dimmed_bgra(&frame);
            let Some(dbmp) = create_ddb(screen_dc.0, vw, vh, &dimmed) else {
                return CaptureOutcome::Cancelled;
            };
            let ddc = MemDcGuard(CreateCompatibleDC(Some(screen_dc.0)));
            if ddc.0.is_invalid() {
                return CaptureOutcome::Cancelled;
            }
            let dold = SelectObject(ddc.0, dbmp.0.into());
            if dold.is_invalid() {
                return CaptureOutcome::Cancelled;
            }
            let ddc_raw = ddc.0;
            Some((SelectGuard { dc: ddc_raw, old: dold }, dbmp, ddc))
        } else {
            None
        };

        let back_dc = MemDcGuard(CreateCompatibleDC(Some(screen_dc.0)));
        let back_bmp = BitmapGuard(CreateCompatibleBitmap(screen_dc.0, vw, vh));
        if back_dc.0.is_invalid() || back_bmp.0.is_invalid() {
            return CaptureOutcome::Cancelled;
        }
        let back_old = SelectObject(back_dc.0, back_bmp.0.into());
        if back_old.is_invalid() {
            return CaptureOutcome::Cancelled;
        }
        let back_sel = SelectGuard { dc: back_dc.0, old: back_old };
        (orig_dc, orig_bmp, orig_sel, dim_dc, back_dc, back_bmp, back_sel)
    };

    let Ok(hinst) = (unsafe { GetModuleHandleW(None) }) else {
        return CaptureOutcome::Cancelled;
    };
    CLASS_ONCE.call_once(|| unsafe {
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst.into(),
            hCursor: LoadCursorW(None, IDC_CROSS).unwrap_or_default(),
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
    });

    let mut cursor_pt = POINT::default();
    let _ = unsafe { GetCursorPos(&mut cursor_pt) };
    let initial_cursor = (cursor_pt.x - vx, cursor_pt.y - vy);

    let mut overlay = Box::new(OverlayState {
        mode,
        frame,
        vw,
        vh,
        _orig_sel: orig_sel,
        _orig_bmp: orig_bmp,
        orig_dc,
        dim_dc,
        _back_sel: back_sel,
        _back_bmp: back_bmp,
        back_dc,
        font_bold: create_ui_font(14, true, false),
        font_mono: create_ui_font(12, false, true),
        font_small: create_ui_font(11, false, false),
        cursor: initial_cursor,
        drag_start: None,
        shift_held: unsafe { GetKeyState(VK_SHIFT.0 as i32) < 0 },
        result: OverlayResult::Cancelled,
        finished: false,
    });

    let state_ptr = (&mut *overlay) as *mut OverlayState as *const c_void;
    let Ok(hwnd) =
        (unsafe { CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW, CLASS_NAME, w!("Sheen Capture"), WS_POPUP | WS_VISIBLE, vx, vy, vw, vh, None, None, Some(hinst.into()), Some(state_ptr)) })
    else {
        return CaptureOutcome::Cancelled;
    };
    let _win_guard = WindowGuard(hwnd);

    unsafe {
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
        let _ = InvalidateRect(Some(hwnd), None, false);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    // Ensure the overlay window is completely gone before running OCR.
    drop(_win_guard);

    match overlay.result {
        OverlayResult::Cancelled => CaptureOutcome::Cancelled,
        OverlayResult::Picked(codes, oklch) => CaptureOutcome::Color(codes, oklch),
        OverlayResult::OcrRect(sel) => {
            let Some(cropped) = crop_pixels(&overlay.frame, sel) else {
                return CaptureOutcome::Cancelled;
            };
            match ocr::recognize_pixels(&cropped) {
                Ok(res) => CaptureOutcome::OcrText(res.text),
                Err(_) => CaptureOutcome::Cancelled,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_selection_handles_all_four_drag_directions_and_zero_area() {
        assert_eq!(normalize_selection((10, 20), (110, 80)), PixelRect { x: 10, y: 20, w: 100, h: 60 });
        assert_eq!(normalize_selection((110, 80), (10, 20)), PixelRect { x: 10, y: 20, w: 100, h: 60 });
        assert_eq!(normalize_selection((110, 20), (10, 80)), PixelRect { x: 10, y: 20, w: 100, h: 60 });
        assert_eq!(normalize_selection((10, 80), (110, 20)), PixelRect { x: 10, y: 20, w: 100, h: 60 });
        assert_eq!(normalize_selection((-50, -20), (-10, 30)), PixelRect { x: -50, y: -20, w: 40, h: 50 });
        assert_eq!(normalize_selection((42, 42), (42, 42)), PixelRect { x: 42, y: 42, w: 0, h: 0 });
    }

    #[test]
    fn clamp_crop_bounds_and_crop_pixels_handle_edges_and_empty_regions() {
        assert_eq!(clamp_crop_bounds(PixelRect { x: -10, y: -5, w: 30, h: 20 }, 100, 100), Some(PixelRect { x: 0, y: 0, w: 20, h: 15 }));
        assert_eq!(clamp_crop_bounds(PixelRect { x: 80, y: 90, w: 50, h: 50 }, 100, 100), Some(PixelRect { x: 80, y: 90, w: 20, h: 10 }));
        assert_eq!(clamp_crop_bounds(PixelRect { x: 100, y: 10, w: 20, h: 20 }, 100, 100), None);
        assert_eq!(clamp_crop_bounds(PixelRect { x: 10, y: 10, w: 0, h: 20 }, 100, 100), None);
        assert_eq!(clamp_crop_bounds(PixelRect { x: 0, y: 0, w: 10, h: 10 }, 0, 100), None);

        // 4x3 frame where pixel (x, y) stores BGRA = (x, y, x + y, 255)
        let mut bgra = Vec::with_capacity(4 * 3 * 4);
        for y in 0..3u8 {
            for x in 0..4u8 {
                bgra.extend_from_slice(&[x, y, x + y, 255]);
            }
        }
        let frame = Pixels { w: 4, h: 3, bgra };
        let cropped = crop_pixels(&frame, PixelRect { x: 1, y: 1, w: 2, h: 2 }).expect("valid crop");
        assert_eq!((cropped.w, cropped.h), (2, 2));
        // Top-left of crop is (1,1) -> BGRA(1,1,2,255), bottom-right is (2,2) -> BGRA(2,2,4,255)
        assert_eq!(&cropped.bgra[0..4], &[1, 1, 2, 255]);
        assert_eq!(&cropped.bgra[12..16], &[2, 2, 4, 255]);
    }

    #[test]
    fn clamp_loupe_origin_flips_and_clamps_near_all_screen_edges() {
        let (pw, ph, sw, sh, off, mar) = (256, 278, 1920, 1080, 22, 12);
        // Center of screen: placed bottom-right of cursor.
        assert_eq!(clamp_loupe_origin(500, 400, pw, ph, sw, sh, off, mar), (522, 422));
        // Near right edge: flips to left of cursor.
        let (rx, ry) = clamp_loupe_origin(1880, 400, pw, ph, sw, sh, off, mar);
        assert_eq!(rx, 1880 - off - pw);
        assert_eq!(ry, 422);
        assert!(rx >= mar && rx + pw <= sw - mar);
        // Near bottom-right corner: flips both left and above cursor.
        let (bx, by) = clamp_loupe_origin(1915, 1075, pw, ph, sw, sh, off, mar);
        assert!(bx >= mar && bx + pw <= sw - mar);
        assert!(by >= mar && by + ph <= sh - mar);
        // Near top-left corner: stays clamped within margin.
        let (tx, ty) = clamp_loupe_origin(0, 0, pw, ph, sw, sh, off, mar);
        assert_eq!((tx, ty), (22, 22));
        // Tiny screen smaller than panel degrades safely to (0, 0) without panicking.
        assert_eq!(clamp_loupe_origin(10, 10, pw, ph, 100, 100, off, mar), (0, 0));
    }

    #[test]
    fn build_loupe_and_dimmed_bgra_preserve_dimensions_and_center_crosshair() {
        let frame = Pixels { w: 4, h: 4, bgra: [200, 150, 100, 255].repeat(16) };
        let dim = build_dimmed_bgra(&frame);
        assert_eq!(dim.len(), frame.bgra.len());
        assert!(dim[0] < frame.bgra[0] && dim[3] == 255);

        let loupe = build_loupe_bgra(&frame, 2, 2);
        assert_eq!(loupe.len(), (LOUPE_PX * LOUPE_PX * 4) as usize);
        // Inner interior of the center magnified cell (7*12 + 4, 7*12 + 4) matches sampled pixel BGRA(200,150,100,255).
        let cx = (LOUPE_RADIUS * LOUPE_MAG + 4) as usize;
        let cy = (LOUPE_RADIUS * LOUPE_MAG + 4) as usize;
        let idx = (cy * LOUPE_PX as usize + cx) * 4;
        assert_eq!(&loupe[idx..idx + 4], &[200, 150, 100, 255]);
        // Outer border of center cell (7*12, 7*12) is the dark crosshair outline.
        let bx = (LOUPE_RADIUS * LOUPE_MAG) as usize;
        let by = (LOUPE_RADIUS * LOUPE_MAG) as usize;
        let bidx = (by * LOUPE_PX as usize + bx) * 4;
        assert_eq!(&loupe[bidx..bidx + 4], &[22, 18, 18, 255]);
    }
}
