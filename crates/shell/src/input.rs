//! The mouse and the keyboard.
use crate::acts::At;
use crate::app::{App, Tick};
use crate::overlay::{Cargo, Panel, Side, Slot};
use crate::state::*;
use crate::surface::{Place, Poke};
use crate::ui::Role;
use crate::uia::Ask;
use crate::views::topic;
use crate::win::{self, Button, Ev};
use sheen_core::config::{Bar, Island};
use sheen_core::edit::{Move, TextBox};
use sheen_core::i18n::tr;
use sheen_core::layout::{drop_index, move_item};
use sheen_core::{rect, Rect};
use sheen_platform::{audio, clipboard, keys, media, power, util, wins};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::Ime::{GCS_COMPSTR, GCS_RESULTSTR};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, DefWindowProcW, PostMessageW, SetWindowLongPtrW, GWLP_WNDPROC, WM_IME_COMPOSITION, WM_IME_ENDCOMPOSITION, WM_IME_STARTCOMPOSITION, WM_NCDESTROY, WNDPROC,
};

/// What the held mouse button is doing. Screens are given by their input window.
pub enum Grab {
    None,
    /// Pressed on a place; it counts when released on the same one.
    Press {
        win: isize,
        slot: Slot,
        place: Place,
        label: String,
        button: Button,
        x: f32,
        y: f32,
        drag: Option<String>,
        take: Option<u64>,
    },
    /// The slider and its box, and whether it is one of the thick ones.
    Slide(Slide, Rect, bool),
    Text(Field, Slot),
    /// An app being moved along the bar (or promoted from the extended apps list / Start).
    /// The third field pins the app to the bar on drop when dragged from Start.
    App(String, isize, bool),
    Island(Island),
    /// A window hanging on the pointer by its picture.
    Window,
}

thread_local! {
    static IME_PROCS: RefCell<HashMap<isize, WNDPROC>> = RefCell::new(HashMap::new());
    static IME_CARETS: RefCell<HashMap<isize, (i32, i32, i32)>> = RefCell::new(HashMap::new());
    static IME_EVENTS: RefCell<VecDeque<util::ImeEvent>> = const { RefCell::new(VecDeque::new()) };
    static IME_HOST: Cell<isize> = const { Cell::new(0) };
    static LAST_FIELD_CLICK: RefCell<Option<(Field, f32, Instant)>> = const { RefCell::new(None) };
}

pub fn set_ime_host(host: isize) {
    IME_HOST.set(host);
}

pub fn attach_ime(win: isize) {
    let h = util::hwnd(win);
    IME_PROCS.with_borrow_mut(|procs| {
        if procs.contains_key(&win) {
            return;
        }
        let prev_raw = unsafe { SetWindowLongPtrW(h, GWLP_WNDPROC, ime_wndproc as *const () as isize) };
        let prev: WNDPROC =
            if prev_raw != 0 { Some(unsafe { std::mem::transmute::<isize, unsafe extern "system" fn(windows::Win32::Foundation::HWND, u32, WPARAM, LPARAM) -> LRESULT>(prev_raw) }) } else { None };
        procs.insert(win, prev);
    });
}

pub fn detach_ime(win: isize) {
    let prev = IME_PROCS.with_borrow_mut(|procs| procs.remove(&win)).flatten();
    IME_CARETS.with_borrow_mut(|c| c.remove(&win));
    if let Some(p) = prev {
        let h = util::hwnd(win);
        if unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindow(Some(h)).as_bool() } {
            unsafe { SetWindowLongPtrW(h, GWLP_WNDPROC, p as *const () as isize) };
        }
    }
}

unsafe extern "system" fn ime_wndproc(h: windows::Win32::Foundation::HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let win = util::id(h);
    let Ok(prev) = IME_PROCS.try_with(|procs| procs.borrow().get(&win).copied().flatten()) else {
        return unsafe { DefWindowProcW(h, m, w, l) };
    };
    match m {
        WM_IME_STARTCOMPOSITION => {
            if let Ok(Some((x, y, ch))) = IME_CARETS.try_with(|c| c.borrow().get(&win).copied()) {
                unsafe { util::ime_place(win, x, y, ch) };
            }
        }
        WM_IME_COMPOSITION => {
            let ev = unsafe { util::ime_composition(win, l.0) };
            let _ = IME_EVENTS.try_with(|q| q.borrow_mut().push_back(ev));
            let host = IME_HOST.try_with(Cell::get).unwrap_or(0);
            if host != 0 {
                unsafe {
                    let _ = PostMessageW(Some(util::hwnd(host)), crate::win::WAKE, WPARAM(0), LPARAM(0));
                }
            }
            if l.0 as u32 & (GCS_COMPSTR.0 | GCS_RESULTSTR.0) != 0 || l.0 == 0 {
                return LRESULT(0);
            }
        }
        WM_IME_ENDCOMPOSITION => {
            let _ = IME_EVENTS.try_with(|q| q.borrow_mut().push_back(util::ImeEvent { preedit: Some(String::new()), caret: 0, commit: None }));
            let host = IME_HOST.try_with(Cell::get).unwrap_or(0);
            if host != 0 {
                unsafe {
                    let _ = PostMessageW(Some(util::hwnd(host)), crate::win::WAKE, WPARAM(0), LPARAM(0));
                }
            }
        }
        WM_NCDESTROY => {
            let _ = IME_PROCS.try_with(|procs| procs.borrow_mut().remove(&win));
            let _ = IME_CARETS.try_with(|c| c.borrow_mut().remove(&win));
        }
        _ => {}
    }
    match prev {
        Some(p) => unsafe { CallWindowProcW(Some(p), h, m, w, l) },
        None => unsafe { DefWindowProcW(h, m, w, l) },
    }
}

/// Pointer travel that turns a click into a drag.
const APP_DRAG: f32 = 5.0;
const ISLAND_DRAG: f32 = 9.0;
const TAKE_DRAG: f32 = 6.0;
/// A click on a preview may be a hurried one.
const WINDOW_DRAG: f32 = 14.0;
/// How far one notch of the wheel scrolls.
const NOTCH: f32 = 92.0;
/// How long the tooltip warm-up group stays warm for 0 ms instant handoff.
const TIP_WARM: Duration = Duration::from_millis(380);
/// Grace window keeping an open tooltip alive across 2–4 DIP inter-icon gaps so ribbon glide never flickers.
const TIP_GAP_GRACE_MS: u64 = 100;
/// Minimum spacing between rubber-band scroll boundary tactile clicks.
const BOUND_CLICK_DEBOUNCE: Duration = Duration::from_millis(220);

/// Lightweight 40 ms exponentially weighted pointer velocity tracker in physical px/sec.
/// Zero heap allocations; decays smoothly to zero when the pointer stops before release.
#[derive(Clone, Copy, Debug, Default)]
pub struct PointerVelocity {
    last_pos: Option<(i32, i32)>,
    last_at: Option<Instant>,
    vx: f32,
    vy: f32,
}

impl PointerVelocity {
    const TAU_SECS: f32 = 0.040;
    const IDLE_CUTOFF_SECS: f32 = 0.14;
    const MAX_SPEED: f32 = 8000.0;

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn sample(&mut self, pos: (i32, i32), now: Instant) {
        let (Some(prev), Some(prev_at)) = (self.last_pos, self.last_at) else {
            self.last_pos = Some(pos);
            self.last_at = Some(now);
            self.vx = 0.0;
            self.vy = 0.0;
            return;
        };
        let dt = now.saturating_duration_since(prev_at).as_secs_f32();
        if dt > Self::IDLE_CUTOFF_SECS {
            self.last_pos = Some(pos);
            self.last_at = Some(now);
            self.vx = 0.0;
            self.vy = 0.0;
            return;
        }
        if pos == prev && dt < 0.025 {
            return;
        }
        let dt_eff = dt.max(0.001);
        let ivx = ((pos.0 - prev.0) as f32 / dt_eff).clamp(-Self::MAX_SPEED, Self::MAX_SPEED);
        let ivy = ((pos.1 - prev.1) as f32 / dt_eff).clamp(-Self::MAX_SPEED, Self::MAX_SPEED);
        let alpha = (1.0 - (-dt_eff / Self::TAU_SECS).exp()).clamp(0.0, 1.0);
        let next_vx = self.vx + (ivx - self.vx) * alpha;
        let next_vy = self.vy + (ivy - self.vy) * alpha;
        self.vx = if next_vx.is_finite() { next_vx.clamp(-Self::MAX_SPEED, Self::MAX_SPEED) } else { 0.0 };
        self.vy = if next_vy.is_finite() { next_vy.clamp(-Self::MAX_SPEED, Self::MAX_SPEED) } else { 0.0 };
        self.last_pos = Some(pos);
        self.last_at = Some(now);
    }

    pub fn velocity(&self, now: Instant) -> (f32, f32) {
        let Some(at) = self.last_at else { return (0.0, 0.0) };
        let idle = now.saturating_duration_since(at).as_secs_f32();
        if !idle.is_finite() || idle > Self::IDLE_CUTOFF_SECS {
            return (0.0, 0.0);
        }
        let decay = (-idle / Self::TAU_SECS).exp();
        let vx = self.vx * decay;
        let vy = self.vy * decay;
        (if vx.is_finite() { vx } else { 0.0 }, if vy.is_finite() { vy } else { 0.0 })
    }
}

pub(crate) fn is_tip_warm(tip_source: Option<(isize, Slot)>, warm_until: Option<(isize, Slot, Instant)>, target: Option<(isize, Slot)>, now: Instant) -> bool {
    let Some((mon, slot)) = target else { return false };
    tip_source.is_some_and(|(m, s)| m == mon && s == slot) || warm_until.is_some_and(|(m, s, u)| m == mon && s == slot && u > now)
}

/// The window whose preview this place belongs to, its buttons included.
fn preview_of(panel: Option<&What>, slot: Slot, act: &Act) -> Option<isize> {
    let there = matches!((panel, slot), (Some(What::Windows(_)), Slot::Pop) | (Some(What::Switcher), Slot::Sheet));
    match act {
        Act::Window(h) | Act::CloseWindow(h) | Act::PinTopToggle(h) | Act::PipToggle(h) if there => Some(*h),
        _ => None,
    }
}
/// How long until the window under the pointer is shown in full, or no longer is. The first one takes a moment, so that
/// passing by does nothing. From there to the next it is immediate, and the gap between two previews does not count.
fn peek_wait(shown: Option<isize>, wanted: Option<isize>) -> Option<u64> {
    match (shown, wanted) {
        (a, b) if a == b => None,
        (Some(_), Some(_)) => Some(0),
        (Some(_), None) => Some(150),
        (None, _) => Some(400),
    }
}
/// 0 ms warm instant tooltips are only allowed when warm, not freshly calling an auto-hidden bar,
/// no soft preview (`What::Windows` / `What::Shot`) is open, and not gliding through a safe corridor.
pub(crate) fn allow_instant_tip(warm: bool, calling: bool, soft: bool, gliding: bool) -> bool {
    warm && !calling && !soft && !gliding
}

/// Returns `true` when moving off a tooltipped spot onto empty/non-tooltipped space on the same
/// monitor & surface should defer dismissal by `TIP_GAP_GRACE_MS` so inter-icon gaps morph-glide.
pub(crate) fn should_defer_tip_dismiss(
    shown_tip_mon: Option<isize>,
    tip_source: Option<(isize, Slot)>,
    pointer_mon: Option<isize>,
    target: Option<(isize, Slot)>,
    soft: bool,
    has_menu: bool,
    has_windows: bool,
) -> bool {
    let Some(tip_mon) = shown_tip_mon else { return false };
    !soft
        && !has_menu
        && !has_windows
        && pointer_mon == Some(tip_mon)
        && match target {
            Some(t) => tip_source == Some(t),
            None => true,
        }
}

pub(crate) fn is_settings_nav_wheel(slot: Slot, what: &What, x: f32, surface_rect: Rect) -> bool {
    slot == Slot::Sheet && matches!(what, What::Settings(_)) && x - surface_rect.x < crate::views::settings::NAV
}

pub(crate) fn suppress_slider_bound_click(s: &Slide, was_sound_fx: bool, now_sound_fx: bool) -> bool {
    matches!(s, Slide::SoundVolume) && !was_sound_fx && now_sound_fx
}

/// Kinetic wheel accumulation for the Settings navigation sidebar (zero timers, zero idle CPU).
pub(crate) fn nav_scroll_step(burst: &mut Option<(Instant, f32, i32)>, delta: i32, now: Instant) -> f32 {
    let dir = delta.signum();
    if dir == 0 {
        return 0.0;
    }
    // A touchpad sends many small steps, and those already say how fast it is.
    if delta.abs() < 60 {
        *burst = None;
        return -(delta as f32 / 120.0) * NOTCH;
    }
    let mult = match *burst {
        Some((prev_at, prev_mult, prev_dir)) if prev_dir == dir && now.saturating_duration_since(prev_at) <= Duration::from_millis(180) => (prev_mult + 0.30).min(2.2),
        _ => 1.0,
    };
    *burst = Some((now, mult, dir));
    -(delta as f32 / 120.0) * NOTCH * mult
}

pub(crate) fn slider_boundary_hit(prev: &mut Option<i8>, v: f32, dragging: bool) -> bool {
    let bound = if v <= 0.001 {
        Some(-1)
    } else if v >= 0.999 {
        Some(1)
    } else {
        None
    };
    let hit = dragging && bound.is_some() && bound != *prev;
    *prev = bound;
    hit
}

pub(crate) fn should_fire_bound_click(last: &mut Option<Instant>, now: Instant) -> bool {
    if last.is_none_or(|t| now.saturating_duration_since(t) >= BOUND_CLICK_DEBOUNCE) {
        *last = Some(now);
        true
    } else {
        false
    }
}

impl App {
    fn index(&self, win: isize) -> Option<usize> {
        self.screens.iter().position(|s| s.input == win)
    }

