//! An ordinary window of Windows, made of the same glass as the bar: it can be moved, snapped, maximised and closed like
//! any other. Only its frame is ours.
use super::ink::Ink;
use super::reel::Reel;
use sheen_apps::ui::{Cmd, Cursor, Input, Key, Out, Tactile};
use sheen_apps::{Canvas, Color, Palette, Rect};
use sheen_compose::gfx::{Gfx, Layer};
use sheen_compose::glass::{fade, quiet, ui_color};
use sheen_compose::painter::Bitmap;
use sheen_core::config::{Config, Glass, Lang, Theme};
use sheen_platform::image::Pixels;
use sheen_platform::util::{self, hwnd, id};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::System::Threading::INFINITE;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::Ime::{GCS_COMPSTR, GCS_RESULTSTR};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::PropertiesSystem::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

/// Something that has to happen on the thread of the window, while nothing of it is in use: menus, dialogs, dragging.
pub type Errand = Box<dyn FnOnce(isize)>;

pub trait App {
    fn title(&self) -> String;
    fn frame(&mut self, c: &mut dyn Canvas, i: &Input, p: &Palette, size: (f32, f32), scale: f32) -> Out;
    /// Take in what the workers found out. `true` if there was anything.
    fn hear(&mut self, now: f64) -> bool;
    fn errands(&mut self, h: isize, now: f64) -> Vec<Errand>;
    /// Something is dragged over the window, or no longer. The answer is the folder it would land in.
    fn dragged(&mut self, _at: Option<(f32, f32)>, _size: (f32, f32)) -> Option<String> {
        None
    }
    fn shown(&mut self, _on: bool) {}
    fn copy_data(&mut self, _dw_data: usize, _bytes: &[u8]) {}
    /// A disk is about to be formatted and must not be in use (`true`), or that is over.
    fn disk(&mut self, _letter: char, _leave: bool, _now: f64) {}
}

/// What makes one kind of window different from another.
pub struct Kind {
    pub class: PCWSTR,
    pub app_id: &'static str,
    /// The number of its icon among the resources.
    pub icon: u16,
    pub name: &'static str,
    pub size: (f32, f32),
    pub least: (f32, f32),
    /// The window it belongs to: it opens over the middle of that.
    pub over: Option<isize>,
}
impl Kind {
    /// What its place is remembered as.
    fn place(&self) -> String {
        format!("{}{}", self.app_id, if self.over.is_some() { ".Ask" } else { "" })
    }
}

/// How long each frame took to draw, in milliseconds, without the wait for the screen.
#[cfg(feature = "check")]
pub static FRAMES: std::sync::Mutex<Vec<f32>> = std::sync::Mutex::new(vec![]);

/// Whose work is done.
pub const WAKE: u32 = WM_APP + 1;
const TIMER: usize = 1;
const DRAG_TIMER: usize = 2;
/// Maximum wait for a single DWM compositor clock tick (~40 Hz floor while keeping
/// `WM_CLOSE` / `SendMessage` responsive on stalled or headless displays).
const COMPOSITOR_CLOCK_TIMEOUT_MS: u32 = 25;
/// Minimum elapsed time since last present before an idle wake may skip waiting on the compositor clock.
const IDLE_WAKE_PACING_WINDOW: Duration = Duration::from_millis(16);
/// If a paced `Present(1)` fallback completes faster than this, the display is occluded/headless.
const OCCLUDED_SPIN_THRESHOLD: Duration = Duration::from_millis(4);
/// Sleep duration used to cap occluded fallback pacing (~60 Hz instead of a 333 Hz spin).
const OCCLUDED_SLEEP: Duration = Duration::from_millis(16);
/// How much body the glass has. It lies behind long lists, so it has more than the bar.
const BODY: f32 = 0.55;

type WaitCompositorClockFn = unsafe extern "system" fn(u32, *const HANDLE, u32) -> u32;

fn resolve_wait_compositor_clock() -> Option<WaitCompositorClockFn> {
    static FN: OnceLock<Option<WaitCompositorClockFn>> = OnceLock::new();
    *FN.get_or_init(|| unsafe {
        let module = GetModuleHandleW(w!("dcomp.dll")).or_else(|_| LoadLibraryW(w!("dcomp.dll"))).ok()?;
        let proc = GetProcAddress(module, s!("DCompositionWaitForCompositorClock"))?;
        Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, WaitCompositorClockFn>(proc))
    })
}

/// Outcome of a `DCompositionWaitForCompositorClock` wait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClockWait {
    /// Compositor clock ticked (`WAIT_OBJECT_0`).
    Synced,
    /// Display/session is occluded or off (`STATUS_GRAPHICS_PRESENT_OCCLUDED`); returned immediately.
    Occluded,
    /// Timed out waiting for a compositor tick (`WAIT_TIMEOUT`).
    Timeout,
    /// `DCompositionWaitForCompositorClock` is unavailable or failed.
    Unavailable,
}

fn classify_clock_wait(ret: u32) -> ClockWait {
    if ret == WAIT_OBJECT_0.0 {
        ClockWait::Synced
    } else if ret == STATUS_GRAPHICS_PRESENT_OCCLUDED.0 as u32 || ret == ERROR_GRAPHICS_PRESENT_OCCLUDED.0 as u32 {
        ClockWait::Occluded
    } else if ret == WAIT_TIMEOUT.0 {
        ClockWait::Timeout
    } else {
        ClockWait::Unavailable
    }
}

/// Synchronize with the next DWM compositor clock VBlank when `DCompositionWaitForCompositorClock`
/// is exported by `dcomp.dll`. Distinguishes occluded sessions and timeouts cleanly so callers
/// never crash, block indefinitely, or spin at 333 Hz.
pub(crate) fn wait_compositor_clock(timeout_ms: u32) -> ClockWait {
    let Some(f) = resolve_wait_compositor_clock() else {
        return ClockWait::Unavailable;
    };
    let ret = unsafe { f(0, std::ptr::null(), timeout_ms) };
    classify_clock_wait(ret)
}

/// Only skip waiting on the compositor clock when waking from idle at least one 60 Hz frame after
/// the previous present; interleaved high-poll mouse packets stay VBlank-paced instead of storming `Present(0)`.
fn should_skip_clock_wait(was_in_burst: bool, last_present: Option<Instant>, now: Instant) -> bool {
    !was_in_burst && last_present.is_none_or(|t| now.saturating_duration_since(t) >= IDLE_WAKE_PACING_WINDOW)
}

/// Returns `(hurry, need_occluded_guard)` for a frame given whether the clock wait was skipped,
/// whether the compositor clock exists, and the wait outcome.
fn present_cadence(skip_wait: bool, has_clock: bool, clock_wait: ClockWait) -> (bool, bool) {
    let synced = clock_wait == ClockWait::Synced;
    let hurry = synced || (skip_wait && has_clock);
    let need_occluded_guard = !skip_wait && !synced;
    (hurry, need_occluded_guard)
}

