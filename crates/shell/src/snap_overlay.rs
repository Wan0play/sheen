//! Smoked-glass drag-to-snap zone overlay, focus spotlight dimmer, and live PiP card.
#![allow(dead_code)]

use crate::ui::g;
use sheen_compose::glass::fade;
use sheen_compose::parts::Lens;
use sheen_compose::thumbs::{SrcCrop, ThumbRequest};
use sheen_compose::{Align, Backdrop, Gfx, Glass, GlassStyle, Layer, Shape, TextStyle, Thumbs};
use sheen_core::color::{Color, Palette};
use sheen_core::geom::concentric_radius;
use sheen_core::i18n::tr;
use sheen_core::tiling::{drag_zones_for_monitor, hit_drag_zones, DragZone};
use sheen_core::{rect, Rect};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::OnceLock;
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::ContainerVisual;
use windows::UI::Composition::Desktop::DesktopWindowTarget;

const SNAP_CLASS: PCWSTR = w!("SheenSnapZoneOverlay");
const DIM_CLASS: PCWSTR = w!("SheenFocusDimmer");
const PIP_CLASS: PCWSTR = w!("SheenLivePipCard");

const SNAP_GAP_DIP: f32 = 10.0;
const SNAP_SPAN_MARGIN_DIP: f32 = 22.0;
const SNAP_RADIUS_DIP: f32 = 16.0;

const DIM_ALPHA_MIN: f32 = 0.10;
const DIM_ALPHA_MAX: f32 = 0.55;
const DIM_ALPHA_DEFAULT: f32 = 0.28;

const PIP_DEFAULT_W_DIP: f32 = 360.0;
const PIP_DEFAULT_H_DIP: f32 = 228.0;
const PIP_MIN_W_DIP: f32 = 220.0;
const PIP_MIN_H_DIP: f32 = 148.0;
const PIP_MARGIN_DIP: f32 = 20.0;
const PIP_HEADER_DIP: f32 = 26.0;
const PIP_PAD_DIP: f32 = 6.0;
const PIP_OUTER_R_DIP: f32 = 16.0;
const PIP_CLOSE_SIZE_DIP: f32 = 20.0;
const PIP_RESIZE_ZONE_DIP: f32 = 18.0;
const PIP_DRAG_THRESHOLD_PX: f32 = 5.0;

fn safe_scale(scale: f32) -> f32 {
    if scale.is_finite() && scale > 0.0 {
        scale.clamp(0.5, 4.0)
    } else {
        1.0
    }
}

/// Clamps focus dimmer opacity to the valid `[0.10..=0.55]` range.
pub fn clamp_dim_alpha(alpha: f32) -> f32 {
    if alpha.is_finite() {
        alpha.clamp(DIM_ALPHA_MIN, DIM_ALPHA_MAX)
    } else {
        DIM_ALPHA_DEFAULT
    }
}

fn snap_is_composite(zones: &[DragZone], idx: usize) -> bool {
    let r = zones[idx].rect;
    let area = r.w.max(0.0) * r.h.max(0.0);
    if area <= 0.0 {
        return false;
    }
    let mut overlaps = Vec::new();
    for (j, other) in zones.iter().enumerate() {
        if j == idx {
            continue;
        }
        let o = other.rect;
        let o_area = o.w.max(0.0) * o.h.max(0.0);
        if o_area <= 0.0 {
            continue;
        }
        let contains = o.x >= r.x - 1.0 && o.y >= r.y - 1.0 && o.right() <= r.right() + 1.0 && o.bottom() <= r.bottom() + 1.0 && area > o_area + 1.0;
        if contains {
            return true;
        }
        let ix = r.right().min(o.right()) - r.x.max(o.x);
        let iy = r.bottom().min(o.bottom()) - r.y.max(o.y);
        if ix > 1.0 && iy > 1.0 {
            overlaps.push(j);
        }
    }
    for a in 0..overlaps.len() {
        for b in (a + 1)..overlaps.len() {
            let ra = zones[overlaps[a]].rect;
            let rb = zones[overlaps[b]].rect;
            let ix = ra.right().min(rb.right()) - ra.x.max(rb.x);
            let iy = ra.bottom().min(rb.bottom()) - ra.y.max(rb.y);
            if !(ix > 1.0 && iy > 1.0) {
                return true;
            }
        }
    }
    false
}

/// Pure hit/span state machine for [`SnapZoneOverlay`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SnapZoneState {
    pub work: Rect,
    pub scale: f32,
    pub span_margin: f32,
    pub zones: Vec<DragZone>,
    pub active_indices: Vec<usize>,
    pub active_rect: Option<Rect>,
    pub visible: bool,
}

impl SnapZoneState {
    pub fn show_for_monitor(&mut self, work: Rect, scale: f32) {
        let s = safe_scale(scale);
        let gap = (SNAP_GAP_DIP * s).round();
        self.work = work;
        self.scale = s;
        self.span_margin = (SNAP_SPAN_MARGIN_DIP * s).round();
        self.zones = drag_zones_for_monitor(work, gap);
        self.active_indices.clear();
        self.active_rect = None;
        self.visible = work.w > 0.0 && work.h > 0.0 && !self.zones.is_empty();
    }

    /// Updates cursor position (in screen pixels). Returns `(state_changed, hovered_target_rect)`.
    pub fn update_cursor(&mut self, pt: (f32, f32)) -> (bool, Option<Rect>) {
        if !self.visible {
            return (false, None);
        }
        let hit = hit_drag_zones(&self.zones, pt, self.span_margin);
        let (next_indices, next_rect) = match hit {
            Some((ids, r)) => (ids, Some(r)),
            None => (Vec::new(), None),
        };
        let changed = next_indices != self.active_indices || next_rect != self.active_rect;
        if changed {
            self.active_indices = next_indices;
            self.active_rect = next_rect;
        }
        (changed, self.active_rect)
    }