    pub fn input(&mut self, e: Ev) {
        match e {
            Ev::Move(h, x, y) => self.moved(h, x, y),
            Ev::Leave(h) => {
                // Automatic checks only pretend to have a pointer, so Windows says it is not here.
                if matches!(self.grab, Grab::None) && !self.run.hands_off {
                    if let Some(n) = self.index(h) {
                        let mon = self.screens[n].m.id;
                        if self.pointer.is_none_or(|(w, ..)| w == h) {
                            self.hide_tip();
                            self.tip_warm_until = None;
                            self.point(n, None);
                        } else {
                            // Out-of-order WM_MOUSELEAVE after pointer already entered another monitor:
                            // clear stale light/warmth on the old monitor without clobbering the new one.
                            self.screens[n].shine(None, self.motion);
                            if self.tip_warm_until.is_some_and(|(m, _, _)| m == mon) {
                                self.tip_warm_until = None;
                            }
                            if self.shown.tip.as_ref().is_some_and(|p| p.monitor == mon) {
                                self.hide_tip();
                            }
                        }
                    }
                }
            }
            Ev::Press(h, b, x, y) => self.press(h, b, x, y),
            Ev::Release(h, b, x, y) => self.release(h, b, x, y),
            // Letting go ourselves also reports this, perhaps after the next press.
            Ev::Lost if !win::captured() => self.let_go(),
            Ev::Wheel(h, d, x, y) => self.wheel(h, d, x, y),
            Ev::Key(k) => self.key_down(k),
            Ev::Char(c) => self.typed(c),
            _ => {}
        }
    }

    // The mouse.

    /// The pointer moved on screen `n`; if the bar is away, see whether it is being called.
    fn at_the_edge(&mut self, n: usize) {
        // What is full screen has the edge to itself: a video has buttons there, and in a game the
        // pointer goes anywhere without being seen.
        if self.screens[n].side == Side::Here || self.waiting(Tick::Reveal) || self.covered.contains(&self.screens[n].m.id) {
            return;
        }
        // While the bar is away, a panel in the middle of the screen hears the pointer too.
        if !self.at_edge(&self.screens[n]) {
            return;
        }
        let x = self.screens[n].point(self.last.0 - self.screens[n].m.x, 0).0;
        self.screens[n].touched(&self.st, self.motion, x);
        self.after(Tick::Reveal, 30);
    }
    fn moved(&mut self, h: isize, x: i32, y: i32) {
        let Some(n) = self.index(h) else { return };
        let pos = (self.screens[n].m.x + x, self.screens[n].m.y + y);
        self.last = pos;
        self.pointer_vel.sample(pos, Instant::now());
        if self.switch_cursor.is_some() && pointer_moved(&mut self.switch_cursor, pos) && matches!(self.hover, Some((_, Slot::Sheet, _))) {
            // Re-evaluate hover if a synthetic move already cached the spot under the still cursor.
            self.hover = None;
        }
        if matches!(self.grab, Grab::Window) {
            return self.haul();
        }
        self.at_the_edge(n);
        let (x, y) = self.screens[n].point(x, y);
        match &self.grab {
            Grab::None => {
                self.point(n, Some((x, y)));
                self.point_clip();
            }
            Grab::Press { slot, place, x: px, y: py, take: Some(id), button: Button::Left, .. } => {
                if (x - px).hypot(y - py) > TAKE_DRAG {
                    let (id, slot, place, scale) = (*id, *slot, *place, self.screens[n].scale);
                    let is_shelf = self.panel() == Some(&What::Shelf);
                    win::capture(None);
                    self.grab = Grab::None;
                    self.squeeze(n, slot, false);
                    self.feel(n, slot, place, None);
                    self.point(n, None);
                    if is_shelf {
                        self.take_shelf(id, scale);
                    } else {
                        self.take_out(id, scale);
                    }
                }
            }
            Grab::Press { slot, place, x: px, y: py, drag, button, .. } => {
                let far = (x - px).hypot(y - py);
                if *button != Button::Left {
                    return;
                }
                match (slot, drag.clone()) {
                    (Slot::Bar(Island::Apps), Some(key)) if far > APP_DRAG => {
                        let place = *place;
                        self.hide_tip();
                        self.tip_warm_until = None;
                        self.last_drag_slot = None;
                        self.feel(n, Slot::Bar(Island::Apps), place, None);
                        self.grab = Grab::App(key, h, false);
                        self.drag_app(n, x);
                    }
                    (Slot::Pop, Some(key)) if far > ISLAND_DRAG && matches!(self.panel(), Some(What::Widget(Island::Apps) | What::Start)) => {
                        let place = *place;
                        let from_start = matches!(self.panel(), Some(What::Start));
                        self.hide_tip();
                        self.tip_warm_until = None;
                        self.last_drag_slot = None;
                        self.feel(n, Slot::Pop, place, None);
                        self.close(false);
                        self.point(n, None);
                        win::capture(Some(h));
                        self.grab = Grab::App(key, h, from_start);
                        self.drag_app(n, x);
                    }
                    (Slot::Bar(i), None) if far > ISLAND_DRAG && *i != Island::Pill && (self.shown.panel.is_none() || self.st.customize) => {
                        let i = *i;
                        let place = *place;
                        self.hide_tip();
                        self.tip_warm_until = None;
                        self.last_drag_slot = None;
                        self.squeeze(n, Slot::Bar(i), false);
                        self.feel(n, Slot::Bar(i), place, None);
                        self.grab = Grab::Island(i);
                        self.drag_island(n, i, x);
                    }
                    (Slot::Pop, None) if far > WINDOW_DRAG && matches!(self.panel(), Some(What::Windows(_))) => {
                        let (place, px, py) = (*place, *px, *py);
                        let Some((Act::Window(win), r)) = self.screens[n].spot(Slot::Pop, place).map(|(s, r)| (s.act.clone(), r)) else { return };
                        let home = self.screens[n].nest(&self.st).unwrap_or_default();
                        self.feel(n, Slot::Pop, place, None);
                        self.close(false);
                        self.point(n, None);
                        // An earlier press does not count.
                        util::pressed(VK_ESCAPE);
                        win::capture(Some(h));
                        self.grab = Grab::Window;
                        self.shown.cargo = Some(Cargo { win, at: self.last, grip: (px - r.x, py - r.y), home, to: None });
                        self.haul();
                    }
                    _ => {}
                }
            }
            Grab::Slide(s, r, thick) => {
                let (s, r, thick) = (s.clone(), *r, *thick);
                self.slide(&s, r, thick, x);
            }
            Grab::Text(f, slot) => {
                let (f, slot) = (*f, *slot);
                self.place_caret(n, slot, f, x, true);
            }
            Grab::App(..) => self.drag_app(n, x),
            Grab::Island(i) => {
                let i = *i;
                self.drag_island(n, i, x);
            }
            Grab::Window => {}
        }
    }

    /// The window on the pointer follows it, and where it would go is marked.
    pub fn haul(&mut self) {
        let Some(mut c) = self.shown.cargo else { return };
        // The keyboard belongs to another program, so nobody tells us about its keys.
        self.later(Tick::Haul, 60);
        if util::pressed(VK_ESCAPE) || !wins::exists(c.win) {
            win::capture(None);
            return self.let_go();
        }
        c.at = self.last;
        let (x, y) = c.at;
        let glass = |s: &crate::overlay::Overlay| {
            let (x, y) = s.point(x - s.m.x, y - s.m.y);
            s.hit(&self.st, x, y).is_some()
        };
        let back = c.home.contains(x as f32, y as f32) || self.screens.iter().any(glass);
        c.to = if back { None } else { wins::landing(c.win, x, y) };
        self.shown.cargo = Some(c);
        if self.dirty == 0 {
            // Nothing else has changed, so there is no need to look at everything.
            self.aside();
            for s in &mut self.screens {
                if s.haul(&self.st, self.motion, Some(&c), 0).is_err() {
                    self.dirty |= topic::VIEW;
                }
            }
        }
    }
    fn drop_window(&mut self) {
        self.dirty |= topic::VIEW;
        let Some((win, to)) = self.shown.cargo.take().and_then(|c| Some((c.win, c.to?))) else { return };
        if if self.glides() { wins::glide_to(win, &to) } else { wins::move_to(win, &to) } {
            if !self.run.hands_off {
                wins::front(win);
            }
            self.after(Tick::Windows, 200);
        } else {
            self.say(tr("This window stays where it is"), tr("It runs as administrator, so Windows does not let others move it."));
        }
    }

