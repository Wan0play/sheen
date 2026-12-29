//! Anti-cheat-safe, zero-DLL-injection, click-through smoked-glass Performance Micro-HUD.
//!
//! Uses an isolated Win32 topmost tool window with `WS_EX_TOPMOST | WS_EX_TOOLWINDOW |
//! WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_NOREDIRECTIONBITMAP` and
//! DirectComposition live glass (`sheen-compose`). Never injects DLLs or hooks any process.
use sheen_compose::painter::{Align, Painter, Shared, TextOpts, TextStyle};
use sheen_compose::parts::{Lens, Odometer};
use sheen_compose::{Backdrop, Gfx, Glass, GlassStyle, Layer, Shape};
use sheen_core::color::{Color, Palette};
use sheen_core::config::{HudCfg, HudCorner};
use sheen_core::{rect, Rect};
use sheen_motion::{Motion, Spring, Style};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::Instant;
use windows::core::{w, Error, Interface, Result, BOOL, HRESULT, PCWSTR};
use windows::Win32::Foundation::{COLORREF, ERROR_CLASS_ALREADY_EXISTS, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_EXCLUDED_FROM_PEEK, DWMWA_USE_HOSTBACKDROPBRUSH};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::ContainerVisual;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows_numerics::Vector2;

const HUD_CLASS: PCWSTR = w!("SheenPerfHud");
const HUD_MARGIN: f32 = 16.0;
const HUD_HEIGHT_DIP: f32 = 30.0;
const HUD_PAD_X: f32 = 12.0;
const HUD_DIV_GAP: f32 = 8.0;
const MIC_GLYPH: char = '\u{E720}';

/// Anti-cheat-safe, click-through, non-activating topmost tool-window extended styles.
const HUD_EX_STYLE: WINDOW_EX_STYLE = WINDOW_EX_STYLE(WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0 | WS_EX_LAYERED.0 | WS_EX_NOREDIRECTIONBITMAP.0);

/// Telemetry snapshot rendered by [`PerfHud`].
#[allow(dead_code)]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HudSnapshot {
    /// CPU load in `0.0..=1.0` (values `> 1.0` are treated as `0..=100` percent).
    pub cpu: f32,
    /// GPU load in `0.0..=1.0` (values `> 1.0` are treated as `0..=100` percent).
    pub gpu: Option<f32>,
    /// GPU temperature in degrees Celsius, if available.
    pub gpu_heat: Option<u32>,
    /// Used physical memory in bytes.
    pub mem_used: u64,
    /// Total physical memory in bytes.
    pub mem_total: u64,
    /// Network download rate in bytes/sec.
    pub net_down: f64,
    /// Network upload rate in bytes/sec.
    pub net_up: f64,
    /// Whether the default microphone is currently muted.
    pub mic_muted: bool,
    /// Pre-formatted clock string (e.g. `"14:32"` or `"2:32 PM"`).
    pub clock: String,
}

/// Computes the HUD placement rectangle inside `work` for the configured [`HudCorner`].
#[allow(dead_code)]
pub fn hud_rect(work: Rect, cfg: &HudCfg, content_w: f32, content_h: f32) -> Rect {
    let work_w = if work.w.is_finite() { work.w.max(0.0) } else { 0.0 };
    let work_h = if work.h.is_finite() { work.h.max(0.0) } else { 0.0 };
    let w = if content_w.is_finite() { content_w.clamp(0.0, work_w) } else { 0.0 };
    let h = if content_h.is_finite() { content_h.clamp(0.0, work_h) } else { 0.0 };
    let mx = HUD_MARGIN.min((work_w - w) * 0.5).max(0.0);
    let my = HUD_MARGIN.min((work_h - h) * 0.5).max(0.0);
    let (x, y) = match cfg.corner {
        HudCorner::TopLeft => (work.x + mx, work.y + my),
        HudCorner::TopRight => (work.x + work_w - mx - w, work.y + my),
        HudCorner::BottomLeft => (work.x + mx, work.y + work_h - my - h),
        HudCorner::BottomRight => (work.x + work_w - mx - w, work.y + work_h - my - h),
    };
    rect(x, y, w, h)
}

fn norm_load(v: f32) -> f32 {
    if !v.is_finite() || v <= 0.0 {
        0.0
    } else if v <= 1.0 {
        v
    } else {
        (v / 100.0).clamp(0.0, 1.0)
    }
}

fn format_pct(v: f32) -> String {
    let pct = (norm_load(v) * 100.0).round().clamp(0.0, 100.0);
    format!("{pct:.0}%")
}

fn format_gpu(gpu: Option<f32>, heat: Option<u32>) -> Option<String> {
    match (gpu, heat) {
        (Some(g), Some(t)) => Some(format!("{} {t}°", format_pct(g))),
        (Some(g), None) => Some(format_pct(g)),
        (None, Some(t)) => Some(format!("{t}°")),
        (None, None) => None,
    }
}

fn format_ram(used: u64, total: u64) -> String {
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let u = used as f64 / GIB;
    if total > 0 {
        let t = total as f64 / GIB;
        if t >= 100.0 {
            format!("{u:.0}/{t:.0}G")
        } else {
            format!("{u:.1}/{t:.0}G")
        }
    } else {
        format!("{u:.1}G")
    }
}

fn format_rate(bps: f64) -> String {
    if !bps.is_finite() || bps < 1024.0 {
        return "0K".into();
    }
    let kb = bps / 1024.0;
    if kb < 1000.0 {
        format!("{kb:.0}K")
    } else {
        let mb = kb / 1024.0;
        if mb < 10.0 {
            format!("{mb:.1}M")
        } else if mb < 1000.0 {
            format!("{mb:.0}M")
        } else {
            format!("{:.1}G", mb / 1024.0)
        }
    }
}

fn format_net(down: f64, up: f64) -> String {
    format!("↓{} ↑{}", format_rate(down), format_rate(up))
}