    pub fn hide(&mut self) -> Option<Rect> {
        let out = self.active_rect.take();
        self.active_indices.clear();
        self.visible = false;
        out
    }

    pub fn active_label(&self) -> Option<String> {
        match self.active_indices.as_slice() {
            [] => None,
            [single] => self.zones.get(*single).map(|z| tr(z.label).to_string()),
            many => {
                // If the union matches a named composite zone (e.g. Left half), prefer that label.
                if let Some(ar) = self.active_rect {
                    if let Some(exact) =
                        self.zones.iter().find(|z| (z.rect.x - ar.x).abs() <= 1.5 && (z.rect.y - ar.y).abs() <= 1.5 && (z.rect.w - ar.w).abs() <= 1.5 && (z.rect.h - ar.h).abs() <= 1.5)
                    {
                        return Some(tr(exact.label).to_string());
                    }
                }
                let parts: Vec<&str> = many.iter().filter_map(|&i| self.zones.get(i).map(|z| tr(z.label))).collect();
                (!parts.is_empty()).then(|| parts.join(" + "))
            }
        }
    }
}

unsafe extern "system" fn snap_wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
            _ => DefWindowProcW(h, m, w, l),
        }
    }
}

fn ensure_snap_class() -> bool {
    static REG: OnceLock<bool> = OnceLock::new();
    *REG.get_or_init(|| unsafe {
        let Ok(hi) = GetModuleHandleW(None) else {
            return false;
        };
        let wc = WNDCLASSW { lpfnWndProc: Some(snap_wndproc), hInstance: hi.into(), lpszClassName: SNAP_CLASS, ..Default::default() };
        RegisterClassW(&wc) != 0 || GetLastError() == ERROR_CLASS_ALREADY_EXISTS
    })
}

struct SnapWin {
    _target: DesktopWindowTarget,
    root: ContainerVisual,
    layer: Layer,
    hwnd: HWND,
}

impl Drop for SnapWin {
    fn drop(&mut self) {
        if !self.hwnd.is_invalid() {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
                let _ = DestroyWindow(self.hwnd);
            }
            self.hwnd = HWND::default();
        }
    }
}

/// Click-through topmost DirectComposition smoked-glass drag-to-snap zone overlay.
pub struct SnapZoneOverlay {
    gfx: Rc<Gfx>,
    state: SnapZoneState,
    pal: Palette,
    win: Option<SnapWin>,
}

impl SnapZoneOverlay {
    pub fn new(gfx: &Rc<Gfx>) -> Self {
        Self { gfx: gfx.clone(), state: SnapZoneState::default(), pal: Palette::new(true, sheen_core::color::rgb(0x7aa2f7), 0.25), win: None }
    }

    pub fn is_visible(&self) -> bool {
        self.state.visible
    }

    pub fn active_rect(&self) -> Option<Rect> {
        self.state.active_rect
    }

    pub fn zones(&self) -> &[DragZone] {
        &self.state.zones
    }

    fn ensure_window(&mut self, work: Rect) -> Result<()> {
        if self.win.is_some() {
            return Ok(());
        }
        if !ensure_snap_class() {
            return Err(Error::from_thread());
        }
        let hi = unsafe { GetModuleHandleW(None)? };
        let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TRANSPARENT | WS_EX_LAYERED;
        let hwnd = unsafe {
            CreateWindowExW(
                ex,
                SNAP_CLASS,
                w!(""),
                WS_POPUP,
                work.x.round() as i32,
                work.y.round() as i32,
                work.w.round().max(1.0) as i32,
                work.h.round().max(1.0) as i32,
                None,
                None,
                Some(hi.into()),
                None,
            )?
        };
        unsafe {
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
            let on = BOOL(1);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_EXCLUDED_FROM_PEEK, &on as *const _ as _, size_of::<BOOL>() as u32);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, &on as *const _ as _, size_of::<BOOL>() as u32);
        }
        let built = (|| -> Result<SnapWin> {
            let c = &self.gfx.compositor;
            let target = unsafe { c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, false)? };
            let root = c.CreateContainerVisual()?;
            target.SetRoot(&root)?;
            let layer = self.gfx.layer()?;
            root.Children()?.InsertAtTop(&layer.visual)?;
            Ok(SnapWin { _target: target, root, layer, hwnd })
        })();
        match built {
            Ok(sw) => {
                self.win = Some(sw);
                Ok(())
            }
            Err(e) => {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                Err(e)
            }
        }
    }

    fn paint(&mut self) {
        let Some(sw) = &self.win else {
            return;
        };
        let work = self.state.work;
        let scale = self.state.scale;
        if work.w <= 0.0 || work.h <= 0.0 {
            return;
        }
        let w_dip = work.w / scale;
        let h_dip = work.h / scale;
        let zones = &self.state.zones;
        let active_indices = &self.state.active_indices;
        let active_rect = self.state.active_rect;
        let active_label = self.state.active_label();
        let pal = self.pal;

        let to_local_dip = |r: Rect| rect((r.x - work.x) / scale, (r.y - work.y) / scale, r.w / scale, r.h / scale);
        let base_fill = if pal.dark { pal.tint.0.alpha(0.30) } else { pal.tint.0.alpha(0.36) };
        let base_stroke = pal.rim.alpha(if pal.dark { 0.28 } else { 0.55 });
        let hi_fill = pal.accent.alpha(if pal.dark { 0.26 } else { 0.22 });
        let hi_stroke = pal.accent.alpha(0.92);
        let sheen = Color::WHITE.alpha(if pal.dark { 0.14 } else { 0.55 });

        let _ = sw.layer.paint(w_dip, h_dip, scale, |p| {
            p.set_dark_glass(pal.dark);
            for (idx, z) in zones.iter().enumerate() {
                if snap_is_composite(zones, idx) {
                    continue;
                }
                let lr = to_local_dip(z.rect);
                let hovered = active_indices.contains(&idx);
                p.fill(lr, SNAP_RADIUS_DIP, if hovered { base_fill.alpha(0.18) } else { base_fill });
                p.stroke(lr, SNAP_RADIUS_DIP, 1.0, base_stroke);
                if active_rect.is_none() {
                    p.text(tr(z.label), lr.inset(12.0, 8.0), TextStyle { size: 13.0, weight: 500, align: Align::Center, color: pal.dim, wrap: false });
                }
            }
            if let Some(ar) = active_rect {
                let lr = to_local_dip(ar);
                p.fill(lr, SNAP_RADIUS_DIP, hi_fill);
                p.stroke(lr, SNAP_RADIUS_DIP, 2.0, hi_stroke);
                let inner = lr.inset(3.0, 3.0);
                p.stroke(inner, concentric_radius(SNAP_RADIUS_DIP, 3.0), 1.0, sheen);
                if let Some(lbl) = active_label.as_deref() {
                    let pill_w = (p.measure(lbl, 13.5, 600) + 28.0).clamp(96.0, (lr.w - 24.0).max(96.0));
                    let pill = lr.center(pill_w, 34.0);
                    p.fill(pill, 17.0, if pal.dark { pal.solid.alpha(0.84) } else { Color::WHITE.alpha(0.88) });
                    p.stroke(pill, 17.0, 1.0, hi_stroke.alpha(0.75));
                    p.text(lbl, pill.inset(10.0, 0.0), TextStyle { size: 13.5, weight: 600, align: Align::Center, color: pal.text, wrap: false });
                }
            }
        });
    }

    pub fn show_for_monitor(&mut self, work: Rect, scale: f32, pal: Palette) {
        self.pal = pal;
        self.state.show_for_monitor(work, scale);
        if !self.state.visible {
            let _ = self.hide();
            return;
        }
        if self.ensure_window(work).is_err() {
            self.state.visible = false;
            return;
        }
        if let Some(sw) = &self.win {
            unsafe {
                let _ = SetWindowPos(
                    sw.hwnd,
                    Some(HWND_TOPMOST),
                    work.x.round() as i32,
                    work.y.round() as i32,
                    work.w.round().max(1.0) as i32,
                    work.h.round().max(1.0) as i32,
                    SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
                );
            }
        }
        self.paint();
        if let Some(sw) = &self.win {
            let _ = fade(&sw.root, Some(0.0), 1.0, Duration::from_millis(110), Duration::ZERO);
        }
    }

    pub fn update_cursor(&mut self, pt: (f32, f32)) -> Option<Rect> {
        let (changed, target) = self.state.update_cursor(pt);
        if changed {
            self.paint();
        }
        target
    }

    pub fn hide(&mut self) -> Option<Rect> {
        let target = self.state.hide();
        if let Some(sw) = &self.win {
            unsafe {
                let _ = ShowWindow(sw.hwnd, SW_HIDE);
            }
        }
        target
    }
}