    /// The pointer is at a point of screen `n`, or has left it.
    pub fn point(&mut self, n: usize, at: Option<(f32, f32)>) {
        let win = self.screens[n].input;
        let hit = at.and_then(|(x, y)| self.screens[n].hit(&self.st, x, y)).filter(|(s, _)| self.shown.menu.is_none() || *s == Slot::Menu).map(|(s, p)| (win, s, p));
        self.pointer = at.map(|(x, y)| (win, x, y));
        self.screens[n].shine(at.filter(|_| hit.is_some()), self.motion);
        let pill_hovered = matches!(hit, Some((_, Slot::Bar(Island::Pill), _)));
        if self.st.pill_hover != pill_hovered {
            self.st.pill_hover = pill_hovered;
            if pill_hovered && self.st.pill() == Pill::Media {
                self.st.maybe_show_tip("media_gestures", tr("Tip: middle-click to play/pause, scroll to adjust volume"));
            }
            self.dirty |= topic::PILL | topic::CUSTOMIZE;
        }
        let spot_and_rect = hit.and_then(|(_, s, p)| self.screens[n].spot(s, p?)).map(|(s, r)| (s.clone(), r));
        let hover_secs = match (&spot_and_rect, at, &self.st.track) {
            (Some((sp, r)), Some((ax, _)), Some(tr)) if matches!(sp.act, Act::Slide(Slide::Seek)) && r.w > 1.0 && tr.duration > 0.0 => Some(((ax - r.x) / r.w).clamp(0.0, 1.0) as f64 * tr.duration),
            _ => None,
        };
        if self.st.media_hover_secs != hover_secs {
            self.st.media_hover_secs = hover_secs;
            self.dirty |= topic::MEDIA;
        }
        let over_apps = matches!(hit, Some((_, Slot::Bar(Island::Apps), _)));
        if hit == self.hover {
            if let (true, Some((x, _))) = (over_apps, at) {
                self.screens[n].lens_to(x);
            }
            return;
        }
        let was = std::mem::replace(&mut self.hover, hit);
        // Another surface than before: that one loses its highlight.
        if let Some((w, slot, _)) = was.filter(|w| hit.is_none_or(|h| (h.0, h.1) != (w.0, w.1))) {
            if let Some(k) = self.index(w) {
                let _ = self.screens[k].with(&self.st, self.motion, slot, |cx, s| s.page.hover(cx, None));
                if let Slot::Bar(i) = slot {
                    self.screens[k].lift(&self.st, i, false, self.motion);
                }
                if slot == Slot::Bar(Island::Pill) {
                    let _ = self.screens[k].with(&self.st, self.motion, slot, |_, s| s.page.set_marquee_paused(false));
                }
                if slot == Slot::Bar(Island::Apps) {
                    self.screens[k].magnify(None, self.motion);
                }
            }
        }
        if let Some((_, slot, place)) = hit {
            let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| s.page.hover(cx, place));
            if let (Slot::Bar(i), true) = (slot, was.is_none_or(|w| (w.0, w.1) != (win, slot))) {
                self.screens[n].lift(&self.st, i, true, self.motion);
                if i == Island::Pill {
                    let _ = self.screens[n].with(&self.st, self.motion, slot, |_, s| s.page.set_marquee_paused(true));
                }
            }
            if over_apps && !matches!(was, Some((w, Slot::Bar(Island::Apps), _)) if w == win) {
                self.screens[n].magnify(at.map(|a| a.0), self.motion);
            }
        }
        let spot = spot_and_rect.map(|(s, _)| s);
        win::text_cursor(spot.as_ref().is_some_and(|s| s.role == Role::Field));
        // Pointing chooses in the switcher only after the cursor has moved.
        if let (Some(What::Switcher), Some(Act::Window(w))) = (self.panel(), spot.as_ref().map(|s| &s.act)) {
            if self.switch_cursor.is_none() {
                if let Some(i) = self.st.switch.iter().position(|x| x == w).filter(|i| *i != self.st.selected) {
                    self.st.selected = i;
                    self.dirty |= topic::VIEW;
                }
            }
        }
        let of = match (hit, spot.as_ref().map(|s| &s.act)) {
            (Some((_, slot, _)), Some(act)) => preview_of(self.panel(), slot, act).filter(|_| self.switch_cursor.is_none()),
            _ => None,
        };
        self.previews(hit, spot.map(|s| (s.act, s.tip)));
        self.peek_at(of);
    }

    /// The pointer has come to the preview of a window, or to none.
    fn peek_at(&mut self, window: Option<isize>) {
        if std::mem::replace(&mut self.peek_to, window) == window {
            return;
        }
        match peek_wait(self.peek.window(), window) {
            Some(ms) => self.later(Tick::Peek, ms),
            None => self.cancel(Tick::Peek),
        }
    }
    /// It has rested there, or stayed away, for long enough.
    pub fn peek_now(&mut self) {
        let free = !self.run.hands_off && self.st.cfg.bar.peek && matches!(self.grab, Grab::None) && self.shown.menu.is_none();
        let above = self.shown.panel.as_ref().and_then(|p| self.screens.iter().find(|s| s.m.id == p.monitor)).map(|s| s.show);
        if let (Some(h), Some(above)) = (self.peek_to.filter(|_| free), above) {
            if self.peek.show(h, above) {
                return;
            }
        }
        if !self.peek.end() {
            self.after(Tick::Peek, 100);
        }
    }
    /// At once: what the preview belongs to goes away.
    pub fn stop_peek(&mut self) {
        self.peek_to = None;
        self.cancel(Tick::Peek);
        if !self.peek.end() {
            self.after(Tick::Peek, 100);
        }
    }

    /// Tooltips, and pictures of an app's windows when pointing at it.
    fn previews(&mut self, hit: Option<(isize, Slot, Option<Place>)>, spot: Option<(Act, Option<String>)>) {
        let now = Instant::now();
        let target = hit.and_then(|(w, slot, _)| Some((self.screens[self.index(w)?].m.id, slot)));
        let pointer_mon = self.pointer.and_then(|(w, _, _)| Some(self.screens[self.index(w)?].m.id));
        let warm = is_tip_warm(self.tip_source, self.tip_warm_until, target, now);
        self.cancel(Tick::Tip);
        // Whoever has just called the bar is still looking for something, not pointing at it.
        let calling = self.revealed.is_some() && self.screens.iter().any(|s| self.at_edge(s));
        let rest = if calling { 1000 } else { 450 };
        let has_tip = spot.as_ref().and_then(|s| s.1.as_deref()).is_some_and(|t| !t.is_empty());
        let windows = match &spot {
            Some((Act::App(id), _)) if matches!(hit, Some((_, Slot::Bar(_), _))) => self.st.tasks.iter().find(|t| t.id == *id).filter(|t| !t.windows.is_empty()).map(|t| t.id.clone()),
            _ => None,
        };
        let mut instant_tip = false;
        if self.soft {
            let over_it = matches!(hit, Some((_, s, _)) if s == Slot::Pop || matches!(s, Slot::Bar(i) if self.panel().and_then(crate::overlay::panel_owner) == Some(i)));
            let gliding = !over_it
                && self.pointer.is_some_and(|(w, px, py)| {
                    self.hover_anchor.filter(|a| a.0 == w).is_some_and(|(_, ax, ay)| {
                        self.index(w).and_then(|n| self.screens[n].surface(Slot::Pop)).is_some_and(|pop| crate::overlay::pointer_in_safe_corridor((px, py), (ax, ay), pop.rect))
                    })
                });
            if over_it {
                if let Some((w, px, py)) = self.pointer {
                    if matches!(hit, Some((_, Slot::Bar(_), _))) {
                        self.hover_anchor = Some((w, px, py));
                    }
                }
            }
            match (&windows, self.panel()) {
                (Some(a), Some(What::Windows(b))) if a == b => self.cancel(Tick::Unhover),
                // From one app to the next without waiting.
                (Some(_), Some(What::Windows(_))) => {
                    self.cancel(Tick::Unhover);
                    self.after(Tick::Tip, 60);
                }
                _ if over_it || gliding => self.cancel(Tick::Unhover),
                _ => self.after(Tick::Unhover, 260),
            }
            if windows.is_none() && has_tip {
                if allow_instant_tip(warm, calling, self.soft, gliding) {
                    instant_tip = true;
                } else if !gliding {
                    self.after(Tick::Tip, rest);
                }
            }
        } else {
            if matches!(hit, Some((_, Slot::Bar(_), _))) {
                self.hover_anchor = self.pointer;
            }
            if self.shown.panel.is_none() && matches!(spot, Some((Act::Open(What::Shot), _))) {
                // Long enough for a pointer that only passes by.
                self.after(Tick::Tip, 140);
            } else if windows.is_some() && self.shown.panel.is_none() {
                // Pictures of windows are what was asked for by pointing there; a name can wait.
                self.after(Tick::Tip, if calling { rest } else { 160 });
            } else if windows.is_none() && has_tip {
                if allow_instant_tip(warm, calling, self.soft, false) {
                    instant_tip = true;
                } else {
                    self.after(Tick::Tip, rest);
                }
            }
        }
        if instant_tip {
            // 0 ms warm handoff: keep `shown.tip` alive so `Overlay` morph-glides the ribbon cleanly.
            self.cancel(Tick::TipHide);
            self.show_tip();
        } else if should_defer_tip_dismiss(self.shown.tip.as_ref().map(|p| p.monitor), self.tip_source, pointer_mon, target, self.soft, self.shown.menu.is_some(), windows.is_some()) {
            // Keep `shown.tip` alive briefly across 2–4 DIP inter-icon gaps so moving to an
            // adjacent icon morph-glides cleanly instead of dual pop-out/pop-in flickering.
            self.after(Tick::TipHide, TIP_GAP_GRACE_MS);
        } else {
            self.dismiss_tip();
        }
    }
    pub(crate) fn dismiss_tip(&mut self) {
        self.cancel(Tick::TipHide);
        let source = self.tip_source.take();
        if self.shown.tip.take().is_some() {
            if let Some((mon, slot)) = source {
                self.tip_warm_until = Some((mon, slot, Instant::now() + TIP_WARM));
            }
            self.dirty |= topic::VIEW;
        }
    }
    fn hide_tip(&mut self) {
        self.cancel(Tick::Tip);
        self.cancel(Tick::TipHide);
        self.dismiss_tip();
    }
    /// The pointer has rested on something long enough (or moved within a warm tooltip group).
    pub fn show_tip(&mut self) {
        self.cancel(Tick::TipHide);
        let Some((win, slot, Some(place))) = self.hover else { return };
        let Some(n) = self.index(win) else { return };
        if !matches!(self.grab, Grab::None) || self.shown.menu.is_some() {
            return;
        }
        let Some((s, r)) = self.screens[n].spot(slot, place).map(|(s, r)| (s.clone(), r)) else { return };
        let mon = self.screens[n].m.id;
        if let (Act::App(id), Slot::Bar(_)) = (&s.act, slot) {
            if self.st.tasks.iter().any(|t| t.id == *id && !t.windows.is_empty()) {
                if self.soft || self.shown.panel.is_none() {
                    self.open_soft(What::Windows(id.clone()), mon, r);
                }
                return;
            }
        }
        if matches!(s.act, Act::Open(What::Shot)) && self.shown.panel.is_none() {
            return self.open_soft(What::Shot, mon, r);
        }
        if let Some(t) = s.tip.filter(|t| !t.is_empty()) {
            if self.soft {
                self.close(false);
            }
            self.shown.tip = Some(Panel { what: What::Tip(t), monitor: mon, from: r });
            self.tip_source = Some((mon, slot));
            self.tip_warm_until = Some((mon, slot, Instant::now() + TIP_WARM));
            self.dirty |= topic::VIEW;
        }
    }

    fn press(&mut self, h: isize, button: Button, x: i32, y: i32) {
        let Some(n) = self.index(h) else { return };
        if matches!(self.grab, Grab::Window) {
            // Any other button means "never mind".
            win::capture(None);
            return self.let_go();
        }
        // Release any earlier active press/slider grab (e.g. overlapping Left+Right buttons)
        // before overwriting `self.grab` or returning early so controls & hover scale never stick.
        if matches!(self.grab, Grab::Press { .. }) {
            if let Grab::Press { win, slot, place, .. } = std::mem::replace(&mut self.grab, Grab::None) {
                if let Some(prev_n) = self.index(win) {
                    self.squeeze(prev_n, slot, false);
                    self.feel(prev_n, slot, place, None);
                    let _ = self.screens[prev_n].with(&self.st, self.motion, slot, |cx, s| s.page.release_controls(cx));
                }
            }
        } else if let Grab::Slide(s, ..) = &self.grab {
            let s = s.clone();
            self.grab = Grab::None;
            self.slide_end(&s);
            self.release_all_controls();
        }
        let pos = (self.screens[n].m.x + x, self.screens[n].m.y + y);
        self.pointer_vel.reset();
        self.pointer_vel.sample(pos, Instant::now());
        self.slider_bound = None;
        self.last_drag_slot = None;
        let (x, y) = self.screens[n].point(x, y);
        self.point(n, Some((x, y)));
        self.hide_tip();
        self.tip_warm_until = None;
        self.show_focus(None);
        let hit = self.screens[n].hit(&self.st, x, y);
        if self.shown.menu.is_some() && !matches!(hit, Some((Slot::Menu, _))) {
            self.play_cue(sheen_platform::sound_fx::Cue::Click);
            self.close_menu();
            // The menu was in the way of whatever is under it: this click only closed it.
            return;
        }
        let Some((slot, place)) = hit else { return };
        let Some((spot, r)) = place.and_then(|p| self.screens[n].spot(slot, p)).map(|(s, r)| (s.clone(), r)) else {
            // On an empty part of the bar the right button still means the bar's menu.
            if self.is_island(n, slot) && button == Button::Right {
                self.play_cue(sheen_platform::sound_fx::Cue::Click);
                self.open_menu(What::Menu(Menu::Bar), self.screens[n].m.id, x, y);
            } else {
                self.set_field(self.home_field());
            }
            return;
        };
        let place = place.unwrap();
        // A tray right-click hands focus over on release, after the click is confirmed.
        if button != Button::Right || !matches!(spot.alt, Act::TrayMenu(_)) {
            self.resume_tray_input(h);
        }
        // Using a panel that opened by itself makes it stay, and gives it the keyboard.
        if self.soft && button == Button::Left && matches!(spot.act, Act::Field(_)) {
            self.keep_open(h);
        }
        win::capture(Some(h));
        self.grab = match (&spot.act, button) {
            (Act::Slide(s), Button::Left) => {
                let thick = spot.r.h > 26.0;
                let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| s.page.hold_slider(cx, place));
                self.slide(s, r, thick, x);
                Grab::Slide(s.clone(), r, thick)
            }
            (Act::Field(f), Button::Left) => {
                self.set_field(Some(*f));
                let dbl = LAST_FIELD_CLICK.with_borrow_mut(|last| {
                    let now = Instant::now();
                    let hit = last.is_some_and(|(lf, lx, lt)| lf == *f && (x - lx).abs() <= 4.0 && now.duration_since(lt) < Duration::from_millis(500));
                    *last = if hit { None } else { Some((*f, x, now)) };
                    hit
                });
                self.place_caret(n, slot, *f, x, win::held(VK_SHIFT));
                if dbl {
                    if let Some(t) = self.st.drafts.get_mut(f) {
                        t.select_word();
                        self.dirty |= topic::EDIT;
                    }
                }
                Grab::Text(*f, slot)
            }
            _ => {
                if button == Button::Left && matches!(slot, Slot::Bar(_)) {
                    self.squeeze(n, slot, true);
                }
                self.feel(n, slot, place, Some((x, y)));
                Grab::Press { win: h, slot, place, label: spot.label.clone(), button, x, y, drag: spot.drag.clone(), take: spot.take }
            }
        };
    }
    /// What was pressed gives way and lights up at that point; `None` when it is let go.
    fn feel(&mut self, n: usize, slot: Slot, place: Place, at: Option<(f32, f32)>) {
        let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| {
            s.page.press(cx, place, at.map(|(x, y)| (x - s.rect.x, y - s.rect.y)))?;
            match s.page.spot(place).and_then(|p| p.pic.as_ref()) {
                Some(key) => s.page.poke(cx, key, if at.is_some() { Poke::Down } else { Poke::Up }),
                None => Ok(()),
            }
        });
    }
    /// A panel that has grown out of an island takes its place, but is not the bar.
    fn is_island(&self, n: usize, slot: Slot) -> bool {
        matches!(slot, Slot::Bar(_)) && matches!(self.screens[n].surface(slot).map(|s| &s.what), Some(What::Island(_)))
    }
    /// The glass gives way a little under the finger.
    fn squeeze(&mut self, n: usize, slot: Slot, down: bool) {
        let on = if down { self.motion.feedback() } else { self.motion.bounce() };
        let island = matches!(self.screens[n].surface(slot).map(|s| &s.what), Some(What::Island(i)) if *i != Island::Apps);
        // Letting go always counts, whatever the island has become since.
        if !down || island && !self.motion.reduced {
            let _ = self.screens[n].with(&self.st, self.motion, slot, |_, s| s.glass.press(down, on));
        }
    }

    fn release(&mut self, h: isize, button: Button, x: i32, y: i32) {
        let Some(n) = self.index(h) else { return };
        if matches!(self.grab, Grab::Window) {
            self.moved(h, x, y);
        }
        let (x, y) = self.screens[n].point(x, y);
        let monitor = self.screens[n].m.id;
        let grab = std::mem::replace(&mut self.grab, Grab::None);
        self.slider_bound = None;
        self.last_drag_slot = None;
        win::capture(None);
        match grab {
            Grab::Press { win, slot, place, label, button: b, .. } if win == h && b == button => {
                self.squeeze(n, slot, false);
                self.feel(n, slot, place, None);
                let hit = self.screens[n].hit(&self.st, x, y);
                // Avoid early return before trailing `self.point(n, Some((x, y)))` so press-drag-off
                // cleanly reconciles hover, island lift, and Pill `Marquee` pause state.
                if let Some((spot, from)) = self.screens[n].spot(slot, place).map(|(s, r)| (s.clone(), r)) {
                    // The page may have changed in the meantime; then this is a different button.
                    if hit == Some((slot, Some(place))) && spot.label == label {
                        let at = At { monitor, slot, from, x, y };
                        match button {
                            Button::Left => self.click_act(spot.role, spot.act, at),
                            Button::Right => {
                                // The menu is about this one, so the card next to the results should be too.
                                if let Act::Result(i) = spot.act {
                                    self.st.selected = i;
                                    self.dirty |= topic::SEARCH;
                                }
                                let act = match (&spot.alt, slot) {
                                    (Act::None, _) if self.is_island(n, slot) => Some(Act::Open(What::Menu(Menu::Bar))),
                                    (Act::TrayMenu(i), _) if win::held(VK_SHIFT) => self.st.tray.get(*i).map(|icon| {
                                        let pid = sheen_platform::tray::owner_pid(icon);
                                        let end = (pid != 0 && !wins::is_shell(pid)).then_some(pid);
                                        Act::Open(What::Menu(Menu::Tray(end, icon.pin_key.clone())))
                                    }),
                                    _ => Some(spot.alt),
                                };
                                if let Some(act) = act {
                                    self.click_act(Role::Button, act, at);
                                }
                            }
                            Button::Middle => match spot.act {
                                Act::App(id) if slot == Slot::Bar(Island::Apps) && self.st.cfg.bar.middle_click_closes => self.click_act(Role::Button, Act::CloseApp(id), at),
                                Act::App(id) => self.click_act(Role::Button, Act::NewWindow(id), at),
                                Act::Window(w) => self.click_act(Role::Button, Act::CloseWindow(w), at),
                                _ if self.st.cfg.bar.bar_gestures && slot == Slot::Bar(Island::Status) => self.click_act(Role::Button, Act::ToggleDnd, at),
                                _ if self.st.cfg.bar.bar_gestures && slot == Slot::Bar(Island::Pill) && self.st.pill() == Pill::Media => {
                                    self.click_act(Role::Button, Act::Media(media::Cmd::Toggle), at);
                                }
                                _ => {}
                            },
                        }
                    }
                }
            }
            Grab::Press { slot, place, .. } => {
                self.squeeze(n, slot, false);
                self.feel(n, slot, place, None);
            }
            Grab::Slide(s, ..) => {
                self.slide_end(&s);
                for s in &self.screens {
                    s.drop_slider(self.motion);
                }
            }
            Grab::App(id, _, pin) => self.drop_app(n, &id, pin),
            Grab::Island(..) => {
                self.shown.held = None;
                self.dirty |= topic::VIEW;
            }
            Grab::Window => self.drop_window(),
            _ => {}
        }
        // What was pressed may have taken the bar off this screen.
        if let Some(n) = self.screens.iter().position(|s| s.m.id == monitor) {
            self.point(n, Some((x, y)));
        }
    }
    fn release_all_controls(&mut self) {
        for s in &mut self.screens {
            s.release_controls(&self.st, self.motion);
        }
    }

    /// Release any held mouse capture and clear in-flight pointer grabs without firing drops.
    /// Must be called when closing panels or ending the Alt+Tab switcher so `SetCapture` can
    /// never remain glued to Sheen's overlay window after switching away.
    pub fn cancel_grab(&mut self) {
        if win::captured() {
            win::capture(None);
        }
        self.slider_bound = None;
        self.last_drag_slot = None;
        match std::mem::replace(&mut self.grab, Grab::None) {
            Grab::None => {}
            Grab::Press { win, slot, place, .. } => {
                if let Some(n) = self.index(win) {
                    self.squeeze(n, slot, false);
                    self.feel(n, slot, place, None);
                }
            }
            Grab::Slide(..) | Grab::Text(..) => {}
            Grab::App(..) => self.forget_held_app(),
            Grab::Island(..) => {
                self.shown.held = None;
                self.dirty |= topic::VIEW;
            }
            Grab::Window => {
                self.shown.cargo = None;
                self.dirty |= topic::VIEW;
            }
        }
        self.release_all_controls();
    }
    /// The button was released where we could not see it.
    pub fn let_go(&mut self) {
        self.slider_bound = None;
        self.last_drag_slot = None;
        match std::mem::replace(&mut self.grab, Grab::None) {
            Grab::None => {}
            Grab::Press { win, slot, place, .. } => {
                if let Some(n) = self.index(win) {
                    self.squeeze(n, slot, false);
                    self.feel(n, slot, place, None);
                }
            }
            Grab::Slide(s, ..) => self.slide_end(&s),
            Grab::App(id, win, pin) => match self.index(win) {
                Some(n) => self.drop_app(n, &id, pin),
                None => self.forget_held_app(),
            },
            Grab::Island(..) => {
                self.shown.held = None;
                self.dirty |= topic::VIEW;
            }
            Grab::Window => {
                self.shown.cargo = None;
                self.dirty |= topic::VIEW;
            }
            Grab::Text(..) => {}
        }
        self.release_all_controls();
    }

    fn slide(&mut self, s: &Slide, r: Rect, thick: bool, x: f32) {
        let raw = if thick { (x - r.x - r.h / 2.0) / (r.w - r.h) } else { (x - r.x) / r.w };
        let v = raw.clamp(0.0, 1.0);
        let hit_bound = slider_boundary_hit(&mut self.slider_bound, v, matches!(self.grab, Grab::Slide(..)));
        let was_sound_fx = self.st.cfg.look.sound_fx;
        self.slide_to(s, v);
        if hit_bound && !suppress_slider_bound_click(s, was_sound_fx, self.st.cfg.look.sound_fx) {
            self.play_cue(sheen_platform::sound_fx::Cue::Click);
        }
        // Past the end the bar stretches a little instead of standing still.
        let past = if raw.is_finite() && !self.motion.reduced { raw - v } else { 0.0 };
        for s in &self.screens {
            s.pull_slider(past, self.motion);
        }
    }
    pub fn slide_to(&mut self, s: &Slide, v: f32) {
        match s {
            Slide::Volume => {
                if self.st.sound.muted && v > 0.0 {
                    let _ = self.to.audio.send(audio::Cmd::ToggleMute);
                }
                (self.st.sound.volume, self.st.sound.muted) = (v, false);
                let _ = self.to.audio.send(audio::Cmd::Volume(v));
                self.dirty |= topic::SOUND;
            }
            Slide::App(exe) => {
                for x in self.st.sound.sessions.iter_mut().filter(|x| x.exe == *exe) {
                    x.volume = v;
                }
                let _ = self.to.audio.send(audio::Cmd::Session(exe.clone(), v));
                self.dirty |= topic::SOUND;
            }
            Slide::Brightness(m) => {
                if self.st.cfg.look.link_brightness {
                    let targets = power::linked_brightness_targets(&self.st.screens, *m, v);
                    for (id, lv) in targets {
                        if let Some(x) = self.st.screens.iter_mut().find(|x| x.monitor == id) {
                            x.level = lv;
                        }
                    }
                    let _ = self.to.light.send(power::Cmd::SetLinked(*m, v));
                } else {
                    for x in self.st.screens.iter_mut().filter(|x| x.monitor == *m) {
                        x.level = v;
                    }
                    let _ = self.to.light.send(power::Cmd::Set(*m, v));
                }
                self.dirty |= topic::SOUND;
            }
            Slide::Seek => {
                if let Some(t) = &mut self.st.track {
                    (t.position, t.at) = (t.duration * v as f64, Instant::now());
                    self.dirty |= topic::MEDIA;
                }
            }
            Slide::Tint => self.set(|c| c.look.tint = 0.05 + 0.9 * v),
            Slide::Light => self.set(|c| c.look.light = v),
            Slide::IconSize => self.set(|c| c.bar.icon_size = (Bar::ICON_SIZE_MIN + (Bar::ICON_SIZE_MAX - Bar::ICON_SIZE_MIN) * v).round()),
            Slide::SoundVolume => self.set(|c| {
                c.look.sound_volume = v;
                if v > 0.001 {
                    c.look.sound_fx = true;
                }
            }),
        }
    }
    fn slide_end(&mut self, s: &Slide) {
        // A song is moved once, when the finger lifts.
        match s {
            Slide::Seek => {
                if let Some(t) = &self.st.track {
                    let _ = self.to.media.send(sheen_platform::media::Cmd::Seek(t.position));
                }
                self.play_cue(sheen_platform::sound_fx::Cue::Click);
            }
            Slide::SoundVolume => self.play_cue_preview(sheen_platform::sound_fx::Cue::Click),
            _ => self.play_cue(sheen_platform::sound_fx::Cue::Click),
        }
    }

    fn drag_app(&mut self, n: usize, x: f32) {
        let Grab::App(id, _, pin_on_drop) = &self.grab else { return };
        let (id, pin_on_drop) = (id.clone(), *pin_on_drop);
        let scale = self.screens[n].scale;
        let _ = self.screens[n].with(&self.st, self.motion, Slot::Bar(Island::Apps), |_, s| {
            s.page.held = Some(id.clone());
            s.page.carry(&id, x - s.rect.x, scale)
        });
        // The others make room.
        let Some(s) = self.screens[n].surface(Slot::Bar(Island::Apps)) else { return };
        let centres: Vec<(String, f32)> = s.page.out.spots.iter().filter_map(|p| Some((p.drag.clone()?, p.r.cx() + s.rect.x))).collect();
        if let Some(from) = centres.iter().position(|c| c.0 == id) {
            let to = drop_index(&centres.iter().map(|c| c.1).collect::<Vec<_>>(), from, x);
            if to != from {
                let place = |st: &State, k: &str| st.order.iter().position(|o| o == k);
                if let (Some(a), Some(b)) = (place(&self.st, &id), place(&self.st, &centres[to].0)) {
                    if a != b && self.last_drag_slot != Some(to) {
                        move_item(&mut self.st.order, a, b);
                        self.last_drag_slot = Some(to);
                        self.windows();
                        self.play_cue(sheen_platform::sound_fx::Cue::Click);
                    }
                }
            }
            return;
        }
        // Dragged from the extended "More apps" list or Start menu: promote straight into the
        // visible taskbar slot under the pointer so it immediately appears and slides with it.
        if self.st.cfg.bar.hidden_apps.contains(&id) {
            self.st.cfg.bar.hidden_apps.retain(|h| h != &id);
        }
        let monitor = self.screens[n].m.id;
        let has_overflow = self.st.tasks_on(monitor).len() > centres.len();
        if promote_app_into_order(&mut self.st.order, &centres, &id, x, has_overflow) {
            if pin_on_drop && !self.st.pins().contains(&id) {
                let mut pins = self.st.pins().to_vec();
                pins.push(id.clone());
                let ordered: Vec<String> = self.st.order.iter().filter(|o| pins.contains(o)).cloned().collect();
                self.st.cfg.bar.pins = Some(ordered);
            }
            self.last_drag_slot = None;
            self.windows();
            self.play_cue(sheen_platform::sound_fx::Cue::Click);
        }
    }
    /// The drag of an app is over without a drop, because something opened or closed meanwhile. A held icon goes only
    /// where the pointer takes it, so it would hang where it was forever.
    fn forget_held_app(&mut self) {
        for n in 0..self.screens.len() {
            let _ = self.screens[n].with(&self.st, self.motion, Slot::Bar(Island::Apps), |_, s| s.page.held = None);
        }
        self.dirty |= topic::APPS;
    }
    fn drop_app(&mut self, n: usize, id: &str, pin_on_drop: bool) {
        let (vx, _) = self.pointer_vel.velocity(Instant::now());
        let _ = self.screens[n].with(&self.st, self.motion, Slot::Bar(Island::Apps), |_, s| {
            s.page.held = None;
            if !self.motion.reduced && vx.abs() > 10.0 {
                s.page.set_drop_velocity(id.to_string(), vx);
            }
        });
        self.dirty |= topic::APPS;
        let already_pinned_in_cfg = self.st.pins().iter().any(|p| p == id);
        let mut pin_set = self.st.pins().to_vec();
        if pin_on_drop && !already_pinned_in_cfg {
            pin_set.push(id.to_string());
        }
        let pins: Vec<String> = self.st.order.iter().filter(|o| pin_set.contains(o)).cloned().collect();
        if pins != self.st.pins() || pin_on_drop {
            self.set(|c| c.bar.pins = Some(pins));
            crate::search::pins_changed(&mut self.st);
        }
        // When `drag_app` already inserted a Start-dragged pin into `st.cfg.bar.pins`, `apply_config_diff`
        // won't see a count increase, so fire the Apps island receiving squash directly here.
        if pin_on_drop && already_pinned_in_cfg {
            for s in &self.screens {
                s.land(Island::Apps, self.motion);
            }
        }
        self.play_cue(sheen_platform::sound_fx::Cue::Snap);
    }
    fn drag_island(&mut self, n: usize, i: Island, x: f32) {
        self.shown.held = Some((i, x));
        self.dirty |= topic::VIEW;
        // The first island to the right of the pointer comes after it.
        let next = self.screens[n].bar.iter().filter(|b| b.0 != i && b.1.rect.cx() > x).min_by(|a, b| a.1.rect.x.total_cmp(&b.1.rect.x)).map(|b| b.0);
        let mut order = self.st.cfg.bar.order.clone();
        order.retain(|o| *o != i);
        let at = next.and_then(|k| order.iter().position(|o| *o == k)).unwrap_or(order.len());
        order.insert(at, i);
        if order != self.st.cfg.bar.order {
            let slot_idx = order.iter().position(|o| *o == i);
            self.set(|c| c.bar.order = order);
            if slot_idx != self.last_drag_slot {
                self.last_drag_slot = slot_idx;
                self.play_cue(sheen_platform::sound_fx::Cue::Click);
            }
        }
    }

    fn wheel(&mut self, h: isize, delta: i32, x: i32, y: i32) {
        let Some(n) = self.index(h) else { return };
        let (x, y) = self.screens[n].point(x, y);
        let Some((slot, _)) = self.screens[n].hit(&self.st, x, y) else { return };
        let bar_island = match self.screens[n].surface(slot).map(|s| &s.what) {
            Some(What::Island(i @ (Island::Pill | Island::Status))) => Some(*i),
            _ => None,
        };
        if let Some(island) = bar_island {
            if !self.st.cfg.bar.bar_gestures {
                return;
            }
            let shift = win::held(VK_SHIFT);
            self.turned += delta;
            let notches = self.turned / 120;
            let steps = self.turned / 60;
            match island {
                Island::Status if shift && notches != 0 => {
                    self.turned -= notches * 120;
                    let mon = self.screens[n].m.id;
                    let cur = self.st.screens.iter().find(|s| s.monitor == mon).map_or(0.5, |s| s.level);
                    let next = (cur + notches as f32 * 0.05).clamp(0.0, 1.0);
                    self.slide_to(&Slide::Brightness(mon), next);
                }
                Island::Status if !shift && notches != 0 => {
                    self.turned -= notches * 120;
                    self.volume(notches * 2);
                }
                Island::Pill if self.st.pill() == Pill::Media && shift && notches != 0 => {
                    self.turned -= notches * 120;
                    let cmd = if notches > 0 { media::Cmd::Prev } else { media::Cmd::Next };
                    let _ = self.to.media.send(cmd);
                }
                Island::Pill if self.st.pill() == Pill::Media && !shift && steps != 0 => {
                    self.turned -= steps * 60;
                    let _ = self.to.media.send(media::Cmd::DeltaVolume(steps as f32 * 0.05));
                }
                Island::Pill if notches != 0 => {
                    self.turned -= notches * 120;
                    self.volume(notches * 2);
                }
                _ => {}
            }
            return;
        }
        if slot == Slot::Sheet && matches!(self.panel(), Some(What::Settings(_))) {
            if let Some(s) = self.screens[n].surface(slot) {
                if is_settings_nav_wheel(slot, &s.what, x, s.rect) {
                    let max_scroll = crate::views::settings::nav_max_scroll(s.rect.h);
                    if max_scroll > 0.0 {
                        let now = Instant::now();
                        let step = nav_scroll_step(&mut self.nav_scroll_burst, delta, now);
                        let raw_next = self.st.nav_scroll.get() + step;
                        let next = raw_next.clamp(0.0, max_scroll);
                        self.st.nav_scroll.set(next);
                        if (raw_next <= 0.0 || raw_next >= max_scroll) && should_fire_bound_click(&mut self.last_bound_click, now) {
                            self.play_cue(sheen_platform::sound_fx::Cue::Click);
                        }
                        self.dirty |= topic::VIEW;
                        return;
                    }
                }
            }
        }
        let hit_bound = self.screens[n]
            .with(&self.st, self.motion, slot, |cx, s| {
                let what = s.what.clone();
                let scrolled = s.page.scroll(cx, &what, -delta as f32 / 120.0 * NOTCH).unwrap_or(false);
                scrolled && s.page.at_scroll_bound()
            })
            .unwrap_or(false);
        if hit_bound && should_fire_bound_click(&mut self.last_bound_click, Instant::now()) {
            self.play_cue(sheen_platform::sound_fx::Cue::Click);
        }
        self.screens[n].sync_thumbs();
        self.hover = None;
        self.point(n, Some((x, y)));
        self.point_clip();
    }
    /// Louder or quieter, and show how much.
    pub fn volume(&mut self, steps: i32) {
        let _ = self.to.audio.send(audio::Cmd::Step(steps));
        self.st.sound.volume = (self.st.sound.volume + steps as f32 / 100.0).clamp(0.0, 1.0);
        if steps > 0 {
            self.st.sound.muted = false;
        }
        self.volume_shown();
    }
    fn volume_shown(&mut self) {
        self.st.volume_until = Some(Instant::now() + Duration::from_millis(1500));
        self.dirty |= topic::SOUND | topic::PILL;
    }

    // Text.

    /// The field that has the caret when nothing else does.
    pub(crate) fn home_field(&self) -> Option<Field> {
        match self.panel()? {
            What::Start => Some(Field::Search),
            What::Clips => Some(Field::Clips),
            _ => None,
        }
    }
    pub fn set_field(&mut self, f: Option<Field>) {
        if self.st.field == f {
            return;
        }
        self.commit_field();
        self.st.field = f;
        self.st.ime = None;
        if let Some(f) = f {
            self.st.drafts.entry(f).or_default();
        }
        self.dirty |= topic::EDIT;
    }
    pub fn sync_ime(&mut self) {
        while let Some(ev) = IME_EVENTS.with_borrow_mut(|q| q.pop_front()) {
            if ev.commit.is_none() && ev.preedit.is_none() {
                continue;
            }
            if self.st.field.is_none() {
                self.set_field(self.home_field());
            }
            let Some(f) = self.st.field else { continue };
            self.show_focus(None);
            if let Some(commit) = ev.commit {
                self.st.ime = None;
                if !commit.is_empty() {
                    self.st.drafts.entry(f).or_default().insert(&commit);
                    self.dirty |= topic::EDIT;
                    self.edited(f);
                }
            }
            if let Some(pre) = ev.preedit {
                if pre.is_empty() {
                    self.st.ime = None;
                } else {
                    self.st.ime = Some((f, pre, ev.caret));
                }
                self.dirty |= topic::EDIT;
            }
        }
    }
    fn place_caret(&mut self, n: usize, slot: Slot, f: Field, x: f32, select: bool) {
        let Some((left, size)) = self.screens[n].surface(slot).and_then(|s| s.page.edit(f).map(|(r, q)| (r.x + s.rect.x, q))) else { return };
        let sh = self.gfx.shared.clone();
        let Some(t) = self.st.drafts.get_mut(&f) else { return };
        let shown = if f == Field::WifiPassword { "•".repeat(t.len()) } else { t.text.clone() };
        t.place(sh.char_at(&shown, size, 400, x - left), select);
        self.dirty |= topic::EDIT;
    }
    /// Typing into a field; `true` when it changed the text.
    fn edit_key(&mut self, f: Field, k: VIRTUAL_KEY, ctrl: bool, shift: bool) -> bool {
        let host = self.link_host();
        let t = self.st.drafts.entry(f).or_default();
        let before = t.text.clone();
        match k {
            VK_LEFT => t.go(if ctrl { Move::WordLeft } else { Move::Left }, shift),
            VK_RIGHT => t.go(if ctrl { Move::WordRight } else { Move::Right }, shift),
            VK_HOME => t.go(Move::Start, shift),
            VK_END => t.go(Move::End, shift),
            VK_BACK => t.delete(if ctrl { Move::WordLeft } else { Move::Left }),
            VK_DELETE => t.delete(if ctrl { Move::WordRight } else { Move::Right }),
            VK_A if ctrl => t.select_all(),
            VK_Z if ctrl => {
                if shift {
                    t.redo();
                } else {
                    t.undo();
                }
            }
            VK_Y if ctrl => {
                t.redo();
            }
            VK_C | VK_X | VK_INSERT if ctrl => {
                let s = t.selected();
                // A password is never copied out.
                if !s.is_empty() && f != Field::WifiPassword {
                    clipboard::write(host, &clipboard::Clip::Text(s));
                    if k == VK_X {
                        t.insert("");
                    }
                }
            }
            VK_V if ctrl => {
                if let Some(clipboard::Clip::Text(s)) = clipboard::read(host) {
                    t.insert(&s);
                }
            }
            _ => return false,
        }
        self.dirty |= topic::EDIT;
        self.st.drafts[&f].text != before
    }
    pub fn typed(&mut self, c: char) {
        if should_ignore_typed(c, win::held(VK_CONTROL), win::held(VK_MENU), self.shown.menu.is_some(), self.focus.is_some()) {
            return;
        }
        if self.st.field.is_none() {
            self.set_field(self.home_field());
        }
        let Some(f) = self.st.field else { return };
        self.show_focus(None);
        self.st.drafts.entry(f).or_default().insert(c.encode_utf8(&mut [0; 4]));
        self.dirty |= topic::EDIT;
        self.edited(f);
    }
    /// The text of a field is different now.
    pub fn edited(&mut self, f: Field) {
        match f {
            Field::Search => {
                let q = self.st.draft(f).to_string();
                let ext_match = self.st.cfg.general.extensions && sheen_core::extensions::match_prefix(&self.st.ext_manifests, &q).is_some();
                if ext_match {
                    self.st.ext_results.clear();
                    self.later(Tick::ExtSearch, 140);
                } else {
                    self.cancel(Tick::ExtSearch);
                    self.st.ext_results.clear();
                }
                (self.st.results, self.st.selected) = (crate::search::results(&self.st, &q), 0);
                self.later(Tick::Files, 120);
                self.dirty |= topic::SEARCH | topic::EXT;
            }
            Field::ActionFilter => {
                if let Some((_, _, sel)) = &mut self.st.action_palette {
                    *sel = 0;
                }
                self.dirty |= topic::SEARCH | topic::LISTS | topic::VIEW;
            }
            Field::SettingsSearch => {
                self.dirty |= topic::VIEW | topic::EDIT;
            }
            Field::NotifySearch => {
                self.dirty |= topic::NOTES | topic::VIEW;
            }
            Field::Town => self.later(Tick::Towns, 350),
            Field::Filter => self.filter_switcher(),
            Field::Clips => self.first_clip(),
            _ => {}
        }
    }

    // The keyboard.

    fn key_down(&mut self, k: u16) {
        self.key_down_mods(k, win::held(VK_CONTROL), win::held(VK_SHIFT), win::held(VK_MENU), win::held(VK_LWIN) || win::held(VK_RWIN));
    }

    pub(crate) fn key_down_mods(&mut self, k: u16, raw_ctrl: bool, shift: bool, alt: bool, win_held: bool) {
        let k = VIRTUAL_KEY(k);
        if let Some(slot_name) = self.st.recording_hotkey.clone() {
            if matches!(k, VK_ESCAPE | VK_BACK | VK_DELETE) && !raw_ctrl && !shift && !alt && !win_held {
                self.st.recording_hotkey = None;
                self.set(move |c| {
                    c.hotkeys.set_slot(&slot_name, String::new());
                });
                self.play_cue(sheen_platform::sound_fx::Cue::Click);
                return;
            }
            if !matches!(k, VK_CONTROL | VK_LCONTROL | VK_RCONTROL | VK_SHIFT | VK_LSHIFT | VK_RSHIFT | VK_MENU | VK_LMENU | VK_RMENU | VK_LWIN | VK_RWIN) {
                if let Some(combo) = format_hotkey(k, raw_ctrl, shift, alt, win_held) {
                    self.st.recording_hotkey = None;
                    self.set(move |c| {
                        c.hotkeys.set_slot(&slot_name, combo);
                    });
                    self.play_cue(sheen_platform::sound_fx::Cue::Done);
                }
            }
            return;
        }
        let ctrl = raw_ctrl && !alt;
        if self.shown.panel.is_none() && self.shown.menu.is_none() {
            return;
        }
        let menu = self.shown.menu.is_some();
        if !menu && self.panel() == Some(&What::Switcher) {
            return self.switch_key(k);
        }
        let searching = self.panel() == Some(&What::Start) && !self.st.draft(Field::Search).trim().is_empty();
        if self.st.action_palette.is_some() && !menu {
            match k {
                VK_ESCAPE | VK_TAB => {
                    self.act(Act::ActionPaletteClose, self.keyboard());
                    return;
                }
                VK_K if ctrl => {
                    self.act(Act::ActionPaletteClose, self.keyboard());
                    return;
                }
                VK_UP | VK_DOWN => {
                    let q = self.st.draft(Field::ActionFilter).to_string();
                    if let Some((_, actions, sel)) = &mut self.st.action_palette {
                        let n = sheen_core::actions::filter_actions(actions, &q).len();
                        if n > 0 {
                            *sel = (*sel + if k == VK_UP { n - 1 } else { 1 }) % n;
                            self.dirty |= topic::SEARCH | topic::LISTS | topic::VIEW;
                        }
                    }
                    return;
                }
                VK_RETURN => {
                    let chosen = self.st.action_palette.as_ref().and_then(|(_, actions, sel)| {
                        let filtered = sheen_core::actions::filter_actions(actions, self.st.draft(Field::ActionFilter));
                        if filtered.is_empty() {
                            None
                        } else {
                            Some(filtered[(*sel).min(filtered.len() - 1)].kind.clone())
                        }
                    });
                    if let Some(kind) = chosen {
                        self.click_act(Role::Button, Act::ActionPaletteRun(kind), self.keyboard());
                    }
                    return;
                }
                _ => {
                    if self.edit_key(Field::ActionFilter, k, ctrl, shift) {
                        self.edited(Field::ActionFilter);
                    }
                    return;
                }
            }
        }
        if !menu && self.focus.is_none() && ((k == VK_TAB && !ctrl && !shift) || (k == VK_K && ctrl)) {
            let target = match self.panel() {
                Some(What::Start) if searching => self.st.results.get(self.st.selected).and_then(crate::search::action_target_of),
                Some(What::Clips) => self.st.clips.get(self.st.selected).and_then(|id| self.st.stash.get(*id)).and_then(crate::views::clips::clip_action_target),
                _ => None,
            };
            if let Some(target) = target {
                self.click_act(Role::Button, Act::ActionPaletteOpen(target), self.keyboard());
                return;
            }
        }
        match k {
            VK_ESCAPE if menu => return self.close_menu(),
            VK_ESCAPE => {
                match self.st.field {
                    Some(f) if !self.st.draft(f).is_empty() && matches!(f, Field::Search | Field::Filter | Field::Clips | Field::SettingsSearch | Field::NotifySearch) => {
                        self.st.drafts.insert(f, TextBox::default());
                        self.dirty |= topic::EDIT;
                        self.edited(f);
                    }
                    Some(Field::WifiPassword) => {
                        self.set_field(None);
                        self.forget_password();
                        self.dirty |= topic::VIEW;
                    }
                    _ => self.close(true),
                }
                return;
            }
            _ if self.clips_key(k, ctrl) => return,
            VK_TAB => return self.step(if shift { -1 } else { 1 }),
            VK_UP | VK_DOWN if menu => return self.step(if k == VK_UP { -1 } else { 1 }),
            VK_UP | VK_DOWN if searching && self.focus.is_none() => {
                let n = self.st.results.len();
                if n > 0 {
                    self.st.selected = (self.st.selected + if k == VK_UP { n - 1 } else { 1 }) % n;
                    self.reveal = true;
                    self.dirty |= topic::SEARCH;
                }
                return;
            }
            VK_RETURN if self.focus.is_none() => {
                if searching {
                    let hit = self.st.results.get(self.st.selected).cloned();
                    if let Some(h) = hit {
                        self.learn(&h);
                        let admin = h.more.iter().find(|m| ctrl && matches!(m.2, Act::Admin(_))).map(|m| m.2.clone());
                        self.click_act(Role::Button, admin.unwrap_or(h.act), self.keyboard());
                    }
                } else if let Some(f) = self.st.field {
                    self.submit(f);
                } else if let Some(What::Welcome(n)) = self.panel() {
                    let next = if *n < 2 { Act::Open(What::Welcome(n + 1)) } else { Act::Close };
                    self.click_act(Role::Button, next, self.keyboard());
                }
                return;
            }
            VK_RETURN | VK_SPACE if self.focus.is_some() => return self.press_focus(false),
            VK_APPS | VK_F10 if (k == VK_APPS || shift) && !menu => return self.press_focus(true),
            _ => {}
        }
        if let (Some(f), None) = (self.st.field, self.focus) {
            if self.edit_key(f, k, ctrl, shift) {
                self.edited(f);
            }
            if !matches!(k, VK_UP | VK_DOWN) {
                return;
            }
        }
        match k {
            VK_LEFT | VK_RIGHT if self.nudge(if k == VK_LEFT { -0.05 } else { 0.05 }) => {}
            VK_LEFT => self.go(-1.0, 0.0),
            VK_RIGHT => self.go(1.0, 0.0),
            VK_UP => self.go(0.0, -1.0),
            VK_DOWN => self.go(0.0, 1.0),
            _ => {}
        }
    }
    /// An action started from the keyboard happens on the open panel.
    pub fn keyboard(&self) -> At {
        let monitor = self.shown.panel.as_ref().map_or(self.st.monitor, |p| p.monitor);
        let r = self.screens.iter().find(|s| s.m.id == monitor).and_then(|s| s.island(Island::Pill)).unwrap_or_default();
        At { monitor, slot: Slot::Pop, from: r, x: r.cx(), y: r.y }
    }
    /// The surface that has the keyboard.
    pub fn front(&self) -> Option<(usize, Slot)> {
        let p = self.shown.menu.as_ref().or(self.shown.panel.as_ref())?;
        let n = self.screens.iter().position(|s| s.m.id == p.monitor)?;
        let slot = [Slot::Menu, Slot::Sheet, Slot::Pop].into_iter().find(|s| self.screens[n].surface(*s).is_some());
        Some((n, slot.or_else(|| crate::overlay::grows_from(&self.st, &p.what).map(Slot::Bar))?))
    }
    /// Move the focus along the reading order.
    fn step(&mut self, by: isize) {
        let Some((n, slot)) = self.front() else { return };
        let Some(s) = self.screens[n].surface(slot) else { return };
        let all = s.page.order();
        if all.is_empty() {
            return;
        }
        let now = self.focus.filter(|f| f.1 == slot).and_then(|f| all.iter().position(|p| *p == f.2));
        let next = match now {
            Some(i) => (i as isize + by).rem_euclid(all.len() as isize) as usize,
            None if by < 0 => all.len() - 1,
            // From a field to what comes after it.
            None => {
                let field = self.st.field.and_then(|f| all.iter().position(|p| matches!(s.page.spot(*p).map(|s| &s.act), Some(Act::Field(g)) if *g == f)));
                field.map_or(0, |i| (i + 1) % all.len())
            }
        };
        self.focus_on(n, slot, all[next]);
    }
    /// Move the focus to the nearest place in a direction.
    fn go(&mut self, dx: f32, dy: f32) {
        let Some((n, slot)) = self.front() else { return };
        let Some(s) = self.screens[n].surface(slot) else { return };
        let all: Vec<(Place, Rect)> = s.page.order().into_iter().filter_map(|p| Some((p, s.page.place(p)?))).collect();
        let here = match self.focus.filter(|f| f.1 == slot).and_then(|f| s.page.place(f.2)) {
            Some(r) => r,
            None => match self.st.field.and_then(|f| s.page.edit(f)) {
                Some((r, _)) => r,
                None => return self.step(1),
            },
        };
        let best = all
            .into_iter()
            .filter_map(|(p, r)| {
                let (ox, oy) = (r.cx() - here.cx(), r.cy() - here.cy());
                let (along, across) = if dx != 0.0 { (ox * dx, (oy.abs() - (r.h + here.h) / 2.0).max(0.0)) } else { (oy * dy, (ox.abs() - (r.w + here.w) / 2.0).max(0.0)) };
                let edge = if dx != 0.0 { along - (r.w + here.w) / 2.0 } else { along - (r.h + here.h) / 2.0 };
                (edge > -4.0 && along > 1.0).then(|| (p, edge.max(0.0) + across * 3.0 + if dx != 0.0 { oy.abs() } else { ox.abs() } * 0.2))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((p, _)) = best {
            self.focus_on(n, slot, p);
        }
    }
    fn focus_on(&mut self, n: usize, slot: Slot, p: Place) {
        let act = self.screens[n].spot(slot, p).map(|s| s.0.act.clone());
        if let Some(Act::Field(f)) = act {
            // A field shows its own caret.
            self.show_focus(None);
            self.set_field(Some(f));
            return;
        }
        if self.st.field.is_some() && self.st.field != self.home_field() {
            self.set_field(None);
        }
        self.show_focus(Some((self.screens[n].input, slot, p)));
    }
    pub fn show_focus(&mut self, f: Option<(isize, Slot, Place)>) {
        if f.is_none() && self.focus.is_none() {
            return;
        }
        if let Some((w, slot, _)) = self.focus.filter(|o| f.is_none_or(|n| (n.0, n.1) != (o.0, o.1))) {
            if let Some(n) = self.index(w) {
                let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| s.page.focus(cx, &s.what.clone(), None));
            }
        }
        self.focus = f;
        if let Some((w, slot, p)) = f {
            if let Some(n) = self.index(w) {
                let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| s.page.focus(cx, &s.what.clone(), Some(p)));
                self.focus_name = self.screens[n].spot(slot, p).map(|s| s.0.label.clone()).unwrap_or_default();
            }
        }
        crate::uia::focused(self);
    }
    fn press_focus(&mut self, menu: bool) {
        let Some((w, slot, p)) = self.focus else { return };
        let Some(n) = self.index(w) else { return };
        let Some((s, r)) = self.screens[n].spot(slot, p).map(|(s, r)| (s.clone(), r)) else { return };
        // Shift+F10 opens the normal menu, never the Shift+right click action (End task).
        let act = if menu { s.alt } else { s.act };
        let role = if menu { Role::Button } else { s.role };
        let (x, y) = if matches!(act, Act::Tray(_) | Act::TrayMenu(_)) { r.center_point() } else { (r.x, r.bottom()) };
        self.click_act(role, act, At { monitor: self.screens[n].m.id, slot, from: r, x, y });
    }
    /// Arrow keys on a slider change it.
    fn nudge(&mut self, by: f32) -> bool {
        let Some((w, slot, p)) = self.focus else { return false };
        let Some(n) = self.index(w) else { return false };
        let Some((Act::Slide(s), v)) = self.screens[n].spot(slot, p).map(|(s, _)| (s.act.clone(), s.value)) else { return false };
        self.slide_to(&s, (v + by).clamp(0.0, 1.0));
        self.slide_end(&s);
        true
    }
    /// After repainting: places have new numbers or are gone, and pages may be new.
    pub fn check_focus(&mut self) {
        // A list changed under its chrome: a place kept by number would be another control.
        let swapped: Vec<(isize, Slot)> = self.screens.iter_mut().flat_map(|s| s.swapped().into_iter().map(move |slot| (s.input, slot))).collect();
        if let Some((w, slot, p)) = self.focus.filter(|f| swapped.contains(&(f.0, f.1))) {
            // The tab that was pressed is still there, and the keyboard goes on from it.
            let name = self.index(w).and_then(|n| self.screens[n].spot(slot, p)).map(|s| s.0.label.as_str());
            if name != Some(self.focus_name.as_str()) {
                self.show_focus(None);
            }
        }
        if self.hover.is_some_and(|h| swapped.contains(&(h.0, h.1))) {
            self.hover = None;
        }
        if std::mem::take(&mut self.focus_tray) && self.panel() == Some(&What::Quick(Quick::Main)) && self.shown.menu.is_none() {
            if let Some((n, slot)) = self.front() {
                let p = self.screens[n].surface(slot).and_then(|s| first_tray(s.page.order().into_iter().filter_map(|p| Some((p, &s.page.spot(p)?.act)))));
                if let Some(p) = p {
                    self.focus_on(n, slot, p);
                }
            }
        } else if let Some((w, slot, p)) = self.focus {
            let there = self.index(w).is_some_and(|n| self.screens[n].spot(slot, p).is_some());
            self.show_focus(there.then_some((w, slot, p)));
        }
        if let (Some((w, x, y)), Grab::None) = (self.pointer, &self.grab) {
            if let Some(n) = self.index(w) {
                let over = self.hover;
                let hit = self.screens[n].hit(&self.st, x, y).map(|(s, p)| (w, s, p));
                if hit == over {
                    if let Some((_, slot, place)) = over {
                        let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| s.page.hover(cx, place));
                        if slot == Slot::Bar(Island::Pill) {
                            let _ = self.screens[n].with(&self.st, self.motion, slot, |_, s| s.page.set_marquee_paused(true));
                        }
                    }
                } else {
                    self.point(n, Some((x, y)));
                }
            }
        }
        if self.st.field.is_some() {
            if let Some((n, slot)) = self.front() {
                let s = &self.screens[n];
                if let Some(r) = s.surface(slot).and_then(|f| Some(f.page.caret()?.offset(f.rect.x, f.rect.y))) {
                    let r = crate::surface::px(r, s.scale);
                    let (cx, cy, ch) = (r.x as i32, r.y as i32, r.h as i32);
                    IME_CARETS.with_borrow_mut(|c| c.insert(s.input, (cx, cy, ch)));
                    unsafe { util::ime_place(s.input, cx, cy, ch) };
                }
            }
        }
    }

    // Keys pressed anywhere, from the hook.

    pub fn key(&mut self, k: keys::Key) {
        use keys::Key;
        let toggle = |a: &mut App, w: What| {
            if a.panel() == Some(&w) && !a.soft {
                a.close(true)
            } else {
                a.open(w, Some(a.here()), None)
            }
        };
        self.step_in();
        match k {
            Key::Win => {
                self.play_cue(sheen_platform::sound_fx::Cue::Click);
                if self.st.cfg.general.win_key_bar_only {
                    if self.shown.panel.is_some() && !self.soft {
                        self.close(true);
                    } else {
                        self.reveal_bar_only(true);
                    }
                } else if self.shown.panel.is_some() && !self.soft && self.panel() != Some(&What::Start) {
                    self.close(true)
                } else {
                    toggle(self, What::Start)
                }
            }
            Key::Search => {
                self.play_cue(sheen_platform::sound_fx::Cue::Click);
                toggle(self, What::Start)
            }
            Key::Clips => {
                self.play_cue(sheen_platform::sound_fx::Cue::Click);
                toggle(self, What::Clips)
            }
            Key::Files => crate::apps::open_files("home"),
            Key::Tasks => crate::apps::open_tasks(),
            Key::Quick => {
                self.play_cue(sheen_platform::sound_fx::Cue::Click);
                toggle(self, What::Quick(Quick::Main))
            }
            Key::Shortcuts => {
                self.play_cue(sheen_platform::sound_fx::Cue::Click);
                toggle(self, What::Shortcuts)
            }
            Key::MicMute => {
                let _ = self.to.audio.send(audio::Cmd::ToggleMicMute);
                self.st.sound.mic_muted ^= true;
                self.dirty |= topic::SOUND;
                self.play_cue(if self.st.sound.mic_muted { sheen_platform::sound_fx::Cue::ToggleOff } else { sheen_platform::sound_fx::Cue::ToggleOn });
            }
            Key::Snap(zone) => {
                let front = wins::foreground();
                if front != 0 && !self.screens.iter().any(|s| s.input == front) {
                    wins::snap_window(front, zone, self.glides());
                    self.play_cue(sheen_platform::sound_fx::Cue::Snap);
                    self.after(Tick::Windows, 120);
                }
            }
            Key::Tray => {
                self.open(What::Quick(Quick::Main), Some(self.here()), None);
                // The icons only have places once Quick settings has been painted.
                self.focus_tray = true;
            }
            Key::App(n, new) => {
                // Counted along the bar of the main screen, whatever the others show.
                let at = At { monitor: self.st.main, ..self.keyboard() };
                if let Some(id) = self.st.tasks_on(at.monitor).get(n).map(|t| t.id.clone()) {
                    self.act(if new { Act::NewWindow(id) } else { Act::App(id) }, at);
                }
            }
            Key::VolumeUp => self.volume(2),
            Key::VolumeDown => self.volume(-2),
            Key::Mute => {
                let _ = self.to.audio.send(audio::Cmd::ToggleMute);
                self.st.sound.muted ^= true;
                self.play_cue(if self.st.sound.muted { sheen_platform::sound_fx::Cue::ToggleOff } else { sheen_platform::sound_fx::Cue::ToggleOn });
                self.volume_shown();
            }
            Key::Switch(back) => {
                if self.st.switch.is_empty() {
                    self.windows();
                    let wins = self.st.wins.iter().map(|w| w.hwnd).collect();
                    if !prepare_switch(&mut self.timers, &mut self.st, &mut self.switch_all, wins) {
                        return;
                    }
                    // A quick press switches at once, without showing anything.
                    self.after(Tick::Switcher, 90);
                }
                self.choose(if back { -1 } else { 1 });
            }
            Key::SwitchKey(k) => self.switch_key(VIRTUAL_KEY(k)),
            Key::SwitchDone => {
                let to = self.st.switch.get(self.st.selected).copied();
                self.end_switch();
                if let Some(h) = to {
                    wins::activate(h);
                }
            }
            Key::Ocr => self.act(Act::OcrCapture, self.keyboard()),
            Key::Eyedropper => self.act(Act::Eyedropper, self.keyboard()),
            Key::PastePlain => self.act(Act::PastePlain, self.keyboard()),
            Key::PinTop => self.act(Act::PinTopToggle(0), self.keyboard()),
            Key::Pip => self.act(Act::PipToggle(0), self.keyboard()),
            Key::Hud => self.act(Act::HudToggle, self.keyboard()),
            Key::TileToggle => {
                use sheen_core::config::TileMode;
                let mon = self.here();
                let cur = self.st.tile_modes.get(&mon).copied().unwrap_or(self.st.cfg.tiling.mode);
                let next = match cur {
                    TileMode::Floating => TileMode::MasterStack,
                    TileMode::MasterStack => TileMode::ScrollStrip,
                    TileMode::ScrollStrip => TileMode::Floating,
                };
                self.act(Act::TileSetMode(mon, next), At { monitor: mon, ..self.keyboard() });
            }
            Key::TileScroll(dir) => {
                let mon = self.here();
                self.act(Act::TileScroll(mon, dir), At { monitor: mon, ..self.keyboard() });
            }
            Key::Snippet(trigger) => self.expand_global_snippet(&trigger),
        }
    }

    fn expand_global_snippet(&mut self, trigger: &str) {
        if self.run.hands_off || !self.st.cfg.general.snippets || self.game {
            return;
        }
        let fg = wins::foreground();
        if fg == 0 || self.is_own_window(fg) || wins::is_start(fg) {
            return;
        }
        if wins::elevated(wins::pid(util::hwnd(fg))) && !wins::elevated(std::process::id()) {
            return;
        }
        let Some(snip) = self.st.snippets.find_trigger(trigger).cloned() else { return };
        let clip_text = match clipboard::read(self.link_host()) {
            Some(clipboard::Clip::Text(t)) => t,
            _ => String::new(),
        };
        let exp = snip.expand(&clip_text, util::local_now());
        let host = self.link_host();
        self.play_cue(sheen_platform::sound_fx::Cue::Done);
        util::thread("snippet-expand", move || {
            keys::send_backspaces(exp.backspaces);
            std::thread::sleep(Duration::from_millis(18));
            if clipboard::write(host, &clipboard::Clip::Text(exp.text)) {
                std::thread::sleep(Duration::from_millis(12));
                keys::paste();
                if exp.cursor_left > 0 {
                    std::thread::sleep(Duration::from_millis(24));
                    keys::send_left_arrows(exp.cursor_left);
                }
            }
        });
    }
    fn choose(&mut self, by: isize) {
        let n = self.st.switch.len();
        if n > 0 {
            self.st.selected = (self.st.selected as isize + by).rem_euclid(n as isize) as usize;
            self.reveal = true;
            self.dirty |= topic::VIEW;
        }
    }
    fn switcher_uses_alt(&self) -> bool {
        self.st.cfg.hotkeys.switcher.split('+').any(|p| p.trim().eq_ignore_ascii_case("alt"))
    }
    pub fn open_switcher(&mut self) {
        if !self.run.hands_off && self.switcher_uses_alt() && !keys::alt_held() {
            if keys::SWITCHING.load(Relaxed) || self.panel() == Some(&What::Switcher) {
                self.key(keys::Key::SwitchDone);
            }
            return;
        }
        if self.panel() != Some(&What::Switcher) && keys::SWITCHING.load(Relaxed) && !self.switch_all.is_empty() {
            self.open(What::Switcher, Some(self.here()), None);
        }
        if !self.run.hands_off && self.switcher_uses_alt() && (keys::SWITCHING.load(Relaxed) || self.panel() == Some(&What::Switcher)) {
            // Watchdog in case Alt is released while an elevated window blocks WH_KEYBOARD_LL.
            self.after(Tick::Switcher, 60);
        }
    }
    pub fn end_switch(&mut self) {
        self.end_switch_with(false);
    }
    pub fn cancel_switch(&mut self) {
        self.end_switch_with(true);
    }
    fn end_switch_with(&mut self, restore_before: bool) {
        self.cancel_grab();
        clear_switcher_state(&mut self.timers, &mut self.st, &mut self.switch_all);
        if self.panel() == Some(&What::Switcher) {
            self.close(restore_before);
        }
        // Shrink the Switcher's input region synchronously BEFORE `wins::activate(h)` runs.
        for s in &mut self.screens {
            s.clear_sheet_mask(&self.st, self.motion);
        }
    }
    fn switch_key(&mut self, k: VIRTUAL_KEY) {
        let filter = !self.st.draft(Field::Filter).is_empty();
        match k {
            VK_ESCAPE => return self.cancel_switch(),
            VK_LEFT => return self.choose(-1),
            VK_RIGHT => return self.choose(1),
            VK_UP | VK_DOWN => return self.go_switcher(if k == VK_UP { -1.0 } else { 1.0 }),
            VK_DELETE => {
                if let Some(h) = self.st.switch.get(self.st.selected).copied() {
                    wins::close(h);
                    self.st.switch.retain(|x| *x != h);
                    self.switch_all.retain(|x| *x != h);
                    self.st.selected = self.st.selected.min(self.st.switch.len().saturating_sub(1));
                    self.dirty |= topic::VIEW;
                }
                return;
            }
            VK_RETURN => return self.key(keys::Key::SwitchDone),
            VIRTUAL_KEY(0x31..=0x39) if !filter => {
                let i = (k.0 - VK_1.0) as usize;
                if i < self.st.switch.len() {
                    self.st.selected = i;
                    self.key(keys::Key::SwitchDone);
                }
                return;
            }
            VK_BACK => self.st.drafts.entry(Field::Filter).or_default().delete(Move::Left),
            _ => {
                let c = unsafe { char::from_u32(MapVirtualKeyW(k.0 as u32, MAPVK_VK_TO_CHAR) & 0xffff) };
                let Some(c) = c.filter(|c| c.is_alphanumeric() || *c == ' ') else { return };
                self.st.drafts.entry(Field::Filter).or_default().insert(&c.to_lowercase().to_string());
            }
        }
        self.filter_switcher();
    }
    /// One row up or down.
    fn go_switcher(&mut self, dy: f32) {
        let Some((n, slot)) = self.front() else { return };
        let Some(s) = self.screens[n].surface(slot) else { return };
        let Some(here) = s.page.out.spots.get(self.st.selected).map(|s| s.r) else { return };
        let best = s.page.out.spots.iter().enumerate().filter(|(_, s)| (s.r.y - here.y) * dy > 1.0).min_by(|a, b| {
            let d = |r: &Rect| (r.y - here.y).abs() * 10.0 + (r.cx() - here.cx()).abs();
            d(&a.1.r).total_cmp(&d(&b.1.r))
        });
        if let Some((i, _)) = best {
            self.st.selected = i;
            self.dirty |= topic::VIEW;
        }
    }
    fn filter_switcher(&mut self) {
        let q = self.st.draft(Field::Filter).trim().to_string();
        let st = &self.st;
        let fits = |h: &isize| {
            let Some(w) = st.wins.iter().find(|w| w.hwnd == *h) else { return false };
            let app = st.owner.get(h).map(|o| st.app_name(o)).unwrap_or_default();
            q.is_empty() || sheen_core::search::score(&q, &app).max(sheen_core::search::score(&q, &w.title)).is_some()
        };
        let v: Vec<isize> = self.switch_all.iter().filter(|h| fits(h)).copied().collect();
        self.st.switch = v;
        self.st.selected = 0;
        self.dirty |= topic::VIEW | topic::EDIT;
        if self.waiting(Tick::Switcher) {
            self.later(Tick::Switcher, 0);
        }
    }

    /// Put a panel that opened by itself under the user's control.
    fn keep_open(&mut self, h: isize) {
        self.soft = false;
        self.cancel(Tick::Unhover);
        if !self.run.hands_off {
            win::focus(h);
        }
    }

    // Dragging from other programs.

    pub fn dragged(&mut self, h: isize, at: Option<(i32, i32)>) {
        let Some(n) = self.index(h) else { return };
        match at {
            Some((x, y)) => {
                self.at_the_edge(n);
                let (x, y) = self.screens[n].point(x, y);
                let on_pill = matches!(self.screens[n].hit(&self.st, x, y), Some((Slot::Bar(Island::Pill), _)));
                self.drop_on_pill = on_pill || self.panel() == Some(&What::Shelf);
                if on_pill && self.shown.panel.is_none() {
                    if let (m, Some(r)) = (self.screens[n].m.id, self.screens[n].island(Island::Pill)) {
                        self.open_soft(What::Shelf, m, r);
                    }
                }
                self.cancel(Tick::Unhover);
            }
            None => self.after(Tick::Unhover, 350),
        }
    }
    pub fn dropped(&mut self, _h: isize, files: Vec<String>, text: Option<String>) {
        use sheen_core::stash::StashKind;
        let to_shelf = std::mem::take(&mut self.drop_on_pill) || self.panel() == Some(&What::Shelf);
        if to_shelf {
            self.park_shelf(files.clone(), text.clone());
        }
        if !files.is_empty() {
            self.keep(StashKind::Files(files));
        } else if let Some(t) = text.filter(|t| !t.trim().is_empty()) {
            self.keep(StashKind::Text(t));
        }
        self.after(Tick::Unhover, 1200);
    }
    pub(crate) fn park_shelf(&mut self, files: Vec<String>, text: Option<String>) {
        let (label, kind) = if !files.is_empty() {
            let lbl = if files.len() == 1 { std::path::Path::new(&files[0]).file_name().and_then(|n| n.to_str()).unwrap_or(&files[0]).to_string() } else { format!("{} items", files.len()) };
            let is_img = files.len() == 1 && sheen_core::stash::is_picture(&files[0]);
            let kind = if is_img { ShelfKind::Image(files[0].clone(), None) } else { ShelfKind::Files(files) };
            (lbl, kind)
        } else if let Some(t) = text.filter(|t| !t.trim().is_empty()) {
            let lbl: String = t.trim().chars().take(48).collect();
            (lbl, ShelfKind::Text(t))
        } else {
            return;
        };
        let id = self.st.next_shelf_id;
        self.st.next_shelf_id += 1;
        self.st.shelf.insert(0, ShelfItem { id, label, kind, added: util::now() });
        while self.st.shelf.len() > 12 {
            self.st.shelf.pop();
        }
        self.dirty |= topic::SHELF | topic::PILL;
    }
    /// Asked for by a screen reader.
    pub fn asked(&mut self, h: isize, id: usize, what: Ask) {
        let Some((slot, place)) = crate::uia::decode(id) else { return };
        let Some(n) = self.index(h) else { return };
        let Some((s, r)) = self.screens[n].spot(slot, place).map(|(s, r)| (s.clone(), r)) else { return };
        match (what, &s.act) {
            (Ask::Focus, _) => self.focus_on(n, slot, place),
            (Ask::Value(v), Act::Slide(x)) => {
                self.slide_to(x, v);
                self.slide_end(x);
            }
            (Ask::Text(t), Act::Field(f)) => {
                self.set_field(Some(*f));
                self.st.drafts.insert(*f, TextBox::new(&t));
                self.dirty |= topic::EDIT;
                self.edited(*f);
            }
            _ if self.is_motion_slow_act(&s.act) => self.toggle_slow_mo(),
            _ => self.act(s.act, At { monitor: self.screens[n].m.id, slot, from: r, x: r.x, y: r.bottom() }),
        }
    }

    /// Beside the pointer, far enough for its shadow not to change the colour being picked.
    pub fn cursor_tip(&mut self, text: String, x: i32, y: i32) {
        let id = util::monitor_at(x, y);
        let Some(s) = self.screens.iter().find(|s| s.m.id == id) else { return };
        let (ux, uy) = s.point(x - s.m.x, y - s.m.y);
        let side = if ux + 180.0 > s.ctx.w { -90.0 } else { 90.0 };
        self.shown.picker = Some(Panel { what: What::Tip(text), monitor: id, from: rect(ux + side - 20.0, uy + 10.0, 40.0, 20.0) });
        self.dirty |= topic::VIEW;
    }
}