/// Sleep until there is something to do: nothing runs meanwhile. Not in `GetMessageW`, which deals with messages that
/// are *sent* without coming back. Losing the focus, another theme and what a second copy hands over all come that
/// way, and would not be drawn until the mouse moves.
fn rest(ms: u32) {
    unsafe {
        MsgWaitForMultipleObjectsEx(None, ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
    }
}

/// Converts a `WM_MOUSEWHEEL` raw delta (`120` = one standard notch) and `SPI_GETWHEELSCROLLLINES`
/// directly into wheel units for `sheen_apps::ui::Scroll::run` (which performs single-stage smooth
/// scrolling). Passing every discrete and Precision Touchpad sub-notch delta directly conserves
/// 100% of travel with zero double-smoothing lag.
fn wheel_delta(raw: i16, lines: u32) -> f32 {
    raw as f32 / 120.0 * (lines.clamp(1, 20) as f32 / 3.0)
}

struct Haze {
    monitor: util::Monitor,
    visual: SpriteVisual,
    _layer: Layer,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct GlowState {
    scale: f32,
    opacity: f32,
    offset: (f32, f32),
}

fn glow_layout(scale: f32, inside: bool, mouse: (f32, f32), dark: bool, lit: f32) -> (f32, f32, Option<(f32, f32)>) {
    let reach = 300.0 * scale;
    let op = if inside { (if dark { 0.085 } else { 0.30 }) * lit } else { 0.0 };
    let offset = if inside && op > 0.0 { Some((mouse.0 * scale - reach, mouse.1 * scale - reach)) } else { None };
    (reach * 2.0, op, offset)
}

struct Host {
    app: Box<dyn App>,
    kind: Kind,
    win: isize,
    gfx: Rc<Gfx>,
    ink: Ink,
    _target: DesktopWindowTarget,
    root: ContainerVisual,
    base: SpriteVisual,
    /// The wallpaper, blurred, or what is behind the window.
    behind: ContainerVisual,
    tint: SpriteVisual,
    glow: SpriteVisual,
    glow_state: GlowState,
    content: SpriteVisual,
    haze: Vec<Haze>,
    news: Receiver<Walls>,
    tell: Sender<Walls>,
    pal: Palette,
    accent: Color,
    cfg: Config,
    cfg_at: Option<std::time::SystemTime>,
    scale: f32,
    size: (u32, u32),
    start: Instant,
    last: f64,
    moving: bool,
    closing: bool,
    /// Windows has its animations off, so nothing glides here either.
    still: bool,
    /// What the preview plays.
    reel: Option<Reel>,
    at: Option<f64>,
    title: String,
}
struct Walls {
    accent: Option<Color>,
    pictures: Vec<(util::Monitor, Pixels)>,
}
/// Where the window can be taken hold of, in its own units.
#[derive(Default)]
struct Hits {
    caption: Vec<Rect>,
    solid: Vec<Rect>,
    max: Option<Rect>,
    ime_rect: Option<Rect>,
    cursor: Cursor,
    scale: f32,
}
#[derive(Default)]
struct Keyboard {
    high: u16,
}

thread_local! {
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
    static INPUT: RefCell<Input> = RefCell::new(Input::default());
    static HITS: RefCell<Hits> = RefCell::new(Hits::default());
    static KEYS: RefCell<Keyboard> = RefCell::new(Keyboard::default());
    static DIRTY: Cell<bool> = const { Cell::new(true) };
    static CLOSING: Cell<bool> = const { Cell::new(false) };
    static LAST_PRESENT: Cell<Option<Instant>> = const { Cell::new(None) };
    static LAST_DRAG: Cell<Option<Instant>> = const { Cell::new(None) };
    /// How large text shall be, from the settings of Windows.
    static TEXT: Cell<f32> = const { Cell::new(1.0) };
    static LEAST: Cell<(f32, f32)> = const { Cell::new((400.0, 300.0)) };
    /// The menu of Windows that is open just now and wants to hear about its own drawing.
    pub static MENU: RefCell<Option<windows::Win32::UI::Shell::IContextMenu2>> = const { RefCell::new(None) };
    static CLIPBOARD: Cell<bool> = const { Cell::new(true) };
    static DISKS: Cell<bool> = const { Cell::new(false) };
}

pub fn dirty() {
    DIRTY.set(true);
}
/// Whether the clipboard changed since the last time.
pub fn clipboard_changed() -> bool {
    CLIPBOARD.replace(false)
}
/// Whether a disk was plugged in or taken out since the last time.
pub fn disks_changed() -> bool {
    DISKS.replace(false)
}
fn disk_message() -> u32 {
    static M: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *M.get_or_init(|| unsafe { RegisterWindowMessageW(w!("SheenDisk")) })
}
/// Every window of Files hears that a disk is about to be formatted, or that this is over, and has acted on it when this returns.
pub fn tell_disk(letter: char, leave: bool) {
    for class in [w!("SheenFiles"), w!("SheenAsk")] {
        let mut h = None;
        while let Ok(next) = unsafe { FindWindowExW(None, h, class, None) } {
            unsafe { SendMessageTimeoutW(next, disk_message(), WPARAM(letter as usize), LPARAM(leave as isize), SMTO_ABORTIFHUNG, 2000, None) };
            h = Some(next);
        }
    }
}
pub fn wake(h: isize) {
    unsafe {
        let _ = PostMessageW(Some(hwnd(h)), WAKE, WPARAM(0), LPARAM(0));
    }
}
/// What somebody who does not see the window wants of a thing in it.
pub fn poked(h: isize, id: u64, a: crate::uia::Ask) {
    use crate::uia::Ask;
    use sheen_apps::ui::Poke;
    let poke = match a {
        Ask::Press => Poke::Press,
        Ask::Focus => Poke::Focus,
        Ask::Value(v) => Poke::Value(v),
        Ask::Text(s) => Poke::Text(s),
    };
    input(|i| i.poke = Some((id, poke)));
    wake(h);
}
/// Close a window of ours from any thread.
pub fn shut(h: isize) {
    unsafe {
        let _ = PostMessageW(Some(hwnd(h)), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}
fn input(f: impl FnOnce(&mut Input)) {
    if CLOSING.get() {
        return;
    }
    INPUT.with_borrow_mut(f);
    dirty();
}

fn seconds(h: &Host) -> f64 {
    h.start.elapsed().as_secs_f64()
}

fn read_look(cfg: &Config, accent: Color, sys: &util::SystemLook) -> Palette {
    if let Some(c) = sys.contrast {
        return Palette::of_contrast(c.map(sheen_core::color::rgb));
    }
    let dark = match cfg.look.theme {
        Theme::Dark => true,
        Theme::Light => false,
        Theme::Auto => sys.dark,
    };
    let own = match cfg.look.accent.as_str() {
        "windows" => sys.accent.map(|c| sheen_core::color::readable(sheen_core::color::rgb(c))),
        c => Color::parse(c),
    };
    Palette::new(dark, own.unwrap_or(accent), cfg.look.tint).lit(cfg.look.light)
}
fn cfg_time() -> Option<std::time::SystemTime> {
    std::fs::metadata(crate::app::file("config.toml")).and_then(|m| m.modified()).ok()
}
const ACCENT: &str = "accent.txt";

impl Host {
    fn new(kind: Kind, app: Box<dyn App>, win: isize) -> Result<Host> {
        let gfx = Gfx::fast()?;
        let c = gfx.compositor.clone();
        let target = unsafe { c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd(win), false)? };
        let root = c.CreateContainerVisual()?;
        target.SetRoot(&root)?;
        let (base, behind, tint, glow, content) = (c.CreateSpriteVisual()?, c.CreateContainerVisual()?, c.CreateSpriteVisual()?, c.CreateSpriteVisual()?, c.CreateSpriteVisual()?);
        glow.SetOpacity(0.0)?;
        for v in [base.cast::<Visual>()?, behind.cast()?, tint.cast()?, glow.cast()?, content.cast()?] {
            root.Children()?.InsertAtTop(&v)?;
        }
        let ink = Ink::new(&gfx)?;
        content.SetBrush(ink.brush())?;
        let cfg = Config::load(&crate::app::file("config.toml"));
        if !cfg.look.font.is_empty() {
            gfx.shared.set_family(&cfg.look.font);
        }
        let accent = std::fs::read_to_string(crate::app::file(ACCENT)).ok().and_then(|s| Color::parse(&s)).unwrap_or(sheen_core::color::rgb(0x7aa2f7));
        let (tell, news) = channel();
        TEXT.set(util::system_look().text);
        let scale = scale_of(unsafe { GetDpiForWindow(hwnd(win)) });
        HITS.with_borrow_mut(|x| x.scale = scale);
        let mut h = Host {
            app,
            kind,
            win,
            gfx,
            ink,
            _target: target,
            root,
            base,
            behind,
            tint,
            glow,
            glow_state: GlowState::default(),
            content,
            haze: vec![],
            news,
            tell,
            pal: read_look(&cfg, accent, &util::system_look()),
            accent,
            cfg,
            cfg_at: cfg_time(),
            scale,
            size: (0, 0),
            start: Instant::now(),
            last: 0.0,
            moving: true,
            closing: false,
            still: false,
            reel: None,
            at: None,
            title: String::new(),
        };
        h.restyle()?;
        h.ask_walls();
        Ok(h)
    }
    /// Does Windows blur what is behind the window? It would do so again with every frame of the screen, over as much of it as the
    /// window covers. So that is only for those who ask for it, and the others get a picture that is blurred once.
    fn live(&self) -> bool {
        !self.solid() && self.cfg.look.live_windows && util::system_look().transparency && util::win11() && matches!(self.cfg.look.glass, Glass::Live | Glass::Mixed)
    }
    fn solid(&self) -> bool {
        self.pal.contrast || self.cfg.look.glass == Glass::Solid
    }
    fn restyle(&mut self) -> Result<()> {
        let sys = util::system_look();
        sheen_core::i18n::set_polish(match self.cfg.general.language {
            Lang::Auto => sys.polish,
            Lang::En => false,
            Lang::Pl => true,
        });
        self.pal = read_look(&self.cfg, self.accent, &sys);
        self.still = !sys.animations;
        TEXT.set(sys.text);
        let c = self.gfx.compositor.clone();
        self.base.SetBrush(&c.CreateColorBrushWithColor(ui_color(self.pal.solid.alpha(1.0)))?)?;
        let tint = c.CreateLinearGradientBrush()?;
        tint.SetStartPoint(Vector2 { X: 0.0, Y: 0.0 })?;
        tint.SetEndPoint(Vector2 { X: 0.0, Y: 1.0 })?;
        for (at, col) in [(0.0, self.pal.tint.0), (1.0, self.pal.tint.1)] {
            tint.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(at, ui_color(col.alpha(col.a.max(BODY))))?)?;
        }
        self.tint.SetBrush(&tint)?;
        let glow = c.CreateRadialGradientBrush()?;
        let spark = self.pal.spark();
        for (at, k) in [(0.0, 1.0), (0.35, 0.62), (0.7, 0.18), (1.0, 0.0)] {
            glow.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(at, ui_color(spark.alpha(spark.a * k)))?)?;
        }
        self.glow.SetBrush(&glow)?;
        self.glow.SetSize(Vector2 { X: 600.0 * self.scale, Y: 600.0 * self.scale })?;
        self.glow_state.scale = self.scale;
        self.behind.Children()?.RemoveAll()?;
        if self.solid() {
            self.haze.clear();
        } else if self.live() {
            self.haze.clear();
            if let Ok(b) = c.CreateHostBackdropBrush() {
                let v = c.CreateSpriteVisual()?;
                v.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
                v.SetBrush(&quiet(&c, &b.cast()?, &self.pal)?.0)?;
                self.behind.Children()?.InsertAtTop(&v)?;
            }
        } else {
            for h in &self.haze {
                h.visual.SetBrush(&quiet(&c, &h._layer.brush().cast()?, &self.pal)?.0)?;
                self.behind.Children()?.InsertAtTop(&h.visual)?;
            }
        }
        let dark = BOOL::from(self.pal.dark);
        unsafe {
            let _ = DwmSetWindowAttribute(hwnd(self.win), DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as _, 4);
        }
        self.place();
        dirty();
        Ok(())
    }
    /// The colour of the wallpaper and, unless what is behind the window shows through, a picture of it.
    fn ask_walls(&self) {
        let pictures = !self.live() && !self.solid();
        let (tell, win) = (self.tell.clone(), self.win);
        util::thread("wallpaper", move || {
            use sheen_platform::wallpaper::{current, pixels};
            let all = util::monitors();
            let main = all.first().map_or((0, 0), |m| (m.x + m.w / 2, m.y + m.h / 2));
            let accent = sheen_core::color::accent(&pixels(&current(main.0, main.1), 320, 180).rgba());
            let mut v = vec![];
            if pictures {
                for m in all {
                    if let Some(p) = sheen_platform::wallpaper::blurred(&current(m.x + m.w / 2, m.y + m.h / 2), (m.w / 8).max(1) as u32, (m.h / 8).max(1) as u32, 11, false) {
                        v.push((m, p));
                    }
                }
            }
            let _ = tell.send(Walls { accent, pictures: v });
            wake(win);
        });
    }
    fn hear_walls(&mut self) -> Result<()> {
        while let Ok(w) = self.news.try_recv() {
            if let Some(a) = w.accent {
                if a != self.accent {
                    let _ = std::fs::write(crate::app::file(ACCENT), a.hex());
                }
                self.accent = a;
            }
            let first = self.haze.is_empty();
            self.haze.clear();
            for (monitor, p) in w.pictures {
                let layer = self.gfx.layer()?;
                let b = Bitmap::new(p.w, p.h, p.bgra);
                layer.paint(b.w as f32, b.h as f32, 1.0, |q| q.image(&b, q.area(), 0.0, 1.0))?;
                layer.stretch()?;
                let visual = self.gfx.compositor.CreateSpriteVisual()?;
                visual.SetSize(Vector2 { X: monitor.w as f32, Y: monitor.h as f32 })?;
                if first {
                    fade(&visual, Some(0.0), 1.0, Duration::from_millis(260), Duration::ZERO)?;
                }
                self.haze.push(Haze { monitor, visual, _layer: layer });
            }
            self.restyle()?;
        }
        Ok(())
    }
    /// The picture of the wallpaper stays with the screen while the window moves over it.
    fn place(&self) {
        let mut p = POINT::default();
        unsafe {
            let _ = ClientToScreen(hwnd(self.win), &mut p);
        }
        for h in &self.haze {
            let _ = h.visual.SetOffset(Vector3 { X: (h.monitor.x - p.x) as f32, Y: (h.monitor.y - p.y) as f32, Z: 0.0 });
        }
    }
    fn resize(&mut self) -> Result<()> {
        let mut r = RECT::default();
        unsafe {
            GetClientRect(hwnd(self.win), &mut r)?;
            self.scale = scale_of(GetDpiForWindow(hwnd(self.win)));
        }
        HITS.with_borrow_mut(|h| h.scale = self.scale);
        let size = (r.right.max(1) as u32, r.bottom.max(1) as u32);
        if size != self.size {
            self.size = size;
            let v = Vector2 { X: size.0 as f32, Y: size.1 as f32 };
            self.root.SetSize(v)?;
            self.behind.SetSize(v)?;
            for s in [&self.base, &self.tint, &self.content] {
                s.SetSize(v)?;
            }
        }
        Ok(())
    }
    fn units(&self) -> (f32, f32) {
        (self.size.0 as f32 / self.scale, self.size.1 as f32 / self.scale)
    }
    /// The settings may have changed while we were not looked at.
    fn look_again(&mut self) {
        let t = cfg_time();
        if t != self.cfg_at {
            self.cfg_at = t;
            self.cfg = Config::load(&crate::app::file("config.toml"));
            self.gfx.shared.set_family(&self.cfg.look.font);
            let _ = self.restyle();
            if self.haze.is_empty() && !self.live() && !self.solid() {
                self.ask_walls();
            }
        }
    }

    fn frame(&mut self, hurry: bool) -> Vec<Errand> {
        DIRTY.set(false);
        if self.closing {
            return vec![];
        }
        let _ = self.resize();
        let _ = self.hear_walls();
        let now = seconds(self);
        let win = hwnd(self.win);
        self.app.hear(now);
        let raw_dt = ((now - self.last) as f32).clamp(0.0, 0.1);
        // Avoid a large first-frame jump in `Scroll::run` when waking out of idle.
        let dt = if !self.moving && raw_dt > 0.04 { 1.0 / 60.0 } else { raw_dt };
        let i = INPUT.with_borrow_mut(|i| {
            (i.now, i.dt, i.still) = (now, dt, self.still);
            i.film = self.reel.as_ref().map(Reel::tell);
            i.heard = crate::uia::heard(self.win);
            unsafe {
                i.maximized = IsZoomed(win).as_bool();
                (i.ctrl, i.shift, i.alt) = (held(VK_CONTROL), held(VK_SHIFT), held(VK_MENU));
            }
            let out = i.clone();
            i.settle();
            out
        });
        self.last = now;
        let (size, scale, pal) = (self.units(), self.scale, self.pal);
        //skip unchanged compositor writes + track dpi scale separately from WM_DPICHANGED
        let (glow_size, op, off) = glow_layout(scale, i.inside, i.mouse, pal.dark, pal.lit);
        if self.glow_state.scale != scale {
            let _ = self.glow.SetSize(Vector2 { X: glow_size, Y: glow_size });
            self.glow_state.scale = scale;
        }
        if self.glow_state.opacity != op {
            let _ = self.glow.SetOpacity(op);
            self.glow_state.opacity = op;
        }
        if let Some((ox, oy)) = off {
            if self.glow_state.offset != (ox, oy) {
                let _ = self.glow.SetOffset(Vector3 { X: ox, Y: oy, Z: 0.0 });
                self.glow_state.offset = (ox, oy);
            }
        }
        let mut out = None;
        let app = &mut self.app;
        let done = self.ink.draw(self.size.0, self.size.1, scale, hurry, |c| {
            #[cfg(feature = "check")]
            let at = Instant::now();
            out = Some(app.frame(c, &i, &pal, size, scale));
            #[cfg(feature = "check")]
            FRAMES.lock().unwrap().push(at.elapsed().as_secs_f32() * 1000.0);
        });
        if done.is_err() {
            // The graphics card was taken away, or its driver replaced. Begin again.
            self.gfx.recover();
            if let Ok(ink) = Ink::new(&self.gfx) {
                let _ = self.content.SetBrush(ink.brush());
                self.ink = ink;
            }
            self.ask_walls();
            std::thread::sleep(Duration::from_millis(30));
            dirty();
        }
        let out = out.unwrap_or_default();
        if let Some(t) = out.tactile {
            self.look_again();
            if self.cfg.look.sound_fx {
                let cue = match t {
                    Tactile::Click => sheen_platform::sound_fx::Cue::Click,
                    Tactile::ToggleOn => sheen_platform::sound_fx::Cue::ToggleOn,
                    Tactile::ToggleOff => sheen_platform::sound_fx::Cue::ToggleOff,
                };
                sheen_platform::sound_fx::play(cue, self.cfg.look.sound_volume, false);
            }
        }
        (self.moving, self.at) = (out.moving, out.at);
        if i.heard {
            let (mut w, mut c) = (RECT::default(), POINT::default());
            unsafe {
                let _ = GetWindowRect(win, &mut w);
                let _ = ClientToScreen(win, &mut c);
            }
            crate::uia::publish_app(self.win, &self.app.title(), &out.said, scale, ((c.x - w.left) as f32, (c.y - w.top) as f32));
            if let Some(s) = &out.aloud {
                crate::uia::announce_app(self.win, s);
            }
        }
        if self.reel.is_some() || out.film.is_some() {
            self.reel = Reel::follow(self.reel.take(), out.film, self.win, &self.gfx, &self.root, self.scale);
        }
        let ime_rect = out.ime_rect;
        HITS.with_borrow_mut(|h| {
            let turned = h.cursor != out.cursor;
            *h = Hits { caption: out.caption, solid: out.solid, max: out.maximize, ime_rect, cursor: out.cursor, scale };
            if turned {
                show_cursor(h.cursor);
            }
        });
        if ime_rect.is_some() {
            place_ime(win);
        }
        let title = self.app.title();
        if title != self.title {
            unsafe {
                let _ = SetWindowTextW(win, &HSTRING::from(&title));
            }
            self.title = title;
        }
        let mut errands = self.app.errands(self.win, now);
        for c in out.cmds {
            errands.push(match c {
                Cmd::Minimize => Box::new(|h| show(h, SW_MINIMIZE)),
                Cmd::Maximize => Box::new(|h| show(h, if unsafe { IsZoomed(hwnd(h)).as_bool() } { SW_RESTORE } else { SW_MAXIMIZE })),
                Cmd::Close => Box::new(|h| unsafe {
                    let _ = PostMessageW(Some(hwnd(h)), WM_CLOSE, WPARAM(0), LPARAM(0));
                }),
                Cmd::Copy(s) => Box::new(move |h| {
                    sheen_platform::clipboard::write(h, &sheen_platform::clipboard::Clip::Text(s));
                }),
                Cmd::Paste => Box::new(|h| {
                    if let Some(sheen_platform::clipboard::Clip::Text(s)) = sheen_platform::clipboard::read(h) {
                        // A field has one line.
                        input(|i| i.pasted = Some(s.lines().next().unwrap_or("").to_string()));
                    }
                }),
            });
        }
        errands
    }
}

fn show(h: isize, how: SHOW_WINDOW_CMD) {
    unsafe {
        let _ = ShowWindow(hwnd(h), how);
    }
}
fn held(k: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(k.0 as i32) < 0 }
}
fn show_cursor(c: Cursor) {
    unsafe {
        let which = match c {
            Cursor::Arrow => IDC_ARROW,
            Cursor::Text => IDC_IBEAM,
            Cursor::Sideways => IDC_SIZEWE,
        };
        if let Ok(c) = LoadCursorW(None, which) {
            SetCursor(Some(c));
        }
    }
}

