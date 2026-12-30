//! One screen: its two windows, the islands and whatever is open above them.
use crate::clips::Flight;
use crate::layout;
use crate::state::*;
use crate::surface::{px, Cx, Place, Surface};
use crate::ui::{Ctx, Spot};
use crate::views::{self, bar};
use crate::win;
use sheen_compose::parts::{Frame, Lens};
use sheen_compose::play::{Away, Carrier, Held, Touch};
use sheen_compose::{Backdrop, Bitmap, Gfx, GlassStyle, Layer, Thumbs};
use sheen_core::color::Color;
use sheen_core::config::{Edge, Island};
use sheen_core::{rect, Rect};
use sheen_motion::Motion;
use sheen_platform::taskbar::Strip;
use sheen_platform::util::Monitor;
use sheen_platform::wins::Landing;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::*;

/// Something open on a screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub what: What,
    pub monitor: isize,
    /// What it belongs to: an island, a button, the point of a click.
    pub from: Rect,
}

/// A window taken from the bar by its picture, on its way to another place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cargo {
    pub win: isize,
    /// The pointer, on the desktop, and where on the picture it holds it, in units of the interface.
    pub at: (i32, i32),
    pub grip: (f32, f32),
    /// The part of the desktop where letting go puts it back.
    pub home: Rect,
    /// Where it goes when it is let go now, if anywhere.
    pub to: Option<Landing>,
}

/// Which island a panel grows out of, if it does.
pub fn grows_from(st: &State, w: &What) -> Option<Island> {
    if st.cfg.bar.floating_panels {
        None
    } else {
        panel_owner(w)
    }
}

/// The island that normally expands, even when the panel is set to float.
pub fn panel_owner(w: &What) -> Option<Island> {
    match w {
        What::Home | What::Start | What::Code | What::Clips | What::Shot | What::Update | What::Shelf => Some(Island::Pill),
        What::Quick(_) => Some(Island::Status),
        _ => None,
    }
}
pub fn in_the_middle(w: &What) -> bool {
    matches!(w, What::Settings(_) | What::Welcome(_) | What::Switcher | What::Shortcuts)
}

/// High-frequency 100x/day floating overlays that use the reflex spring/duration tier for crisp responsiveness.
/// Docked panels like `Start` morph out of the pill on `motion.panel()` so glass expansion stays fluid.
pub(crate) fn is_reflex(w: &What) -> bool {
    matches!(w, What::Switcher | What::Menu(_))
}

/// Normalized horizontal gleam origin in `0.0..=1.0` computed from a panel's trigger rect `from`
/// relative to its destination rect `r`.
pub(crate) fn gleam_origin_frac(from: Rect, r: Rect) -> f32 {
    if r.w.is_finite() && r.w > 1.0 && from.x.is_finite() && from.w.is_finite() {
        ((from.cx() - r.x) / r.w).clamp(0.0, 1.0)
    } else {
        0.5
    }
}

/// How much of the bar a screen shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Here,
    /// Only the pill, because it has something to say.
    Pill,
    /// Nothing of it, but there is a panel in the middle of the screen.
    Panel,
    /// Nothing at all, and the window is gone too.
    Gone,
}

/// What decides about that.
#[derive(Clone, Copy, Debug, Default)]
pub struct Scene {
    /// The bar is not wanted right now.
    pub away: bool,
    /// The pointer called it back.
    pub revealed: bool,
    /// Something belonging to the bar is open.
    pub used: bool,
    pub middle: bool,
    pub news: bool,
}
impl Side {
    pub fn of(s: Scene) -> Side {
        match s {
            _ if !s.away || s.revealed || s.used => Side::Here,
            _ if s.news => Side::Pill,
            _ if s.middle => Side::Panel,
            _ => Side::Gone,
        }
    }
    pub fn shows(self, i: Island) -> bool {
        match self {
            Side::Here => true,
            Side::Pill => i == Island::Pill,
            Side::Panel | Side::Gone => false,
        }
    }
}

#[derive(Default, Clone)]
pub struct Shown {
    pub panel: Option<Panel>,
    pub menu: Option<Panel>,
    pub tip: Option<Panel>,
    /// The colour preview outlives hover and the bar itself.
    pub picker: Option<Panel>,
    /// An island under the pointer while it is being dragged, and the pointer's place.
    pub held: Option<(Island, f32)>,
    pub cargo: Option<Cargo>,
}

/// The layers of a screen, from the top.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Menu,
    Sheet,
    Pop,
    Bar(Island),
}

pub struct Overlay {
    pub m: Monitor,
    pub scale: f32,
    pub ctx: Ctx,
    pub show: isize,
    pub input: isize,
    gfx: Rc<Gfx>,
    _target: DesktopWindowTarget,
    /// The islands, and what opens above them.
    bars: ContainerVisual,
    panels: ContainerVisual,
    touch: Touch,
    style: GlassStyle,
    wall: Option<Layer>,
    /// Sampled relative luminance (`0.0..=1.0`) of the wallpaper band behind the bar.
    wall_luma: Option<f32>,
    /// Nothing but the wallpaper is behind the islands.
    calm: bool,
    /// When to see whether an island that was moving can have it too.
    calm_at: Option<Instant>,
    lens: Lens,
    thumbs: Thumbs,
    thumbs_at: Option<Instant>,
    strip: Option<Strip>,
    pub bar: Vec<(Island, Surface)>,
    /// What takes each of them over the edge and back.
    carriers: Vec<(Island, Carrier)>,
    pop: Option<Surface>,
    sheet: Option<Surface>,
    menu: Option<Surface>,
    tip: Option<Surface>,
    /// The picture under the pointer, and the outline and the shade of the place the window goes to.
    cargo: Option<Surface>,
    target: Option<[Frame; 2]>,
    leaving: Vec<(Surface, Option<Carrier>)>,
    /// Drag previews fading out after a drop, and when to remove them.
    fading_drags: Vec<(ContainerVisual, Instant)>,
    /// Only one screenshot can own the pill. Fading clipboard drags are independent.
    shot_flight: Option<ContainerVisual>,
    /// What is being dragged out of the stash.
    held: Option<Held>,
    /// Pointer release velocity `(vx, vy)` in physical px/sec for the next `let_go`.
    release_vel: (f32, f32),
    /// Opt-in GPU optical effects controlled by Settings and the Adaptive Motion Governor.
    refraction: bool,
    blur_bridge: bool,
    region: Vec<(i32, i32, i32, i32, i32)>,
    pub side: Side,
    /// The pill is out without the others, so it takes the middle of the screen.
    alone: bool,
    /// What was out of sight goes to its new place unseen.
    unseen: bool,
    /// Something is full screen here, and the edge belongs to it.
    kept_off: bool,
    hide_at: Option<Instant>,
}