fn format_hotkey(k: VIRTUAL_KEY, ctrl: bool, shift: bool, alt: bool, win: bool) -> Option<String> {
    let key_name = match k {
        VK_LEFT => "Left".into(),
        VK_RIGHT => "Right".into(),
        VK_UP => "Up".into(),
        VK_DOWN => "Down".into(),
        VK_RETURN => "Enter".into(),
        VK_TAB => "Tab".into(),
        VK_SPACE => "Space".into(),
        VK_OEM_2 => "/".into(),
        VIRTUAL_KEY(v) if (0x30..=0x39).contains(&v) => ((v as u8) as char).to_string(),
        VIRTUAL_KEY(v) if (0x41..=0x5A).contains(&v) => ((v as u8) as char).to_string(),
        VIRTUAL_KEY(v) if (VK_F1.0..=VK_F12.0).contains(&v) => format!("F{}", v - VK_F1.0 + 1),
        _ => return None,
    };
    let mut parts = Vec::new();
    if win {
        parts.push("Win");
    }
    if ctrl {
        parts.push("Ctrl");
    }
    if alt {
        parts.push("Alt");
    }
    if shift {
        parts.push("Shift");
    }
    parts.push(&key_name);
    Some(parts.join("+"))
}

/// Promote an app dragged from the extended "More apps" overflow list or Start menu into
/// `order` at the visible taskbar slot nearest `x`. When the taskbar already overflows, clamps
/// the insertion inside the visible slots so the app lands directly on the bar instead of
/// falling back into overflow.
pub(crate) fn promote_app_into_order(order: &mut Vec<String>, visible: &[(String, f32)], id: &str, x: f32, has_overflow: bool) -> bool {
    if visible.iter().any(|(k, _)| k == id) {
        return false;
    }
    let mut vis_idx = visible.iter().position(|(_, cx)| x < *cx).unwrap_or(visible.len());
    if has_overflow && !visible.is_empty() && vis_idx >= visible.len() {
        vis_idx = visible.len() - 1;
    }
    order.retain(|o| o != id);
    let ins = if visible.is_empty() {
        0
    } else if vis_idx < visible.len() {
        order.iter().position(|o| o == &visible[vis_idx].0).unwrap_or(0)
    } else {
        order.iter().position(|o| o == &visible[visible.len() - 1].0).map_or(order.len(), |i| i + 1)
    };
    order.insert(ins, id.to_string());
    true
}