#[derive(Clone, Debug, PartialEq)]
enum Segment {
    Metric { label: &'static str, value: String, template: &'static str, load: f32 },
    Net { text: String, template: &'static str },
    MicMuted,
    Clock(String),
}

fn build_segments(cfg: &HudCfg, snap: &HudSnapshot) -> Vec<Segment> {
    let mut segs = Vec::with_capacity(6);
    if cfg.show_cpu {
        segs.push(Segment::Metric { label: "CPU", value: format_pct(snap.cpu), template: "100%", load: norm_load(snap.cpu) });
    }
    if cfg.show_gpu {
        if let Some(value) = format_gpu(snap.gpu, snap.gpu_heat) {
            let template = if snap.gpu.is_some() && snap.gpu_heat.is_some() {
                "100% 99°"
            } else if snap.gpu.is_some() {
                "100%"
            } else {
                "99°"
            };
            segs.push(Segment::Metric { label: "GPU", value, template, load: snap.gpu.map(norm_load).unwrap_or(0.0) });
        }
    }
    if cfg.show_ram && (snap.mem_total > 0 || snap.mem_used > 0) {
        let ratio = if snap.mem_total > 0 { (snap.mem_used as f32 / snap.mem_total as f32).clamp(0.0, 1.0) } else { 0.0 };
        segs.push(Segment::Metric { label: "RAM", value: format_ram(snap.mem_used, snap.mem_total), template: "99.9/99G", load: ratio });
    }
    if cfg.show_net {
        segs.push(Segment::Net { text: format_net(snap.net_down, snap.net_up), template: "↓999K ↑999K" });
    }
    if snap.mic_muted {
        segs.push(Segment::MicMuted);
    }
    if cfg.show_clock {
        let clock = snap.clock.trim();
        if !clock.is_empty() {
            segs.push(Segment::Clock(clock.to_string()));
        }
    }
    segs
}

fn measure_segments(sh: &Shared, segs: &[Segment]) -> f32 {
    if segs.is_empty() {
        return 0.0;
    }
    let mut w = HUD_PAD_X * 2.0;
    for (idx, seg) in segs.iter().enumerate() {
        if idx > 0 {
            w += HUD_DIV_GAP * 2.0 + 1.0;
        }
        w += segment_width(sh, seg);
    }
    w.ceil()
}

fn hud_text_width(sh: &Shared, text: &str, template: Option<&str>, size: f32, weight: u16) -> f32 {
    let style = TextStyle { size, weight, align: Align::Left, color: Color::WHITE, wrap: false };
    let mut w = sh.measure_styled(text, size, weight, None, TextOpts::TABULAR).0.max(Odometer::measure_shared(sh, text, style));
    if let Some(tpl) = template {
        w = w.max(sh.measure_styled(tpl, size, weight, None, TextOpts::TABULAR).0).max(Odometer::measure_shared(sh, tpl, style));
    }
    w.ceil() + 1.0
}

fn segment_width(sh: &Shared, seg: &Segment) -> f32 {
    match seg {
        Segment::Metric { label, value, template, .. } => {
            let lw = sh.measure_styled(label, 10.5, 600, None, TextOpts::TABULAR).0.ceil();
            let vw = hud_text_width(sh, value, Some(template), 12.0, 600);
            lw + 4.0 + vw
        }
        Segment::Net { text, template } => hud_text_width(sh, text, Some(template), 11.5, 500),
        Segment::MicMuted => 20.0,
        Segment::Clock(s) => hud_text_width(sh, s, None, 12.0, 600),
    }
}

fn load_color(pal: &Palette, load: f32) -> Color {
    if load >= 0.90 {
        pal.bad
    } else if load >= 0.75 {
        pal.warn
    } else {
        pal.text
    }
}

fn smoked_palette(pal: Palette) -> Palette {
    let mut p = pal;
    if p.dark {
        p.tint = (p.tint.0.alpha(p.tint.0.a.max(0.58)), p.tint.1.alpha(p.tint.1.a.max(0.68)));
    } else {
        p.tint = (p.tint.0.alpha(p.tint.0.a.max(0.64)), p.tint.1.alpha(p.tint.1.a.max(0.74)));
    }
    p
}

#[cfg(test)]
fn paint_hud(p: &mut Painter, pal: &Palette, segs: &[Segment]) {
    paint_hud_inner(p, pal, segs, false);
}

fn paint_hud_inner(p: &mut Painter, pal: &Palette, segs: &[Segment], skip_values: bool) {
    p.set_dark_glass(pal.dark);
    let h = p.size.1;
    let mut x = HUD_PAD_X;
    for (idx, seg) in segs.iter().enumerate() {
        if idx > 0 {
            x += HUD_DIV_GAP;
            p.fill(rect(x, 7.0, 1.0, (h - 14.0).max(2.0)), 0.0, pal.line);
            x += 1.0 + HUD_DIV_GAP;
        }
        let sh = p.shared();
        match seg {
            Segment::Metric { label, value, template, load } => {
                let lw = sh.measure_styled(label, 10.5, 600, None, TextOpts::TABULAR).0.ceil();
                let vw = hud_text_width(sh, value, Some(template), 12.0, 600);
                p.text_styled(label, rect(x, 0.0, lw + 1.0, h), TextStyle { size: 10.5, weight: 600, align: Align::Left, color: pal.dim, wrap: false }, TextOpts::TABULAR);
                x += lw + 4.0;
                if !skip_values {
                    p.text_styled(value, rect(x, 0.0, vw, h), TextStyle { size: 12.0, weight: 600, align: Align::Right, color: load_color(pal, *load), wrap: false }, TextOpts::TABULAR);
                }
                x += vw;
            }
            Segment::Net { text, template } => {
                let w = hud_text_width(sh, text, Some(template), 11.5, 500);
                if !skip_values {
                    p.text_styled(text, rect(x, 0.0, w, h), TextStyle { size: 11.5, weight: 500, align: Align::Left, color: pal.text, wrap: false }, TextOpts::TABULAR);
                }
                x += w;
            }
            Segment::MicMuted => {
                let b = rect(x, 0.0, 20.0, h).center(18.0, 18.0);
                p.fill(b, 9.0, pal.bad.alpha(0.24));
                p.icon(MIC_GLYPH, b, 11.5, pal.bad);
                p.fill(rect(b.x + 3.0, b.cy() - 0.8, b.w - 6.0, 1.6), 0.8, pal.bad);
                x += 20.0;
            }
            Segment::Clock(s) => {
                let w = hud_text_width(sh, s, None, 12.0, 600);
                if !skip_values {
                    p.text_styled(s, rect(x, 0.0, w, h), TextStyle { size: 12.0, weight: 600, align: Align::Left, color: pal.text, wrap: false }, TextOpts::TABULAR);
                }
                x += w;
            }
        }
    }
}

struct HudOdoSlot {
    key: &'static str,
    r: Rect,
    text: String,
    style: TextStyle,
}

fn hud_odometer_slots(sh: &Shared, pal: &Palette, segs: &[Segment], h: f32) -> Vec<HudOdoSlot> {
    let mut out = Vec::with_capacity(segs.len());
    let mut x = HUD_PAD_X;
    for (idx, seg) in segs.iter().enumerate() {
        if idx > 0 {
            x += HUD_DIV_GAP * 2.0 + 1.0;
        }
        match seg {
            Segment::Metric { label, value, template, load } => {
                let lw = sh.measure_styled(label, 10.5, 600, None, TextOpts::TABULAR).0.ceil();
                let vw = hud_text_width(sh, value, Some(template), 12.0, 600);
                x += lw + 4.0;
                out.push(HudOdoSlot {
                    key: label,
                    r: rect(x, 0.0, vw, h),
                    text: value.clone(),
                    style: TextStyle { size: 12.0, weight: 600, align: Align::Right, color: load_color(pal, *load), wrap: false },
                });
                x += vw;
            }
            Segment::Net { text, template } => {
                let w = hud_text_width(sh, text, Some(template), 11.5, 500);
                out.push(HudOdoSlot { key: "NET", r: rect(x, 0.0, w, h), text: text.clone(), style: TextStyle { size: 11.5, weight: 500, align: Align::Left, color: pal.text, wrap: false } });
                x += w;
            }
            Segment::MicMuted => {
                x += 20.0;
            }
            Segment::Clock(s) => {
                let w = hud_text_width(sh, s, None, 12.0, 600);
                out.push(HudOdoSlot { key: "CLK", r: rect(x, 0.0, w, h), text: s.clone(), style: TextStyle { size: 12.0, weight: 600, align: Align::Left, color: pal.text, wrap: false } });
                x += w;
            }
        }
    }
    out
}

unsafe extern "system" fn hud_wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_CLOSE => LRESULT(0),
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn ensure_class_registered() -> Result<()> {
    static REGISTERED: OnceLock<std::result::Result<(), i32>> = OnceLock::new();
    let res = REGISTERED.get_or_init(|| unsafe {
        let hi = match GetModuleHandleW(None) {
            Ok(h) => h,
            Err(e) => return Err(e.code().0),
        };
        let wc = WNDCLASSW { lpfnWndProc: Some(hud_wnd_proc), hInstance: hi.into(), lpszClassName: HUD_CLASS, ..Default::default() };
        if RegisterClassW(&wc) == 0 {
            let err = Error::from_thread();
            if err.code() != HRESULT::from_win32(ERROR_CLASS_ALREADY_EXISTS.0) {
                return Err(err.code().0);
            }
        }
        Ok(())
    });
    res.map_err(|code| Error::from_hresult(HRESULT(code)))
}

struct OwnedHwnd(HWND);

impl Drop for OwnedHwnd {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = DestroyWindow(self.0);
            }
        }
    }
}