/// Everything grows with the text, so that nothing is cut off, but only as far as the largest panel still fits.
fn scale_for(screen: (f32, f32), dpi: f32, size: f32) -> f32 {
    const ROOM: (f32, f32) = (1180.0, 690.0);
    let most = (screen.0 / ROOM.0).min(screen.1 / ROOM.1);
    (dpi * size).min(most.max(dpi))
}
impl Overlay {
    pub fn new(gfx: &Rc<Gfx>, st: &State, m: &Monitor) -> Result<Overlay> {
        let (show, input) = win::pair(m.x, m.y, m.w, m.h)?;
        Self::inside(gfx, st, m, show, input).inspect_err(|_| {
            win::destroy(input);
            win::destroy(show);
        })
    }
    fn inside(gfx: &Rc<Gfx>, st: &State, m: &Monitor, show: isize, input: isize) -> Result<Overlay> {
        let scale = scale_for((m.w as f32, m.h as f32), m.scale, st.cfg.general.size.factor() * st.look.text);
        let c = &gfx.compositor;
        // Not the topmost layer: live pictures of windows go above it.
        let target = unsafe { c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(sheen_platform::util::hwnd(show), false)? };
        let root = c.CreateContainerVisual()?;
        target.SetRoot(&root)?;
        let (bars, panels) = (c.CreateContainerVisual()?, c.CreateContainerVisual()?);
        let glow = st.pal.accent;
        let touch = Touch::new(gfx, (620.0 * scale, 150.0 * scale), glow.alpha(0.55))?;
        root.Children()?.InsertAtTop(&touch.visual)?;
        root.Children()?.InsertAtTop(&bars)?;
        root.Children()?.InsertAtTop(&panels)?;
        let o = Overlay {
            ctx: Ctx { apps: 0, monitor: m.id, w: m.w as f32 / scale, h: m.h as f32 / scale },
            m: m.clone(),
            scale,
            show,
            input,
            gfx: gfx.clone(),
            _target: target,
            bars,
            panels,
            touch,
            style: GlassStyle::new_styled(gfx, Backdrop::Solid, scale, Self::shadow(st), Self::shadow_tint(st), st.cfg.bar.edge == Edge::Top)?,
            wall: None,
            wall_luma: None,
            calm: false,
            calm_at: None,
            lens: Lens::new(gfx)?,
            thumbs: Thumbs::new(show),
            thumbs_at: None,
            strip: None,
            bar: vec![],
            carriers: vec![],
            pop: None,
            sheet: None,
            menu: None,
            tip: None,
            cargo: None,
            target: None,
            leaving: vec![],
            fading_drags: vec![],
            shot_flight: None,
            held: None,
            release_vel: (0.0, 0.0),
            refraction: false,
            blur_bridge: false,
            region: vec![],
            side: Side::Here,
            alone: false,
            unseen: false,
            kept_off: false,
            hide_at: None,
        };
        win::visible(show, true);
        win::visible(input, true);
        Ok(o)
    }
    fn shadow(st: &State) -> f32 {
        if st.pal.dark {
            1.0
        } else {
            0.55
        }
    }
    fn shadow_tint(st: &State) -> Color {
        if st.pal.dark {
            // Pure black shadow on dark glass never brightens dark wallpapers into a hazy box.
            Color::BLACK
        } else {
            Color { r: 0.03, g: 0.04, b: 0.07, a: 1.0 }.mix(st.pal.accent, 0.08)
        }
    }
    /// The resting app icon, in physical desktop coordinates.
    pub fn minimize_rect(&self, id: &str) -> Option<[i16; 4]> {
        if !self.side.shows(Island::Apps) {
            return None;
        }
        let bar = self.surface(Slot::Bar(Island::Apps))?;
        let icon = bar.page.out.sprites.iter().find(|s| s.key == id)?;
        icon_rect(icon.r.offset(bar.rect.x, bar.rect.y), self.scale, self.m.x, self.m.y)
    }
    /// Pixels of the window as units of the interface.
    pub fn point(&self, x: i32, y: i32) -> (f32, f32) {
        (x as f32 / self.scale, y as f32 / self.scale)
    }

    /// Glass made of a blurred picture of the wallpaper; `None` for live blur or a plain colour. `mixed`: of the picture
    /// only while nothing else is behind the islands. `clear`: Windows does not blur, so see through it.
    pub fn restyle(&mut self, st: &State, motion: Motion, solid: bool, wall: Option<&Rc<Bitmap>>, mixed: bool, clear: bool) -> Result<()> {
        if self.gfx.needs_recover() {
            let _ = self.gfx.recover();
        }
        self.wall_luma = wall.and_then(|b| sample_bitmap_luma(b, st.cfg.bar.edge == Edge::Top));
        let backdrop = match wall {
            _ if solid => Backdrop::Solid,
            Some(b) => {
                let l = self.gfx.layer()?;
                l.paint(b.w as f32, b.h as f32, 1.0, |p| p.image(b, p.area(), 0.0, 1.0))?;
                l.stretch()?;
                let brush = l.brush().cast()?;
                self.wall = Some(l);
                if clear {
                    Backdrop::Clear(Some(brush))
                } else if mixed {
                    Backdrop::Mixed(brush)
                } else {
                    Backdrop::Wallpaper(brush)
                }
            }
            None if clear => Backdrop::Clear(None),
            None => Backdrop::Live,
        };
        self.style = GlassStyle::new_styled(&self.gfx, backdrop, self.scale, Self::shadow(st), Self::shadow_tint(st), st.cfg.bar.edge == Edge::Top)?;
        self.style.set_refraction(self.refraction);
        self.style.recover()?;
        for (s, c) in self.leaving.drain(..) {
            let _ = match c {
                Some(c) => self.bars.Children().and_then(|k| k.Remove(&c.visual)),
                None => self.panels.Children().and_then(|k| k.Remove(&s.glass.root)),
            };
        }
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        for s in self.bar.iter_mut().map(|b| &mut b.1).chain([&mut self.pop, &mut self.sheet, &mut self.menu, &mut self.tip, &mut self.cargo].into_iter().flatten()) {
            s.glass.set_blur_bridge(self.blur_bridge);
            s.redo(&cx, &self.style)?;
        }
        self.sync_scrim_boost(st);
        if let Some(t) = self.target.take() {
            let kids = self.panels.Children()?;
            for f in t {
                let _ = kids.Remove(&f.visual);
            }
        }
        self.settle(Duration::ZERO)
    }

    /// Recover glass/shadow surfaces after a graphics device reset without replacing the whole overlay.
    pub fn recover(&mut self, st: &State, motion: Motion) -> Result<()> {
        self.style.recover()?;
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        for s in self.bar.iter_mut().map(|b| &mut b.1).chain([&mut self.pop, &mut self.sheet, &mut self.menu, &mut self.tip, &mut self.cargo].into_iter().flatten()) {
            s.glass.recover(&self.style, &st.pal)?;
            s.redo(&cx, &self.style)?;
        }
        self.sync_scrim_boost(st);
        self.sync_thumbs();
        Ok(())
    }

    /// Resolves the active backdrop luminance (`0.0..=1.0`) for this monitor from live samples
    /// (`st.backdrop_luma`) or the wallpaper band behind the bar.
    pub fn backdrop_luma(&self, st: &State) -> Option<f32> {
        st.backdrop_luma.get(&self.m.id).copied().filter(|v| v.is_finite()).or(self.wall_luma)
    }

    /// Applies adaptive APCA scrim contrast protection across every live glass surface on this screen.
    pub fn sync_scrim_boost(&self, st: &State) {
        let boost = if matches!(self.style.backdrop, Backdrop::Solid) { 0.0 } else { compute_scrim_boost(st, self.backdrop_luma(st)) };
        for s in self.bar.iter().map(|b| &b.1).chain([&self.pop, &self.sheet, &self.menu, &self.tip, &self.cargo].into_iter().flatten()) {
            let _ = s.glass.set_scrim_boost(boost);
        }
    }

    /// Enable or disable opt-in GPU optical effects (`liquid_refraction` and `blur_bridge`)
    /// across this overlay's shared `GlassStyle` and every active or leaving surface.
    pub fn set_optical_effects(&mut self, refraction: bool, blur_bridge: bool) {
        self.refraction = refraction;
        self.blur_bridge = blur_bridge;
        self.style.set_refraction(refraction);
        for s in self.bar.iter().map(|b| &b.1).chain([&self.pop, &self.sheet, &self.menu, &self.tip, &self.cargo].into_iter().flatten()).chain(self.leaving.iter().map(|(s, _)| s)) {
            s.glass.set_blur_bridge(blur_bridge);
        }
    }

    pub fn refraction_enabled(&self) -> bool {
        self.refraction
    }

    #[allow(dead_code)]
    pub fn blur_bridge_enabled(&self) -> bool {
        self.blur_bridge
    }