fn first_tray<'a>(mut spots: impl Iterator<Item = (Place, &'a Act)>) -> Option<Place> {
    spots.find_map(|(p, a)| matches!(a, Act::Tray(_)).then_some(p))
}

fn pointer_moved(origin: &mut Option<(i32, i32)>, at: (i32, i32)) -> bool {
    match *origin {
        Some(start) if (at.0 - start.0).abs().max((at.1 - start.1).abs()) <= 4 => false,
        Some(_) => {
            *origin = None;
            true
        }
        None => true,
    }
}

fn should_ignore_typed(c: char, ctrl: bool, alt: bool, has_menu: bool, has_focus: bool) -> bool {
    c.is_control() || (ctrl && !alt) || has_menu || has_focus
}

pub(crate) fn clear_switcher_state(timers: &mut Vec<(Tick, Instant)>, st: &mut State, switch_all: &mut Vec<isize>) {
    timers.retain(|x| x.0 != Tick::Switcher);
    keys::SWITCHING.store(false, Relaxed);
    st.switch.clear();
    switch_all.clear();
}

fn prepare_switch(timers: &mut Vec<(Tick, Instant)>, st: &mut State, switch_all: &mut Vec<isize>, wins: Vec<isize>) -> bool {
    if st.switch.is_empty() {
        *switch_all = wins;
        st.switch = switch_all.clone();
        st.selected = 0;
        st.drafts.remove(&Field::Filter);
        if switch_all.is_empty() {
            clear_switcher_state(timers, st, switch_all);
            return false;
        }
        return true;
    }
    false
}

