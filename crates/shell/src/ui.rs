//! The controls. A view is a function that draws itself and says what can be clicked;
//! anything that has to move is declared here and carried out by the compositor.
use crate::state::*;
use sheen_compose::painter::TextOpts;
use sheen_compose::{Align, Bitmap, Painter, TextStyle};
use sheen_core::color::{Color, Palette};
use sheen_core::config::Density;
use sheen_core::{rect, Rect};
use std::rc::Rc;

/// Concentric inner corner radius delegating to `sheen_shapes::geom::concentric_radius`.
#[allow(dead_code)]
pub fn concentric(outer: f32, inset: f32) -> f32 {
    sheen_core::geom::concentric_radius(outer, inset)
}

/// UI spacing scale factor derived from the active layout density setting.
pub fn density_scale(st: &State) -> f32 {
    match st.cfg.look.density {
        Density::Compact => 0.88,
        Density::Balanced => 1.0,
        Density::Spacious => 1.12,
    }
}

pub mod g {
    //! Glyphs of Segoe Fluent Icons.
    pub const SETTINGS: char = '\u{E713}';
    pub const SEARCH: char = '\u{E721}';
    pub const WIFI: [char; 5] = ['\u{EB5E}', '\u{E872}', '\u{E873}', '\u{E874}', '\u{E701}'];
    pub const ETHERNET: char = '\u{E839}';
    pub const OFFLINE: char = '\u{F384}';
    pub const BLUETOOTH: char = '\u{E702}';
    pub const VOLUME: [char; 4] = ['\u{E992}', '\u{E993}', '\u{E994}', '\u{E995}'];
    pub const MUTE: char = '\u{E74F}';
    pub const POWER: char = '\u{E7E8}';
    pub const LOCK: char = '\u{E72E}';
    pub const MOON: char = '\u{E708}';
    pub const RESTART: char = '\u{E777}';
    pub const SIGN_OUT: char = '\u{F3B1}';
    pub const PLAY: char = '\u{F5B0}';
    pub const PAUSE: char = '\u{F8AE}';
    pub const NEXT: char = '\u{F8AD}';
    pub const PREV: char = '\u{F8AC}';
    pub const BELL: char = '\u{EA8F}';
    pub const CALENDAR: char = '\u{E787}';
    pub const ADD: char = '\u{E710}';
    pub const DOWNLOAD: char = '\u{E896}';
    pub const DELETE: char = '\u{E74D}';
    pub const PIN: char = '\u{E718}';
    pub const UNPIN: char = '\u{E77A}';
    pub const CLOSE: char = '\u{E711}';
    pub const CHECK: char = '\u{E73E}';
    pub const RIGHT: char = '\u{E76C}';
    pub const LEFT: char = '\u{E76B}';
    pub const DOWN: char = '\u{E70D}';
    pub const UP: char = '\u{E70E}';
    pub const BACK: char = '\u{E72B}';
    pub const FOLDER: char = '\u{E8B7}';
    pub const FILE: char = '\u{E8A5}';
    pub const GLOBE: char = '\u{E774}';
    pub const CALC: char = '\u{E8EF}';
    pub const COPY: char = '\u{E8C8}';
    pub const PASTE: char = '\u{E77F}';
    pub const CAMERA: char = '\u{E722}';
    pub const MIC: char = '\u{E720}';
    pub const SUN: char = '\u{E706}';
    pub const NIGHT: char = '\u{F08C}';
    pub const TIMER: char = '\u{E916}';
    pub const CLOCK: char = '\u{E823}';
    pub const CPU: char = '\u{E950}';
    pub const MEMORY: char = '\u{EEA0}';
    pub const DISK: char = '\u{EDA2}';
    pub const NETWORK: char = '\u{E968}';
    pub const HEADPHONES: char = '\u{E7F6}';
    pub const SPEAKER: char = '\u{E7F5}';
    pub const STAR: char = '\u{E734}';
    pub const KEYBOARD: char = '\u{E765}';
    pub const PERSON: char = '\u{E77B}';
    pub const BRUSH: char = '\u{E771}';
    pub const APPS: char = '\u{E71D}';
    pub const INFO: char = '\u{E946}';
    pub const LINK: char = '\u{E71B}';
    pub const SHIELD: char = '\u{EA18}';
    pub const PICTURE: char = '\u{E8B9}';
    pub const TEXT: char = '\u{E8D2}';
    pub const MORE: char = '\u{E712}';
    pub const LEAF: char = '\u{EC0A}';
    pub const SPEED: char = '\u{EC4A}';
    pub const CODE: char = '\u{E943}';
    pub const HOME: char = '\u{E80F}';
    pub const HIDE: char = '\u{ED1A}';
    pub const WINDOW: char = '\u{E8A7}';
    pub const FOCUS: char = '\u{F272}';
    pub const TODO: char = '\u{E9D5}';
    pub const STASH: char = '\u{F0E3}';
    pub const BOLT: char = '\u{E945}';
    pub const SCREEN: char = '\u{E7F4}';
    pub const PLACE: char = '\u{E707}';
    pub const CAST: char = '\u{EC15}';
    pub const PICKER: char = '\u{EF3C}';
    pub const ACCESS: char = '\u{E776}';
    pub const EDIT: char = '\u{E70F}';
    pub const KEY: char = '\u{E8D7}';
    pub const STOP: char = '\u{E71A}';
    pub const BATTERY: [char; 11] = ['\u{E850}', '\u{E851}', '\u{E852}', '\u{E853}', '\u{E854}', '\u{E855}', '\u{E856}', '\u{E857}', '\u{E858}', '\u{E859}', '\u{E83F}'];
    pub const CHARGING: [char; 11] = ['\u{E85A}', '\u{E85B}', '\u{E85C}', '\u{E85D}', '\u{E85E}', '\u{E85F}', '\u{E860}', '\u{E861}', '\u{E862}', '\u{E83E}', '\u{EA93}'];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Button,
    Toggle(bool),
    Radio(bool),
    Slider,
    Field,
}