    /// Re-apply the shared `GlassStyle` (e.g. after toggling edge refraction via the governor)
    /// without tearing down layers or wallpaper brushes.
    pub fn sync_glass_style(&mut self, st: &State) {
        for s in self.bar.iter().map(|b| &b.1).chain([&self.pop, &self.sheet, &self.menu, &self.tip, &self.cargo].into_iter().flatten()) {
            let _ = s.glass.style(&self.style, &st.pal);
        }
        self.sync_scrim_boost(st);
    }

    /// Returns `true` when `pt` lies inside the diagonal safe-hover corridor from `anchor` to the
    /// open menu or popover on this monitor (all in overlay DIP coordinates).
    #[allow(dead_code)]
    pub fn pointer_gliding_to_panel(&self, pt: (f32, f32), anchor: (f32, f32)) -> bool {
        let target = self.menu.as_ref().or(self.pop.as_ref()).map(|s| s.rect);
        target.is_some_and(|r| pointer_in_safe_corridor(pt, anchor, r))
    }
    /// Whether anything but the wallpaper is behind the islands.
    pub fn calm(&mut self, on: bool, motion: Motion) {
        if std::mem::replace(&mut self.calm, on) != on {
            let _ = self.settle(motion.popover());
        }
    }
    /// The picture of the wallpaper for islands with nothing behind them. What opens reaches further than anyone
    /// looked for windows, and so does a pill with a message, so they stay live. An island that was a panel gets its
    /// picture once it is small again.
    fn settle(&mut self, time: Duration) -> Result<()> {
        let now = Instant::now();
        self.calm_at = None;
        for (_, s) in &self.bar {
            let on = self.calm && matches!(s.what, What::Island(_)) && s.rect.h <= bar::PILL_H;
            if on && !s.glass.settled(now) {
                self.calm_at = Some(now + Duration::from_millis(200));
            } else {
                s.glass.calm(on, time)?;
            }
        }
        Ok(())
    }

    /// Keep maximised windows off the bar.
    pub fn reserve(&mut self, st: &State, on: bool) {
        if !on {
            self.strip = None;
            return;
        }
        let (top, height) = self.strip_of(st);
        self.strip.get_or_insert_with(|| Strip::new(self.show, win::STRIP)).set(&self.m, top, height);
    }
    /// The strip the bar keeps free where it keeps one: along the top?, and how high.
    fn strip_of(&self, st: &State) -> (bool, i32) {
        (st.cfg.bar.edge == Edge::Top, (layout::STRIP * self.scale).round() as i32)
    }
    pub fn reserves(&self, st: &State) -> Option<(bool, i32)> {
        self.strip.as_ref().map(|_| self.strip_of(st))
    }
    /// The part of the monitor the bar needs, down to the edge: `left, top, right, bottom`.
    pub fn area(&self, st: &State) -> (i32, i32, i32, i32) {
        let (m, h) = (&self.m, ((layout::STRIP + 4.0 - layout::MARGIN) * self.scale).round() as i32);
        match st.cfg.bar.edge {
            Edge::Bottom => (m.x, m.y + m.h - h, m.x + m.w, m.y + m.h),
            Edge::Top => (m.x, m.y, m.x + m.w, m.y + h),
        }
    }
    pub fn forget_strip(&mut self) {
        self.strip = None;
    }

    /// Bring everything on this screen in line with the state.
    pub fn refresh(&mut self, st: &State, motion: Motion, shown: &Shown, dirty: u64) -> Result<()> {
        let sh = self.gfx.shared.clone();
        let mine = |p: &Option<Panel>| p.clone().filter(|p| p.monitor == self.m.id);
        let (panel, menu, tip) = (mine(&shown.panel), mine(&shown.menu), mine(&shown.picker).or_else(|| mine(&shown.tip)));
        let grown = panel.as_ref().and_then(|p| Some((grows_from(st, &p.what)?, views::size(st, &sh, self.ctx, &p.what))));
        let mut places = layout::islands(st, &sh, &mut self.ctx, grown);
        // Adding a pin changes the width of the whole bar. Keep the switches under the pointer.
        if matches!(panel.as_ref().map(|p| &p.what), Some(What::Quick(Quick::Tray))) {
            let old = self.surface(Slot::Bar(Island::Status)).filter(|s| s.what == What::Quick(Quick::Tray));
            if let (Some(old), Some((_, new))) = (old, places.iter().find(|p| p.0 == Island::Status)) {
                let dx = old.rect.x - new.x;
                places.retain_mut(|(i, r)| {
                    r.x += dx;
                    *i == Island::Status || (r.x >= layout::MARGIN && r.right() <= self.ctx.w - layout::MARGIN)
                });
            }
        }
        if self.alone {
            if let Some(p) = places.iter_mut().find(|p| p.0 == Island::Pill) {
                p.1.x = ((self.ctx.w - p.1.w) / 2.0).round();
            }
        }
        if let Some((i, x)) = shown.held {
            if let Some(p) = places.iter_mut().find(|p| p.0 == i) {
                p.1.x = x - p.1.w / 2.0;
            }
        }
        let bottom = st.cfg.bar.edge == Edge::Bottom;
        let edge = if bottom { (0.5, 1.0) } else { (0.5, 0.0) };
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        let size = (self.m.w as f32, self.m.h as f32);
        let first = self.bar.is_empty();
        let unseen = std::mem::take(&mut self.unseen);

        let mut old = std::mem::take(&mut self.bar);
        for (i, r) in &places {
            let what = panel.as_ref().map(|p| &p.what).filter(|_| grown.is_some_and(|(owner, _)| owner == *i)).cloned().unwrap_or(What::Island(*i));
            match old.iter().position(|b| b.0 == *i) {
                Some(k) => {
                    let (_, mut s) = old.remove(k);
                    let held = shown.held.is_some_and(|h| h.0 == *i);
                    let opens = matches!(s.what, What::Island(_)) && !matches!(what, What::Island(_));
                    // Growing swings a little, going back does not; high-frequency surfaces use the reflex tier.
                    let spring = match panel {
                        _ if held || unseen => None,
                        None if r.w <= s.rect.w && r.h <= s.rect.h => motion.retreat(),
                        _ if is_reflex(&what) => motion.reflex(),
                        _ => motion.panel(),
                    };
                    s.update(&cx, &what, *r, dirty, spring)?;
                    if opens || held {
                        s.glass.lift(0.0, motion.feedback())?;
                        // Panels lie above the other islands.
                        if let Some((_, c)) = self.carriers.iter().find(|c| c.0 == *i) {
                            self.bars.Children()?.Remove(&c.visual)?;
                            self.bars.Children()?.InsertAtTop(&c.visual)?;
                        }
                    }
                    if *i == Island::Apps {
                        s.page.turn(&cx, panel.as_ref().is_some_and(|p| p.what == What::Start))?;
                    }
                    self.bar.push((*i, s));
                }
                None => {
                    let s = Surface::new(&cx, &self.style, size, &what, *r, edge)?;
                    s.glass.set_blur_bridge(self.blur_bridge);
                    let c = Carrier::new(&self.gfx, &s.glass)?;
                    self.bars.Children()?.InsertAtTop(&c.visual)?;
                    if first || !self.side.shows(*i) {
                        c.stow()?;
                        s.glass.show()?;
                    } else {
                        s.glass.pop_in_opts(px(*r, self.scale).center_point(), motion.popover(), s.glass.blur_bridge())?;
                    }
                    self.carriers.push((*i, c));
                    self.bar.push((*i, s));
                }
            }
        }
        for (i, s) in old {
            s.glass.pop_out_opts(motion.popover(), s.glass.blur_bridge())?;
            let c = self.carriers.iter().position(|c| c.0 == i).map(|k| self.carriers.remove(k).1);
            self.leaving.push((s, c));
        }

        if first {
            self.carry(st, motion, None, |i| self.side.shows(i).then_some(true));
        }
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };

        // What floats: at most one popover, one sheet, one menu, one tooltip.
        let floating = |p: &Option<Panel>, sheet: bool| p.clone().filter(|p| grown.is_none() && in_the_middle(&p.what) == sheet);
        let apps = places.iter().find(|i| i.0 == Island::Apps && st.cfg.bar.magnify).map(|i| i.1);
        let rect_of = |p: &Panel| {
            let s = views::size(st, &sh, cx.ctx, &p.what);
            match &p.what {
                w if in_the_middle(w) => layout::middle(cx.ctx, s),
                What::Menu(_) => layout::at(st, cx.ctx, p.from.x, p.from.y, s),
                // Magnified apps reach above the bar.
                What::Tip(_) => layout::above(st, cx.ctx, p.from, s, if apps.is_some_and(|a| a.contains(p.from.cx(), p.from.cy())) { 19.0 } else { 9.0 }),
                w if st.cfg.bar.floating_panels && panel_owner(w).is_some() => layout::popover(st, cx.ctx, p.from, s),
                _ => layout::above(st, cx.ctx, p.from, s, 10.0),
            }
        };
        let slots = [(&mut self.pop, floating(&panel, false), edge), (&mut self.sheet, floating(&panel, true), (0.5, 0.5)), (&mut self.menu, menu, (0.0, 0.0)), (&mut self.tip, tip, edge)];
        for (slot, want, anchor) in slots {
            match (slot.as_mut(), want) {
                (Some(s), Some(p)) => {
                    let r = rect_of(&p);
                    let jump = matches!(p.what, What::Menu(_)) && s.what != p.what;
                    // From one app preview or warm tooltip to the next, glide smoothly along the ribbon.
                    let quick = s.what == p.what || matches!((&s.what, &p.what), (What::Windows(_), What::Windows(_)) | (What::Tip(_), What::Tip(_)));
                    let spring = if jump {
                        None
                    } else if is_reflex(&p.what) {
                        motion.reflex()
                    } else if quick {
                        motion.follow()
                    } else {
                        motion.panel()
                    };
                    s.update(&cx, &p.what, r, dirty, spring)?;
                }
                (None, Some(p)) => {
                    let r = rect_of(&p);
                    let s = Surface::new(&cx, &self.style, size, &p.what, r, anchor)?;
                    s.glass.set_blur_bridge(self.blur_bridge);
                    self.panels.Children()?.InsertAtTop(&s.glass.root)?;
                    let at = match &p.what {
                        What::Menu(_) => (p.from.x, p.from.y),
                        _ if anchor == (0.5, 0.5) => (r.cx(), r.cy()),
                        _ => (p.from.cx(), if bottom { r.bottom() } else { r.y }),
                    };
                    let time = if is_reflex(&p.what) { motion.reflex_time() } else { motion.popover() };
                    s.glass.pop_in_opts((at.0 * self.scale, at.1 * self.scale), time, s.glass.blur_bridge())?;
                    if !matches!(p.what, What::Menu(_) | What::Tip(_) | What::Switcher) {
                        let origin_x_frac = gleam_origin_frac(p.from, r);
                        s.glass.gleam_from(self.scale, origin_x_frac, motion.gleam(), time / 2)?;
                    }
                    *slot = Some(s);
                }
                (Some(_), None) => {
                    let s = slot.take().unwrap();
                    let time = if is_reflex(&s.what) { motion.reflex_time() } else { motion.popover().mul_f32(0.8) };
                    s.glass.pop_out_opts(time, s.glass.blur_bridge())?;
                    self.leaving.push((s, None));
                }
                (None, None) => {}
            }
        }
        let res = (|| -> Result<()> {
            self.settle(motion.popover())?;
            self.sync_scrim_boost(st);
            self.haul(st, motion, shown.cargo.as_ref(), dirty)?;
            if self.cargo.is_none() {
                self.pictures(motion);
            }
            Ok(())
        })();
        // Always update the click-capture window region even if a DComp call returned an error,
        // so a closed panel/switcher can never leave an invisible topmost region blocking mouse clicks.
        self.mask(st);
        res
    }

    /// Synchronously drop any open center sheet (such as the Alt+Tab Switcher) from hit-testing
    /// and shrink the input window's `SetWindowRgn` immediately before activating another window.
    pub fn clear_sheet_mask(&mut self, st: &State, motion: Motion) {
        if let Some(s) = self.sheet.take() {
            let time = if is_reflex(&s.what) { motion.reflex_time() } else { motion.popover().mul_f32(0.8) };
            let _ = s.glass.pop_out_opts(time, s.glass.blur_bridge());
            self.leaving.push((s, None));
            self.thumbs.clear();
            self.thumbs_at = None;
            self.mask(st);
        }
    }

    /// The picture of a carried window, if any of it is on this screen.
    fn card(&self, c: &Cargo) -> Option<Rect> {
        let (x, y) = self.point(c.at.0 - self.m.x, c.at.1 - self.m.y);
        let (w, h) = views::widgets::PREVIEW;
        let r = rect(x - c.grip.0, y - c.grip.1, w, h);
        (r.right() > 0.0 && r.x < self.ctx.w && r.bottom() > 0.0 && r.y < self.ctx.h).then_some(r)
    }
    pub fn concerns(&self, c: &Cargo) -> bool {
        c.to.is_some_and(|l| l.monitor == self.m.id) || self.card(c).is_some()
    }
    /// The pointer moves with a window, or without one again. Screens next to each other each show
    /// their part of the picture.
    pub fn haul(&mut self, st: &State, motion: Motion, cargo: Option<&Cargo>, dirty: u64) -> Result<()> {
        if cargo.is_none() && self.cargo.is_none() && self.target.is_none() {
            return Ok(());
        }
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        let size = (self.m.w as f32, self.m.h as f32);
        let card = cargo.and_then(|c| Some((What::Carried(c.win), self.card(c)?)));
        match (self.cargo.as_mut(), &card) {
            (Some(s), Some((what, r))) => s.update(&cx, what, *r, dirty, None)?,
            (None, Some((what, r))) => {
                // At once: it takes the place of what the pointer was on.
                let s = Surface::new(&cx, &self.style, size, what, *r, (0.0, 0.0))?;
                s.glass.set_blur_bridge(self.blur_bridge);
                self.panels.Children()?.InsertAtTop(&s.glass.root)?;
                s.glass.show()?;
                self.cargo = Some(s);
            }
            (Some(_), None) => {
                let s = self.cargo.take().unwrap();
                s.glass.pop_out_opts(motion.popover(), s.glass.blur_bridge())?;
                self.leaving.push((s, None));
                self.thumbs.clear();
            }
            (None, None) => {}
        }
        if self.cargo.is_some() {
            self.thumbs_at = None;
            let list = self.wanted_pictures();
            self.thumbs.show(&list, 9.0 * self.scale);
        }

        let k = self.scale;
        let to = cargo.and_then(|c| c.to).filter(|l| l.monitor == self.m.id).map(|l| l.seen.offset(-self.m.x as f32, -self.m.y as f32).inset(3.0 * k, 3.0 * k));
        match (to, &self.target) {
            (Some(to), t) => {
                if t.is_none() {
                    let accent = st.pal.accent;
                    let f = [Frame::new(&self.gfx, size, (2.0 * k).round(), accent)?, Frame::new(&self.gfx, size, 0.0, accent.alpha(0.12))?];
                    for f in &f {
                        self.panels.Children()?.InsertAtBottom(&f.visual)?;
                    }
                    self.target = Some(f);
                }
                for f in self.target.iter().flatten() {
                    // It opens out of the picture.
                    if let (None, Some((_, r))) = (f.at(), &card) {
                        f.go(px(*r, k), 15.0 * k, None, motion.popover())?;
                    }
                    f.go(to, 11.0 * k, motion.follow(), motion.popover())?;
                }
            }
            (None, Some(t)) => {
                for f in t {
                    f.hide(motion.popover())?;
                }
            }
            (None, None) => {}
        }
        Ok(())
    }
    /// The open popover and what is between it and the edge, on the desktop.
    pub fn nest(&self, st: &State) -> Option<Rect> {
        let r = self.pop.as_ref()?.rect;
        let r = if st.cfg.bar.edge == Edge::Bottom { rect(r.x, r.y, r.w, self.ctx.h - r.y) } else { rect(r.x, 0.0, r.w, r.bottom()) };
        Some(px(r, self.scale).offset(self.m.x as f32, self.m.y as f32))
    }
    /// Live pictures of windows belong to the compositor, not to our glass, so they are placed by hand. They
    /// cannot travel with it: they go when it sets out, and come when it is there.
    fn pictures(&mut self, motion: Motion) {
        let list = self.wanted_pictures();
        if list.is_empty() {
            self.thumbs.clear();
            self.thumbs_at = None;
        } else {
            if !self.thumbs.any(&list) {
                // The windows of another app, whose panel this was a moment ago.
                self.thumbs.clear();
            }
            let now = Instant::now();
            let there = self.pop.as_ref().map_or(Duration::ZERO, |s| s.glass.left(now));
            self.thumbs_at = Some(now + if self.sheet.is_some() { motion.content_out() / 2 } else { motion.popover().max(there) });
        }
    }
    fn wanted_pictures(&self) -> Vec<(isize, Rect)> {
        let k = self.scale;
        [&self.sheet, &self.pop, &self.cargo].into_iter().flatten().flat_map(|s| s.page.thumbs().into_iter().map(move |(h, r)| (h, px(r.offset(s.rect.x, s.rect.y), k)))).collect()
    }
    pub fn sync_thumbs(&mut self) {
        let list = self.wanted_pictures();
        if list.is_empty() {
            self.thumbs.clear();
        } else if self.thumbs_at.is_none() {
            self.thumbs.show(&list, 9.0 * self.scale);
        }
    }

    /// Take clicks exactly where there is glass.
    fn mask(&mut self, st: &State) {
        let k = self.scale;
        let mut v: Vec<_> = vec![];
        if self.side != Side::Here && !self.kept_off {
            // A thread at the edge brings the bar back.
            let strip = (2.0 * k).round().max(2.0) as i32;
            let y = if st.cfg.bar.edge == Edge::Bottom { self.m.h - strip } else { 0 };
            v.push((0, y, self.m.w, y + strip, 0));
        }
        let resting: Vec<Rect> = self.bar.iter().filter(|b| self.side.shows(b.0) && matches!(b.1.what, What::Island(_))).map(|b| b.1.rect).collect();
        for r in resting {
            let r = px(self.to_the_edge(st, r), k);
            v.push((r.x as i32, r.y as i32, r.right() as i32, r.bottom() as i32, 0));
        }
        for s in self.bar.iter().filter(|b| self.side.shows(b.0)).map(|b| &b.1).chain([&self.pop, &self.sheet, &self.menu].into_iter().flatten()) {
            let r = px(s.rect, k);
            v.push((r.x as i32, r.y as i32, r.right() as i32, r.bottom() as i32, (views::radius(&s.what, s.rect.h) * k) as i32));
        }
        if v != self.region {
            win::region(self.input, &v);
            self.region = v;
        }
    }

    /// The part between the middle of an island and the edge of the screen. It belongs to the island
    /// too: the edge is easy to hit, and the pointer is there when it has called the bar.
    fn to_the_edge(&self, st: &State, r: Rect) -> Rect {
        match st.cfg.bar.edge {
            Edge::Bottom => rect(r.x, r.cy(), r.w, self.ctx.h - r.cy()),
            Edge::Top => rect(r.x, 0.0, r.w, r.cy()),
        }
    }

    /// The places whose list changed under its chrome since anyone asked.
    pub fn swapped(&mut self) -> Vec<Slot> {
        let mut out = vec![];
        for (i, s) in &mut self.bar {
            if std::mem::take(&mut s.swapped) {
                out.push(Slot::Bar(*i));
            }
        }
        for (slot, s) in [(Slot::Pop, &mut self.pop), (Slot::Sheet, &mut self.sheet), (Slot::Menu, &mut self.menu)] {
            if let Some(s) = s {
                if std::mem::take(&mut s.swapped) {
                    out.push(slot);
                }
            }
        }
        for s in [&mut self.tip, &mut self.cargo].into_iter().flatten() {
            s.swapped = false;
        }
        out
    }
    pub fn surface(&self, s: Slot) -> Option<&Surface> {
        match s {
            Slot::Menu => self.menu.as_ref(),
            Slot::Sheet => self.sheet.as_ref(),
            Slot::Pop => self.pop.as_ref(),
            Slot::Bar(i) => self.bar.iter().find(|b| b.0 == i).map(|b| &b.1),
        }
    }
    /// Do something to a surface that may paint.
    pub fn with<R>(&mut self, st: &State, motion: Motion, s: Slot, f: impl FnOnce(&Cx, &mut Surface) -> R) -> Option<R> {
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        let surface = match s {
            Slot::Menu => self.menu.as_mut(),
            Slot::Sheet => self.sheet.as_mut(),
            Slot::Pop => self.pop.as_mut(),
            Slot::Bar(i) => self.bar.iter_mut().find(|b| b.0 == i).map(|b| &mut b.1),
        }?;
        Some(f(&cx, surface))
    }
    /// What is at a point, from the top layer down.
    pub fn hit(&self, st: &State, x: f32, y: f32) -> Option<(Slot, Option<Place>)> {
        let mut slots = vec![Slot::Menu, Slot::Sheet, Slot::Pop];
        // An open panel covers its neighbours.
        let (open, rest): (Vec<_>, Vec<_>) = self.bar.iter().filter(|b| self.side.shows(b.0)).partition(|b| !matches!(b.1.what, What::Island(_)));
        slots.extend(open.into_iter().chain(rest).map(|b| Slot::Bar(b.0)));
        slots.into_iter().find_map(|s| {
            let f = self.surface(s)?;
            let below = || matches!(f.what, What::Island(_)).then(|| self.to_the_edge(st, f.rect)).filter(|e| e.contains(x, y)).map(|_| (x - f.rect.x, f.rect.h / 2.0));
            let (lx, ly) = f.local(x, y).or_else(below)?;
            Some((s, f.page.hit(lx, ly)))
        })
    }
    pub fn spot(&self, s: Slot, p: Place) -> Option<(&Spot, Rect)> {
        let f = self.surface(s)?;
        Some((f.page.spot(p)?, f.page.place(p)?.offset(f.rect.x, f.rect.y)))
    }
    pub fn island(&self, i: Island) -> Option<Rect> {
        self.bar.iter().find(|b| b.0 == i).map(|b| b.1.rect)
    }

    /// Release any pressed compositor controls (`SliderVisual`/`ToggleVisual`/`PillIndicator`)
    /// and hover press scale across all live interactive surfaces on this screen.
    pub fn release_controls(&mut self, st: &State, motion: Motion) {
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        for s in self.bar.iter_mut().map(|b| &mut b.1).chain([&mut self.pop, &mut self.sheet, &mut self.menu].into_iter().flatten()) {
            let _ = s.page.release_controls(&cx);
        }
    }

    /// The held slider, wherever on this screen it is, is dragged past its end by `by` of its length.
    pub fn pull_slider(&self, by: f32, motion: Motion) {
        for s in self.controlled() {
            let _ = s.page.pull_slider(by, motion.effects());
        }
    }
    pub fn drop_slider(&self, motion: Motion) {
        for s in self.controlled() {
            let _ = s.page.drop_slider(motion.follow());
        }
    }
    fn controlled(&self) -> impl Iterator<Item = &Surface> {
        self.bar.iter().map(|b| &b.1).chain([&self.pop, &self.sheet, &self.menu].into_iter().flatten())
    }

    /// The pointer is over the apps, at `x` in units of the interface, or no longer there.
    pub fn magnify(&self, x: Option<f32>, motion: Motion) {
        let k = x.is_some() as u8 as f32;
        let _ = match x {
            Some(x) => {
                let left = self.island(Island::Apps).map_or(0.0, |r| r.x);
                self.lens.follow((x - left) * self.scale)
            }
            None => Ok(()),
        }
        .and_then(|_| self.lens.strength_spring(k, lens_strength_spring(k, motion)));
    }
    /// The light on the glass goes with the pointer. `at` in units of the interface.
    pub fn shine(&self, at: Option<(f32, f32)>, motion: Motion) {
        let _ = self.lens.shine(at.map(|(x, y)| (x * self.scale, y * self.scale)), motion.popover());
    }
    pub fn lens_to(&self, x: f32) {
        let left = self.island(Island::Apps).map_or(0.0, |r| r.x);
        let _ = self.lens.follow((x - left) * self.scale);
    }

    pub fn levels(&self, v: &[f32; 5], time: Duration) {
        for (_, s) in &self.bar {
            s.page.levels(v, time);
            // The low notes carry it.
            let loud = if s.page.has_wave() { v[0] * 0.55 + v[1] * 0.30 + v[2] * 0.15 } else { 0.0 };
            let _ = s.glass.pulse(loud, time);
        }
    }
    pub fn has_wave(&self) -> bool {
        self.bar.iter().any(|b| self.side.shows(b.0) && b.1.page.has_wave())
    }

    /// Send islands over the edge (`false`) or bring them back (`true`), in a wave that starts at
    /// `from`, a place along the bar, or ends there. Returns how long the last one is on its way.
    fn carry(&self, st: &State, motion: Motion, from: Option<f32>, which: impl Fn(Island) -> Option<bool>) -> Duration {
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        let x = from.unwrap_or(self.ctx.w / 2.0);
        let dy = if st.cfg.bar.edge == Edge::Bottom { 76.0 } else { -76.0 } * self.scale;
        // The pill alone comes out from below itself.
        let far = |r: Rect| if self.alone { 0.0 } else { (r.x - x).max(x - r.right()).max(0.0) };
        let list: Vec<_> = self.bar.iter().filter_map(|(i, s)| Some((*i, s, &self.carriers.iter().find(|c| c.0 == *i)?.1, which(*i)?))).collect();
        let (first, last) = list.iter().map(|l| far(l.1.rect)).fold((f32::MAX, 0.0f32), |a, f| (a.0.min(f), a.1.max(f)));
        let mut longest = Duration::ZERO;
        for (i, s, c, on) in list {
            let f = far(s.rect);
            // Gathered under the pointer, from where they spread out.
            let pull = if self.alone { 0.0 } else { ((x - s.rect.cx()) * 0.24).clamp(-150.0, 150.0) * self.scale };
            let _ = if on {
                let after = motion.wave(f - first);
                if i == Island::Apps {
                    let _ = s.page.emerge(&cx, x - s.rect.x, after);
                }
                // What grows from less swings further, so the place of the pointer stands out.
                let near = (1.0 - f / 600.0).max(0.0);
                c.enter(Away { x: pull, y: dy, scale: 0.66 - 0.36 * near }, motion.emerge(near), after, motion.content_out())
            } else {
                // The furthest go first, the last one is where the pointer was.
                let after = motion.wave((last - f) * 0.4);
                longest = longest.max(after);
                c.leave(Away { x: pull * 0.6, y: dy, scale: 0.72 }, motion.sink(), after, motion.depart())
            };
        }
        longest + motion.depart()
    }

    /// Step aside, or come back. `from`: where along the bar the pointer is, if it is on this screen.
    pub fn step_aside(&mut self, st: &State, motion: Motion, side: Side, from: Option<f32>) {
        let was = std::mem::replace(&mut self.side, side);
        if was == side {
            return;
        }
        if side.shows(Island::Pill) {
            let alone = side == Side::Pill;
            self.unseen |= !was.shows(Island::Pill) && self.alone != alone;
            self.alone = alone;
        }
        let time = self.carry(st, motion, from, |i| Some(side.shows(i)).filter(|on| *on != was.shows(i)));
        if side == Side::Gone {
            // Gone from the screen altogether, so the system can hand it to the video or the game.
            self.hide_at = Some(Instant::now() + time + Duration::from_millis(60));
            if !self.kept_off {
                win::raise(self.input);
            }
        } else if was == Side::Gone {
            self.wake();
        }
        self.mask(st);
    }
    fn wake(&mut self) {
        self.hide_at = None;
        win::visible(self.show, true);
        win::raise(self.show);
        win::raise(self.input);
    }
    /// Leave the edge to what is full screen: neither the pointer nor clicks end up with us there.
    pub fn keep_off(&mut self, st: &State, on: bool) {
        if std::mem::replace(&mut self.kept_off, on) != on {
            self.mask(st);
        }
    }
    /// The pointer touches the edge where the bar is hidden: answer at once.
    pub fn touched(&mut self, st: &State, motion: Motion, x: f32) {
        let time = motion.bloom();
        if time.is_zero() || self.side == Side::Here {
            return;
        }
        if self.side == Side::Gone {
            self.wake();
            self.hide_at = Some(Instant::now() + time);
        }
        let _ = self.touch.at(x * self.scale, if st.cfg.bar.edge == Edge::Bottom { self.m.h as f32 } else { 0.0 }, time);
    }
    /// An island rises crisply to meet the pointer.
    pub fn lift(&self, st: &State, i: Island, up: bool, motion: Motion) {
        let Some(s) = self.surface(Slot::Bar(i)).filter(|s| i != Island::Apps && (!up || matches!(s.what, What::Island(_)))) else { return };
        let dy = if st.cfg.bar.edge == Edge::Bottom { -4.0 } else { 4.0 } * self.scale;
        let spring = motion.follow().map(|f| sheen_motion::Spring::new(f.omega * 1.25, f.zeta));
        let _ = s.glass.lift(if up && !motion.reduced { dy.round() } else { 0.0 }, spring);
    }
    /// Would something of this size show here, with the pointer there on the desktop?
    pub fn touches(&self, (w, h): (f32, f32), at: (i32, i32)) -> bool {
        // As it leans, it takes a little more.
        let (x, y, r) = (at.0 - self.m.x, at.1 - self.m.y, (w.max(h) * self.scale) as i32 + 40);
        x > -r && x < self.m.w + r && y > -r && y < self.m.h + r
    }
    /// Something of the stash hangs on the pointer. Screens next to each other show their part of it.
    pub fn hold(&mut self, motion: Motion, b: &Bitmap, size: (f32, f32), at: (i32, i32), lean: f32) -> Result<()> {
        let k = self.scale;
        if self.held.is_none() {
            if !self.touches(size, at) {
                return Ok(());
            }
            let (w, h) = ((size.0 * k).round(), (size.1 * k).round());
            // By its lower part, so that the place it goes to can be seen.
            let v = Held::new(&self.gfx, b, (w, h), (w / 2.0, h * 0.86), k, motion.follow())?;
            self.panels.Children()?.InsertAtTop(&v.root)?;
            self.held = Some(v);
            // Over windows that stay on top as well.
            self.raise();
        }
        let v = self.held.as_ref().unwrap();
        v.at((at.0 - self.m.x) as f32, (at.1 - self.m.y) as f32)?;
        v.lean(lean, motion.swing())
    }
    /// Store the pointer's live release velocity `(vx, vy)` in physical px/sec for the upcoming `let_go`.
    pub fn set_release_vel(&mut self, vx: f32, vy: f32) {
        self.release_vel = (if vx.is_finite() { vx } else { 0.0 }, if vy.is_finite() { vy } else { 0.0 });
    }
    /// The button is up. What was held goes into the program below, or is gone at once.
    pub fn let_go(&mut self, motion: Motion, gently: bool) {
        let (vx, vy) = std::mem::take(&mut self.release_vel);
        self.let_go_vel(motion, gently, vx, vy);
    }
    /// Release a dragged stash item with explicit pointer velocity `(vx, vy)` in physical px/sec.
    pub fn let_go_vel(&mut self, motion: Motion, gently: bool, vx: f32, vy: f32) {
        let Some(v) = self.held.take() else { return };
        let time = if gently { motion.popover() } else { Duration::ZERO };
        if !time.is_zero() {
            let _ = v.leave_vel(vx, vy, motion.retreat(), time);
        }
        self.fading_drags.push((v.root, Instant::now() + time));
    }
    pub fn has_shot_flight(&self) -> bool {
        self.shot_flight.is_some()
    }
    pub fn end_flight(&mut self) -> bool {
        let Some(v) = self.shot_flight.take() else { return false };
        let _ = self.panels.Children().and_then(|c| c.Remove(&v));
        true
    }
    /// The picture of a screenshot flies from the pointer into the pill. Says when it is there; `None`
    /// if it cannot go.
    pub fn fly(&mut self, st: &State, motion: Motion, f: &Flight) -> Option<Duration> {
        if st.pill() != Pill::Shot {
            return None;
        }
        let (b, at) = (&f.picture, f.at);
        let time = motion.flight();
        let k = self.scale;
        let pill = self.surface(Slot::Bar(Island::Pill)).filter(|s| !time.is_zero() && self.side.shows(Island::Pill) && matches!(s.what, What::Island(_)))?.rect;
        let to = px(views::bar::shot_place(st)?.offset(pill.x, pill.y), k);
        // As large as the pointer can hold, and all of it on the screen.
        let w = (f.width * k).min(self.m.w as f32 / 3.0);
        let h = w * to.h / to.w;
        let on = |at: i32, size: f32, all: i32| (at as f32 - size / 2.0).clamp(12.0 * k, (all as f32 - size - 12.0 * k).max(12.0 * k));
        let from = rect(on(at.0 - self.m.x, w, self.m.w), on(at.1 - self.m.y, h, self.m.h), w, h);
        let v = sheen_compose::play::fly(&self.gfx, b, k, from, to, views::bar::SHOT_ROUND * k, f.fresh, time).ok()?;
        self.panels.Children().and_then(|c| c.InsertAtTop(&v)).ok()?;
        self.shot_flight = Some(v);
        Some(time)
    }
    /// Something has landed in an island: it gives way for a moment.
    pub fn land(&self, i: Island, motion: Motion) {
        if let Some(s) = self.surface(Slot::Bar(i)).filter(|_| !motion.reduced && self.side.shows(i)) {
            let _ = s.glass.press(true, None).and_then(|_| s.glass.press(false, motion.bounce()));
        }
    }
    /// For games: not even the thread at the edge stays.
    pub fn vanish(&self, gone: bool) {
        win::visible(self.input, !gone);
    }

    /// Finish what was scheduled. Returns when to look again.
    pub fn tick(&mut self, now: Instant) -> Option<Instant> {
        let mut next: Option<Instant> = None;
        let mut soon = |t: Option<Instant>| {
            if let Some(t) = t {
                next = Some(next.map_or(t, |n| n.min(t)));
            }
        };
        for s in self.bar.iter_mut().map(|b| &mut b.1).chain([&mut self.pop, &mut self.sheet, &mut self.menu, &mut self.tip, &mut self.cargo].into_iter().flatten()) {
            soon(s.tick(now));
        }
        self.leaving.retain_mut(|(s, c)| {
            let t = s.tick(now);
            soon(t);
            // A surface on its way out lives until its glass is hidden.
            let keep = s.glass.leaving();
            if !keep {
                let _ = match c {
                    Some(c) => self.bars.Children().and_then(|k| k.Remove(&c.visual)),
                    None => self.panels.Children().and_then(|k| k.Remove(&s.glass.root)),
                };
            }
            keep
        });
        if self.thumbs_at.is_some_and(|t| now >= t) {
            self.thumbs_at = None;
            let list = self.wanted_pictures();
            self.thumbs.show(&list, 9.0 * self.scale);
        }
        soon(self.thumbs_at);
        if self.calm_at.is_some_and(|t| now >= t) {
            let _ = self.settle(Duration::from_millis(200));
        }
        soon(self.calm_at);
        let panels = &self.panels;
        self.fading_drags.retain(|(v, t)| {
            if now >= *t {
                let _ = panels.Children().and_then(|c| c.Remove(v));
            }
            now < *t
        });
        soon(self.fading_drags.iter().map(|f| f.1).min());
        if self.hide_at.is_some_and(|t| now >= t) {
            self.hide_at = None;
            win::visible(self.show, false);
        }
        soon(self.hide_at);
        next
    }
    pub fn raise(&self) {
        if self.side != Side::Gone {
            win::raise(self.show);
            win::raise(self.input);
        } else if !self.kept_off {
            win::raise(self.input);
        }
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        self.thumbs.clear();
        self.strip = None;
        crate::input::detach_ime(self.input);
        crate::uia::forget(self.input);
        crate::drop::refuse(self.input);
        win::destroy(self.input);
        win::destroy(self.show);
    }
}