#[cfg(test)]
pub(crate) static SWITCH_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_suppressed_when_focus_is_some() {
        assert!(should_ignore_typed(' ', false, false, false, true));
        assert!(should_ignore_typed('a', false, false, false, true));
        assert!(should_ignore_typed(' ', false, false, true, false));
        assert!(should_ignore_typed('a', true, false, false, false));
        assert!(!should_ignore_typed(' ', false, false, false, false));
        // AltGr (ctrl + alt) stays allowed when neither menu nor button focus is active.
        assert!(!should_ignore_typed('ż', true, true, false, false));
    }

    #[test]
    fn empty_switch_all_clears_switching() {
        let _guard = SWITCH_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let look = util::SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false, accent: None, text: 1.0, contrast: None };
        let mut st = State::new(sheen_core::config::Config::default(), look);
        let mut switch_all = vec![];
        let mut timers = vec![(Tick::Switcher, Instant::now())];
        keys::SWITCHING.store(true, Relaxed);

        assert!(!prepare_switch(&mut timers, &mut st, &mut switch_all, vec![]));
        assert!(!keys::SWITCHING.load(Relaxed));
        assert!(st.switch.is_empty());
        assert!(switch_all.is_empty());
        assert!(timers.is_empty());
    }

    #[test]
    fn win_b_skips_controls_and_hidden_icons() {
        let controls = [(Place::Chrome(0), &Act::Wifi(true))];
        assert_eq!(first_tray(controls.into_iter()), None);
        let icons = [(Place::Chrome(1), &Act::Tray(3)), (Place::Chrome(2), &Act::Tray(6))];
        assert_eq!(first_tray(controls.into_iter().chain(icons)), Some(Place::Chrome(1)));
    }

    #[test]
    fn a_preview_is_shown_in_full_after_a_rest_and_the_next_one_at_once() {
        assert_eq!(peek_wait(None, Some(1)), Some(400));
        assert_eq!(peek_wait(Some(1), Some(2)), Some(0));
        assert_eq!(peek_wait(Some(1), None), Some(150), "a gap between two previews");
        assert_eq!(peek_wait(Some(1), Some(1)), None, "back before anyone noticed");
        assert_eq!(peek_wait(None, None), None);

        let app = What::Windows("Notes".into());
        assert_eq!(preview_of(Some(&app), Slot::Pop, &Act::Window(7)), Some(7));
        assert_eq!(preview_of(Some(&app), Slot::Pop, &Act::CloseWindow(7)), Some(7), "its button is part of it");
        assert_eq!(preview_of(Some(&What::Switcher), Slot::Sheet, &Act::PipToggle(7)), Some(7));
        assert_eq!(preview_of(Some(&app), Slot::Bar(Island::Apps), &Act::Window(7)), None, "not from the bar itself");
        assert_eq!(preview_of(Some(&What::Start), Slot::Pop, &Act::Window(7)), None);
        assert_eq!(preview_of(Some(&app), Slot::Pop, &Act::NewDesktop), None);
    }
    #[test]
    fn switcher_ignores_still_cursor_until_it_moves() {
        let mut origin = Some((500, 300));
        assert!(!pointer_moved(&mut origin, (500, 300)));
        assert!(!pointer_moved(&mut origin, (504, 297)));
        assert_eq!(origin, Some((500, 300)));
        assert!(pointer_moved(&mut origin, (505, 300)));
        assert_eq!(origin, None);
        assert!(pointer_moved(&mut origin, (500, 300)));
    }

    #[test]
    fn promote_app_moves_overflow_and_start_apps_into_visible_bar() {
        let visible = vec![("A".into(), 100.0), ("B".into(), 150.0), ("C".into(), 200.0)];

        // Overflow app "E" dragged between A and B lands before B.
        let mut order = vec!["A".into(), "B".into(), "C".into(), "D".into(), "E".into()];
        assert!(promote_app_into_order(&mut order, &visible, "E", 130.0, true));
        assert_eq!(order, vec!["A", "E", "B", "C", "D"]);

        // Overflow app "E" dragged past the right edge of a full bar clamps into the last visible slot (before C).
        let mut order = vec!["A".into(), "B".into(), "C".into(), "D".into(), "E".into()];
        assert!(promote_app_into_order(&mut order, &visible, "E", 300.0, true));
        assert_eq!(order, vec!["A", "B", "E", "C", "D"]);

        // New app "Notepad" dragged from Start past the right edge of a non-full bar appends right after C.
        let mut order = vec!["A".into(), "B".into(), "C".into()];
        assert!(promote_app_into_order(&mut order, &visible, "Notepad", 300.0, false));
        assert_eq!(order, vec!["A", "B", "C", "Notepad"]);

        // Already-visible app returns false (handled by normal live reorder).
        assert!(!promote_app_into_order(&mut order, &visible, "B", 110.0, false));
    }

    #[test]
    fn pointer_velocity_tracks_ema_and_decays_to_zero_when_idle() {
        let mut pv = PointerVelocity::default();
        let t0 = Instant::now();
        assert_eq!(pv.velocity(t0), (0.0, 0.0));

        // Constant 1000 px/s rightward, -500 px/s upward in 10 ms increments.
        for i in 0..=12 {
            let t = t0 + Duration::from_millis(i * 10);
            pv.sample((i as i32 * 10, -(i as i32 * 5)), t);
        }
        let t_end = t0 + Duration::from_millis(120);
        let (vx, vy) = pv.velocity(t_end);
        assert!((vx - 1000.0).abs() < 80.0, "expected vx ~1000 px/s, got {vx}");
        assert!((vy + 500.0).abs() < 40.0, "expected vy ~-500 px/s, got {vy}");

        // Idle past 140 ms cutoff returns exact zero so gently releasing after stopping never flings.
        assert_eq!(pv.velocity(t_end + Duration::from_millis(160)), (0.0, 0.0));
    }

    #[test]
    fn tooltip_warmup_kinetic_nav_and_boundary_click_debounces() {
        let t0 = Instant::now();
        let apps_1 = (101, Slot::Bar(Island::Apps));
        let apps_2 = (202, Slot::Bar(Island::Apps));
        let sheet_1 = (101, Slot::Sheet);

        // Tooltip warm-up window is strictly scoped to (monitor, Slot): no cross-monitor or cross-surface leak.
        assert!(!is_tip_warm(None, None, Some(apps_1), t0));
        assert!(is_tip_warm(Some(apps_1), None, Some(apps_1), t0));
        assert!(!is_tip_warm(Some(apps_1), None, Some(apps_2), t0), "open tip on mon 1 must not warm mon 2");
        assert!(!is_tip_warm(Some(apps_1), None, Some(sheet_1), t0), "open tip on bar must not warm Settings sheet");
        let warm_until = Some((101, Slot::Bar(Island::Apps), t0 + TIP_WARM));
        assert!(is_tip_warm(None, warm_until, Some(apps_1), t0 + Duration::from_millis(200)));
        assert!(!is_tip_warm(None, warm_until, Some(apps_2), t0 + Duration::from_millis(200)), "warm timer must not leak across monitors");
        assert!(!is_tip_warm(None, warm_until, Some(sheet_1), t0 + Duration::from_millis(200)), "warm timer must not leak across slots");
        assert!(!is_tip_warm(None, warm_until, Some(apps_1), t0 + Duration::from_millis(400)));

        // Safe-corridor & soft-preview protection: never allow 0 ms instant tips while `soft` or `gliding`.
        assert!(allow_instant_tip(true, false, false, false));
        assert!(!allow_instant_tip(false, false, false, false));
        assert!(!allow_instant_tip(true, true, false, false));
        assert!(!allow_instant_tip(true, false, true, false), "must suppress 0 ms warm tip while soft preview is open");
        assert!(!allow_instant_tip(true, false, false, true), "must suppress 0 ms warm tip while gliding through safe corridor");
        assert!(!allow_instant_tip(true, false, true, true));

        // Inter-icon gap grace deferral: keeps tip alive in same-monitor/same-slot gaps, dismisses immediately on leave/monitor/slot/menu/windows.
        assert!(should_defer_tip_dismiss(Some(101), Some(apps_1), Some(101), Some(apps_1), false, false, false));
        assert!(should_defer_tip_dismiss(Some(101), Some(apps_1), Some(101), None, false, false, false));
        assert!(!should_defer_tip_dismiss(Some(101), Some(apps_1), None, None, false, false, false), "Ev::Leave must dismiss immediately");
        assert!(!should_defer_tip_dismiss(Some(101), Some(apps_1), Some(202), Some(apps_2), false, false, false), "monitor switch must dismiss immediately");
        assert!(!should_defer_tip_dismiss(Some(101), Some(apps_1), Some(101), Some(sheet_1), false, false, false), "slot switch must dismiss immediately");
        assert!(!should_defer_tip_dismiss(Some(101), Some(apps_1), Some(101), Some(apps_1), true, false, false), "soft preview must dismiss immediately");
        assert!(!should_defer_tip_dismiss(Some(101), Some(apps_1), Some(101), Some(apps_1), false, true, false), "open menu must dismiss immediately");
        assert!(!should_defer_tip_dismiss(Some(101), Some(apps_1), Some(101), Some(apps_1), false, false, true), "running app preview target must dismiss immediately");

        // Settings nav_scroll wheel handler must ONLY match Slot::Sheet with What::Settings inside NAV column.
        let settings_r = rect(200.0, 100.0, 880.0, 620.0);
        let bar_r = rect(100.0, 1030.0, 160.0, 40.0);
        assert!(is_settings_nav_wheel(Slot::Sheet, &What::Settings(Page::Look), 250.0, settings_r));
        assert!(!is_settings_nav_wheel(Slot::Sheet, &What::Settings(Page::Look), 500.0, settings_r), "body column must scroll body, not nav");
        assert!(!is_settings_nav_wheel(Slot::Bar(Island::Apps), &What::Island(Island::Apps), 120.0, bar_r), "bar island must never mutate Settings nav_scroll");
        assert!(!is_settings_nav_wheel(Slot::Menu, &What::Menu(Menu::Bar), 120.0, bar_r), "menu must never mutate Settings nav_scroll");
        assert!(!is_settings_nav_wheel(Slot::Sheet, &What::Switcher, 250.0, settings_r));

        // Slide::SoundVolume 0->1 while sound_fx transitions false->true suppresses duplicate boundary Click.
        assert!(suppress_slider_bound_click(&Slide::SoundVolume, false, true));
        assert!(!suppress_slider_bound_click(&Slide::SoundVolume, true, true));
        assert!(!suppress_slider_bound_click(&Slide::SoundVolume, false, false));
        assert!(!suppress_slider_bound_click(&Slide::Volume, false, true));

        // Kinetic nav scroll accumulation: builds smoothly in same direction, resets on direction flip or gap.
        let mut burst = None;
        let s1 = nav_scroll_step(&mut burst, -120, t0);
        let s2 = nav_scroll_step(&mut burst, -120, t0 + Duration::from_millis(40));
        let s3 = nav_scroll_step(&mut burst, -120, t0 + Duration::from_millis(80));
        assert!((s1 - NOTCH).abs() < 1e-3);
        assert!(s2 > s1 && s3 > s2, "consecutive notches should accelerate: {s1}, {s2}, {s3}");
        let rev = nav_scroll_step(&mut burst, 120, t0 + Duration::from_millis(110));
        assert!((rev + NOTCH).abs() < 1e-3, "direction flip must reset momentum: {rev}");
        let stale = nav_scroll_step(&mut burst, -120, t0 + Duration::from_millis(400));
        assert!((stale - NOTCH).abs() < 1e-3, "gap > 180 ms must reset momentum: {stale}");
        // A touchpad moves the list exactly as far as the fingers go.
        let pad: f32 = (0..12).map(|i| nav_scroll_step(&mut burst, -10, t0 + Duration::from_millis(500 + i * 8))).sum();
        assert!((pad - NOTCH).abs() < 1e-2, "twelve twelfths of a notch are one notch: {pad}");

        // Slider boundary hit: debounced per edge entry while dragging.
        let mut b = None;
        assert!(!slider_boundary_hit(&mut b, 0.5, true));
        assert!(slider_boundary_hit(&mut b, 0.0, true));
        assert!(!slider_boundary_hit(&mut b, 0.0, true), "holding at 0.0 must not spam");
        assert!(!slider_boundary_hit(&mut b, 0.3, true));
        assert!(slider_boundary_hit(&mut b, 1.0, true));
        assert!(!slider_boundary_hit(&mut b, 1.0, true), "holding at 1.0 must not spam");
        assert!(!slider_boundary_hit(&mut b, 0.0, false), "non-drag must not fire drag boundary click");

        // Scroll boundary click debounce: allows once, suppresses inside 220 ms, allows after.
        let mut last = None;
        assert!(should_fire_bound_click(&mut last, t0));
        assert!(!should_fire_bound_click(&mut last, t0 + Duration::from_millis(50)));
        assert!(!should_fire_bound_click(&mut last, t0 + Duration::from_millis(200)));
        assert!(should_fire_bound_click(&mut last, t0 + Duration::from_millis(250)));
    }
}