#[derive(Clone)]
pub struct Spot {
    pub r: Rect,
    pub act: Act,
    /// Right click.
    pub alt: Act,
    /// For screen readers.
    pub label: String,
    /// What it shows at the moment, also for them; may change while the button is held.
    pub detail: String,
    pub role: Role,
    /// Corner radius of the hover highlight; `None`: no highlight.
    pub glow: Option<f32>,
    /// A slider's value.
    pub value: f32,
    /// Shown in a bubble while hovering.
    pub tip: Option<String>,
    /// Can be dragged along the bar.
    pub drag: Option<String>,
    /// Something of the stash that can be dragged into other programs.
    pub take: Option<u64>,
    /// The sprite that gives way when this is pressed.
    pub pic: Option<String>,
}

/// A picture that keeps its identity between redraws, so it can glide to its new place.
#[derive(Clone)]
pub struct Sprite {
    pub key: String,
    pub r: Rect,
    pub draw: Drawn,
    /// Grows when the pointer comes near.
    pub magnify: bool,
}
#[derive(Clone)]
pub enum Drawn {
    Icon(Rc<Bitmap>, f32),
    /// Name to take a letter from while there is no icon.
    Letter(String),
    Dot(Color),
    /// The mark of Start.
    Mark,
    /// With a small picture on its corner. In one piece, so that it stays there when the icon grows or is dragged.
    Badged(Box<Drawn>, Rc<Bitmap>),
}
impl PartialEq for Drawn {
    fn eq(&self, o: &Self) -> bool {
        match (self, o) {
            (Drawn::Icon(a, x), Drawn::Icon(b, y)) => Rc::ptr_eq(a, b) && x == y,
            (Drawn::Letter(a), Drawn::Letter(b)) => a == b,
            (Drawn::Dot(a), Drawn::Dot(b)) => a == b,
            (Drawn::Mark, Drawn::Mark) => true,
            (Drawn::Badged(a, x), Drawn::Badged(b, y)) => a == b && Rc::ptr_eq(x, y),
            _ => false,
        }
    }
}

/// A compositor-driven toggle switch declaration.
#[derive(Clone, Debug, PartialEq)]
pub struct ToggleDecl {
    pub key: String,
    pub r: Rect,
    pub on: bool,
}

/// One cell inside a compositor-driven segmented control (rendered in `controls.over` above `PillIndicator`).
#[derive(Clone, Debug, PartialEq)]
pub struct SegmentCell {
    pub r: Rect,
    pub label: String,
    pub on: bool,
}

/// A compositor-driven segmented-control active pill + label overlay declaration.
#[derive(Clone, Debug, PartialEq)]
pub struct SegmentDecl {
    pub key: String,
    pub r: Rect,
    pub active: Rect,
    pub radius: f32,
    pub cells: Vec<SegmentCell>,
}

/// A compositor-driven slider bar declaration.
#[derive(Clone, Debug, PartialEq)]
pub struct SliderDecl {
    pub key: String,
    pub r: Rect,
    pub value: f32,
    pub glyph: Option<char>,
}

/// A compositor-driven rolling tabular odometer declaration.
#[derive(Clone, Debug, PartialEq)]
pub struct OdometerDecl {
    pub key: String,
    pub r: Rect,
    pub text: String,
    pub style: TextStyle,
}

/// Everything a view declares besides what it paints.
#[derive(Default, Clone)]
pub struct Out {
    pub spots: Vec<Spot>,
    /// Where the scrolled part goes and how tall it is.
    pub body: Option<(Rect, f32)>,
    pub caret: Option<Rect>,
    /// The selection frame; it glides between places.
    pub ring: Option<(Rect, f32)>,
    pub sprites: Vec<Sprite>,
    pub wave: Option<(Rect, Color)>,
    pub thumbs: Vec<(isize, Rect)>,
    /// Text too long for its place: it scrolls by.
    pub marquee: Option<(Rect, String, TextStyle)>,
    /// Text fields: where the text starts, how wide it is, its size.
    pub edits: Vec<(Field, Rect, f32)>,
    /// Compositor-animated toggle switches (populated only when `Ui::composited` is true).
    pub toggles: Vec<ToggleDecl>,
    /// Compositor-animated segmented-control pills (populated only when `Ui::composited` is true).
    pub segments: Vec<SegmentDecl>,
    /// Compositor-animated sliders (populated only when `Ui::composited` is true).
    pub sliders: Vec<SliderDecl>,
    /// Compositor-animated rolling tabular odometers (populated only when `Ui::composited` is true).
    pub odometers: Vec<OdometerDecl>,
}

pub struct Ui<'a, 'p> {
    pub p: &'a mut Painter<'p>,
    pub st: &'a State,
    pub c: Palette,
    pub out: Out,
    pub ctx: Ctx,
    /// `false` for static offscreen `--render` and tests; set `true` only by compositor `Page`/`Body`.
    pub composited: bool,
}