const HUD_SHAPE_SPRING: Spring = Spring::new(26.0, 0.92);

fn hud_odometer_spring(motion: Motion) -> Option<Spring> {
    let eff = motion.effects()?;
    let k = (eff.omega / 32.0).clamp(0.1, 4.0);
    let zeta = match motion.style {
        Style::Calm => 1.0,
        Style::Crisp => 0.96,
        Style::Springy => Odometer::SPRING.zeta,
        Style::Expressive => 0.84,
    };
    Some(Spring::new(Odometer::SPRING.omega * k, zeta))
}

fn hud_shape_spring(motion: Motion) -> Option<Spring> {
    let eff = motion.effects()?;
    let k = (eff.omega / 32.0).clamp(0.1, 4.0);
    let (omega_scale, zeta) = match motion.style {
        Style::Calm => (1.0, 1.0),
        Style::Crisp => (1.25, 0.98),
        Style::Springy => (1.0, HUD_SHAPE_SPRING.zeta),
        Style::Expressive => (0.94, 0.82),
    };
    Some(Spring::new(HUD_SHAPE_SPRING.omega * omega_scale * k, zeta))
}

/// Shift the previous local HUD pill right by `dx = old_win_x - new_win_x` so its screen-space
/// position stays locked across a right-edge widening `SetWindowPos` before springing width.
fn shifted_right_edge_shape(prev: Shape, dx: f32) -> Shape {
    Shape { rect: prev.rect.offset(dx, 0.0), radius: prev.radius }
}

#[derive(PartialEq)]
struct HudPaintKey {
    cfg: HudCfg,
    snap: Option<HudSnapshot>,
    pal: Palette,
    scale_q: u32,
    use_odo: bool,
    width_px: u32,
    mic_muted: bool,
}

struct HudLive {
    // Drop order matters: DirectComposition visuals, layers, and target must drop before `hwnd`.
    odometers: HashMap<&'static str, (Rect, Odometer)>,
    odo_host: ContainerVisual,
    content_root: ContainerVisual,
    layer: Layer,
    glass: Glass,
    style: GlassStyle,
    _lens: Lens,
    _target: DesktopWindowTarget,
    gfx: Rc<Gfx>,
    hwnd: OwnedHwnd,
    win_rect: (i32, i32, i32, i32),
    pill_size_px: (f32, f32),
    local_pill: Option<Shape>,
    last_corner: Option<(HudCorner, Rect)>,
    style_key: (Palette, u32, bool),
    last_paint: Option<HudPaintKey>,
}