impl Drop for SnapZoneOverlay {
    fn drop(&mut self) {
        let _ = self.hide();
        self.win = None;
    }
}

// ---------------------------------------------------------------------------
// Focus Spotlight Dimmer
// ---------------------------------------------------------------------------

unsafe extern "system" fn dim_wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
            WM_ERASEBKGND => {
                let hdc = HDC(w.0 as _);
                let mut r = RECT::default();
                if GetClientRect(h, &mut r).is_ok() {
                    let brush = HBRUSH(GetStockObject(BLACK_BRUSH).0);
                    FillRect(hdc, &r, brush);
                }
                LRESULT(1)
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(h, &mut ps);
                let brush = HBRUSH(GetStockObject(BLACK_BRUSH).0);
                FillRect(hdc, &ps.rcPaint, brush);
                let _ = EndPaint(h, &ps);
                LRESULT(0)
            }
            _ => DefWindowProcW(h, m, w, l),
        }
    }
}

fn ensure_dim_class() -> bool {
    static REG: OnceLock<bool> = OnceLock::new();
    *REG.get_or_init(|| unsafe {
        let Ok(hi) = GetModuleHandleW(None) else {
            return false;
        };
        let wc = WNDCLASSW { lpfnWndProc: Some(dim_wndproc), hInstance: hi.into(), hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0), lpszClassName: DIM_CLASS, ..Default::default() };
        RegisterClassW(&wc) != 0 || GetLastError() == ERROR_CLASS_ALREADY_EXISTS
    })
}