/// What depends on the screen the view is on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ctx {
    /// How many app buttons fit in the bar.
    pub apps: usize,
    pub monitor: isize,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Primary,
    Normal,
    Quiet,
}

impl<'a, 'p> Ui<'a, 'p> {
    pub fn new(p: &'a mut Painter<'p>, st: &'a State, ctx: Ctx) -> Self {
        p.set_dark_glass(st.pal.dark);
        Ui { p, st, c: st.pal, out: Out::default(), ctx, composited: false }
    }
    #[inline]
    fn composited_controls(&self) -> bool {
        self.composited && !(self.st.cfg.look.instant_reduced && !self.st.look.animations)
    }
    /// Renders ticking numeric text with compositor rolling tabular digits when composited and enabled;
    /// falls back to static `TextOpts::TABULAR` painting for `--render` or when odometer is disabled.
    pub fn odometer(&mut self, key: &str, text: &str, r: Rect, style: TextStyle) {
        if self.composited && self.st.cfg.look.odometer {
            self.out.odometers.push(OdometerDecl { key: key.to_string(), r, text: text.to_string(), style });
        } else {
            self.p.text_styled(text, r, style, TextOpts::TABULAR);
        }
    }
    #[inline]
    pub fn read(&self, topic_mask: u64) {
        self.st.track(topic_mask);
    }
    pub fn style(size: f32, weight: u16, color: Color, align: Align) -> TextStyle {
        TextStyle { size, weight, align, color, wrap: false }
    }
    pub fn text(&self, s: &str, r: Rect, size: f32, weight: u16, color: Color) {
        self.p.text(s, r, Self::style(size, weight, color, Align::Left));
    }
    pub fn center(&self, s: &str, r: Rect, size: f32, weight: u16, color: Color) {
        self.p.text(s, r, Self::style(size, weight, color, Align::Center));
    }
    pub fn right(&self, s: &str, r: Rect, size: f32, weight: u16, color: Color) {
        self.p.text(s, r, Self::style(size, weight, color, Align::Right));
    }
    /// Left-aligned text explicitly rendered with OpenType tabular figures (`tnum`).
    #[allow(dead_code)]
    pub fn tabular(&mut self, s: &str, a: Rect, size: f32, weight: u16, col: Color) {
        self.p.text_styled(s, a, Self::style(size, weight, col, Align::Left), TextOpts::TABULAR);
    }
    /// Micro-label typography with subtle positive optical tracking (`+0.03em`).
    #[allow(dead_code)]
    pub fn micro_cap(&mut self, s: &str, a: Rect, size: f32, weight: u16, col: Color) {
        self.p.text_styled(s, a, Self::style(size, weight, col, Align::Left), TextOpts::tracked(size * 0.03));
    }
    /// Wrapped text. Returns its height.
    pub fn para(&self, s: &str, r: Rect, size: f32, color: Color) -> f32 {
        let h = self.p.shared().measure(s, size, 400, Some(r.w)).1;
        self.p.text(s, rect(r.x, r.y, r.w, h.min(r.h) + 1.0), TextStyle { size, weight: 400, align: Align::Left, color, wrap: true });
        h
    }
    /// Physical-pixel-snapped 1 px inner top specular sheen clipped cleanly inside rounded corners.
    pub fn top_sheen(&mut self, r: Rect, radius: f32) {
        if r.w <= 2.0 || r.h <= 2.0 || !self.p.sees(r) {
            return;
        }
        let s = if self.p.scale.is_finite() && self.p.scale > 0.0 { self.p.scale } else { 1.0 };
        let px = 1.0 / s;
        let x0 = Painter::snap_px(r.x, s);
        let y0 = Painter::snap_px(r.y, s);
        let w = (Painter::snap_px(r.right(), s) - x0).max(px);
        let sheen = Color::WHITE.alpha(if self.c.dark { 0.085 } else { 0.62 });
        let rad = radius.clamp(0.0, (w * 0.5).min(r.h * 0.5));
        let band_h = if rad > 1.0 { (rad * 0.42).max(px * 1.5).min(r.h) } else { px.min(r.h) };
        self.p.clip(rect(x0, y0, w, band_h));
        if rad > 1.0 {
            self.p.stroke(rect(x0, y0, w, r.h), rad, px, sheen);
        } else {
            self.p.fill(rect(x0, y0, w, px), 0.0, sheen);
        }
        self.p.unclip();
    }
    pub fn card(&mut self, r: Rect) {
        let q = r.concentric(28.0, 12.0);
        self.p.fill(r, q, self.c.card);
        self.top_sheen(r, q);
    }
    /// Make an area clickable.
    pub fn spot(&mut self, r: Rect, label: &str, glow: f32, act: Act) -> &mut Spot {
        self.out.spots.push(Spot {
            r,
            act,
            alt: Act::None,
            label: label.into(),
            detail: String::new(),
            role: Role::Button,
            glow: Some(glow),
            value: 0.0,
            tip: None,
            drag: None,
            take: None,
            pic: None,
        });
        self.out.spots.last_mut().unwrap()
    }
    pub fn icon_button(&mut self, r: Rect, glyph: char, label: &str, act: Act) -> &mut Spot {
        self.p.icon(glyph, r, 15.0, self.c.dim);
        self.spot(r, label, r.h / 2.0, act)
    }
    pub fn button(&mut self, r: Rect, glyph: Option<char>, label: &str, kind: Kind, act: Act) -> &mut Spot {
        let (bg, fg) = match kind {
            Kind::Primary => (self.c.accent, self.c.on_accent),
            Kind::Normal => (self.c.track, self.c.text),
            Kind::Quiet => (Color::BLACK.alpha(0.0), self.c.dim),
        };
        let q = r.concentric(16.0, 4.0);
        self.p.fill(r, q, bg);
        if kind == Kind::Primary {
            self.top_sheen(r, q);
        }
        match glyph {
            Some(gl) if label.is_empty() => self.p.icon(gl, r, 14.0, fg),
            Some(gl) => {
                let w = self.p.measure(label, 13.0, 600) + 22.0;
                let mut row = r.center(w.min(r.w - 12.0), r.h);
                self.p.icon(gl, row.cut_left(16.0), 14.0, fg);
                row.cut_left(6.0);
                self.text(label, row, 13.0, 600, fg);
            }
            None => self.center(label, r.inset(8.0, 0.0), 13.0, 600, fg),
        }
        self.spot(r, label, q, act)
    }
    /// The whole row is interactive. Padding positions only the switch itself.
    pub fn toggle(&mut self, r: Rect, pad: f32, radius: f32, on: bool, label: &str, act: Act) {
        self.toggle_keyed(label, r, pad, radius, on, label, act);
    }
    /// Like [`Ui::toggle`], with an explicit stable `key` so dynamic display/screen-reader labels
    /// (e.g. `"Mute mic"` ↔ `"Mic muted"`) keep the same `ToggleVisual` identity across clicks.
    #[allow(clippy::too_many_arguments)]
    pub fn toggle_keyed(&mut self, key: &str, r: Rect, pad: f32, radius: f32, on: bool, label: &str, act: Act) {
        let t = rect(r.right() - pad - 42.0, r.cy() - 12.0, 42.0, 24.0);
        if self.composited_controls() {
            let prefix = format!("t:{key}#");
            let dup = self.out.toggles.iter().filter(|d| d.key.starts_with(&prefix)).count();
            self.out.toggles.push(ToggleDecl { key: format!("{prefix}{dup}"), r: t, on });
        } else {
            self.draw_toggle_at(t, on);
        }
        self.spot(r, label, radius, act).role = Role::Toggle(on);
    }
    fn draw_toggle_at(&self, t: Rect, on: bool) {
        self.p.fill(t, 12.0, if on { self.c.accent } else { self.c.track });
        let x = if on { t.right() - 12.0 } else { t.x + 12.0 };
        self.p.circle(x, t.cy(), 8.5, if on { self.c.on_accent } else { self.c.dim });
    }
    /// A thick slider with an icon inside.
    pub fn slider(&mut self, r: Rect, value: f32, glyph: Option<char>, label: &str, slide: Slide) {
        let v = value.clamp(0.0, 1.0);
        let q = r.h / 2.0;
        if self.composited_controls() {
            let prefix = format!("sl:{slide:?}#");
            let dup = self.out.sliders.iter().filter(|d| d.key.starts_with(&prefix)).count();
            self.out.sliders.push(SliderDecl { key: format!("{prefix}{dup}"), r, value: v, glyph });
        } else {
            self.p.fill(r, q, self.c.track);
            let fill = rect(r.x, r.y, (r.h + (r.w - r.h) * v).max(r.h), r.h);
            self.p.fill(fill, q, self.c.accent);
            if let Some(gl) = glyph {
                self.p.icon(gl, rect(r.x, r.y, r.h, r.h), (r.h * 0.44).min(17.0), self.c.on_accent);
            }
        }
        let s = self.spot(r, label, q, Act::Slide(slide));
        s.role = Role::Slider;
        s.glow = None;
        s.value = v;
    }
    /// Computes a compact segmented-control container width for `labels`, clamped to `max_w`.
    /// Uses equal column widths when labels are similar in length, and proportional widths when
    /// labels vary significantly (e.g. "Never" / "When in the way" / "Always").
    pub fn segments_fit_width(&self, labels: &[&str], max_w: f32) -> f32 {
        if labels.is_empty() || max_w <= 0.0 {
            return 0.0;
        }
        let gap = 3.0;
        let pad = 6.0; // 3.0 inset on each horizontal side
        let nat: Vec<f32> = labels.iter().map(|l| (self.p.measure(l, 12.5, 600) + 22.0).max(36.0)).collect();
        let min_nat = nat.iter().copied().fold(f32::MAX, f32::min);
        let max_nat = nat.iter().copied().fold(0.0f32, f32::max);
        let gaps = gap * labels.len().saturating_sub(1) as f32;
        let ideal = if max_nat <= min_nat * 1.35 { max_nat * labels.len() as f32 + gaps + pad } else { nat.iter().sum::<f32>() + gaps + pad };
        ideal.min(max_w)
    }
    pub fn segments(&mut self, r: Rect, items: &[(String, bool, Act)]) {
        if items.is_empty() {
            return;
        }
        let outer = (r.h / 2.0).min(12.0);
        self.p.fill(r, outer, self.c.well);
        let inner = r.inset(3.0, 3.0);
        let gap = 3.0;
        let n = items.len();
        let nat: Vec<f32> = items.iter().map(|(l, _, _)| (self.p.measure(l, 12.5, 600) + 22.0).max(36.0)).collect();
        let min_nat = nat.iter().copied().fold(f32::MAX, f32::min);
        let max_nat = nat.iter().copied().fold(0.0f32, f32::max);
        let cells: Vec<Rect> = if n == 1 || max_nat <= min_nat * 1.35 {
            inner.columns(n, gap)
        } else {
            let total_gap = gap * (n - 1) as f32;
            let avail = (inner.w - total_gap).max(0.0);
            let sum_nat = nat.iter().sum::<f32>().max(1.0);
            let widths: Vec<f32> = if avail >= sum_nat {
                let extra = (avail - sum_nat) / n as f32;
                nat.iter().map(|w| w + extra).collect()
            } else {
                let floor = (avail / n as f32).min(34.0);
                let rem = (avail - floor * n as f32).max(0.0);
                let excess: Vec<f32> = nat.iter().map(|w| (w - floor).max(0.0)).collect();
                let sum_excess: f32 = excess.iter().sum();
                if sum_excess > 0.0 {
                    excess.iter().map(|e| floor + rem * (e / sum_excess)).collect()
                } else {
                    vec![avail / n as f32; n]
                }
            };
            let mut x = inner.x;
            widths
                .into_iter()
                .enumerate()
                .map(|(i, w)| {
                    let cell_w = if i + 1 == n { (inner.right() - x).max(0.0) } else { w.max(0.0) };
                    let cell = rect(x, inner.y, cell_w, inner.h);
                    x += cell_w + gap;
                    cell
                })
                .collect()
        };
        let use_pill = self.composited_controls() && items.iter().any(|(_, on, _)| *on);
        let mut active_decl: Option<(Rect, f32)> = None;
        let mut seg_cells: Vec<SegmentCell> = if use_pill { Vec::with_capacity(n) } else { Vec::new() };
        for ((label, on, act), cell) in items.iter().zip(cells) {
            let inner_rad = cell.concentric(outer, 3.0);
            if use_pill {
                if *on {
                    active_decl = Some((cell, inner_rad));
                }
                seg_cells.push(SegmentCell { r: cell, label: label.clone(), on: *on });
            } else {
                if *on {
                    self.p.fill(cell, inner_rad, self.c.raised);
                    self.top_sheen(cell, inner_rad);
                }
                self.center(label, cell.inset(4.0, 0.0), 12.5, if *on { 600 } else { 400 }, if *on { self.c.text } else { self.c.dim });
            }
            let s = self.spot(cell, label, inner_rad, act.clone());
            s.role = Role::Radio(*on);
        }
        if let Some((active, radius)) = active_decl {
            let mut base = String::from("seg:");
            for (i, (label, _, _)) in items.iter().enumerate() {
                if i > 0 {
                    base.push('|');
                }
                let stripped: String = label.chars().filter(|c| !c.is_ascii_digit()).collect();
                for ch in stripped.trim_end().chars().take(12) {
                    base.push(ch);
                }
            }
            let prefix = format!("{base}#");
            let dup = self.out.segments.iter().filter(|d| d.key.starts_with(&prefix)).count();
            self.out.segments.push(SegmentDecl { key: format!("{prefix}{dup}"), r, active, radius, cells: seg_cells });
        }
    }
    pub fn field(&mut self, r: Rect, f: Field, placeholder: &str, glyph: Option<char>, size: f32) {
        let on = self.st.field == Some(f);
        self.p.fill(r, (r.h / 2.0).min(14.0), if on { self.c.raised } else { self.c.well });
        let mut a = r.inset(14.0, 0.0);
        if let Some(gl) = glyph {
            self.p.icon(gl, a.cut_left(18.0), 15.0, self.c.dim);
            a.cut_left(8.0);
        }
        let s = self.spot(r, placeholder, 14.0, Act::Field(f));
        s.role = Role::Field;
        s.glow = None;
        self.edit(a, f, placeholder, size);
    }
    /// The text of a field, its selection and caret.
    pub fn edit(&mut self, a: Rect, f: Field, placeholder: &str, size: f32) {
        self.st.track(crate::views::topic::EDIT);
        let empty = Default::default();
        let t = self.st.drafts.get(&f).unwrap_or(&empty);
        let on = self.st.field == Some(f);
        let secret = f == Field::WifiPassword;
        let preedit = if on && !secret { self.st.ime.as_ref().filter(|(field, s, _)| *field == f && !s.is_empty()).map(|(_, s, c)| (s.as_str(), *c)) } else { None };
        let shown = if secret {
            "•".repeat(t.len())
        } else if let Some((pre, _)) = preedit {
            let b = t.byte_of(t.caret);
            format!("{}{}{}", &t.text[..b], pre, &t.text[b..])
        } else {
            t.text.clone()
        };
        if shown.is_empty() {
            self.text(placeholder, a, size, 400, self.c.faint);
        }
        let measure_at = |at: usize| {
            if secret {
                let s = "•".repeat(at.min(t.len()));
                self.p.shared().measure(&s, size, 400, None).0
            } else {
                self.p.shared().measure(t.before_str(at), size, 400, None).0
            }
        };
        let pre_l = measure_at(t.caret);
        let pre_w = preedit.map_or(0.0, |(pre, _)| self.p.shared().measure(pre, size, 400, None).0);
        let caret = match preedit {
            Some((pre, c_chars)) => {
                let b_pre: String = pre.chars().take(c_chars).collect();
                pre_l + self.p.shared().measure(&b_pre, size, 400, None).0
            }
            None => pre_l,
        };
        let marked = t.selection();
        let marked = (marked.0 != marked.1 && preedit.is_none()).then(|| (measure_at(marked.0), measure_at(marked.1)));
        // Keep the caret in view.
        let shift = (caret - a.w + 4.0).max(0.0);
        self.out.edits.push((f, rect(a.x - shift, a.y, a.w + shift, a.h), size));
        if self.p.sees(a) {
            self.p.clip(a.inset(-1.0, 0.0));
            if let Some((l, r)) = marked.filter(|_| on) {
                self.p.fill(rect(a.x + l - shift, a.cy() - size * 0.75, r - l, size * 1.5), 4.0, self.c.accent.alpha(0.35));
            }
            if preedit.is_some() && pre_w > 0.0 {
                self.p.fill(rect(a.x + pre_l - shift, a.cy() + size * 0.58, pre_w, 1.5), 0.75, self.c.accent);
            }
            if !shown.is_empty() {
                self.text(&shown, rect(a.x - shift, a.y, a.w + shift + 1000.0, a.h), size, 400, self.c.text);
            }
            self.p.unclip();
        }
        if on {
            self.out.caret = Some(rect(a.x + caret - shift, a.cy() - size * 0.7, 1.6, size * 1.4));
        }
    }
    /// Draw an app or file picture, or its first letter until it arrives.
    pub fn picture(&self, i: &IconRef, r: Rect) {
        // Out of sight there is no need to load anything either.
        if !self.p.sees(r) {
            return;
        }
        match i {
            IconRef::Glyph(gl) => self.p.icon(*gl, r, r.h * 0.56, self.c.text),
            IconRef::Swatch(col) => {
                let s = r.inset(2.0, 2.0);
                let q = (s.h * 0.28).min(8.0);
                self.p.fill(s, q, *col);
                self.p.stroke(s, q, 1.0, self.c.rim);
            }
            IconRef::App(k) | IconRef::File(k) => match self.st.icon(k) {
                Some(b) => self.p.image_fit(&b, r, 1.0),
                None => letter(self.p, &self.c, &self.st.app_name(k), r),
            },
        }
    }
    /// Who a notification is from: their picture with the app in the corner, or just the app.
    pub fn sender(&self, n: &sheen_platform::notify::Note, r: Rect) {
        let app = if n.aumid.is_empty() { IconRef::Glyph(g::BELL) } else { IconRef::App(self.st.sender(n)) };
        match n.face.as_ref().filter(|_| self.p.sees(r)).and_then(|f| Some((self.st.icon(&format!("{}{}", crate::icons::FACE, f.path))?, f.round))) {
            Some((b, round)) => {
                self.p.image(&b, r, if round { r.h / 2.0 } else { r.h * 0.26 }, 1.0);
                if !n.aumid.is_empty() {
                    let s = (r.h * 0.5).round();
                    self.picture(&app, rect(r.right() - s + 3.0, r.bottom() - s + 3.0, s, s));
                }
            }
            None => self.picture(&app, r),
        }
    }
    pub fn empty(&self, r: Rect, glyph: char, title: &str, sub: &str) {
        let a = r.center(r.w - 40.0, 78.0);
        self.p.icon(glyph, rect(a.x, a.y, a.w, 26.0), 22.0, self.c.faint);
        self.center(title, rect(a.x, a.y + 32.0, a.w, 20.0), 13.0, 600, self.c.dim);
        self.center(sub, rect(a.x, a.y + 52.0, a.w, 18.0), 12.0, 400, self.c.faint);
    }
}