impl HudLive {
    fn new(win_rect: (i32, i32, i32, i32), scale: f32, pal: Palette, top_edge: bool) -> Result<Self> {
        ensure_class_registered()?;
        let hwnd = unsafe {
            let hi = GetModuleHandleW(None)?;
            let h = CreateWindowExW(HUD_EX_STYLE, HUD_CLASS, w!(""), WS_POPUP, win_rect.0, win_rect.1, win_rect.2.max(1), win_rect.3.max(1), None, None, Some(hi.into()), None)?;
            let _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
            let on = BOOL(1);
            let _ = DwmSetWindowAttribute(h, DWMWA_USE_HOSTBACKDROPBRUSH, &on as *const _ as _, 4);
            let _ = DwmSetWindowAttribute(h, DWMWA_EXCLUDED_FROM_PEEK, &on as *const _ as _, 4);
            OwnedHwnd(h)
        };
        let gfx = Gfx::new()?;
        let target = unsafe { gfx.compositor.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd.0, false)? };
        let root = gfx.compositor.CreateContainerVisual()?;
        target.SetRoot(&root)?;
        let lens = Lens::new(&gfx)?;
        let smoked = smoked_palette(pal);
        let style = make_style(&gfx, scale, &smoked, top_edge)?;
        let glass = Glass::new(&gfx, (win_rect.2.max(1) as f32, win_rect.3.max(1) as f32), &lens, (1.0 * scale).max(1.0))?;
        glass.style(&style, &smoked)?;
        let content_root = gfx.compositor.CreateContainerVisual()?;
        let layer = gfx.layer()?;
        let odo_host = gfx.compositor.CreateContainerVisual()?;
        let ck = content_root.Children()?;
        ck.InsertAtTop(&layer.visual)?;
        ck.InsertAtTop(&odo_host)?;
        glass.content.Children()?.InsertAtTop(&content_root)?;
        root.Children()?.InsertAtTop(&glass.root)?;
        glass.show()?;
        Ok(Self {
            odometers: HashMap::new(),
            odo_host,
            content_root,
            layer,
            glass,
            style,
            _lens: lens,
            _target: target,
            gfx,
            hwnd,
            win_rect,
            pill_size_px: (0.0, 0.0),
            local_pill: None,
            last_corner: None,
            style_key: (smoked, (scale * 100.0).round() as u32, top_edge),
            last_paint: None,
        })
    }

    fn clear_odometers(&mut self) {
        if let Ok(kids) = self.odo_host.Children() {
            for (_, (_, odo)) in self.odometers.drain() {
                let _ = kids.Remove(&odo.visual);
            }
        } else {
            self.odometers.clear();
        }
    }
}

fn make_style(gfx: &Rc<Gfx>, scale: f32, pal: &Palette, top_edge: bool) -> Result<GlassStyle> {
    let backdrop = if sheen_platform::util::win11() { Backdrop::Live } else { Backdrop::Solid };
    let strength = if pal.dark { 0.85 } else { 0.45 };
    let shadow_tint = if pal.dark { Color::BLACK } else { Color { r: 0.03, g: 0.04, b: 0.07, a: 1.0 }.mix(pal.accent, 0.08) };
    GlassStyle::new_styled(gfx, backdrop, scale, strength, shadow_tint, top_edge)
}

/// Anti-cheat-safe click-through smoked-glass Performance Micro-HUD.
///
/// Allocates zero resources and consumes 0% CPU while hidden (`set_visible(false)`).
#[allow(dead_code)]
pub struct PerfHud {
    visible: bool,
    odometer: bool,
    motion: Motion,
    live: Option<HudLive>,
}

impl Default for PerfHud {
    fn default() -> Self {
        Self::new()
    }
}

#[allow(dead_code)]
impl PerfHud {
    /// Creates a hidden HUD instance with zero Win32 or graphics allocations.
    pub fn new() -> Self {
        Self { visible: false, odometer: true, motion: Motion::default(), live: None }
    }

    /// Configure rolling tabular odometer digits (`cfg.look.odometer`) and reduced-motion mode.
    pub fn set_motion(&mut self, odometer: bool, reduced: bool) {
        self.odometer = odometer;
        self.motion.reduced = reduced;
    }

    /// Configure rolling tabular odometer digits and full shell [`Motion`] tokens
    /// (respecting `Calm` damping, `speed`, `slow_mo`, and `reduced` for odometer rolls and width glides).
    pub fn set_motion_full(&mut self, odometer: bool, motion: Motion) {
        self.odometer = odometer;
        self.motion = motion;
    }

    /// Shows or hides the HUD. Hiding immediately destroys the Win32 window and DComp resources.
    pub fn set_visible(&mut self, on: bool) {
        self.visible = on;
        if !on {
            self.live = None;
        }
    }