fn should_skip_dim_target(fg: HWND) -> bool {
    unsafe {
        if fg.is_invalid() || !IsWindow(Some(fg)).as_bool() || IsIconic(fg).as_bool() {
            return true;
        }
        let mut buf = [0u16; 64];
        let n = GetClassNameW(fg, &mut buf);
        let cls = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
        matches!(cls.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd")
    }
}

/// Lightweight click-through backdrop dimmer placed immediately behind the active foreground window.
pub struct FocusDimmer {
    hwnd: HWND,
    active: bool,
    last_fg: isize,
    last_alpha_u8: u8,
}

impl Default for FocusDimmer {
    fn default() -> Self {
        Self::new()
    }
}

impl FocusDimmer {
    pub fn new() -> Self {
        Self { hwnd: HWND::default(), active: false, last_fg: 0, last_alpha_u8: 0 }
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn hwnd(&self) -> isize {
        self.hwnd.0 as isize
    }

    fn ensure_window(&mut self) -> bool {
        if !self.hwnd.is_invalid() && unsafe { IsWindow(Some(self.hwnd)).as_bool() } {
            return true;
        }
        if !ensure_dim_class() {
            return false;
        }
        let Ok(hi) = (unsafe { GetModuleHandleW(None) }) else {
            return false;
        };
        let (vx, vy, vw, vh) =
            unsafe { (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN), GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1), GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1)) };
        let ex = WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
        let Ok(h) = (unsafe { CreateWindowExW(ex, DIM_CLASS, w!(""), WS_POPUP, vx, vy, vw, vh, None, None, Some(hi.into()), None) }) else {
            return false;
        };
        unsafe {
            let on = BOOL(1);
            let _ = DwmSetWindowAttribute(h, DWMWA_EXCLUDED_FROM_PEEK, &on as *const _ as _, size_of::<BOOL>() as u32);
            let _ = DwmSetWindowAttribute(h, DWMWA_TRANSITIONS_FORCEDISABLED, &on as *const _ as _, size_of::<BOOL>() as u32);
            let _ = SetLayeredWindowAttributes(h, COLORREF(0), 0, LWA_ALPHA);
        }
        self.hwnd = h;
        true
    }

    pub fn hide(&mut self) {
        self.active = false;
        self.last_fg = 0;
        if !self.hwnd.is_invalid() {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }

    pub fn set_active(&mut self, on: bool, fg_hwnd: isize, alpha: f32) {
        if !on || fg_hwnd == 0 || fg_hwnd == self.hwnd() {
            self.hide();
            return;
        }
        let fg = HWND(fg_hwnd as _);
        if should_skip_dim_target(fg) {
            self.hide();
            return;
        }
        if !self.ensure_window() {
            return;
        }
        let a_u8 = (clamp_dim_alpha(alpha) * 255.0).round().clamp(1.0, 255.0) as u8;
        if !self.active || self.last_alpha_u8 != a_u8 {
            unsafe {
                let _ = SetLayeredWindowAttributes(self.hwnd, COLORREF(0), a_u8, LWA_ALPHA);
            }
            self.last_alpha_u8 = a_u8;
        }
        let (vx, vy, vw, vh) =
            unsafe { (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN), GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1), GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1)) };
        unsafe {
            let fg_topmost = WINDOW_EX_STYLE(GetWindowLongW(fg, GWL_EXSTYLE) as u32).contains(WS_EX_TOPMOST);
            let me_topmost = WINDOW_EX_STYLE(GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32).contains(WS_EX_TOPMOST);
            if !fg_topmost && me_topmost {
                let _ = SetWindowPos(self.hwnd, Some(HWND_NOTOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
            }
            let _ = SetWindowPos(self.hwnd, Some(fg), vx, vy, vw, vh, SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW);
        }
        self.active = true;
        self.last_fg = fg_hwnd;
    }
}

impl Drop for FocusDimmer {
    fn drop(&mut self) {
        self.hide();
        if !self.hwnd.is_invalid() {
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
            self.hwnd = HWND::default();
        }
    }
}

// ---------------------------------------------------------------------------
// Floating Live Glass PiP Card
// ---------------------------------------------------------------------------

/// Default floating PiP card placement in physical screen pixels (bottom-right of `work`).
pub fn pip_default_rect(work: Rect, scale: f32) -> Rect {
    let s = safe_scale(scale);
    let margin = (PIP_MARGIN_DIP * s).round();
    let max_w = (work.w - 2.0 * margin).max(1.0);
    let max_h = (work.h - 2.0 * margin).max(1.0);
    let w = (PIP_DEFAULT_W_DIP * s).round().min(max_w);
    let h = (PIP_DEFAULT_H_DIP * s).round().min(max_h);
    let x = (work.right() - margin - w).max(work.x);
    let y = (work.bottom() - margin - h).max(work.y);
    clamp_pip_rect(rect(x, y, w, h), work, s)
}

/// Clamps a floating PiP card rect to stay strictly inside `work` with sane min/max dimensions.
pub fn clamp_pip_rect(r: Rect, work: Rect, scale: f32) -> Rect {
    let s = safe_scale(scale);
    if work.w <= 0.0 || work.h <= 0.0 {
        return rect(work.x, work.y, 0.0, 0.0);
    }
    let min_w = (PIP_MIN_W_DIP * s).round().min(work.w);
    let min_h = (PIP_MIN_H_DIP * s).round().min(work.h);
    let max_w = (work.w * 0.85).round().max(min_w).min(work.w);
    let max_h = (work.h * 0.85).round().max(min_h).min(work.h);
    let w = if r.w.is_finite() { r.w.round().clamp(min_w, max_w) } else { min_w };
    let h = if r.h.is_finite() { r.h.round().clamp(min_h, max_h) } else { min_h };
    let max_x = (work.right() - w).max(work.x);
    let max_y = (work.bottom() - h).max(work.y);
    let x = if r.x.is_finite() { r.x.round().clamp(work.x, max_x) } else { work.x };
    let y = if r.y.is_finite() { r.y.round().clamp(work.y, max_y) } else { work.y };
    rect(x, y, w, h)
}