pub fn letter(p: &Painter, c: &Palette, name: &str, r: Rect) {
    p.fill(r, r.h * 0.26, c.track);
    let l: String = name.chars().next().unwrap_or('?').to_uppercase().collect();
    p.text(&l, r, Ui::style(r.h * 0.5, 600, c.dim, Align::Center));
}

pub fn draw_sprite(p: &Painter, c: &Palette, d: &Drawn, r: Rect) {
    match d {
        Drawn::Icon(b, o) => p.image_fit(b, r, *o),
        Drawn::Letter(n) => letter(p, c, n, r),
        Drawn::Dot(col) => p.fill(r, r.h / 2.0, *col),
        Drawn::Badged(d, b) => {
            draw_sprite(p, c, d, r);
            let s = (r.w * 0.56).round();
            p.image_fit(b, rect(r.right() - s, r.bottom() - s, s, s), 1.0);
        }
        // Four drops around a point.
        Drawn::Mark => {
            for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let s = r.h * 0.285;
                let q = rect(r.cx() + if dx < 0.0 { -s - 1.0 } else { 1.0 }, r.cy() + if dy < 0.0 { -s - 1.0 } else { 1.0 }, s, s);
                p.fill(q, s * 0.38, if dx * dy > 0.0 { c.accent } else { c.accent.mix(c.text, 0.55) });
            }
        }
    }
}