    /// Returns whether the HUD is currently enabled for display.
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// Updates geometry, smoked-glass styling, and tabular metric text.
    ///
    /// No-ops immediately when hidden (`!self.is_visible()`).
    pub fn update(&mut self, monitor_work: Rect, scale: f32, pal: Palette, cfg: &HudCfg, snap: &HudSnapshot) {
        if !self.visible {
            return;
        }
        let scale = if scale.is_finite() && scale > 0.0 { scale.clamp(0.5, 4.0) } else { 1.0 };
        let scale_q = (scale * 100.0).round() as u32;
        let segs = build_segments(cfg, snap);
        if segs.is_empty() {
            self.live = None;
            return;
        }
        let top_edge = matches!(cfg.corner, HudCorner::TopLeft | HudCorner::TopRight);
        let right_edge = matches!(cfg.corner, HudCorner::TopRight | HudCorner::BottomRight);
        let smoked = smoked_palette(pal);

        let initial_shadow_pad = (34.0 * scale).round();
        if self.live.is_none() {
            let init_rect = (
                monitor_work.x.round() as i32,
                monitor_work.y.round() as i32,
                (200.0 * scale + initial_shadow_pad * 2.0).ceil() as i32,
                (HUD_HEIGHT_DIP * scale + initial_shadow_pad * 2.0).ceil() as i32,
            );
            match HudLive::new(init_rect, scale, pal, top_edge) {
                Ok(live) => self.live = Some(live),
                Err(_) => return,
            }
        }

        let Some(live) = self.live.as_mut() else {
            return;
        };

        if live.gfx.needs_recover() && live.gfx.recover() {
            if let Ok(new_style) = make_style(&live.gfx, scale, &smoked, top_edge) {
                live.style = new_style;
                let _ = live.glass.recover(&live.style, &smoked);
                live.style_key = (smoked, scale_q, top_edge);
                live.clear_odometers();
                live.last_paint = None;
            }
        }

        let want_style = (smoked, scale_q, top_edge);
        if live.style_key != want_style {
            if let Ok(new_style) = make_style(&live.gfx, scale, &smoked, top_edge) {
                live.style = new_style;
                let _ = live.glass.style(&live.style, &smoked);
                live.style_key = want_style;
                live.last_paint = None;
            }
        }

        let content_w_dip = measure_segments(&live.gfx.shared, &segs);
        let content_h_dip = HUD_HEIGHT_DIP;
        let content_w_px = (content_w_dip * scale).ceil().max(1.0);
        let content_h_px = (content_h_dip * scale).ceil().max(1.0);
        let pill_px = hud_rect(monitor_work, cfg, content_w_px, content_h_px);
        let pad = live.style.shadow_reach.ceil();

        let corner_changed = live.last_corner != Some((cfg.corner, monitor_work));
        let min_win_w = (pill_px.w + pad * 2.0).ceil().max(1.0);
        let win_w = if corner_changed || live.pill_size_px.0 <= 0.0 {
            min_win_w
        } else {
            // Keep high-water width headroom on width changes so the glass spring can shrink without clipping.
            min_win_w.max(live.win_rect.2 as f32).min((monitor_work.w + pad * 2.0).ceil().max(min_win_w))
        };
        let win_h = (pill_px.h + pad * 2.0).ceil().max(1.0);
        let win_x = if right_edge { (pill_px.right() + pad - win_w).round() as i32 } else { (pill_px.x - pad).round() as i32 };
        let win_y = (pill_px.y - pad).round() as i32;
        let win_rect = (win_x, win_y, win_w as i32, win_h as i32);

        let old_win_x = live.win_rect.0;
        let moved_or_resized = live.win_rect != win_rect;
        if moved_or_resized {
            let _ = live.glass.resize_overlay(win_rect.2 as f32, win_rect.3 as f32);
            unsafe {
                let _ = SetWindowPos(live.hwnd.0, Some(HWND_TOPMOST), win_rect.0, win_rect.1, win_rect.2, win_rect.3, SWP_NOACTIVATE | SWP_NOOWNERZORDER);
            }
            live.win_rect = win_rect;
        }

        let (ax, ay) = (if right_edge { 1.0 } else { 0.0 }, if top_edge { 0.0 } else { 1.0 });
        let _ = live.glass.set_anchor(ax, ay);

        let pill_size_px = (pill_px.w, pill_px.h);
        let can_glide = !self.motion.reduced && !corner_changed && live.pill_size_px.0 > 0.0 && (live.pill_size_px.0 - pill_px.w).abs() > 0.5;
        if moved_or_resized || corner_changed || live.pill_size_px != pill_size_px {
            let local_x = if right_edge { win_w - pad - pill_px.w } else { pad };
            let local_pill = rect(local_x, pad, pill_px.w, pill_px.h);
            let radius = (pill_px.h * 0.5).min(18.0 * scale);
            let target = Shape { rect: local_pill, radius };
            let shape_spring = if can_glide { hud_shape_spring(self.motion) } else { None };
            if moved_or_resized && right_edge && shape_spring.is_some() {
                if let Some(prev) = live.local_pill {
                    let dx = (old_win_x - win_rect.0) as f32;
                    if dx.abs() > 0.5 {
                        let _ = live.glass.move_to(shifted_right_edge_shape(prev, dx), None);
                    }
                }
            }
            let _ = live.glass.move_to(target, shape_spring);
            let _ = live.glass.pin(&live.content_root, pill_px.w, pill_px.h);
            let _ = live.odo_host.SetSize(Vector2 { X: pill_px.w, Y: pill_px.h });
            live.local_pill = Some(target);
            live.pill_size_px = pill_size_px;
            live.last_corner = Some((cfg.corner, monitor_work));
        }

        let use_odo = self.odometer;
        let draw_w_dip = (pill_px.w / scale).max(1.0);
        let draw_h_dip = (pill_px.h / scale).max(1.0);
        let paint_key = HudPaintKey { cfg: cfg.clone(), snap: (!use_odo).then(|| snap.clone()), pal: smoked, scale_q, use_odo, width_px: pill_px.w.round() as u32, mic_muted: snap.mic_muted };
        if (live.layer.stale() || live.last_paint.as_ref() != Some(&paint_key)) && live.layer.paint(draw_w_dip, draw_h_dip, scale, |p| paint_hud_inner(p, &smoked, &segs, use_odo)).is_ok() {
            live.last_paint = Some(paint_key);
        }

        if use_odo {
            let slots = hud_odometer_slots(&live.gfx.shared, &smoked, &segs, draw_h_dip);
            let now = Instant::now();
            let odo_spring = hud_odometer_spring(self.motion);
            let mut old = std::mem::take(&mut live.odometers);
            if let Ok(kids) = live.odo_host.Children() {
                for s in slots {
                    let pr = rect((s.r.x * scale).round(), (s.r.y * scale).round(), (s.r.w * scale).ceil().max(1.0), (s.r.h * scale).ceil().max(1.0));
                    let mut entry = match old.remove(s.key) {
                        Some((prev_r, mut odo)) => {
                            if prev_r != pr {
                                let _ = odo.set_rect(pr, scale);
                            }
                            let _ = odo.gc(now);
                            (pr, odo)
                        }
                        None => match Odometer::new(&live.gfx, pr, scale) {
                            Ok(odo) => {
                                let _ = kids.InsertAtTop(&odo.visual);
                                (pr, odo)
                            }
                            Err(_) => continue,
                        },
                    };
                    entry.1.set_dark_glass(smoked.dark);
                    let _ = entry.1.set_text(&live.gfx, &s.text, s.style, self.motion.reduced, odo_spring);
                    live.odometers.insert(s.key, entry);
                }
                for (_, (_, odo)) in old {
                    let _ = kids.Remove(&odo.visual);
                }
            }
        } else if !live.odometers.is_empty() {
            live.clear_odometers();
        }

        unsafe {
            if !IsWindowVisible(live.hwnd.0).as_bool() {
                let _ = ShowWindow(live.hwnd.0, SW_SHOWNOACTIVATE);
            }
        }
    }
}