fn icon_rect(r: Rect, scale: f32, x: i32, y: i32) -> Option<[i16; 4]> {
    let pixel = |origin: i32, dip: f32| i16::try_from(origin.checked_add((dip * scale).round() as i32)?).ok();
    let rect = [pixel(x, r.x)?, pixel(y, r.y)?, pixel(x, r.right())?, pixel(y, r.bottom())?];
    (rect[0] < rect[2] && rect[1] < rect[3]).then_some(rect)
}

/// Samples average relative luminance (`0.0..=1.0`) across the 20% wallpaper strip behind the bar.
pub fn sample_bitmap_luma(b: &Bitmap, top_edge: bool) -> Option<f32> {
    let expected = (b.w as usize).checked_mul(b.h as usize)?.checked_mul(4)?;
    if b.w == 0 || b.h == 0 || b.bgra.len() < expected {
        return None;
    }
    let band_h = ((b.h as f32) * 0.20).ceil().clamp(1.0, b.h as f32) as usize;
    let (y0, y1) = if top_edge { (0, band_h) } else { ((b.h as usize).saturating_sub(band_h), b.h as usize) };
    let w = b.w as usize;
    let step_x = (w / 32).max(1);
    let step_y = ((y1 - y0) / 16).max(1);
    let mut sum = 0.0f64;
    let mut count = 0usize;
    let mut y = y0;
    while y < y1 {
        let mut x = 0;
        while x < w {
            let i = (y * w + x) * 4;
            let a = b.bgra[i + 3];
            if a > 0 {
                let denom = a as f32;
                let col = Color { r: (b.bgra[i + 2] as f32 / denom).clamp(0.0, 1.0), g: (b.bgra[i + 1] as f32 / denom).clamp(0.0, 1.0), b: (b.bgra[i] as f32 / denom).clamp(0.0, 1.0), a: 1.0 };
                sum += col.luminance() as f64;
                count += 1;
            }
            x += step_x;
        }
        y += step_y;
    }
    (count > 0).then(|| (sum / count as f64).clamp(0.0, 1.0) as f32)
}