/// Computes resized PiP card bounds from a bottom-right corner drag delta `(dx, dy)` in physical pixels.
pub fn resize_pip_rect(start: Rect, dx: f32, dy: f32, work: Rect, scale: f32) -> Rect {
    let next = rect(start.x, start.y, start.w + dx, start.h + dy);
    clamp_pip_rect(next, work, scale)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PipHit {
    Close,
    ResizeCorner,
    Header,
    Body,
}

fn pip_close_rect_dip(w_dip: f32) -> Rect {
    rect((w_dip - PIP_PAD_DIP - PIP_CLOSE_SIZE_DIP).max(0.0), ((PIP_HEADER_DIP - PIP_CLOSE_SIZE_DIP) * 0.5).max(0.0), PIP_CLOSE_SIZE_DIP, PIP_CLOSE_SIZE_DIP)
}

fn pip_thumb_rect_dip(w_dip: f32, h_dip: f32) -> Rect {
    rect(PIP_PAD_DIP, PIP_HEADER_DIP, (w_dip - 2.0 * PIP_PAD_DIP).max(0.0), (h_dip - PIP_HEADER_DIP - PIP_PAD_DIP).max(0.0))
}

/// Hit-tests a local DIP coordinate inside a PiP card of size `(w_dip, h_dip)`.
pub fn pip_hit_test(pt_dip: (f32, f32), size_dip: (f32, f32)) -> PipHit {
    let (x, y) = pt_dip;
    let (w, h) = size_dip;
    if pip_close_rect_dip(w).contains(x, y) {
        return PipHit::Close;
    }
    if x >= (w - PIP_RESIZE_ZONE_DIP).max(0.0) && y >= (h - PIP_RESIZE_ZONE_DIP).max(0.0) {
        return PipHit::ResizeCorner;
    }
    if y <= PIP_HEADER_DIP {
        return PipHit::Header;
    }
    PipHit::Body
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum PipDrag {
    None,
    ClosePress,
    PendingMove { start_cur: (i32, i32), start_rect: Rect, focus_on_click: bool },
    Move { start_cur: (i32, i32), start_rect: Rect },
    Resize { start_cur: (i32, i32), start_rect: Rect },
}

struct PipWinResources {
    _target: DesktopWindowTarget,
    _lens: Lens,
    glass: Glass,
    layer: Layer,
    thumbs: Thumbs,
}

struct PipInner {
    gfx: Rc<Gfx>,
    hwnd: HWND,
    res: Option<PipWinResources>,
    source: Option<isize>,
    crop: Option<SrcCrop>,
    work: Rect,
    card_rect: Rect,
    scale: f32,
    pal: Palette,
    open: bool,
    hover_close: bool,
    hover_resize: bool,
    drag: PipDrag,
}

thread_local! {
    static PIP_MAP: RefCell<HashMap<isize, Weak<RefCell<PipInner>>>> = RefCell::new(HashMap::new());
}

fn ensure_pip_class() -> bool {
    static REG: OnceLock<bool> = OnceLock::new();
    *REG.get_or_init(|| unsafe {
        let Ok(hi) = GetModuleHandleW(None) else {
            return false;
        };
        let wc = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(pip_wndproc),
            hInstance: hi.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: PIP_CLASS,
            ..Default::default()
        };
        RegisterClassW(&wc) != 0 || GetLastError() == ERROR_CLASS_ALREADY_EXISTS
    })
}

impl PipInner {
    fn sync_visuals(&mut self) {
        let Some(res) = self.res.as_mut() else {
            return;
        };
        let w = self.card_rect.w.max(1.0);
        let h = self.card_rect.h.max(1.0);
        let s = self.scale;
        let _ = res.glass.resize_overlay(w, h);
        let _ = res.glass.move_to(Shape { rect: rect(0.0, 0.0, w, h), radius: PIP_OUTER_R_DIP * s }, None);
        self.paint_chrome();
        self.sync_thumb();
    }

    fn paint_chrome(&mut self) {
        let Some(res) = self.res.as_ref() else {
            return;
        };
        let s = self.scale;
        let w_dip = self.card_rect.w / s;
        let h_dip = self.card_rect.h / s;
        let pal = self.pal;
        let title = self.source.map(sheen_platform::wins::title).unwrap_or_default();
        let hover_close = self.hover_close;
        let hover_resize = self.hover_resize;
        let close_r = pip_close_rect_dip(w_dip);
        let thumb_r = pip_thumb_rect_dip(w_dip, h_dip);
        let inner_r = concentric_radius(PIP_OUTER_R_DIP, PIP_PAD_DIP);

        let _ = res.layer.paint(w_dip, h_dip, s, |p| {
            p.set_dark_glass(pal.dark);
            // Subtle live dot + title in header bar.
            p.circle(PIP_PAD_DIP + 7.0, PIP_HEADER_DIP * 0.5, 3.2, pal.accent);
            let title_r = rect(PIP_PAD_DIP + 16.0, 2.0, (close_r.x - PIP_PAD_DIP - 22.0).max(0.0), PIP_HEADER_DIP - 4.0);
            if !title.is_empty() && title_r.w > 8.0 {
                p.text(&title, title_r, TextStyle { size: 11.5, weight: 600, align: Align::Left, color: pal.text, wrap: false });
            }
            // Close button.
            if hover_close {
                p.fill(close_r, close_r.h * 0.5, pal.bad.alpha(0.26));
            }
            p.icon(g::CLOSE, close_r, 10.5, if hover_close { pal.bad } else { pal.dim });
            // Well behind live thumbnail.
            if thumb_r.w > 1.0 && thumb_r.h > 1.0 {
                p.fill(thumb_r, inner_r, pal.well);
            }
            // Subtle corner resize handle indicator.
            let grip_col = if hover_resize { pal.accent } else { pal.faint };
            p.circle(w_dip - 6.0, h_dip - 6.0, 1.4, grip_col);
            p.circle(w_dip - 10.5, h_dip - 6.0, 1.2, grip_col.alpha(grip_col.a * 0.75));
            p.circle(w_dip - 6.0, h_dip - 10.5, 1.2, grip_col.alpha(grip_col.a * 0.75));
        });
    }

    fn sync_thumb(&mut self) {
        let Some(res) = self.res.as_mut() else {
            return;
        };
        let Some(src) = self.source.filter(|_| self.open) else {
            res.thumbs.clear();
            return;
        };
        let s = self.scale;
        let w_dip = self.card_rect.w / s;
        let h_dip = self.card_rect.h / s;
        let dest = pip_thumb_rect_dip(w_dip, h_dip).scale(s);
        let radius = concentric_radius(PIP_OUTER_R_DIP, PIP_PAD_DIP) * s;
        res.thumbs.show_cropped(&[ThumbRequest { source: src, dest, src_crop: self.crop }], radius);
    }

    fn close_state(&mut self) -> Option<HWND> {
        self.open = false;
        self.source = None;
        self.crop = None;
        self.drag = PipDrag::None;
        self.hover_close = false;
        self.hover_resize = false;
        if let Some(res) = self.res.as_mut() {
            res.thumbs.clear();
        }
        (!self.hwnd.is_invalid()).then_some(self.hwnd)
    }
}

unsafe extern "system" fn pip_wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let key = h.0 as isize;
    let weak = PIP_MAP.try_with(|map| map.borrow().get(&key).cloned()).ok().flatten();
    let Some(rc) = weak.and_then(|w| w.upgrade()) else {
        return unsafe { DefWindowProcW(h, m, w, l) };
    };
    let (lx, ly) = ((l.0 & 0xffff) as i16 as f32, ((l.0 >> 16) & 0xffff) as i16 as f32);

    match m {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_SETCURSOR => {
            let cursor_id = rc
                .try_borrow()
                .ok()
                .map(|st| {
                    if st.hover_resize || matches!(st.drag, PipDrag::Resize { .. }) {
                        IDC_SIZENWSE
                    } else if st.hover_close {
                        IDC_HAND
                    } else {
                        IDC_ARROW
                    }
                })
                .unwrap_or(IDC_ARROW);
            unsafe {
                if let Ok(cur) = LoadCursorW(None, cursor_id) {
                    SetCursor(Some(cur));
                }
            }
            return LRESULT(1);
        }
        WM_LBUTTONDOWN => {
            let should_capture = if let Ok(mut st) = rc.try_borrow_mut() {
                let pt_dip = (lx / st.scale, ly / st.scale);
                let sz_dip = (st.card_rect.w / st.scale, st.card_rect.h / st.scale);
                let mut cur = POINT::default();
                let _ = unsafe { GetCursorPos(&mut cur) };
                st.drag = match pip_hit_test(pt_dip, sz_dip) {
                    PipHit::Close => PipDrag::ClosePress,
                    PipHit::ResizeCorner => PipDrag::Resize { start_cur: (cur.x, cur.y), start_rect: st.card_rect },
                    PipHit::Header => PipDrag::PendingMove { start_cur: (cur.x, cur.y), start_rect: st.card_rect, focus_on_click: false },
                    PipHit::Body => PipDrag::PendingMove { start_cur: (cur.x, cur.y), start_rect: st.card_rect, focus_on_click: true },
                };
                true
            } else {
                false
            };
            if should_capture {
                unsafe {
                    let _ = SetCapture(h);
                }
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let mut move_to: Option<(Rect, bool)> = None;
            if let Ok(mut st) = rc.try_borrow_mut() {
                match st.drag {
                    PipDrag::PendingMove { start_cur, start_rect, focus_on_click } => {
                        let mut cur = POINT::default();
                        let _ = unsafe { GetCursorPos(&mut cur) };
                        let dx = (cur.x - start_cur.0) as f32;
                        let dy = (cur.y - start_cur.1) as f32;
                        if dx.hypot(dy) >= PIP_DRAG_THRESHOLD_PX || !focus_on_click {
                            st.drag = PipDrag::Move { start_cur, start_rect };
                            let next = clamp_pip_rect(start_rect.offset(dx, dy), st.work, st.scale);
                            if next != st.card_rect {
                                st.card_rect = next;
                                move_to = Some((next, false));
                            }
                        }
                    }
                    PipDrag::Move { start_cur, start_rect } => {
                        let mut cur = POINT::default();
                        let _ = unsafe { GetCursorPos(&mut cur) };
                        let dx = (cur.x - start_cur.0) as f32;
                        let dy = (cur.y - start_cur.1) as f32;
                        let next = clamp_pip_rect(start_rect.offset(dx, dy), st.work, st.scale);
                        if next != st.card_rect {
                            st.card_rect = next;
                            move_to = Some((next, false));
                        }
                    }
                    PipDrag::Resize { start_cur, start_rect } => {
                        let mut cur = POINT::default();
                        let _ = unsafe { GetCursorPos(&mut cur) };
                        let dx = (cur.x - start_cur.0) as f32;
                        let dy = (cur.y - start_cur.1) as f32;
                        let next = resize_pip_rect(start_rect, dx, dy, st.work, st.scale);
                        if next != st.card_rect {
                            st.card_rect = next;
                            move_to = Some((next, true));
                        }
                    }
                    PipDrag::None | PipDrag::ClosePress => {
                        let hit = pip_hit_test((lx / st.scale, ly / st.scale), (st.card_rect.w / st.scale, st.card_rect.h / st.scale));
                        let hc = hit == PipHit::Close;
                        let hr = hit == PipHit::ResizeCorner;
                        if st.hover_close != hc || st.hover_resize != hr {
                            st.hover_close = hc;
                            st.hover_resize = hr;
                            st.paint_chrome();
                        }
                    }
                }
            }
            if let Some((r, resized)) = move_to {
                unsafe {
                    let _ = SetWindowPos(h, Some(HWND_TOPMOST), r.x.round() as i32, r.y.round() as i32, r.w.round().max(1.0) as i32, r.h.round().max(1.0) as i32, SWP_NOACTIVATE | SWP_NOOWNERZORDER);
                }
                if resized {
                    if let Ok(mut st) = rc.try_borrow_mut() {
                        st.sync_visuals();
                    }
                }
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let mut close_hwnd: Option<HWND> = None;
            let mut focus_source: Option<isize> = None;
            if let Ok(mut st) = rc.try_borrow_mut() {
                let drag = std::mem::replace(&mut st.drag, PipDrag::None);
                let hit = pip_hit_test((lx / st.scale, ly / st.scale), (st.card_rect.w / st.scale, st.card_rect.h / st.scale));
                match drag {
                    PipDrag::ClosePress if hit == PipHit::Close => {
                        close_hwnd = st.close_state();
                    }
                    PipDrag::PendingMove { focus_on_click: true, .. } => {
                        focus_source = st.source;
                    }
                    _ => {}
                }
            }
            unsafe {
                let _ = ReleaseCapture();
            }
            if let Some(ch) = close_hwnd {
                unsafe {
                    let _ = ShowWindow(ch, SW_HIDE);
                }
            } else if let Some(src) = focus_source {
                if sheen_platform::wins::exists(src) {
                    sheen_platform::wins::activate(src);
                }
            }
            return LRESULT(0);
        }
        WM_CAPTURECHANGED => {
            if let Ok(mut st) = rc.try_borrow_mut() {
                st.drag = PipDrag::None;
            }
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            let _ = PIP_MAP.try_with(|map| map.borrow_mut().remove(&key));
        }
        _ => {}
    }
    unsafe { DefWindowProcW(h, m, w, l) }
}

/// Floating rounded smoked-glass topmost Live PiP card hosting `Thumbs::show_cropped`.
pub struct PipCard {
    inner: Rc<RefCell<PipInner>>,
}

impl PipCard {
    pub fn new(gfx: &Rc<Gfx>) -> Self {
        Self {
            inner: Rc::new(RefCell::new(PipInner {
                gfx: gfx.clone(),
                hwnd: HWND::default(),
                res: None,
                source: None,
                crop: None,
                work: Rect::default(),
                card_rect: Rect::default(),
                scale: 1.0,
                pal: Palette::new(true, sheen_core::color::rgb(0x7aa2f7), 0.25),
                open: false,
                hover_close: false,
                hover_resize: false,
                drag: PipDrag::None,
            })),
        }
    }

    pub fn is_open(&self) -> bool {
        self.inner.borrow().open
    }

    pub fn source(&self) -> Option<isize> {
        let st = self.inner.borrow();
        st.open.then_some(st.source).flatten()
    }

    pub fn hwnd(&self) -> isize {
        self.inner.borrow().hwnd.0 as isize
    }

    pub fn rect(&self) -> Rect {
        self.inner.borrow().card_rect
    }

    pub fn open(&mut self, source_hwnd: isize, crop: Option<(i32, i32, i32, i32)>, monitor_work: Rect, scale: f32, pal: Palette) {
        if source_hwnd == 0 || monitor_work.w <= 0.0 || monitor_work.h <= 0.0 {
            self.close();
            return;
        }
        let s = safe_scale(scale);
        let target_rect = {
            let st = self.inner.borrow();
            if st.open && st.card_rect.w > 0.0 && st.card_rect.h > 0.0 && st.work == monitor_work {
                clamp_pip_rect(st.card_rect, monitor_work, s)
            } else {
                pip_default_rect(monitor_work, s)
            }
        };

        // Ensure Win32 window exists without holding a RefCell borrow across CreateWindowExW.
        let need_win = {
            let st = self.inner.borrow();
            st.hwnd.is_invalid() || !unsafe { IsWindow(Some(st.hwnd)).as_bool() }
        };
        let hwnd = if need_win {
            if !ensure_pip_class() {
                return;
            }
            let Ok(hi) = (unsafe { GetModuleHandleW(None) }) else {
                return;
            };
            let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE;
            let Ok(h) = (unsafe {
                CreateWindowExW(
                    ex,
                    PIP_CLASS,
                    w!(""),
                    WS_POPUP,
                    target_rect.x.round() as i32,
                    target_rect.y.round() as i32,
                    target_rect.w.round().max(1.0) as i32,
                    target_rect.h.round().max(1.0) as i32,
                    None,
                    None,
                    Some(hi.into()),
                    None,
                )
            }) else {
                return;
            };
            unsafe {
                let on = BOOL(1);
                let _ = DwmSetWindowAttribute(h, DWMWA_USE_HOSTBACKDROPBRUSH, &on as *const _ as _, size_of::<BOOL>() as u32);
                let _ = DwmSetWindowAttribute(h, DWMWA_EXCLUDED_FROM_PEEK, &on as *const _ as _, size_of::<BOOL>() as u32);
            }
            PIP_MAP.with_borrow_mut(|map| {
                map.insert(h.0 as isize, Rc::downgrade(&self.inner));
            });
            h
        } else {
            self.inner.borrow().hwnd
        };

        let setup_ok = {
            let mut st = self.inner.borrow_mut();
            st.hwnd = hwnd;
            st.source = Some(source_hwnd);
            st.crop = crop;
            st.work = monitor_work;
            st.card_rect = target_rect;
            st.scale = s;
            st.pal = pal;
            st.open = true;
            st.drag = PipDrag::None;

            let gfx = st.gfx.clone();
            let style_res = GlassStyle::new_styled(&gfx, Backdrop::Live, s, 0.0, Color::BLACK, false);
            if st.res.is_none() {
                let created = (|| -> Result<PipWinResources> {
                    let c = &gfx.compositor;
                    let target = unsafe { c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, false)? };
                    let lens = Lens::new(&gfx)?;
                    let glass = Glass::new(&gfx, (target_rect.w.max(1.0), target_rect.h.max(1.0)), &lens, s.round().max(1.0))?;
                    target.SetRoot(&glass.root)?;
                    let layer = gfx.layer()?;
                    glass.content.Children()?.InsertAtTop(&layer.visual)?;
                    glass.show()?;
                    let thumbs = Thumbs::new(hwnd.0 as isize);
                    Ok(PipWinResources { _target: target, _lens: lens, glass, layer, thumbs })
                })();
                match created {
                    Ok(r) => st.res = Some(r),
                    Err(_) => {
                        st.open = false;
                        st.source = None;
                    }
                }
            }
            if let (Some(res), Ok(style)) = (st.res.as_ref(), style_res) {
                let _ = res.glass.style(&style, &pal);
            }
            if st.open {
                st.sync_visuals();
            }
            st.open
        };

        if setup_ok {
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    target_rect.x.round() as i32,
                    target_rect.y.round() as i32,
                    target_rect.w.round().max(1.0) as i32,
                    target_rect.h.round().max(1.0) as i32,
                    SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
                );
            }
        }
    }

    pub fn close(&mut self) {
        let hwnd = self.inner.borrow_mut().close_state();
        if let Some(h) = hwnd {
            unsafe {
                let _ = ShowWindow(h, SW_HIDE);
            }
        }
    }
}