/// Draw, and then do what came of it.
fn frame(hurry: bool) {
    if CLOSING.get() {
        DIRTY.set(false);
        return;
    }
    let made = HOST.with(|h| {
        h.try_borrow_mut().ok().and_then(|mut h| {
            let h = h.as_mut()?;
            if h.closing {
                DIRTY.set(false);
                return None;
            }
            let errands = h.frame(hurry);
            LAST_PRESENT.set(Some(Instant::now()));
            Some((errands, h.win))
        })
    });
    if let Some((errands, win)) = made {
        for e in errands {
            if CLOSING.get() {
                break;
            }
            e(win);
            dirty();
        }
    }
}
fn with<T>(f: impl FnOnce(&mut Host) -> T) -> Option<T> {
    HOST.with(|h| h.try_borrow_mut().ok().and_then(|mut h| h.as_mut().map(f)))
}
fn place_ime(h: HWND) {
    let info = HITS.with_borrow(|s| s.ime_rect.map(|r| (r, s.scale)));
    if let Some((r, scale)) = info {
        let s = if scale > 0.0 { scale } else { 1.0 };
        unsafe {
            util::ime_place(id(h), (r.x * s).round() as i32, (r.y * s).round() as i32, (r.h * s).round() as i32);
        }
    }
}
/// Something is dragged over the window by the hand of Windows, which keeps our own loop from running.
pub fn dragged(screen: Option<(i32, i32)>) -> Option<String> {
    if CLOSING.get() {
        return None;
    }
    let (to, win) = with(|h| {
        if h.closing {
            return None;
        }
        let at = screen.map(|(x, y)| {
            let mut p = POINT { x, y };
            unsafe {
                let _ = ScreenToClient(hwnd(h.win), &mut p);
            }
            (p.x as f32 / h.scale, p.y as f32 / h.scale)
        });
        let size = h.units();
        input(|i| {
            i.dragged = at.is_some();
            if let Some(at) = at {
                (i.mouse, i.inside) = (at, true);
            }
        });
        Some((h.app.dragged(at, size), h.win))
    })
    .flatten()?;
    if screen.is_none() {
        LAST_DRAG.set(None);
        unsafe {
            let _ = KillTimer(Some(hwnd(win)), DRAG_TIMER);
        }
        dirty();
        return to;
    }
    let now = Instant::now();
    let due = LAST_DRAG.get().is_none_or(|t| now.duration_since(t) >= Duration::from_millis(16));
    if due {
        LAST_DRAG.set(Some(now));
        unsafe {
            let _ = KillTimer(Some(hwnd(win)), DRAG_TIMER);
        }
        frame(true);
    } else {
        dirty();
        unsafe {
            SetTimer(Some(hwnd(win)), DRAG_TIMER, 16, None);
        }
    }
    to
}