/// `1,5 GB` style, short.
pub fn bytes(n: u64) -> String {
    let n = n as f64;
    let (v, u) = match n {
        n if n >= 1e12 => (n / 1099511627776.0, "TB"),
        n if n >= 1e9 => (n / 1073741824.0, "GB"),
        n if n >= 1e6 => (n / 1048576.0, "MB"),
        _ => (n / 1024.0, "KB"),
    };
    let s = if v >= 100.0 || u == "KB" { format!("{v:.0}") } else { format!("{v:.1}") };
    format!("{} {u}", if sheen_core::i18n::polish() { s.replace('.', ",") } else { s })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concentric_and_density_scale_match_spec() {
        assert_eq!(concentric(28.0, 12.0), 16.0);
        assert_eq!(concentric(12.0, 3.0), 9.0);
        assert_eq!(concentric(8.0, 6.0), 4.0);
        assert_eq!(concentric(0.0, 4.0), 0.0);

        let look = sheen_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false, accent: None, text: 1.0, contrast: None };
        let mut st = State::new(Default::default(), look);
        st.cfg.look.density = Density::Compact;
        assert_eq!(density_scale(&st), 0.88);
        st.cfg.look.density = Density::Balanced;
        assert_eq!(density_scale(&st), 1.0);
        st.cfg.look.density = Density::Spacious;
        assert_eq!(density_scale(&st), 1.12);
    }

    #[test]
    fn segments_fit_and_proportional_layout_never_overlap_or_overflow() {
        std::thread::spawn(|| {
            use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT};
            let opts = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
            let _dq = unsafe { CreateDispatcherQueueController(opts) }.expect("dq");
            let gfx = sheen_compose::Gfx::new().expect("gfx");
            let look = sheen_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false, accent: None, text: 1.0, contrast: None };
            let st = State::new(Default::default(), look);
            let ctx = Ctx { apps: 4, monitor: 1, w: 1280.0, h: 800.0 };

            gfx.offscreen(640, 200, 1.0, |p| {
                let mut ui = Ui::new(p, &st, ctx);
                // Mixed-length items ("Hide by itself") use proportional sizing.
                let labels = ["Never", "When in the way", "Always"];
                let fit_w = ui.segments_fit_width(&labels, 360.0);
                let equal_bloated = (ui.p.measure("When in the way", 12.5, 600) + 26.0) * 3.0;
                assert!(fit_w < equal_bloated - 40.0, "proportional width {fit_w} should beat bloated equal width {equal_bloated}");
                let box_r = rect(200.0, 20.0, fit_w, 34.0);
                let items: Vec<_> = labels.iter().enumerate().map(|(i, l)| (l.to_string(), i == 0, Act::None)).collect();
                ui.segments(box_r, &items);
                assert_eq!(ui.out.spots.len(), 3);
                let [s0, s1, s2] = [&ui.out.spots[0].r, &ui.out.spots[1].r, &ui.out.spots[2].r];
                assert!(s1.w > s0.w && s1.w > s2.w, "middle label should get proportionally more width: {s0:?}, {s1:?}, {s2:?}");
                assert!(s0.x >= box_r.x + 2.5 && s2.right() <= box_r.right() - 2.5);
                assert!(s0.right() <= s1.x + 0.5 && s1.right() <= s2.x + 0.5);

                // Uniform-length items stay equal width.
                let from = ui.out.spots.len();
                let eq_r = rect(20.0, 80.0, 240.0, 34.0);
                let eq_items = vec![("4 s".into(), true, Act::None), ("6 s".into(), false, Act::None), ("10 s".into(), false, Act::None), ("20 s".into(), false, Act::None)];
                ui.segments(eq_r, &eq_items);
                let cells: Vec<Rect> = ui.out.spots[from..].iter().map(|s| s.r).collect();
                assert_eq!(cells.len(), 4);
                for pair in cells.windows(2) {
                    assert!((pair[0].w - pair[1].w).abs() < 1.0, "uniform items should stay equal width: {:?}", cells);
                    assert!(pair[0].right() <= pair[1].x + 0.5);
                }
            })
            .expect("offscreen");
        })
        .join()
        .expect("ui segments test panicked");
    }

    #[test]
    fn non_composited_static_rendering_safety_and_composited_decls() {
        std::thread::spawn(|| {
            use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT};
            let opts = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
            let _dq = unsafe { CreateDispatcherQueueController(opts) }.expect("dq");
            let gfx = sheen_compose::Gfx::new().expect("gfx");
            let look = sheen_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false, accent: None, text: 1.0, contrast: None };
            let mut st = State::new(Default::default(), look);
            let ctx = Ctx { apps: 4, monitor: 1, w: 1280.0, h: 800.0 };
            let seg_items = vec![("Calm".into(), true, Act::None), ("Crisp".into(), false, Act::None)];

            // 1. Default Ui::new has composited == false (matches --render static path):
            //    must paint static pixels and emit ZERO compositor control/odometer decls.
            let static_px = gfx
                .offscreen(360, 220, 1.0, |p| {
                    let mut ui = Ui::new(p, &st, ctx);
                    assert!(!ui.composited);
                    ui.toggle(rect(10.0, 10.0, 300.0, 36.0), 8.0, 12.0, true, "Sample toggle", Act::None);
                    ui.segments(rect(10.0, 56.0, 200.0, 34.0), &seg_items);
                    ui.slider(rect(10.0, 102.0, 260.0, 36.0), 0.6, Some(g::SUN), "Brightness", Slide::Volume);
                    ui.odometer("bar:clock", "14:32", rect(10.0, 152.0, 80.0, 24.0), Ui::style(14.0, 600, ui.c.text, Align::Left));
                    assert!(ui.out.toggles.is_empty());
                    assert!(ui.out.segments.is_empty());
                    assert!(ui.out.sliders.is_empty());
                    assert!(ui.out.odometers.is_empty());
                })
                .expect("static offscreen");
            assert!(static_px.as_chunks::<4>().0.iter().any(|c| c[3] > 0), "static render must paint pixels");

            // 2. When composited == true (Page/Body path), decls are emitted with unique stable keys.
            gfx.offscreen(360, 220, 1.0, |p| {
                let mut ui = Ui::new(p, &st, ctx);
                ui.composited = true;
                ui.toggle(rect(10.0, 10.0, 300.0, 36.0), 8.0, 12.0, true, "Dup", Act::None);
                ui.toggle(rect(10.0, 50.0, 300.0, 36.0), 8.0, 12.0, false, "Dup", Act::None);
                ui.segments(rect(10.0, 96.0, 200.0, 34.0), &seg_items);
                ui.slider(rect(10.0, 138.0, 260.0, 36.0), 0.6, Some(g::SUN), "Brightness", Slide::Volume);
                ui.odometer("bar:clock", "14:32", rect(10.0, 182.0, 80.0, 24.0), Ui::style(14.0, 600, ui.c.text, Align::Left));
                assert_eq!(ui.out.toggles.len(), 2);
                assert_ne!(ui.out.toggles[0].key, ui.out.toggles[1].key);
                assert_eq!(ui.out.segments.len(), 1);
                assert_eq!(ui.out.segments[0].r, rect(10.0, 96.0, 200.0, 34.0));
                assert_eq!(ui.out.segments[0].cells.len(), 2);
                assert_eq!(ui.out.segments[0].cells[0].label, "Calm");
                assert!(ui.out.segments[0].cells[0].on);
                assert!(!ui.out.segments[0].cells[1].on);
                assert_eq!(ui.out.sliders.len(), 1);
                assert_eq!(ui.out.sliders[0].glyph, Some(g::SUN));
                assert_eq!(ui.out.odometers.len(), 1);
                assert_eq!(ui.out.odometers[0].text, "14:32");

                // Badge-stripped segment keys stay identical across badge count 0 <-> >0, and
                // toggle_keyed keeps identity stable across dynamic labels.
                let tabs_zero = vec![("Stash".into(), true, Act::None), ("To do".into(), false, Act::None), ("Notifications".into(), false, Act::None)];
                let tabs_badge = vec![("Stash".into(), false, Act::None), ("To do  3".into(), true, Act::None), ("Notifications  12".into(), false, Act::None)];
                let mut ui_a = Ui::new(ui.p, &st, ctx);
                ui_a.composited = true;
                ui_a.segments(rect(10.0, 96.0, 280.0, 34.0), &tabs_zero);
                ui_a.toggle_keyed("mic", rect(10.0, 10.0, 300.0, 36.0), 8.0, 12.0, false, "Mute mic", Act::None);
                let key_a = ui_a.out.segments[0].key.clone();
                let tkey_a = ui_a.out.toggles[0].key.clone();

                let mut ui_b = Ui::new(ui_a.p, &st, ctx);
                ui_b.composited = true;
                ui_b.segments(rect(10.0, 96.0, 280.0, 34.0), &tabs_badge);
                ui_b.toggle_keyed("mic", rect(10.0, 10.0, 300.0, 36.0), 8.0, 12.0, true, "Mic muted", Act::None);
                assert_eq!(key_a, ui_b.out.segments[0].key, "badge count 0 <-> >0 must not change SegmentDecl key");
                assert_eq!(tkey_a, ui_b.out.toggles[0].key, "toggle_keyed must keep stable key across label change");
            })
            .expect("composited offscreen");

            // 3. instant_reduced == true with Windows animations ON still keeps composited controls active;
            //    odometer == false still disables odometer decls.
            st.cfg.look.instant_reduced = true;
            st.cfg.look.odometer = false;
            st.look.animations = true;
            gfx.offscreen(360, 220, 1.0, |p| {
                let mut ui = Ui::new(p, &st, ctx);
                ui.composited = true;
                ui.toggle(rect(10.0, 10.0, 300.0, 36.0), 8.0, 12.0, true, "Sample toggle", Act::None);
                ui.segments(rect(10.0, 56.0, 200.0, 34.0), &seg_items);
                ui.slider(rect(10.0, 102.0, 260.0, 36.0), 0.6, Some(g::SUN), "Brightness", Slide::Volume);
                ui.odometer("bar:clock", "14:32", rect(10.0, 152.0, 80.0, 24.0), Ui::style(14.0, 600, ui.c.text, Align::Left));
                assert_eq!(ui.out.toggles.len(), 1, "instant_reduced must not disable composited toggles when animations=true");
                assert_eq!(ui.out.segments.len(), 1, "instant_reduced must not disable composited segments when animations=true");
                assert_eq!(ui.out.sliders.len(), 1, "instant_reduced must not disable composited sliders when animations=true");
                assert!(ui.out.odometers.is_empty());
            })
            .expect("instant reduced with animations=true offscreen");

            // 4. instant_reduced == true with Windows animations OFF disables composited control decls.
            st.look.animations = false;
            gfx.offscreen(360, 220, 1.0, |p| {
                let mut ui = Ui::new(p, &st, ctx);
                ui.composited = true;
                ui.toggle(rect(10.0, 10.0, 300.0, 36.0), 8.0, 12.0, true, "Sample toggle", Act::None);
                ui.segments(rect(10.0, 56.0, 200.0, 34.0), &seg_items);
                ui.slider(rect(10.0, 102.0, 260.0, 36.0), 0.6, Some(g::SUN), "Brightness", Slide::Volume);
                ui.odometer("bar:clock", "14:32", rect(10.0, 152.0, 80.0, 24.0), Ui::style(14.0, 600, ui.c.text, Align::Left));
                assert!(ui.out.toggles.is_empty(), "instant_reduced with animations=false must disable composited toggles");
                assert!(ui.out.segments.is_empty(), "instant_reduced with animations=false must disable composited segments");
                assert!(ui.out.sliders.is_empty(), "instant_reduced with animations=false must disable composited sliders");
                assert!(ui.out.odometers.is_empty());
            })
            .expect("instant reduced with animations=false offscreen");
        })
        .join()
        .expect("composited ui test panicked");
    }
}