/// Computes the adaptive APCA scrim alpha boost for a monitor's backdrop luminance.
pub fn compute_scrim_boost(st: &State, luma: Option<f32>) -> f32 {
    if !st.cfg.look.adaptive_contrast {
        return 0.0;
    }
    let Some(luma) = luma.filter(|v| v.is_finite()) else {
        return 0.0;
    };
    let adapted = st.pal.for_backdrop_luminance(luma);
    let base_a = st.pal.tint.0.a.clamp(0.05, 0.95);
    let target_a = adapted.tint.0.a.clamp(0.05, 0.95);
    (target_a - base_a).clamp(0.0, 0.90)
}

/// Computes the magnification strength spring for `Lens::strength_spring`:
/// `None` under WCAG reduced motion (snaps cleanly), otherwise scaled by `motion.speed` & `slow_mo`
/// via `motion.effects()`, using critically damped `zeta = 1.0` in Calm/Crisp and on exit (`k <= 0.5`).
pub(crate) fn lens_strength_spring(k: f32, motion: Motion) -> Option<sheen_motion::Spring> {
    let eff = motion.effects()?;
    let scale = (eff.omega / 32.0).max(0.05);
    Some(if k > 0.5 {
        let zeta = match motion.style {
            sheen_motion::Style::Calm | sheen_motion::Style::Crisp => 1.0,
            sheen_motion::Style::Springy | sheen_motion::Style::Expressive => 0.82,
        };
        sheen_motion::Spring::new(42.0 * scale, zeta)
    } else {
        sheen_motion::Spring::new(30.0 * scale, 1.0)
    })
}