/// Pixels for one unit: as large as the screen wants it, times as large as the text shall be.
fn scale_of(dpi: u32) -> f32 {
    (if dpi == 0 { 96 } else { dpi.max(48) }) as f32 / 96.0 * TEXT.get()
}
fn frame_width(h: HWND) -> i32 {
    unsafe {
        let dpi = GetDpiForWindow(h);
        GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    }
}
fn at(h: HWND, l: LPARAM, screen: bool) -> (f32, f32) {
    let mut p = POINT { x: (l.0 & 0xffff) as i16 as i32, y: (l.0 >> 16 & 0xffff) as i16 as i32 };
    if screen {
        unsafe {
            let _ = ScreenToClient(h, &mut p);
        }
    }
    let k = HITS.with_borrow(|h| if h.scale > 0.0 { h.scale } else { 1.0 });
    (p.x as f32 / k, p.y as f32 / k)
}
fn follow(h: HWND, frame: bool) {
    let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: if frame { TME_LEAVE | TME_NONCLIENT } else { TME_LEAVE }, hwndTrack: h, dwHoverTime: 0 };
    unsafe {
        let _ = TrackMouseEvent(&mut t);
    }
}
fn button(m: u32) -> usize {
    match m {
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_LBUTTONUP => 0,
        WM_RBUTTONDOWN | WM_RBUTTONUP | WM_RBUTTONDBLCLK => 1,
        _ => 2,
    }
}
fn key(vk: u16) -> Option<Key> {
    Some(match VIRTUAL_KEY(vk) {
        VK_LEFT => Key::Left,
        VK_RIGHT => Key::Right,
        VK_UP => Key::Up,
        VK_DOWN => Key::Down,
        VK_HOME => Key::Home,
        VK_END => Key::End,
        VK_PRIOR => Key::PageUp,
        VK_NEXT => Key::PageDown,
        VK_RETURN => Key::Enter,
        VK_ESCAPE => Key::Escape,
        VK_TAB => Key::Tab,
        VK_BACK => Key::Back,
        VK_DELETE => Key::Delete,
        VK_SPACE => Key::Space,
        VK_APPS => Key::Menu,
        _ if (0x70..=0x7B).contains(&vk) => Key::F((vk - 0x6F) as u8),
        // Both together make letters on many keyboards.
        _ if matches!(vk, 0x30..=0x39 | 0x41..=0x5A) && held(VK_CONTROL) != held(VK_MENU) => Key::Char(vk as u8 as char),
        _ => return None,
    })
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        let default = || DefWindowProcW(h, m, w, l);
        match m {
            WM_NCCALCSIZE if w.0 != 0 => {
                // The sides and the lower edge stay with Windows, invisible, so that shadow, snapping and dragging an
                // edge work as everywhere. The title bar is ours.
                let p = &mut *(l.0 as *mut NCCALCSIZE_PARAMS);
                let top = p.rgrc[0].top;
                let r = default();
                if r.0 != 0 {
                    return r;
                }
                p.rgrc[0].top = top + if IsZoomed(h).as_bool() { frame_width(h) } else { 0 };
                return LRESULT(0);
            }
            WM_NCHITTEST => {
                let r = default();
                if r.0 != HTCLIENT as isize {
                    return r;
                }
                let mut p = POINT { x: (l.0 & 0xffff) as i16 as i32, y: (l.0 >> 16 & 0xffff) as i16 as i32 };
                let _ = ScreenToClient(h, &mut p);
                if !IsZoomed(h).as_bool() {
                    let edge = frame_width(h);
                    let mut c = RECT::default();
                    let _ = GetClientRect(h, &mut c);
                    if p.y < edge * 3 / 4 {
                        return LRESULT(if p.x < edge * 2 {
                            HTTOPLEFT
                        } else if p.x > c.right - edge * 2 {
                            HTTOPRIGHT
                        } else {
                            HTTOP
                        } as isize);
                    }
                }
                let (x, y) = at(h, l, true);
                return HITS.with_borrow(|s| {
                    LRESULT(if s.max.is_some_and(|r| r.contains(x, y)) {
                        // This is what makes Windows offer its layouts.
                        HTMAXBUTTON
                    } else if s.caption.iter().any(|r| r.contains(x, y)) && !s.solid.iter().any(|r| r.contains(x, y)) {
                        HTCAPTION
                    } else {
                        HTCLIENT
                    } as isize)
                });
            }
            WM_GETMINMAXINFO => {
                let r = default();
                let i = &mut *(l.0 as *mut MINMAXINFO);
                let k = scale_of(GetDpiForWindow(h).max(96));
                let (a, b) = LEAST.get();
                i.ptMinTrackSize = POINT { x: (a * k) as i32, y: (b * k) as i32 };
                return r;
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT => {
                let _ = ValidateRect(Some(h), None);
                dirty();
            }
            WM_SIZE => {
                let gone = w.0 == SIZE_MINIMIZED as usize;
                with(|x| {
                    x.app.shown(!gone);
                    if gone {
                        x.ink.rest();
                    }
                });
                if !gone && !CLOSING.get() {
                    frame(true);
                }
            }
            WM_WINDOWPOSCHANGED => {
                with(|x| x.place());
                return default();
            }
            WM_ENTERSIZEMOVE => {
                if !CLOSING.get() {
                    SetTimer(Some(h), TIMER, 10, None);
                }
            }
            WM_EXITSIZEMOVE => {
                let _ = KillTimer(Some(h), TIMER);
                if !CLOSING.get() {
                    dirty();
                }
            }
            WM_TIMER if w.0 == TIMER => {
                if !CLOSING.get() && (DIRTY.get() || with(|x| x.moving).unwrap_or(false)) {
                    frame(true);
                }
            }
            WM_TIMER if w.0 == DRAG_TIMER => {
                let _ = KillTimer(Some(h), DRAG_TIMER);
                if !CLOSING.get() && DIRTY.get() {
                    LAST_DRAG.set(Some(Instant::now()));
                    frame(true);
                }
            }
            WM_DPICHANGED => {
                let dpi = (w.0 & 0xffff) as u32;
                if dpi > 0 {
                    let s = scale_of(dpi);
                    HITS.with_borrow_mut(|h| h.scale = s);
                    with(|x| x.scale = s);
                }
                let r = &*(l.0 as *const RECT);
                let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            WM_DISPLAYCHANGE => {
                with(|x| x.ask_walls());
            }
            WM_GETOBJECT => {
                if let Some(r) = crate::uia::answer_app(h, w, l) {
                    return r;
                }
                return default();
            }
            WM_SETTINGCHANGE | WM_DWMCOLORIZATIONCOLORCHANGED => {
                with(|x| {
                    let _ = x.restyle();
                    let _ = x.resize();
                    x.ask_walls();
                });
                return default();
            }
            WM_ACTIVATE => {
                let on = w.0 & 0xffff != WA_INACTIVE as usize;
                input(|i| {
                    i.focused = on;
                    if !on {
                        i.down = [false; 3];
                    }
                });
                if on && !CLOSING.get() {
                    with(|x| x.look_again());
                }
                return default();
            }
            WM_CLIPBOARDUPDATE => {
                CLIPBOARD.set(true);
                if !CLOSING.get() {
                    dirty();
                }
            }
            WM_COPYDATA => {
                if CLOSING.get() {
                    return LRESULT(0);
                }
                let cds = &*(l.0 as *const COPYDATASTRUCT);
                let bytes = if !cds.lpData.is_null() && cds.cbData > 0 { std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize) } else { &[] };
                with(|x| x.app.copy_data(cds.dwData, bytes));
                dirty();
                return LRESULT(1);
            }
            WAKE => {
                if !CLOSING.get() {
                    dirty();
                }
            }
            WM_SETCURSOR if l.0 & 0xffff == HTCLIENT as isize => {
                HITS.with_borrow(|s| show_cursor(s.cursor));
                return LRESULT(1);
            }
            WM_MOUSEMOVE => {
                if !CLOSING.get() {
                    let p = at(h, l, false);
                    input(|i| {
                        if !i.inside {
                            follow(h, false);
                        }
                        (i.mouse, i.inside) = (p, true);
                    });
                }
            }
            WM_NCMOUSEMOVE => {
                if !CLOSING.get() {
                    let p = at(h, l, true);
                    follow(h, true);
                    input(|i| (i.mouse, i.inside) = (p, true));
                }
                if w.0 as u32 != HTMAXBUTTON {
                    return default();
                }
            }
            WM_MOUSELEAVE | WM_NCMOUSELEAVE => {
                if !CLOSING.get() {
                    // Out of one part and into another is not out.
                    let mut p = POINT::default();
                    let _ = GetCursorPos(&mut p);
                    if WindowFromPoint(p) != h {
                        input(|i| i.inside = i.down[0]);
                    }
                }
            }
            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if w.0 as u32 == HTMAXBUTTON => {
                if !CLOSING.get() {
                    let p = at(h, l, true);
                    input(|i| (i.mouse, i.press[0], i.down[0]) = (p, true, true));
                }
            }
            WM_NCLBUTTONUP if w.0 as u32 == HTMAXBUTTON => {
                if !CLOSING.get() {
                    let p = at(h, l, true);
                    input(|i| (i.mouse, i.release[0], i.down[0]) = (p, true, false));
                }
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_RBUTTONDBLCLK | WM_MBUTTONDOWN => {
                if !CLOSING.get() {
                    SetCapture(h);
                    let (p, b) = (at(h, l, false), button(m));
                    input(|i| {
                        (i.mouse, i.press[b], i.down[b], i.inside) = (p, true, true, true);
                        i.double |= m == WM_LBUTTONDBLCLK;
                    });
                }
            }
            WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => {
                if !CLOSING.get() {
                    let (p, b) = (at(h, l, false), button(m));
                    input(|i| (i.mouse, i.release[b], i.down[b]) = (p, i.down[b], false));
                }
                if w.0 as u32 & (MK_BUTTONS) == 0 {
                    let _ = ReleaseCapture();
                }
            }
            WM_CAPTURECHANGED => input(|i| i.down = [false; 3]),
            WM_XBUTTONUP => {
                if !CLOSING.get() {
                    input(|i| i.side = if (w.0 >> 16) & 0xffff == 1 { -1 } else { 1 });
                }
                return LRESULT(1);
            }
            WM_MOUSEWHEEL => {
                if !CLOSING.get() {
                    let raw = (w.0 >> 16) as i16;
                    let mut lines = 3u32;
                    let _ = SystemParametersInfoW(SPI_GETWHEELSCROLLLINES, 0, Some(&mut lines as *mut _ as _), Default::default());
                    let by = wheel_delta(raw, lines);
                    if by != 0.0 {
                        input(|i| i.wheel += by);
                    }
                }
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                if CLOSING.get() {
                    return default();
                }
                if let Some(k) = key(w.0 as u16) {
                    // Alt+Space and Alt+F4 are for Windows.
                    if m == WM_SYSKEYDOWN && matches!(k, Key::Space | Key::F(4) | Key::Tab) {
                        return default();
                    }
                    let ctrl_only = held(VK_CONTROL) && !held(VK_MENU);
                    let shift = held(VK_SHIFT);
                    input(|i| {
                        if ctrl_only {
                            match k {
                                Key::Char('Z') if !shift => i.ctrl_z = true,
                                Key::Char('Z') if shift => i.ctrl_y = true,
                                Key::Char('Y') => i.ctrl_y = true,
                                _ => {}
                            }
                        }
                        i.keys.push(k);
                    });
                    return LRESULT(0);
                }
                return default();
            }
            // Alt and F10 alone would open a menu that is not there.
            WM_SYSKEYUP if matches!(VIRTUAL_KEY(w.0 as u16), VK_MENU | VK_F10) => {}
            WM_SYSCHAR if w.0 != 0x20 => {}
            WM_IME_STARTCOMPOSITION => {
                if !CLOSING.get() {
                    place_ime(h);
                }
                return default();
            }
            WM_IME_COMPOSITION => {
                if CLOSING.get() {
                    return default();
                }
                let ev = util::ime_composition(id(h), l.0);
                input(|i| {
                    if let Some(c) = ev.commit {
                        if !c.is_empty() {
                            i.ime_commit.get_or_insert_with(String::new).push_str(&c);
                        }
                    }
                    if let Some(p) = ev.preedit {
                        if p.is_empty() {
                            i.ime_preedit = None;
                            i.ime_caret = 0;
                        } else {
                            i.ime_preedit = Some(p);
                            i.ime_caret = ev.caret;
                        }
                    }
                });
                place_ime(h);
                let flags = l.0 as u32;
                if flags == 0 || flags & (GCS_COMPSTR.0 | GCS_RESULTSTR.0) != 0 {
                    return LRESULT(0);
                }
                return default();
            }
            WM_IME_ENDCOMPOSITION => {
                input(|i| {
                    i.ime_preedit = None;
                    i.ime_caret = 0;
                });
                return default();
            }
            WM_CHAR => {
                if !CLOSING.get() {
                    let u = w.0 as u16;
                    KEYS.with_borrow_mut(|k| {
                        if (0xD800..0xDC00).contains(&u) {
                            k.high = u;
                            return;
                        }
                        let pair = [std::mem::take(&mut k.high), u];
                        let s = if (0xDC00..0xE000).contains(&u) { &pair[..] } else { &pair[1..] };
                        if let Some(Ok(c)) = char::decode_utf16(s.iter().copied()).next() {
                            if !c.is_control() {
                                input(|i| i.text.push(c));
                            }
                        }
                    });
                }
            }
            WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM => {
                // Taken out for the call: a menu may well send another message meanwhile.
                if let Some(x) = MENU.with_borrow(|x| x.clone()) {
                    let _ = x.HandleMenuMsg(m, w, l);
                    return LRESULT(if m == WM_INITMENUPOPUP { 0 } else { 1 });
                }
                return default();
            }
            WM_CLOSE => {
                if !CLOSING.replace(true) {
                    let _ = KillTimer(Some(h), TIMER);
                    let _ = KillTimer(Some(h), DRAG_TIMER);
                    let _ = ReleaseCapture();
                    with(|x| {
                        remember(x);
                        x.closing = true;
                        x.moving = false;
                        x.at = None;
                    });
                    INPUT.with_borrow_mut(|i| i.settle());
                }
                // Let native Windows DWM animate closing the window and its drop shadow together cleanly,
                // avoiding both a lingering hollow shadow box and any zombie-input race window.
                let _ = DestroyWindow(h);
            }
            WM_ENDSESSION if w.0 != 0 => {
                with(remember);
            }
            WM_DESTROY => {
                CLOSING.set(true);
                crate::uia::forget_app(id(h));
                let _ = KillTimer(Some(h), TIMER);
                let _ = KillTimer(Some(h), DRAG_TIMER);
                PostQuitMessage(0);
            }
            // Windows tells every window about a disk that has a letter.
            WM_DEVICECHANGE if matches!(w.0 as u32, DBT_DEVICEARRIVAL | DBT_DEVICEREMOVECOMPLETE) => {
                let what = l.0 as *const DEV_BROADCAST_HDR;
                if !what.is_null() && (*what).dbch_devicetype == DBT_DEVTYP_VOLUME && !CLOSING.get() {
                    DISKS.set(true);
                    dirty();
                }
                return LRESULT(1);
            }
            _ if m == disk_message() => {
                if let Some(letter) = char::from_u32(w.0 as u32).filter(char::is_ascii_alphabetic) {
                    with(|x| {
                        let now = seconds(x);
                        x.app.disk(letter, l.0 != 0, now);
                    });
                    dirty();
                }
            }
            _ => return default(),
        }
        LRESULT(0)
    }
}
const MK_BUTTONS: u32 = 0x0001 | 0x0002 | 0x0010;

// Where the window was.

fn places() -> serde_json::Map<String, serde_json::Value> {
    std::fs::read_to_string(crate::app::file("windows.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}
fn remember(h: &mut Host) {
    let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    if unsafe { GetWindowPlacement(hwnd(h.win), &mut p) }.is_ok() {
        let r = p.rcNormalPosition;
        let max = p.showCmd == SW_SHOWMAXIMIZED.0 as u32 || p.flags.contains(WPF_RESTORETOMAXIMIZED);
        let mut all = places();
        all.insert(h.kind.place(), serde_json::json!([r.left, r.top, r.right, r.bottom, max]));
        let _ = std::fs::write(crate::app::file("windows.json"), serde_json::Value::Object(all).to_string());
    }
}
/// Left, top, width, height, and whether it filled the screen.
fn place_for(k: &Kind) -> (i32, i32, i32, i32, bool) {
    let was = places().get(&k.place()).and_then(|v| {
        let v = v.as_array()?;
        let n = |i: usize| v.get(i)?.as_i64().map(|n| n as i32);
        Some((n(0)?, n(1)?, n(2)? - n(0)?, n(3)? - n(1)?, v.get(4)?.as_bool()?))
    });
    let mut all = util::monitors();
    let text = util::system_look().text;
    all.iter_mut().for_each(|m| m.scale *= text);
    let mut at = RECT::default();
    let over = k.over.filter(|o| unsafe { !IsIconic(hwnd(*o)).as_bool() && GetWindowRect(hwnd(*o), &mut at).is_ok() });
    let (cx, cy) = if over.is_some() { ((at.left + at.right) / 2, (at.top + at.bottom) / 2) } else { util::cursor() };
    let near = |x: i32, y: i32| all.iter().find(|m| x >= m.x && x < m.x + m.w && y >= m.y && y < m.y + m.h);
    if let (Some(_), Some(m)) = (k.over, near(cx, cy).or(all.first())) {
        // As large as it was the last time, in the middle of what it belongs to, and on the screen.
        let (w, h) = was.map_or(((k.size.0 * m.scale) as i32, (k.size.1 * m.scale) as i32), |p| (p.2, p.3));
        let (w, h) = (w.min(m.w * 9 / 10), h.min(m.h * 8 / 10));
        return ((cx - w / 2).clamp(m.x, m.x + m.w - w), (cy - h / 2).clamp(m.y, m.y + m.h * 9 / 10 - h), w, h, false);
    }
    if let Some((mut x, mut y, w, h, max)) = was {
        // Only if its title bar can still be reached.
        if w > 100 && h > 100 && near(x + w / 2, y + 20).is_some() {
            // Not exactly on top of another one.
            let mut on = unsafe { FindWindowW(k.class, None) }.ok();
            while let Some(o) = on {
                let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
                let _ = unsafe { GetWindowPlacement(o, &mut p) };
                if (p.rcNormalPosition.left - x).abs() < 12 && (p.rcNormalPosition.top - y).abs() < 12 {
                    (x, y) = (x + 30, y + 30);
                }
                on = unsafe { FindWindowExW(None, Some(o), k.class, None) }.ok();
            }
            return (x, y, w, h, max);
        }
    }
    let Some(m) = near(cx, cy).or(all.first()) else { return (80, 80, k.size.0 as i32, k.size.1 as i32, false) };
    let (w, h) = (((k.size.0 * m.scale) as i32).min(m.w * 9 / 10), ((k.size.1 * m.scale) as i32).min(m.h * 8 / 10));
    (m.x + (m.w - w) / 2, m.y + (m.h - h) * 2 / 5, w, h, false)
}

/// Dark menus and dialogs of Windows where the theme is dark. There is no official way; every Explorer replacement and
/// Notepad++ do it like this. Where it does not work nothing happens.
fn dark_menus(dark: bool) {
    unsafe {
        let Ok(m) = LoadLibraryW(w!("uxtheme.dll")) else { return };
        if let Some(f) = GetProcAddress(m, PCSTR(135 as *const u8)) {
            let f: extern "system" fn(i32) -> i32 = std::mem::transmute(f);
            f(if dark { 2 } else { 3 });
        }
        if let Some(f) = GetProcAddress(m, PCSTR(136 as *const u8)) {
            let f: extern "system" fn() = std::mem::transmute(f);
            f();
        }
    }
}

/// Say to Windows, and to the bar, which app this window is of.
fn name(h: HWND, k: &Kind) {
    unsafe {
        let _ = windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(k.app_id));
        if let Ok(s) = SHGetPropertyStoreForWindow::<IPropertyStore>(h) {
            let _ = s.SetValue(&PKEY_AppUserModel_ID, &windows::Win32::System::Com::StructuredStorage::PROPVARIANT::from(k.app_id));
            let _ = s.Commit();
        }
        if let Ok(m) = GetModuleHandleW(None) {
            let dpi = GetDpiForWindow(h);
            for (which, metric) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)] {
                let px = GetSystemMetricsForDpi(metric, dpi);
                if let Ok(i) = LoadImageW(Some(m.into()), PCWSTR(k.icon as usize as *const u16), IMAGE_ICON, px, px, LR_SHARED) {
                    SendMessageW(h, WM_SETICON, Some(WPARAM(which as usize)), Some(LPARAM(i.0 as isize)));
                }
            }
        }
    }
}
use windows::Win32::UI::Shell::PropertiesSystem::SHGetPropertyStoreForWindow;

/// Open the window and stay until it is closed. The app is made once the window is there.
pub fn run(kind: Kind, app: impl FnOnce(isize) -> Box<dyn App>) -> Result<()> {
    unsafe {
        let module = GetModuleHandleW(None)?;
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(proc),
            hInstance: module.into(),
            lpszClassName: kind.class,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        // The check opens more than one after the other.
        if RegisterClassExW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            return Err(Error::from_thread());
        }
        CLOSING.set(false);
        LAST_PRESENT.set(None);
        LAST_DRAG.set(None);
        DIRTY.set(true);
        LEAST.set(kind.least);
        let (x, y, w, h, max) = place_for(&kind);
        let win = CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP, kind.class, &HSTRING::from(kind.name), WS_OVERLAPPEDWINDOW, x, y, w, h, None, None, Some(module.into()), None)?;
        name(win, &kind);
        let on = BOOL(1);
        let _ = DwmSetWindowAttribute(win, DWMWA_USE_HOSTBACKDROPBRUSH, &on as *const _ as _, 4);
        let corner = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(win, DWMWA_WINDOW_CORNER_PREFERENCE, &corner as *const _ as _, 4);
        let none = COLORREF(DWMWA_COLOR_NONE);
        let _ = DwmSetWindowAttribute(win, DWMWA_BORDER_COLOR, &none as *const _ as _, 4);
        sheen_platform::clipboard::watch(id(win));
        let _ = ChangeWindowMessageFilterEx(win, disk_message(), MSGFLT_ALLOW, None);
        // Now our own idea of the frame counts.
        let _ = SetWindowPos(win, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        let made = app(id(win));
        let host = Host::new(kind, made, id(win))?;
        dark_menus(host.pal.dark);
        HOST.set(Some(host));
        // Paint the first frame before showing so native Windows DWM animates the complete window and shadow cleanly.
        frame(true);
        let _ = ShowWindow(win, if max { SW_SHOWMAXIMIZED } else { SW_SHOWNORMAL });
        let _ = SetForegroundWindow(win);
        let mut m = MSG::default();
        let mut in_burst = false;
        let has_clock = resolve_wait_compositor_clock().is_some();
        loop {
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                if m.message == WM_QUIT {
                    // Its app goes while the thread still has everything it needs.
                    CLOSING.set(false);
                    LAST_PRESENT.set(None);
                    HOST.with(|h| h.replace(None));
                    return Ok(());
                }
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
            let hidden = IsIconic(win).as_bool();
            let wait = with(|h| {
                let now = seconds(h);
                if hidden || h.closing {
                    // Out of sight (or closing) nothing ticks CPU-side.
                    INFINITE
                } else if h.moving || DIRTY.get() {
                    0
                } else {
                    h.at.map_or(INFINITE, |t| ((t - now) * 1000.0).ceil().clamp(0.0, 6e5) as u32)
                }
            })
            .unwrap_or(INFINITE);
            if hidden && DIRTY.replace(false) {
                with(|h| {
                    if !h.closing {
                        let now = seconds(h);
                        h.app.hear(now);
                    }
                });
            }
            if wait == 0 {
                let was_in_burst = in_burst;
                let skip_wait = should_skip_clock_wait(was_in_burst, LAST_PRESENT.get(), Instant::now());
                let clock_wait = if !skip_wait && has_clock {
                    let status = wait_compositor_clock(COMPOSITOR_CLOCK_TIMEOUT_MS);
                    // Drain any input that arrived while waiting for VBlank so this frame samples freshest state.
                    while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                        if m.message == WM_QUIT {
                            CLOSING.set(false);
                            LAST_PRESENT.set(None);
                            HOST.with(|h| h.replace(None));
                            return Ok(());
                        }
                        let _ = TranslateMessage(&m);
                        DispatchMessageW(&m);
                    }
                    if IsIconic(win).as_bool() || CLOSING.get() || with(|h| h.closing).unwrap_or(false) {
                        in_burst = false;
                        continue;
                    }
                    status
                } else {
                    ClockWait::Unavailable
                };
                let (hurry, need_occluded_guard) = present_cadence(skip_wait, has_clock, clock_wait);
                let began = Instant::now();
                frame(hurry);
                in_burst = true;
                // Cap occluded/headless fallback pacing to ~60 Hz instead of a 333 Hz spin when neither
                // the compositor clock nor DXGI Present(1) blocked on VBlank.
                if need_occluded_guard && began.elapsed() < OCCLUDED_SPIN_THRESHOLD {
                    std::thread::sleep(OCCLUDED_SLEEP);
                }
            } else {
                in_burst = false;
                rest(wait);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compositor_clock_wrapper_is_safe_and_distinguishes_occluded_status() {
        // Must never panic or crash regardless of whether dcomp.dll exports DCompositionWaitForCompositorClock
        // or whether DWM is active in this environment.
        let _ = wait_compositor_clock(1);

        assert_eq!(classify_clock_wait(WAIT_OBJECT_0.0), ClockWait::Synced);
        assert_eq!(classify_clock_wait(STATUS_GRAPHICS_PRESENT_OCCLUDED.0 as u32), ClockWait::Occluded);
        assert_eq!(classify_clock_wait(ERROR_GRAPHICS_PRESENT_OCCLUDED.0 as u32), ClockWait::Occluded);
        assert_eq!(classify_clock_wait(WAIT_TIMEOUT.0), ClockWait::Timeout);
        assert_eq!(classify_clock_wait(u32::MAX), ClockWait::Unavailable);
        const { assert!(COMPOSITOR_CLOCK_TIMEOUT_MS <= 30) };
    }

    /// `SendMessageW` from elsewhere has to end the rest just like a posted message, or its change stays undrawn.
    #[test]
    fn a_sent_message_ends_the_rest() {
        let (tx, rx) = channel();
        std::thread::spawn(move || unsafe {
            let h = CreateWindowExW(Default::default(), w!("STATIC"), w!(""), WS_POPUP, 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None).expect("window");
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {}
            let to = id(h);
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(50));
                SendMessageTimeoutW(hwnd(to), WM_NULL, WPARAM(0), LPARAM(0), SMTO_NORMAL, 5000, None);
            });
            rest(INFINITE);
            let _ = tx.send(());
            let _ = PeekMessageW(&mut m, None, 0, 0, PM_REMOVE);
        });
        rx.recv_timeout(Duration::from_secs(10)).expect("a sent message must wake the window");
    }

    #[test]
    fn present_pacing_blocks_unpaced_mouse_storm_and_guards_occluded_spin() {
        let t0 = Instant::now();

        // First wake from idle (no previous present, or >= 16 ms since last present) skips clock wait for zero latency.
        assert!(should_skip_clock_wait(false, None, t0));
        assert!(should_skip_clock_wait(false, Some(t0), t0 + Duration::from_millis(16)));
        assert!(should_skip_clock_wait(false, Some(t0), t0 + Duration::from_millis(50)));

        // Interleaved high-poll mouse packet (< 16 ms after settled frame) MUST NOT skip clock wait.
        assert!(!should_skip_clock_wait(false, Some(t0), t0 + Duration::from_millis(1)));
        assert!(!should_skip_clock_wait(false, Some(t0), t0 + Duration::from_millis(8)));
        assert!(!should_skip_clock_wait(false, Some(t0), t0 + Duration::from_millis(15)));

        // Continuous bursts always wait on compositor clock even if elapsed >= 16 ms.
        assert!(!should_skip_clock_wait(true, None, t0));
        assert!(!should_skip_clock_wait(true, Some(t0), t0 + Duration::from_millis(32)));

        // Present cadence matrix:
        // Idle wake with clock -> immediate Present(0), no occluded guard.
        assert_eq!(present_cadence(true, true, ClockWait::Unavailable), (true, false));
        // Idle wake without clock -> Present(1) fallback, no occluded guard.
        assert_eq!(present_cadence(true, false, ClockWait::Unavailable), (false, false));
        // Synced on compositor clock -> Present(0), no occluded guard.
        assert_eq!(present_cadence(false, true, ClockWait::Synced), (true, false));
        // Occluded / timeout / unavailable while paced -> Present(1) fallback + 16 ms spin guard.
        assert_eq!(present_cadence(false, true, ClockWait::Occluded), (false, true));
        assert_eq!(present_cadence(false, true, ClockWait::Timeout), (false, true));
        assert_eq!(present_cadence(false, false, ClockWait::Unavailable), (false, true));
        assert_eq!(OCCLUDED_SPIN_THRESHOLD, Duration::from_millis(4));
        assert_eq!(OCCLUDED_SLEEP, Duration::from_millis(16));
    }

    #[test]
    fn wheel_delta_conserves_exact_travel_across_mixed_notches_and_touchpad_deltas() {
        // Precision Touchpad fast flick accelerating past 120 and decelerating through sub-120 deltas,
        // followed by a direction reversal across mixed magnitudes: zero travel may ever be discarded.
        let deltas: &[i16] = &[180, 140, 120, 95, 60, 35, 10, -120, -85, -35];
        let lines = 3u32;
        let total_raw: i32 = deltas.iter().map(|&d| d as i32).sum();
        let expected_units = total_raw as f32 / 120.0;

        let mut accumulated = 0.0f32;
        for &raw in deltas {
            accumulated += wheel_delta(raw, lines);
        }
        assert!((accumulated - expected_units).abs() < 1e-5, "mixed >=120 and <120 wheel stream must conserve exact total travel: got {accumulated}, expected {expected_units}");

        // Verify SPI_GETWHEELSCROLLLINES scaling and clamping [1..=20].
        assert!((wheel_delta(120, 6) - 2.0).abs() < 1e-5);
        assert!((wheel_delta(-120, 0) - -(1.0 / 3.0)).abs() < 1e-5);
        assert!((wheel_delta(120, 99) - (20.0 / 3.0)).abs() < 1e-5);

        // Verify single-stage Scroll target accumulation receives exact pixel travel without double-filtering loss.
        let flick_down: &[i16] = &[-150, -120, -90, -45, -15];
        let mut scroll_to = 0.0f32;
        for &raw in flick_down {
            scroll_to -= wheel_delta(raw, 3) * 108.0;
        }
        let expected_px = (420.0 / 120.0) * 108.0;
        assert!((scroll_to - expected_px).abs() < 1e-3, "exact pixel travel preserved: {scroll_to} vs {expected_px}");
    }

    #[test]
    fn closing_state_blocks_input_and_dragged_callbacks() {
        CLOSING.set(false);
        DIRTY.set(false);
        INPUT.with_borrow_mut(|i| *i = Input::default());

        input(|i| i.wheel += 1.0);
        assert!(DIRTY.get());
        assert_eq!(INPUT.with_borrow(|i| i.wheel), 1.0);

        // Once closing is set, no mouse/key/wheel/drag input may mutate INPUT or re-dirty the window.
        CLOSING.set(true);
        DIRTY.set(false);
        input(|i| {
            i.wheel += 5.0;
            i.press[0] = true;
            i.keys.push(Key::Enter);
            i.text.push('x');
        });
        assert!(!DIRTY.get(), "closing window must ignore input dirtying");
        INPUT.with_borrow(|i| {
            assert_eq!(i.wheel, 1.0);
            assert!(!i.press[0]);
            assert!(i.keys.is_empty());
            assert!(i.text.is_empty());
        });
        assert_eq!(dragged(Some((100, 100))), None);

        // Restore thread-local state cleanly.
        CLOSING.set(false);
        INPUT.with_borrow_mut(|i| *i = Input::default());
    }

    #[test]
    fn glow_layout_scales_centers_and_handles_dpi_change() {
        let (sz, op, off) = glow_layout(1.0, false, (400.0, 250.0), true, 0.8);
        assert_eq!((sz, op, off), (600.0, 0.0, None));

        //high contrast leaves lit=0.0 so glow stays hidden
        let (_, hc_op, hc_off) = glow_layout(1.0, true, (400.0, 250.0), true, 0.0);
        assert_eq!((hc_op, hc_off), (0.0, None));

        //dark & light opacities match old Ui::glass() peaks
        let (_, d_op, _) = glow_layout(1.0, true, (400.0, 250.0), true, 0.8);
        let (_, l_op, _) = glow_layout(1.0, true, (400.0, 250.0), false, 0.8);
        assert!((d_op - 0.085 * 0.8).abs() < 1e-6);
        assert!((l_op - 0.30 * 0.8).abs() < 1e-6);

        //center always lands on mouse * scale across dpi scales
        let mouse = (412.5, 287.25);
        for scale in [1.0f32, 1.5, 2.0] {
            let (s, _, off) = glow_layout(scale, true, mouse, true, 1.0);
            let (ox, oy) = off.expect("visible glow needs an offset");
            assert!((s - 600.0 * scale).abs() < 1e-5);
            assert!((ox + s * 0.5 - mouse.0 * scale).abs() < 1e-4);
            assert!((oy + s * 0.5 - mouse.1 * scale).abs() < 1e-4);
        }

        //WM_DPICHANGED sets host.scale before resize(), so cached GlowState.scale must still detect 1.0 -> 2.0
        let mut state = GlowState { scale: 1.0, opacity: 0.0, offset: (0.0, 0.0) };
        let new_scale = 2.0f32;
        assert_ne!(state.scale, new_scale);
        state.scale = new_scale;
        assert_eq!(state.scale, 2.0);
    }
}