impl Drop for PipCard {
    fn drop(&mut self) {
        let hwnd = {
            let mut st = self.inner.borrow_mut();
            let h = st.close_state();
            st.res = None;
            st.hwnd = HWND::default();
            h
        };
        if let Some(h) = hwnd {
            let _ = PIP_MAP.try_with(|map| map.borrow_mut().remove(&(h.0 as isize)));
            unsafe {
                let _ = ShowWindow(h, SW_HIDE);
                let _ = DestroyWindow(h);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snap_zone_state_transitions_cover_single_span_and_hide() {
        // Standard 16:9 monitor work area
        let work = rect(0.0, 0.0, 1920.0, 1080.0);
        let mut st = SnapZoneState::default();
        assert!(!st.visible);
        assert_eq!(st.update_cursor((300.0, 300.0)), (false, None));

        st.show_for_monitor(work, 1.0);
        assert!(st.visible);
        assert_eq!(st.zones.len(), 6);

        // First hover inside top-left quarter triggers change
        let (changed, r1) = st.update_cursor((300.0, 200.0));
        assert!(changed);
        let q_tl = r1.expect("quarter-tl hit");
        assert_eq!(st.active_indices, vec![2]);

        // Moving within the same quarter does NOT trigger redundant repaint
        let (changed_same, r1_again) = st.update_cursor((320.0, 220.0));
        assert!(!changed_same);
        assert_eq!(r1_again, Some(q_tl));

        // Moving to the vertical divider between TL and BL spans into left half
        let mid_y = (st.zones[2].rect.bottom() + st.zones[4].rect.y) * 0.5;
        let (changed_span, r_half) = st.update_cursor((300.0, mid_y));
        assert!(changed_span);
        assert_eq!(st.active_indices, vec![2, 4]);
        assert_eq!(r_half, Some(st.zones[0].rect));
        assert_eq!(st.active_label().as_deref(), Some("Left half"));

        // Moving outside the monitor clears hover
        let (changed_out, r_out) = st.update_cursor((-100.0, 500.0));
        assert!(changed_out);
        assert_eq!(r_out, None);
        assert!(st.active_indices.is_empty());

        // Hover bottom-right quarter, then hide() returns it and resets state
        let (changed_br, r_br) = st.update_cursor((1600.0, 850.0));
        assert!(changed_br);
        assert!(r_br.is_some());
        assert_eq!(st.hide(), r_br);
        assert!(!st.visible);
        assert_eq!(st.active_rect, None);
        assert!(st.active_indices.is_empty());
    }

    #[test]
    fn snap_zone_state_ultrawide_two_thirds_span() {
        let work = rect(0.0, 0.0, 3440.0, 1440.0);
        let mut st = SnapZoneState::default();
        st.show_for_monitor(work, 1.25);
        assert_eq!(st.zones.len(), 4);

        let div_01 = (st.zones[0].rect.right() + st.zones[1].rect.x) * 0.5;
        let (changed, span) = st.update_cursor((div_01, 720.0));
        assert!(changed);
        assert_eq!(st.active_indices, vec![0, 1]);
        let r = span.expect("two thirds span");
        assert_eq!(r.x, st.zones[0].rect.x);
        assert_eq!(r.right(), st.zones[1].rect.right());
    }

    #[test]
    fn pip_default_placement_clamping_resize_and_hit_testing() {
        let work = rect(100.0, 50.0, 1920.0, 1030.0);
        let def = pip_default_rect(work, 1.25);
        assert_eq!(def.w, (PIP_DEFAULT_W_DIP * 1.25).round());
        assert_eq!(def.h, (PIP_DEFAULT_H_DIP * 1.25).round());
        assert!(def.x >= work.x && def.y >= work.y);
        assert!(def.right() <= work.right() && def.bottom() <= work.bottom());

        // Off-screen drag clamps back inside monitor work area
        let off = clamp_pip_rect(rect(-999.0, 9999.0, 400.0, 260.0), work, 1.0);
        assert_eq!(off.x, work.x);
        assert_eq!(off.bottom(), work.bottom());

        // Tiny / huge resize clamps cleanly to [min, 85% work]
        let tiny = resize_pip_rect(def, -1000.0, -1000.0, work, 1.0);
        assert_eq!(tiny.w, PIP_MIN_W_DIP);
        assert_eq!(tiny.h, PIP_MIN_H_DIP);
        let huge = resize_pip_rect(rect(work.x, work.y, 400.0, 300.0), 5000.0, 5000.0, work, 1.0);
        assert!(huge.w <= work.w * 0.85 + 1.0 && huge.h <= work.h * 0.85 + 1.0);
        assert!(huge.right() <= work.right() && huge.bottom() <= work.bottom());

        // Small monitor gracefully shrinks default card to fit inside work area
        let small_work = rect(0.0, 0.0, 300.0, 200.0);
        let small_def = pip_default_rect(small_work, 1.0);
        assert!(small_def.w <= small_work.w && small_def.h <= small_work.h);
        assert!(small_def.x >= 0.0 && small_def.y >= 0.0);

        // Hit-testing regions
        let sz = (360.0, 228.0);
        let close = pip_close_rect_dip(sz.0);
        assert_eq!(pip_hit_test((close.cx(), close.cy()), sz), PipHit::Close);
        assert_eq!(pip_hit_test((sz.0 - 4.0, sz.1 - 4.0), sz), PipHit::ResizeCorner);
        assert_eq!(pip_hit_test((40.0, 12.0), sz), PipHit::Header);
        assert_eq!(pip_hit_test((120.0, 120.0), sz), PipHit::Body);
    }

    #[test]
    fn focus_dimmer_alpha_clamps_bounds() {
        assert_eq!(clamp_dim_alpha(0.0), 0.10);
        assert_eq!(clamp_dim_alpha(-1.0), 0.10);
        assert_eq!(clamp_dim_alpha(0.32), 0.32);
        assert_eq!(clamp_dim_alpha(0.95), 0.55);
        assert_eq!(clamp_dim_alpha(f32::NAN), DIM_ALPHA_DEFAULT);
    }
}