impl Drop for PerfHud {
    fn drop(&mut self) {
        self.set_visible(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hud_rect_places_all_four_corners_and_clamps() {
        let work = rect(0.0, 0.0, 1920.0, 1080.0);
        let mut cfg = HudCfg { corner: HudCorner::TopRight, ..Default::default() };
        assert_eq!(hud_rect(work, &cfg, 320.0, 30.0), rect(1920.0 - HUD_MARGIN - 320.0, HUD_MARGIN, 320.0, 30.0));

        cfg.corner = HudCorner::TopLeft;
        assert_eq!(hud_rect(work, &cfg, 320.0, 30.0), rect(HUD_MARGIN, HUD_MARGIN, 320.0, 30.0));

        cfg.corner = HudCorner::BottomRight;
        assert_eq!(hud_rect(work, &cfg, 320.0, 30.0), rect(1920.0 - HUD_MARGIN - 320.0, 1080.0 - HUD_MARGIN - 30.0, 320.0, 30.0));

        cfg.corner = HudCorner::BottomLeft;
        assert_eq!(hud_rect(work, &cfg, 320.0, 30.0), rect(HUD_MARGIN, 1080.0 - HUD_MARGIN - 30.0, 320.0, 30.0));

        // Negative-origin secondary monitor work area.
        let left_mon = rect(-1920.0, 40.0, 1920.0, 1040.0);
        cfg.corner = HudCorner::TopRight;
        assert_eq!(hud_rect(left_mon, &cfg, 240.0, 30.0), rect(-HUD_MARGIN - 240.0, 40.0 + HUD_MARGIN, 240.0, 30.0));
        cfg.corner = HudCorner::BottomLeft;
        assert_eq!(hud_rect(left_mon, &cfg, 240.0, 30.0), rect(-1920.0 + HUD_MARGIN, 1080.0 - HUD_MARGIN - 30.0, 240.0, 30.0));

        // Oversized content or NaN clamps cleanly within work area.
        let tiny = rect(10.0, 20.0, 100.0, 24.0);
        assert_eq!(hud_rect(tiny, &cfg, 400.0, 80.0), rect(10.0, 20.0, 100.0, 24.0));
        assert_eq!(hud_rect(work, &cfg, f32::NAN, -5.0), rect(HUD_MARGIN, 1080.0 - HUD_MARGIN, 0.0, 0.0));
    }

    #[test]
    fn hud_compact_formatting_and_visibility_flags() {
        assert_eq!(format_pct(0.0), "0%");
        assert_eq!(format_pct(0.426), "43%");
        assert_eq!(format_pct(1.0), "100%");
        assert_eq!(format_pct(78.4), "78%");
        assert_eq!(format_pct(f32::NAN), "0%");

        assert_eq!(format_gpu(Some(0.62), Some(68)), Some("62% 68°".into()));
        assert_eq!(format_gpu(Some(0.35), None), Some("35%".into()));
        assert_eq!(format_gpu(None, Some(54)), Some("54°".into()));
        assert_eq!(format_gpu(None, None), None);

        const GIB: u64 = 1024 * 1024 * 1024;
        assert_eq!(format_ram(12 * GIB + GIB / 2, 32 * GIB), "12.5/32G");
        assert_eq!(format_ram(42 * GIB, 128 * GIB), "42/128G");
        assert_eq!(format_ram(8 * GIB, 0), "8.0G");

        assert_eq!(format_rate(0.0), "0K");
        assert_eq!(format_rate(512.0), "0K");
        assert_eq!(format_rate(420.0 * 1024.0), "420K");
        assert_eq!(format_rate(5.4 * 1024.0 * 1024.0), "5.4M");
        assert_eq!(format_rate(125.0 * 1024.0 * 1024.0), "125M");
        assert_eq!(format_net(12.0 * 1024.0 * 1024.0, 256.0 * 1024.0), "↓12M ↑256K");

        let snap = HudSnapshot {
            cpu: 0.42,
            gpu: Some(0.68),
            gpu_heat: Some(71),
            mem_used: 16 * GIB,
            mem_total: 32 * GIB,
            net_down: 2.5 * 1024.0 * 1024.0,
            net_up: 128.0 * 1024.0,
            mic_muted: true,
            clock: "14:35".into(),
        };
        let cfg = HudCfg { enabled: true, corner: HudCorner::TopRight, show_cpu: true, show_gpu: true, show_ram: true, show_net: true, show_clock: true };
        let segs = build_segments(&cfg, &snap);
        assert_eq!(segs.len(), 6);
        assert!(segs.contains(&Segment::MicMuted));
        assert!(segs.contains(&Segment::Clock("14:35".into())));

        let minimal_cfg = HudCfg { enabled: true, corner: HudCorner::TopLeft, show_cpu: true, show_gpu: false, show_ram: false, show_net: false, show_clock: false };
        let minimal_segs = build_segments(&minimal_cfg, &HudSnapshot { cpu: 0.15, ..Default::default() });
        assert_eq!(minimal_segs.len(), 1);
    }

    #[test]
    fn hud_window_flags_and_lazy_lifecycle_are_anticheat_safe() {
        assert!(HUD_EX_STYLE.contains(WS_EX_TOPMOST));
        assert!(HUD_EX_STYLE.contains(WS_EX_TOOLWINDOW));
        assert!(HUD_EX_STYLE.contains(WS_EX_NOACTIVATE));
        assert!(HUD_EX_STYLE.contains(WS_EX_TRANSPARENT));
        assert!(HUD_EX_STYLE.contains(WS_EX_LAYERED));

        let mut hud = PerfHud::new();
        assert!(!hud.is_visible());
        assert!(hud.live.is_none());
        // Updating while hidden does not allocate a window or DComp target.
        let pal = Palette::new(true, sheen_core::color::rgb(0x3b82f6), 0.25);
        hud.update(rect(0.0, 0.0, 1920.0, 1080.0), 1.0, pal, &HudCfg::default(), &HudSnapshot::default());
        assert!(hud.live.is_none());
        hud.set_visible(true);
        assert!(hud.is_visible());
        hud.set_visible(false);
        assert!(!hud.is_visible());
        assert!(hud.live.is_none());
    }

    #[test]
    fn hud_paints_tabular_metrics_on_dark_and_light_smoked_glass() {
        std::thread::spawn(|| {
            use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT};
            let opts = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
            let _dq = unsafe { CreateDispatcherQueueController(opts) }.expect("dispatcher queue");
            let gfx = Gfx::new().expect("WARP gfx");
            let cfg = HudCfg::default();
            const GIB: u64 = 1024 * 1024 * 1024;
            let snap = HudSnapshot {
                cpu: 0.52,
                gpu: Some(0.77),
                gpu_heat: Some(69),
                mem_used: 14 * GIB,
                mem_total: 32 * GIB,
                net_down: 4.2 * 1024.0 * 1024.0,
                net_up: 320.0 * 1024.0,
                mic_muted: true,
                clock: "18:45".into(),
            };
            let segs = build_segments(&cfg, &snap);
            let w = measure_segments(&gfx.shared, &segs);
            assert!(w > 180.0, "expected measured HUD width > 180 DIPs, got {w}");
            for dark in [true, false] {
                let pal = smoked_palette(Palette::new(dark, sheen_core::color::rgb(0x3b82f6), 0.25));
                let px = gfx.offscreen(w.ceil() as u32, HUD_HEIGHT_DIP as u32, 1.0, |p| paint_hud(p, &pal, &segs)).expect("offscreen paint_hud");
                assert!(px.as_chunks::<4>().0.iter().any(|c| c[3] > 0), "expected non-empty rendered pixels for dark={dark}");
            }

            // Exercise real Win32 + DComp lifecycle: show -> update -> verify extended style -> hide destroys HWND.
            let mut hud = PerfHud::new();
            hud.set_visible(true);
            let pal = Palette::new(true, sheen_core::color::rgb(0x3b82f6), 0.25);
            hud.update(rect(0.0, 0.0, 1920.0, 1080.0), 1.0, pal, &cfg, &snap);
            let hwnd = hud.live.as_ref().expect("live HUD window created").hwnd.0;
            unsafe {
                assert!(IsWindow(Some(hwnd)).as_bool());
                let ex = WINDOW_EX_STYLE(GetWindowLongW(hwnd, GWL_EXSTYLE) as u32);
                assert!(ex.contains(WS_EX_TOPMOST), "missing WS_EX_TOPMOST");
                assert!(ex.contains(WS_EX_TOOLWINDOW), "missing WS_EX_TOOLWINDOW");
                assert!(ex.contains(WS_EX_NOACTIVATE), "missing WS_EX_NOACTIVATE");
                assert!(ex.contains(WS_EX_TRANSPARENT), "missing WS_EX_TRANSPARENT");
                assert!(ex.contains(WS_EX_LAYERED), "missing WS_EX_LAYERED");
            }
            hud.set_visible(false);
            assert!(hud.live.is_none());
            unsafe {
                assert!(!IsWindow(Some(hwnd)).as_bool(), "set_visible(false) must destroy HUD HWND");
            }
        })
        .join()
        .expect("hud paint test panicked");
    }

    #[test]
    fn hud_odometer_toggle_and_width_glide_lifecycle() {
        std::thread::spawn(|| {
            use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT};
            let opts = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
            let _dq = unsafe { CreateDispatcherQueueController(opts) }.expect("dispatcher queue");

            let mut hud = PerfHud::new();
            hud.set_visible(true);
            let pal = Palette::new(true, sheen_core::color::rgb(0x3b82f6), 0.25);
            let mut cfg = HudCfg::default();
            let mut snap = HudSnapshot {
                cpu: 0.24,
                gpu: Some(0.55),
                gpu_heat: Some(62),
                mem_used: 12 << 30,
                mem_total: 32 << 30,
                net_down: 1.2 * 1024.0 * 1024.0,
                net_up: 64.0 * 1024.0,
                mic_muted: false,
                clock: "14:30".into(),
            };
            // Odometer enabled (default): creates rolling odometer slots for CPU, GPU, RAM, NET, CLK.
            hud.update(rect(0.0, 0.0, 1920.0, 1080.0), 1.0, pal, &cfg, &snap);
            assert_eq!(hud.live.as_ref().unwrap().odometers.len(), 5);

            // Digit update rolls cleanly; width change (toggling mic_muted + removing GPU) glides glass Shape.
            snap.cpu = 0.78;
            snap.clock = "14:31".into();
            snap.mic_muted = true;
            cfg.show_gpu = false;
            hud.update(rect(0.0, 0.0, 1920.0, 1080.0), 1.0, pal, &cfg, &snap);
            assert_eq!(hud.live.as_ref().unwrap().odometers.len(), 4);

            // Disabling odometer clears all Odometer visuals cleanly and falls back to static layer paint.
            hud.set_motion(false, false);
            hud.update(rect(0.0, 0.0, 1920.0, 1080.0), 1.0, pal, &cfg, &snap);
            assert!(hud.live.as_ref().unwrap().odometers.is_empty());

            // Reduced motion with odometer enabled updates in place without panicking.
            hud.set_motion(true, true);
            snap.cpu = 0.91;
            hud.update(rect(0.0, 0.0, 1920.0, 1080.0), 1.0, pal, &cfg, &snap);
            assert_eq!(hud.live.as_ref().unwrap().odometers.len(), 4);

            hud.set_visible(false);
        })
        .join()
        .expect("hud odometer test panicked");
    }