/// Pure diagonal safe-triangle hover corridor check delegating to `sheen_shapes::geom::in_safe_triangle`.
pub fn pointer_in_safe_corridor(pt: (f32, f32), anchor: (f32, f32), target: Rect) -> bool {
    sheen_core::geom::in_safe_triangle(pt, anchor, target)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn minimize_to_the_icon_in_desktop_pixels() {
        let icon = rect(300.0, 20.0, 24.0, 24.0);
        assert_eq!(icon_rect(icon, 1.25, -1920, 120), Some([-1545, 145, -1515, 175]));
        assert_eq!(icon_rect(icon, 1.5, 0, -1080), Some([450, -1050, 486, -1014]));
        assert_eq!(icon_rect(icon, 1.0, 32700, 0), None, "never wrap across the desktop");
        assert_eq!(icon_rect(rect(0.0, 0.0, 0.0, 0.0), 1.0, 0, 0), None);
    }
    #[test]
    fn floating_panels_leave_their_islands_in_place() {
        let look = sheen_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false, accent: None, text: 1.0, contrast: None };
        let mut st = State::new(Default::default(), look);
        for floating in [false, true, false] {
            st.cfg.bar.floating_panels = floating;
            for what in [What::Start, What::Home, What::Clips, What::Code, What::Shot, What::Update] {
                assert_eq!(grows_from(&st, &what), (!floating).then_some(Island::Pill));
            }
            assert_eq!(grows_from(&st, &What::Quick(Quick::Main)), (!floating).then_some(Island::Status));
            assert_eq!(grows_from(&st, &What::Widget(Island::Github)), None);
        }
    }
    #[test]
    fn the_bar_leaves_only_when_nobody_needs_it() {
        let away = Scene { away: true, ..Default::default() };
        assert_eq!(Side::of(Scene { news: true, middle: true, ..Default::default() }), Side::Here);
        assert_eq!(Side::of(away), Side::Gone);
        assert_eq!(Side::of(Scene { revealed: true, ..away }), Side::Here);
        assert_eq!(Side::of(Scene { used: true, news: true, ..away }), Side::Here);
        assert_eq!(Side::of(Scene { news: true, middle: true, ..away }), Side::Pill);
        assert_eq!(Side::of(Scene { middle: true, ..away }), Side::Panel);
        assert!(Side::Pill.shows(Island::Pill) && !Side::Pill.shows(Island::Apps));
    }
    #[test]
    fn adaptive_contrast_guard_and_dark_shadow_tint_invariants() {
        let look = sheen_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false, accent: None, text: 1.0, contrast: None };
        let mut st = State::new(Default::default(), look);
        assert_eq!(Overlay::shadow_tint(&st), Color::BLACK, "dark shadow tint must remain pure Color::BLACK");

        // Dark wallpaper produces ~0 scrim boost; bright white wallpaper boosts dark scrim cleanly.
        let white_wall = Bitmap::new(16, 16, [255, 255, 255, 255].repeat(256));
        let black_wall = Bitmap::new(16, 16, [0, 0, 0, 255].repeat(256));
        let bright_luma = sample_bitmap_luma(&white_wall, false).expect("bright luma");
        let dark_luma = sample_bitmap_luma(&black_wall, false).expect("dark luma");
        assert!(bright_luma > 0.95);
        assert!(dark_luma < 0.05);

        st.cfg.look.adaptive_contrast = true;
        let boost_bright = compute_scrim_boost(&st, Some(bright_luma));
        let boost_dark = compute_scrim_boost(&st, Some(dark_luma));
        assert!(boost_bright > 0.15, "bright backdrop should boost dark glass scrim: {boost_bright}");
        assert_eq!(boost_dark, 0.0, "dark backdrop needs zero extra scrim");

        st.cfg.look.adaptive_contrast = false;
        assert_eq!(compute_scrim_boost(&st, Some(bright_luma)), 0.0);

        // Diagonal safe-triangle corridor checks
        let panel = rect(100.0, 200.0, 300.0, 180.0);
        let anchor = (250.0, 420.0);
        assert!(pointer_in_safe_corridor((220.0, 395.0), anchor, panel));
        assert!(!pointer_in_safe_corridor((250.0, 440.0), anchor, panel));
    }

    #[test]
    fn reflex_tier_classification_and_origin_gleam_fraction() {
        assert!(!is_reflex(&What::Start));
        assert!(is_reflex(&What::Switcher));
        assert!(is_reflex(&What::Menu(Menu::Bar)));
        assert!(!is_reflex(&What::Quick(Quick::Main)));
        assert!(!is_reflex(&What::Home));
        assert!(!is_reflex(&What::Welcome(0)));
        assert!(!is_reflex(&What::Update));
        assert!(!is_reflex(&What::Tip("Test".into())));

        let panel = rect(100.0, 200.0, 400.0, 300.0);
        assert!((gleam_origin_frac(rect(100.0, 520.0, 40.0, 30.0), panel) - 0.05).abs() < 1e-4);
        assert!((gleam_origin_frac(rect(460.0, 520.0, 40.0, 30.0), panel) - 0.95).abs() < 1e-4);
        assert!((gleam_origin_frac(rect(280.0, 520.0, 40.0, 30.0), panel) - 0.5).abs() < 1e-4);
        assert_eq!(gleam_origin_frac(rect(0.0, 0.0, 10.0, 10.0), panel), 0.0);
        assert_eq!(gleam_origin_frac(rect(900.0, 0.0, 10.0, 10.0), panel), 1.0);
        assert_eq!(gleam_origin_frac(rect(f32::NAN, 0.0, 10.0, 10.0), panel), 0.5);
        assert_eq!(gleam_origin_frac(rect(100.0, 0.0, 10.0, 10.0), rect(0.0, 0.0, 0.0, 0.0)), 0.5);
    }

    #[test]
    fn lens_strength_spring_obeys_wcag_reduced_motion_style_and_slow_mo() {
        let reduced = Motion { reduced: true, instant_reduced: false, ..Motion::default() };
        assert_eq!(lens_strength_spring(1.0, reduced), None, "WCAG reduced motion must snap Lens strength");
        assert_eq!(lens_strength_spring(0.0, reduced), None);

        let normal = Motion::default();
        let enter = lens_strength_spring(1.0, normal).expect("enter spring");
        let exit = lens_strength_spring(0.0, normal).expect("exit spring");
        assert!((enter.omega - 42.0).abs() < 1e-3 && (enter.zeta - 0.82).abs() < 1e-3);
        assert!((exit.omega - 30.0).abs() < 1e-3 && (exit.zeta - 1.0).abs() < 1e-3);

        let calm = Motion { style: sheen_motion::Style::Calm, ..Motion::default() };
        let crisp = Motion { style: sheen_motion::Style::Crisp, ..Motion::default() };
        assert!((lens_strength_spring(1.0, calm).unwrap().zeta - 1.0).abs() < 1e-3);
        assert!((lens_strength_spring(1.0, crisp).unwrap().zeta - 1.0).abs() < 1e-3);

        let slow = Motion { slow_mo: true, ..Motion::default() };
        let slow_enter = lens_strength_spring(1.0, slow).expect("slow_mo enter spring");
        assert!((slow_enter.omega - 42.0 * 0.25).abs() < 1e-3, "slow_mo must dilate Lens spring to 0.25x: {slow_enter:?}");
    }
}