    #[test]
    fn hud_odometer_slots_fit_measure_shared_across_dpi_and_motion_full_respects_tokens() {
        use sheen_motion::Speed;

        // Motion tokens: Calm => zeta=1.0, speed & slow_mo scale omega, reduced => None.
        let calm = Motion { style: Style::Calm, ..Default::default() };
        assert_eq!(hud_odometer_spring(calm).unwrap().zeta, 1.0);
        assert_eq!(hud_shape_spring(calm).unwrap().zeta, 1.0);

        let normal = Motion::default();
        let slow = Motion { slow_mo: true, ..normal };
        assert!((hud_odometer_spring(slow).unwrap().omega - hud_odometer_spring(normal).unwrap().omega * 0.25).abs() < 1e-3);
        assert!((hud_shape_spring(slow).unwrap().omega - hud_shape_spring(normal).unwrap().omega * 0.25).abs() < 1e-3);

        let relaxed = Motion { speed: Speed::Relaxed, ..normal };
        let snappy = Motion { speed: Speed::Snappy, ..normal };
        assert!(hud_odometer_spring(relaxed).unwrap().omega < hud_odometer_spring(normal).unwrap().omega);
        assert!(hud_odometer_spring(normal).unwrap().omega < hud_odometer_spring(snappy).unwrap().omega);

        let reduced = Motion { reduced: true, ..normal };
        assert!(hud_odometer_spring(reduced).is_none());
        assert!(hud_shape_spring(reduced).is_none());

        // Right-edge shift locks screen-space anchor across SetWindowPos widening.
        let old_win_x = 1500.0;
        let new_win_x = 1460.0;
        let dx = old_win_x - new_win_x;
        let prev = Shape { rect: rect(34.0, 34.0, 320.0, 30.0), radius: 15.0 };
        let shifted = shifted_right_edge_shape(prev, dx);
        assert_eq!(old_win_x + prev.rect.x, new_win_x + shifted.rect.x);
        assert_eq!(old_win_x + prev.rect.right(), new_win_x + shifted.rect.right());
        assert_eq!(shifted.rect.w, prev.rect.w);

        std::thread::spawn(|| {
            use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT};
            let opts = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
            let _dq = unsafe { CreateDispatcherQueueController(opts) }.expect("dispatcher queue");
            let gfx = Gfx::new().expect("gfx");
            const GIB: u64 = 1024 * 1024 * 1024;
            let cfg = HudCfg::default();
            let snap = HudSnapshot {
                cpu: 1.0,
                gpu: Some(1.0),
                gpu_heat: Some(99),
                mem_used: 99 * GIB + (GIB * 9) / 10,
                mem_total: 99 * GIB,
                net_down: 125.0 * 1024.0 * 1024.0,
                net_up: 256.0 * 1024.0,
                mic_muted: true,
                clock: "12:59 PM".into(),
            };
            let segs = build_segments(&cfg, &snap);
            let total_w = measure_segments(&gfx.shared, &segs);
            let pal = smoked_palette(Palette::new(false, sheen_core::color::rgb(0x3b82f6), 0.25));
            let slots = hud_odometer_slots(&gfx.shared, &pal, &segs, HUD_HEIGHT_DIP);
            assert_eq!(slots.len(), 5);
            for (idx, slot) in slots.iter().enumerate() {
                let need_dip = Odometer::measure_shared(&gfx.shared, &slot.text, slot.style);
                assert!(slot.r.w >= need_dip, "HUD slot {} width {} < measure_shared {} ({:?})", slot.key, slot.r.w, need_dip, slot.text);
                assert!(slot.r.right() <= total_w - HUD_PAD_X + 0.5, "HUD slot {} right {} overflows total_w {}", slot.key, slot.r.right(), total_w);
                if let Some(next) = slots.get(idx + 1) {
                    assert!(slot.r.right() + HUD_DIV_GAP <= next.r.x + 0.5, "HUD slot {} ({:?}) encroaches on divider before {} ({:?})", slot.key, slot.r, next.key, next.r);
                }
                for scale in [1.0f32, 1.25, 1.5, 2.0, 2.5] {
                    let pr_w = (slot.r.w * scale).ceil().max(1.0);
                    let need_px = (need_dip * scale).round();
                    assert!(need_px <= pr_w, "HUD slot {} rendered {need_px}px > {pr_w}px at scale {scale} ({:?})", slot.key, slot.text);
                }
            }

            // Live PerfHud widening at TopRight and BottomRight preserves screen-space right edge cleanly.
            for corner in [HudCorner::TopRight, HudCorner::BottomRight] {
                let mut hud = PerfHud::new();
                hud.set_motion_full(true, Motion { style: Style::Calm, ..Default::default() });
                hud.set_visible(true);
                let mut c = HudCfg { corner, show_gpu: false, ..Default::default() };
                let mut s = HudSnapshot { cpu: 0.20, mem_used: 8 * GIB, mem_total: 32 * GIB, net_down: 1024.0, net_up: 1024.0, mic_muted: false, clock: "9:59".into(), ..Default::default() };
                let work = rect(0.0, 0.0, 1920.0, 1080.0);
                let light_pal = Palette::new(false, sheen_core::color::rgb(0x3b82f6), 0.25);
                hud.update(work, 1.25, light_pal, &c, &s);
                let before_right = {
                    let l = hud.live.as_ref().unwrap();
                    l.win_rect.0 as f32 + l.local_pill.unwrap().rect.right()
                };
                // Widen significantly (enable GPU + mic_muted + longer net + 12h clock) -> triggers SetWindowPos shift.
                c.show_gpu = true;
                s.gpu = Some(0.95);
                s.gpu_heat = Some(82);
                s.mic_muted = true;
                s.net_down = 125.0 * 1024.0 * 1024.0;
                s.clock = "12:59 PM".into();
                hud.update(work, 1.25, light_pal, &c, &s);
                let after_right = {
                    let l = hud.live.as_ref().unwrap();
                    l.win_rect.0 as f32 + l.local_pill.unwrap().rect.right()
                };
                assert!((before_right - after_right).abs() <= 1.5, "{corner:?} right edge jumped: before={before_right}, after={after_right}");
                hud.set_visible(false);
            }
        })
        .join()
        .expect("hud dpi/right-edge test panicked");
    }
}
