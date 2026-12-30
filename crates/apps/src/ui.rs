//! A small immediate interface: whatever is drawn also says what happens to it. Only what moves is remembered.
use crate::canvas::{Align, Canvas, Text};
use sheen_core::edit::{Move, TextBox};
use sheen_core::i18n::tr;
use sheen_shapes::color::{Color, Palette};
use sheen_shapes::{rect, Rect};
use std::collections::HashMap;

pub mod g {
    pub const BACK: char = '\u{E72B}';
    pub const FORWARD: char = '\u{E72A}';
    pub const UP: char = '\u{E74A}';
    pub const REFRESH: char = '\u{E72C}';
    pub const SEARCH: char = '\u{E721}';
    pub const HOME: char = '\u{E80F}';
    pub const FOLDER: char = '\u{E8B7}';
    pub const NEW_FOLDER: char = '\u{E8F4}';
    pub const FILE: char = '\u{E8A5}';
    pub const CUT: char = '\u{E8C6}';
    pub const COPY: char = '\u{E8C8}';
    pub const PASTE: char = '\u{E77F}';
    pub const RENAME: char = '\u{E8AC}';
    pub const DELETE: char = '\u{E74D}';
    pub const SORT: char = '\u{E8CB}';
    pub const LIST: char = '\u{E8FD}';
    pub const GRID: char = '\u{F0E2}';
    pub const PANE: char = '\u{E90D}';
    pub const PC: char = '\u{E977}';
    pub const DRIVE: char = '\u{EDA2}';
    pub const USB: char = '\u{E88E}';
    pub const DISC: char = '\u{E958}';
    pub const DOWNLOAD: char = '\u{E896}';
    pub const PICTURES: char = '\u{E8B9}';
    pub const MUSIC: char = '\u{E8D6}';
    pub const VIDEO: char = '\u{E8B2}';
    pub const DESKTOP: char = '\u{E7F4}';
    pub const PHONE: char = '\u{E8EA}';
    pub const PIN: char = '\u{E718}';
    pub const UNPIN: char = '\u{E77A}';
    pub const MORE: char = '\u{E712}';
    pub const RIGHT: char = '\u{E76C}';
    pub const DOWN: char = '\u{E70D}';
    pub const UPWARD: char = '\u{E70E}';
    pub const CLOSE: char = '\u{E711}';
    pub const ADD: char = '\u{E710}';
    pub const CHECK: char = '\u{E73E}';
    pub const WINDOW: char = '\u{E8A7}';
    pub const INFO: char = '\u{E946}';
    pub const TERMINAL: char = '\u{E756}';
    pub const ZIP: char = '\u{F012}';
    pub const UNDO: char = '\u{E7A7}';
    pub const EYE: char = '\u{E7B3}';
    pub const LINK: char = '\u{E71B}';
    pub const NETWORK: char = '\u{E968}';
    pub const STOP: char = '\u{E71A}';
    pub const PLAY: char = '\u{E768}';
    pub const PLAY_ON: char = '\u{F5B0}';
    pub const PAUSE: char = '\u{F8AE}';
    pub const LAYERS: char = '\u{E81E}';
    pub const FILE_TEXT: char = '\u{E8A5}';
    pub const LINES: char = '\u{E8E4}';
    pub const CODE: char = '\u{E943}';
    pub const LETTERS: char = '\u{E8D2}';
    pub const MUTE: char = '\u{E74F}';
    pub const SOUND: char = '\u{E767}';
    pub const SHIELD: char = '\u{EA18}';
    pub const SPEED: char = '\u{EC4A}';
    pub const CPU: char = '\u{E950}';
    pub const MEMORY: char = '\u{EEA0}';
    pub const APPS: char = '\u{E71D}';
    pub const SERVICE: char = '\u{E713}';
    pub const POWER: char = '\u{E7E8}';
    pub const LEAF: char = '\u{EC0A}';
    pub const GLOBE: char = '\u{E774}';
    pub const CLOUD: char = '\u{E753}';
    pub const CLOCK: char = '\u{E81C}';
    pub const WARN: char = '\u{E7BA}';
    pub const MIN: char = '\u{E921}';
    pub const MAX: char = '\u{E922}';
    pub const RESTORE: char = '\u{E923}';
    pub const SHUT: char = '\u{E8BB}';
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    Enter,
    Escape,
    Tab,
    Back,
    Delete,
    Space,
    Menu,
    F(u8),
    /// A letter or digit pressed together with Ctrl or Alt.
    Char(char),
}

/// What happened since the last frame.
#[derive(Clone, Debug, Default)]
pub struct Input {
    pub mouse: (f32, f32),
    pub inside: bool,
    /// Left, right, middle.
    pub press: [bool; 3],
    pub release: [bool; 3],
    pub down: [bool; 3],
    pub double: bool,
    /// Mouse buttons on the side: -1 back, 1 forward.
    pub side: i32,
    /// Notches, away from the user is positive.
    pub wheel: f32,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub keys: Vec<Key>,
    pub text: String,
    /// Seconds.
    pub now: f64,
    pub dt: f32,
    pub focused: bool,
    /// Something was copied elsewhere and Ctrl+V was pressed in a field.
    pub pasted: Option<String>,
    pub maximized: bool,
    /// Something is dragged over the window from anywhere.
    pub dragged: bool,
    /// Active IME composition preedit string, caret (chars inside preedit), and committed text.
    pub ime_preedit: Option<String>,
    pub ime_caret: usize,
    pub ime_commit: Option<String>,
    pub ctrl_z: bool,
    pub ctrl_y: bool,
    /// Windows, or the settings, say that nothing should move.
    pub still: bool,
    /// What the preview plays, and how far it is.
    pub film: Option<crate::films::Playing>,
    /// Somebody hears this window instead of seeing it, so things have to say what they are.
    pub heard: bool,
    /// What they want of one of them.
    pub poke: Option<(u64, Poke)>,
}
/// What a thing is to somebody who does not see it, and how it stands.
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Button,
    Toggle(bool),
    Tab(bool),
    /// One of a list, and whether it is chosen.
    Item(bool),
    Text,
    /// From 0 to 1.
    Slider(f32),
    Field(String),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Said {
    pub id: u64,
    pub part: Part,
    pub name: String,
    pub r: Rect,
    /// The keyboard is here.
    pub focus: bool,
    /// The how manieth of how many.
    pub of: Option<(usize, usize)>,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Poke {
    Press,
    Focus,
    Value(f32),
    Text(String),
}
impl Input {
    /// What happened once must not happen again in the next frame.
    pub fn settle(&mut self) {
        (self.press, self.release, self.double, self.side, self.wheel) = ([false; 3], [false; 3], false, 0, 0.0);
        self.keys.clear();
        self.text.clear();
        self.pasted = None;
        self.ime_commit = None;
        self.poke = None;
        self.ctrl_z = false;
        self.ctrl_y = false;
    }
    pub fn key(&self, k: Key) -> bool {
        self.keys.contains(&k)
    }
    pub fn plain(&self) -> bool {
        self.ctrl == self.alt
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Cursor {
    #[default]
    Arrow,
    Text,
    Sideways,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    Minimize,
    Maximize,
    Close,
    /// Text for the clipboard, out of a field.
    Copy(String),
    /// A field wants what is on the clipboard.
    Paste,
}

#[derive(Default)]
pub struct Memory {
    moving: HashMap<u64, (f32, f64)>,
    pub active: Option<u64>,
    pub focus: Option<u64>,
    pub boxes: HashMap<u64, TextBox>,
    slides: HashMap<u64, f32>,
    /// Which thing the pointer rests on, and since when.
    rest: Option<(u64, f64)>,
    typed_at: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tactile {
    Click,
    ToggleOn,
    ToggleOff,
}

/// What the host has to know after a frame.
#[derive(Default)]
pub struct Out {
    /// Something still moves: draw again at once.
    pub moving: bool,
    /// Draw again then, in seconds.
    pub at: Option<f64>,
    pub cursor: Cursor,
    /// Where the window can be dragged by, minus what lies on it.
    pub caption: Vec<Rect>,
    pub solid: Vec<Rect>,
    pub maximize: Option<Rect>,
    pub cmds: Vec<Cmd>,
    pub ime_rect: Option<Rect>,
    pub tactile: Option<Tactile>,
    pub film: Option<crate::films::Screen>,
    /// Everything there is to hear, in the order it is drawn. Only if somebody listens.
    pub said: Vec<Said>,
    /// Something to be said at once.
    pub aloud: Option<String>,
    tip: Option<(Rect, String)>,
}

pub struct Ui<'a> {
    pub c: &'a mut dyn Canvas,
    pub i: &'a Input,
    pub m: &'a mut Memory,
    pub p: &'a Palette,
    pub size: (f32, f32),
    pub scale: f32,
    pub out: Out,
    /// False for everything below an open menu or sheet.
    pub live: bool,
    clips: Vec<Rect>,
}

/// A number for a thing, from its name and place in a list.
pub fn id(name: &str) -> u64 {
    name.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}
pub fn nth(id: u64, n: usize) -> u64 {
    (id ^ (n as u64 + 1)).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(17)
}
/// How round the corners of a window are. Windows itself rounds them like this.
pub const WINDOW: f32 = 8.0;
pub fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hit {
    pub over: bool,
    pub held: bool,
    pub click: bool,
    pub right: bool,
    pub middle: bool,
    pub double: bool,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Typed {
    pub changed: bool,
    pub enter: bool,
    pub escape: bool,
}

impl<'a> Ui<'a> {
    pub fn new(c: &'a mut dyn Canvas, i: &'a Input, m: &'a mut Memory, p: &'a Palette, size: (f32, f32)) -> Self {
        Ui { c, i, m, p, size, scale: 1.0, out: Out::default(), live: true, clips: vec![] }
    }
    pub fn with_scale(mut self, scale: f32) -> Self {
        self.scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
        self
    }

    // Motion.

    /// A number on its way to `to`; `speed` is how many times a second it gets most of the way there.
    pub fn go(&mut self, id: u64, to: f32, speed: f32) -> f32 {
        let now = self.i.now;
        let e = self.m.moving.entry(id).or_insert((to, now));
        if self.i.still {
            *e = (to, now);
            return to;
        }
        let dt = (now - e.1).clamp(0.0, 0.05) as f32;
        e.0 += (to - e.0) * (1.0 - (-dt * speed).exp());
        e.1 = now;
        if (e.0 - to).abs() < 0.002 * to.abs().max(1.0) {
            e.0 = to;
        } else {
            self.out.moving = true;
        }
        e.0
    }
    pub fn jump(&mut self, id: u64, to: f32) {
        self.m.moving.insert(id, (to, self.i.now));
    }
    /// 0 to 1 in `secs` since `from`, eased.
    pub fn since(&mut self, from: f64, secs: f64) -> f32 {
        let t = if self.i.still { 1.0 } else { ((self.i.now - from) / secs) as f32 };
        if t < 1.0 {
            self.out.moving = true;
        }
        ease(t)
    }
    pub fn again(&mut self, at: f64) {
        self.out.at = Some(self.out.at.map_or(at, |a| a.min(at)));
    }
    /// Forget what has not been seen for a while.
    pub fn sweep(&mut self) {
        let now = self.i.now;
        if self.m.moving.len() > 3000 {
            self.m.moving.retain(|_, v| now - v.1 < 5.0);
        }
    }

    // The pointer.

    pub fn clip(&mut self, r: Rect) {
        let s = self.clips.last().copied().unwrap_or(rect(0.0, 0.0, self.size.0, self.size.1));
        let (x, y) = (s.x.max(r.x), s.y.max(r.y));
        self.clips.push(rect(x, y, (s.right().min(r.right()) - x).max(0.0), (s.bottom().min(r.bottom()) - y).max(0.0)));
        self.c.clip(r);
    }
    pub fn unclip(&mut self) {
        self.clips.pop();
        self.c.unclip();
    }
    pub fn over(&self, r: Rect) -> bool {
        let (x, y) = self.i.mouse;
        self.live && self.i.inside && r.contains(x, y) && self.clips.last().is_none_or(|c| c.contains(x, y))
    }
    pub fn hit(&mut self, id: u64, r: Rect) -> Hit {
        let over = self.over(r) && self.m.active.is_none_or(|a| a == id);
        if over && self.i.press[0] {
            self.m.active = Some(id);
        }
        let mine = self.m.active == Some(id);
        let click = mine && over && self.i.release[0] || matches!(self.poked(id), Some(Poke::Press));
        if mine && !self.i.down[0] {
            self.m.active = None;
        }
        let right = over && self.i.release[1];
        let middle = over && self.i.release[2];
        if (click || right || middle) && self.out.tactile.is_none() {
            self.out.tactile = Some(Tactile::Click);
        }
        self.solid(r, over);
        Hit { over, held: mine && over && self.i.down[0], click, right, middle, double: over && self.i.double }
    }
    /// Say what is here to somebody who does not see it. The name is only made if anybody listens.
    pub fn part(&mut self, id: u64, r: Rect, part: Part, name: impl FnOnce() -> String) {
        self.part_of(id, r, part, name, false, None);
    }
    pub fn part_of(&mut self, id: u64, r: Rect, part: Part, name: impl FnOnce() -> String, focus: bool, of: Option<(usize, usize)>) {
        if !self.i.heard || !self.live {
            return;
        }
        let s = self.clips.last().copied().unwrap_or(rect(0.0, 0.0, self.size.0, self.size.1));
        let (x, y) = (s.x.max(r.x), s.y.max(r.y));
        let r = rect(x, y, s.right().min(r.right()) - x, s.bottom().min(r.bottom()) - y);
        if r.w > 0.0 && r.h > 0.0 {
            self.out.said.push(Said { id, part, name: name(), r, focus, of });
        }
    }
    /// What somebody who does not see the window wants of this.
    pub fn poked(&self, id: u64) -> Option<&Poke> {
        self.i.poke.as_ref().filter(|p| self.live && p.0 == id).map(|p| &p.1)
    }
    /// The window cannot be dragged by this. What lies in the title bar says so before the pointer is there.
    fn solid(&mut self, r: Rect, over: bool) {
        if over || self.clips.is_empty() && self.out.caption.iter().any(|c| r.y < c.bottom()) {
            self.out.solid.push(r);
        }
    }
    /// Words for a thing the pointer rests on.
    pub fn tip(&mut self, id: u64, r: Rect, over: bool, s: &str) {
        if !over || s.is_empty() || self.i.down[0] {
            if self.m.rest.is_some_and(|x| x.0 == id) {
                self.m.rest = None;
            }
            return;
        }
        let since = match self.m.rest {
            Some((i, t)) if i == id => t,
            _ => {
                self.m.rest = Some((id, self.i.now));
                self.i.now
            }
        };
        if self.i.now - since >= 0.55 {
            self.out.tip = Some((r, s.into()));
        } else {
            self.again(since + 0.56);
        }
    }

    // Things to draw with.

    pub fn say(&mut self, s: &str, r: Rect, size: f32, weight: u16, color: Color) {
        self.c.text(s, r, Text { size, weight, color, align: Align::Left });
    }
    pub fn say_mid(&mut self, s: &str, r: Rect, size: f32, weight: u16, color: Color) {
        self.c.text(s, r, Text { size, weight, color, align: Align::Center });
    }
    pub fn say_right(&mut self, s: &str, r: Rect, size: f32, weight: u16, color: Color) {
        self.c.text(s, r, Text { size, weight, color, align: Align::Right });
    }
    pub fn width(&self, s: &str, size: f32, weight: u16) -> f32 {
        self.c.measure(s, size, weight)
    }
    /// The window itself, made like the glass of the bar: light in the upper and lower border, light at the pointer,
    /// and the cut edge around it.
    pub fn glass(&mut self) {
        let r = rect(0.0, 0.0, self.size.0, self.size.1);
        let q = if self.i.maximized { 0.0 } else { WINDOW };
        let white = |a: f32| Color::WHITE.alpha(a);
        let (up, low) = if self.p.dark { (0.105, 0.040) } else { (0.42, 0.16) };
        self.c.gradient(rect(0.0, 0.0, r.w, 20.0), q, &[(0.0, white(up)), (0.35, white(up * 0.38)), (1.0, white(0.0))], false);
        self.c.gradient(rect(0.0, r.h - 12.0, r.w, 12.0), q, &[(0.0, white(0.0)), (0.6, white(low * 0.35)), (1.0, white(low))], false);
        if self.i.inside {
            let c = self.p.spark().alpha(if self.p.dark { 0.085 } else { 0.30 } * self.p.lit);
            self.c.light(r, q, self.i.mouse, 300.0, c, 0.0);
        }
        if !self.i.maximized {
            self.c.rim(r, q, 1.0, &self.p.edge());
            self.lit(r, q, 0.9);
        }
    }
    /// Physical-pixel-snapped 1 px inner top specular sheen clipped cleanly inside the card corner inset.
    pub fn top_sheen(&mut self, r: Rect, radius: f32) {
        if r.w <= 2.0 || r.h <= 2.0 {
            return;
        }
        let s = if self.scale.is_finite() && self.scale > 0.0 { self.scale } else { 1.0 };
        let px = 1.0 / s;
        let snap = |v: f32| (v * s).round() / s;
        let x0 = snap(r.x);
        let y0 = snap(r.y);
        let w = (snap(r.right()) - x0).max(px);
        let sheen = Color::WHITE.alpha(if self.p.dark { 0.085 } else { 0.62 });
        let rad = radius.clamp(0.0, (w * 0.5).min(r.h * 0.5));
        let band_h = if rad > 1.0 { (rad * 0.42).max(px * 1.5).min(r.h) } else { px.min(r.h) };
        self.clip(rect(x0, y0, w, band_h));
        if rad > 1.0 {
            self.c.stroke(rect(x0, y0, w, r.h), rad, px, sheen);
        } else {
            self.c.fill(rect(x0, y0, w, px), 0.0, sheen);
        }
        self.unclip();
    }
    /// The same plate that everything in the panels of the bar lies on.
    pub fn card(&mut self, r: Rect, radius: f32) {
        self.c.fill(r, radius, self.p.card);
        self.top_sheen(r, radius);
        self.lit(r, radius, 0.4);
    }
    pub fn lit(&mut self, r: Rect, radius: f32, strength: f32) {
        if self.i.inside && self.p.lit > 0.0 {
            self.c.light(r, radius, self.i.mouse, 210.0, self.p.spark().alpha(strength * self.p.lit), 1.0);
        }
    }
    /// Something that lies above the rest: a shadow, a body, an edge.
    pub fn float(&mut self, r: Rect, radius: f32) {
        self.c.shadow(r, radius, self.p.dark);
        let s = self.p.solid;
        self.c.fill(r, radius, s.alpha(0.985));
        let up = if self.p.dark { 0.055 } else { 0.5 };
        self.c.gradient(rect(r.x, r.y, r.w, r.h.min(56.0)), radius, &[(0.0, Color::WHITE.alpha(up)), (1.0, Color::WHITE.alpha(0.0))], false);
        self.c.stroke(r, radius, 1.0, Color::WHITE.alpha(if self.p.dark { 0.13 } else { 0.8 }));
        self.lit(r, radius, 0.8);
    }
    /// The highlight under the pointer.
    pub fn glow(&mut self, id: u64, r: Rect, radius: f32, h: Hit, on: bool) {
        let to = if on { 1.0 } else { 0.0 }
            + if h.held {
                0.9
            } else if h.over {
                0.6
            } else {
                0.0
            };
        let a = self.go(id, to, 22.0);
        if a > 0.004 {
            let c = self.p.glow;
            self.c.fill(r, radius, c.alpha(c.a * 1.35 * a));
            if on {
                self.top_sheen(r, radius);
            }
        }
    }
    pub fn icon_button(&mut self, name: &str, r: Rect, glyph: char, tip: &str, on: bool) -> bool {
        let i = id(name);
        if !on {
            self.c.icon(glyph, r, 15.0, self.p.faint.alpha(self.p.faint.a * 0.55));
            return false;
        }
        let h = self.hit(i, r);
        self.glow(i, r, 9.0, h, false);
        let squeeze = self.go(nth(i, 1), if h.held { 0.88 } else { 1.0 }, 30.0);
        self.c.icon(glyph, r, 15.0 * squeeze, if h.over { self.p.text } else { self.p.text.alpha(0.82) });
        self.tip(i, r, h.over, tip);
        self.part(i, r, Part::Button, || tip.into());
        h.click
    }
    /// A button with a word. The strong one is what Enter does.
    pub fn button(&mut self, name: &str, r: Rect, label: &str, strong: bool, on: bool) -> bool {
        let i = id(name);
        let h = if on { self.hit(i, r) } else { Hit::default() };
        let o = self.go(nth(i, 1), h.over as u8 as f32, 20.0);
        let k = self.go(nth(i, 2), if h.held { 0.96 } else { 1.0 }, 30.0);
        let b = r.center(r.w * k, r.h * k);
        let (fill, text) = match (strong, on) {
            (true, true) => (self.p.accent.mix(Color::WHITE, 0.12 * o), self.p.on_accent),
            (_, true) => (self.p.raised.alpha(self.p.raised.a * (0.8 + 0.4 * o)), self.p.text),
            _ => (self.p.raised.alpha(self.p.raised.a * 0.5), self.p.faint),
        };
        self.c.fill(b, 11.0, fill);
        self.c.stroke(b, 11.0, 1.0, Color::WHITE.alpha(0.07));
        if on {
            self.top_sheen(b, 11.0);
        }
        self.lit(b, 11.0, 0.6);
        self.say_mid(label, b, 13.0, 600, text);
        if on {
            self.part(i, r, Part::Button, || label.into());
        }
        h.click
    }
    /// A button with a sign and a word. Returns how wide it is.
    #[allow(clippy::too_many_arguments)]
    pub fn chip(&mut self, name: &str, x: f32, y: f32, glyph: Option<char>, label: &str, more: bool, on: bool) -> (f32, bool) {
        let w = 20.0 + glyph.map_or(0.0, |_| 23.0) + self.width(label, 12.5, 500) + if more { 17.0 } else { 0.0 };
        let r = rect(x, y, w, 32.0);
        let i = id(name);
        let h = self.hit(i, r);
        self.glow(i, r, 10.0, h, on);
        let mut a = r.inset(10.0, 0.0);
        if let Some(gl) = glyph {
            self.c.icon(gl, a.cut_left(16.0), 14.0, self.p.text.alpha(0.88));
            a.cut_left(7.0);
        }
        if more {
            self.c.icon(g::DOWN, a.cut_right(12.0), 9.0, self.p.dim);
        }
        self.say(label, a, 12.5, 500, self.p.text);
        self.part(i, r, Part::Button, || label.into());
        (w, h.click)
    }
    pub fn toggle(&mut self, i: u64, r: Rect, on: bool) -> bool {
        let r = r.center(38.0, 21.0);
        let h = self.hit(i, r.inset(-4.0, -4.0));
        let t = self.go(i, on as u8 as f32, 20.0);
        self.c.fill(r, 11.0, self.p.track.mix(self.p.accent, t));
        let k = self.go(nth(i, 1), if h.held { 1.0 } else { 0.0 }, 24.0) * 3.0;
        let x = r.x + 10.5 + t * (r.w - 21.0);
        self.c.fill(rect(x - 7.0 - k * if on { 1.0 } else { 0.0 }, r.cy() - 7.0, 14.0 + k, 14.0), 7.0, Color::WHITE.mix(self.p.on_accent, t));
        if h.click {
            self.out.tactile = Some(if on { Tactile::ToggleOff } else { Tactile::ToggleOn });
        }
        h.click
    }

    /// A line to type in. The text lives in `self.m.boxes`.
    pub fn field(&mut self, i: u64, r: Rect, hint: &str, size: f32) -> Typed {
        let mut out = Typed::default();
        let mut b = self.m.boxes.remove(&i).unwrap_or_default();
        match self.poked(i).cloned() {
            Some(Poke::Press | Poke::Focus) => self.m.focus = Some(i),
            Some(Poke::Text(s)) => {
                b = TextBox::new(&s);
                out.changed = true;
            }
            _ => {}
        }
        let over = self.over(r);
        self.solid(r, over);
        if over {
            self.out.cursor = Cursor::Text;
        }
        if self.live && self.i.press[0] {
            if over {
                if self.m.focus != Some(i) {
                    self.m.focus = Some(i);
                }
                self.m.active = Some(i);
            } else if self.m.focus == Some(i) {
                self.m.focus = None;
                out.escape = false;
            }
        }
        let mine = self.m.focus == Some(i);
        // Long texts slide so that the caret can be seen, without drifting during a mouse drag.
        let text_w = self.width(&b.text, size, 400);
        let max_slide = (text_w - r.w + 4.0).max(0.0);
        let caret_x = self.width(b.before_str(b.caret), size, 400);
        let mut slide = self.m.slides.get(&i).copied().unwrap_or_else(|| (caret_x - r.w + 4.0).max(0.0)).clamp(0.0, max_slide);
        let mut dragging = false;
        if self.m.active == Some(i) {
            if self.i.down[0] {
                dragging = true;
                if !self.i.press[0] {
                    if self.i.mouse.0 < r.x {
                        slide = (slide - (r.x - self.i.mouse.0) * self.i.dt * 8.0).max(0.0);
                    } else if self.i.mouse.0 > r.right() {
                        slide = (slide + (self.i.mouse.0 - r.right()) * self.i.dt * 8.0).min(max_slide);
                    }
                }
                let at = self.c.char_at(&b.text, size, 400, self.i.mouse.0 - r.x + slide);
                b.place(at, !self.i.press[0] || self.i.shift);
            } else {
                self.m.active = None;
            }
            if self.i.double {
                b.select_word();
            }
        }
        if mine {
            let was = b.text.clone();
            let (word, sel) = (self.i.ctrl && !self.i.alt, self.i.shift);
            let (mut did_undo, mut did_redo) = (false, false);
            for k in &self.i.keys {
                match k {
                    Key::Left => b.go(if word { Move::WordLeft } else { Move::Left }, sel),
                    Key::Right => b.go(if word { Move::WordRight } else { Move::Right }, sel),
                    Key::Home => b.go(Move::Start, sel),
                    Key::End => b.go(Move::End, sel),
                    Key::Back | Key::Delete => {
                        if b.selected_str().is_empty() {
                            b.go(
                                match (k, word) {
                                    (Key::Back, false) => Move::Left,
                                    (Key::Back, true) => Move::WordLeft,
                                    (_, false) => Move::Right,
                                    (_, true) => Move::WordRight,
                                },
                                true,
                            );
                        }
                        b.insert("");
                    }
                    Key::Char('A') if word => b.select_all(),
                    Key::Char('Z') if word && !sel && !did_undo => {
                        b.undo();
                        did_undo = true;
                    }
                    Key::Char('Z') if word && sel && !did_redo => {
                        b.redo();
                        did_redo = true;
                    }
                    Key::Char('Y') if word && !did_redo => {
                        b.redo();
                        did_redo = true;
                    }
                    Key::Char(c @ ('C' | 'X')) if word => {
                        let s = b.selected();
                        if !s.is_empty() {
                            self.out.cmds.push(Cmd::Copy(s));
                            if *c == 'X' {
                                b.insert("");
                            }
                        }
                    }
                    Key::Char('V') if word => self.out.cmds.push(Cmd::Paste),
                    Key::Enter => out.enter = true,
                    Key::Escape => out.escape = true,
                    _ => {}
                }
            }
            if self.i.ctrl_z && !did_undo {
                b.undo();
            }
            if self.i.ctrl_y && !did_redo {
                b.redo();
            }
            if let Some(s) = &self.i.pasted {
                b.insert(s);
            }
            if let Some(commit) = self.i.ime_commit.as_deref().filter(|s| !s.is_empty()) {
                b.insert(commit);
            }
            if self.i.plain() && !self.i.text.is_empty() {
                b.insert(&self.i.text);
            }
            out.changed |= b.text != was;
            if out.changed || !self.i.keys.is_empty() || self.i.press[0] || self.i.ime_commit.is_some() {
                self.m.typed_at = self.i.now;
            }
        }
        let preedit = if mine { self.i.ime_preedit.as_deref().filter(|s| !s.is_empty()) } else { None };
        let (display_text, pre_start_x, pre_w, caret_x) = if let Some(pre) = preedit {
            let (sa, sb) = b.selection();
            let head = b.before_str(sa);
            let tail = &b.text[b.byte_of(sb)..];
            let pre_caret_byte = pre.char_indices().nth(self.i.ime_caret).map_or(pre.len(), |(idx, _)| idx);
            let mut full = String::with_capacity(head.len() + pre.len() + tail.len());
            full.push_str(head);
            full.push_str(pre);
            full.push_str(tail);
            let sx = self.width(head, size, 400);
            let pw = self.width(pre, size, 400);
            let cx = sx + self.width(&pre[..pre_caret_byte], size, 400);
            (Some(full), sx, pw, cx)
        } else {
            (None, 0.0, 0.0, self.width(b.before_str(b.caret), size, 400))
        };
        let shown_text = display_text.as_deref().unwrap_or(&b.text);
        let full_w = self.width(shown_text, size, 400);
        if !dragging {
            if caret_x - slide > r.w - 4.0 {
                slide = caret_x - r.w + 4.0;
            } else if caret_x < slide {
                slide = caret_x;
            }
            let max_slide = (full_w - r.w + 4.0).max(0.0);
            slide = slide.clamp(0.0, max_slide);
        }
        self.m.slides.insert(i, slide);
        self.clip(rect(r.x - 1.0, r.y, r.w + 2.0, r.h));
        if shown_text.is_empty() {
            self.say(hint, r, size, 400, self.p.faint);
        }
        if mine && preedit.is_none() {
            let (s, e) = b.selection();
            if s != e {
                let (x, y) = (self.width(b.before_str(s), size, 400), self.width(b.before_str(e), size, 400));
                self.c.fill(rect(r.x + x - slide, r.cy() - size * 0.8, y - x, size * 1.6), 3.0, self.p.accent.alpha(0.40));
            }
        }
        if preedit.is_some() && pre_w > 0.0 {
            self.c.fill(rect(r.x + pre_start_x - slide, r.cy() + size * 0.65, pre_w, 1.5), 0.75, self.p.accent);
        }
        let wide = full_w + 8.0;
        self.say(shown_text, rect(r.x - slide, r.y, wide.max(r.w), r.h), size, 400, self.p.text);
        if mine {
            self.out.ime_rect = Some(rect((r.x + caret_x - slide).round(), r.y, 1.5, r.h));
            if self.i.focused {
                let t = (self.i.now - self.m.typed_at) % 1.06;
                if t < 0.53 {
                    self.c.fill(rect((r.x + caret_x - slide).round(), r.cy() - size * 0.62, 1.5, size * 1.24), 0.0, self.p.text);
                }
                self.again(self.i.now + if t < 0.53 { 0.531 - t } else { 1.061 - t });
            }
        }
        self.unclip();
        self.part_of(i, r, Part::Field(b.text.clone()), || hint.into(), mine, None);
        self.m.boxes.insert(i, b);
        out
    }
    pub fn typed(&self, i: u64) -> &str {
        self.m.boxes.get(&i).map_or("", |b| b.text.as_str())
    }

    /// Minimise, maximise and close, at the right end of `bar`, which is where the window can be dragged by.
    pub fn frame(&mut self, bar: Rect) -> Rect {
        self.out.caption.push(bar);
        let mut a = bar;
        for (n, gl, cmd) in [("shut", g::SHUT, Cmd::Close), ("max", if self.i.maximized { g::RESTORE } else { g::MAX }, Cmd::Maximize), ("min", g::MIN, Cmd::Minimize)] {
            let r = a.cut_right(44.0).center(36.0, 30.0);
            let i = id(n);
            let h = self.hit(i, r);
            self.part(i, r, Part::Button, || {
                tr(if n == "shut" {
                    tr("Close")
                } else if n == "min" {
                    tr("Minimise")
                } else {
                    tr("Maximise")
                })
                .into()
            });
            if n == "max" {
                self.out.maximize = Some(r);
            }
            if n == "shut" {
                let t = self.go(
                    i,
                    if h.held {
                        1.0
                    } else if h.over {
                        0.85
                    } else {
                        0.0
                    },
                    22.0,
                );
                self.c.fill(r, 9.0, Color { r: 0.90, g: 0.22, b: 0.25, a: t });
            } else {
                self.glow(i, r, 9.0, h, false);
            }
            self.c.icon(gl, r, 10.0, self.p.text.alpha(if h.over { 1.0 } else { 0.75 }));
            if h.click {
                self.out.cmds.push(cmd);
            }
        }
        a
    }

    /// Draw what lies above everything, after everything.
    pub fn finish(mut self) -> Out {
        if let Some((r, s)) = self.out.tip.take() {
            let w = self.width(&s, 12.0, 400) + 20.0;
            let y = if r.bottom() + 38.0 < self.size.1 { r.bottom() + 7.0 } else { r.y - 35.0 };
            let t = rect((r.cx() - w / 2.0).clamp(6.0, (self.size.0 - w - 6.0).max(6.0)), y, w, 28.0);
            self.float(t, 9.0);
            self.say_mid(&s, t, 12.0, 400, self.p.text);
        }
        self.sweep();
        self.out
    }
}

/// A place in something longer than its window. It glides.
#[derive(Clone, Copy, Debug, Default)]
pub struct Scroll {
    pub at: f32,
    pub to: f32,
    grip: Option<f32>,
}
impl Scroll {
    pub fn jump(&mut self, to: f32) {
        (self.at, self.to) = (to, to);
    }
    /// Bring a part into view.
    pub fn show(&mut self, y: f32, h: f32, view: f32) {
        if y < self.to {
            self.to = y;
        } else if y + h > self.to + view {
            self.to = y + h - view;
        }
    }
    /// Listen to the wheel and draw the bar. Call it after what is scrolled.
    pub fn run(&mut self, ui: &mut Ui, name: &str, view: Rect, total: f32) {
        let most = (total - view.h).max(0.0);
        if ui.over(view) && ui.i.wheel != 0.0 && !ui.i.ctrl {
            self.to -= ui.i.wheel * 108.0;
        }
        let i = id(name);
        let track_h = (view.h - 8.0).max(0.0);
        if most > 0.0 && track_h > 4.0 {
            let track = rect(view.right() - 12.0, view.y + 4.0, 10.0, track_h);
            let len = (view.h / total * track.h).max(36.0).min(track.h);
            let at = |s: f32| track.y + (track.h - len) * (s / most).clamp(0.0, 1.0);
            let thumb = rect(track.x, at(self.at), track.w, len);
            let h = ui.hit(i, track);
            if h.over && ui.i.press[0] {
                self.grip = Some(if thumb.contains(ui.i.mouse.0, ui.i.mouse.1) { ui.i.mouse.1 - thumb.y } else { len / 2.0 });
            }
            match self.grip.filter(|_| ui.i.down[0]) {
                Some(d) => self.jump((ui.i.mouse.1 - d - track.y) / (track.h - len).max(1.0) * most),
                None => self.grip = None,
            }
            let wide = ui.go(nth(i, 1), if h.over || self.grip.is_some() { 6.0 } else { 3.0 }, 18.0);
            let bright = ui.go(
                nth(i, 2),
                if h.over || self.grip.is_some() {
                    0.42
                } else if ui.over(view) {
                    0.24
                } else {
                    0.12
                },
                12.0,
            );
            ui.c.fill(rect(track.right() - wide - 1.0, at(self.at), wide, len), wide / 2.0, ui.p.text.alpha(bright));
        }
        self.to = self.to.clamp(0.0, most);
        let d = self.to - self.at;
        if d.abs() > 0.3 {
            self.at += d * (1.0 - (-ui.i.dt.min(0.05) * 17.0).exp());
            ui.out.moving = true;
        } else {
            self.at = self.to;
        }
    }
}

pub struct Item<A> {
    pub glyph: char,
    pub label: String,
    pub keys: &'static str,
    pub act: Option<A>,
    pub on: bool,
    pub gap: bool,
    pub alarm: bool,
}
impl<A> Item<A> {
    pub fn new(glyph: char, label: &str, act: A) -> Self {
        Item { glyph, label: label.into(), keys: "", act: Some(act), on: true, gap: false, alarm: false }
    }
    pub fn keys(mut self, k: &'static str) -> Self {
        self.keys = k;
        self
    }
    pub fn when(mut self, on: bool) -> Self {
        self.on = on;
        self
    }
    /// A line above it.
    pub fn apart(mut self) -> Self {
        self.gap = true;
        self
    }
    pub fn alarm(mut self) -> Self {
        self.alarm = true;
        self
    }
}
pub struct Menu<A> {
    pub at: (f32, f32),
    pub items: Vec<Item<A>>,
    pub born: f64,
    pick: Option<usize>,
    scroll: Scroll,
    last_mouse: (f32, f32),
}
pub enum Picked<A> {
    Nothing,
    Gone,
    One(A),
}
impl<A: Clone> Menu<A> {
    pub fn new(at: (f32, f32), items: Vec<Item<A>>, now: f64) -> Self {
        Menu { at, items, born: now, pick: None, scroll: Scroll::default(), last_mouse: (0.0, 0.0) }
    }
    pub fn run(&mut self, ui: &mut Ui) -> Picked<A> {
        const H: f32 = 33.0;
        let gaps = self.items.iter().filter(|i| i.gap).count() as f32 * 9.0;
        let content_h = self.items.len() as f32 * H + gaps;
        let max_h = (ui.size.1 - 16.0).max(60.0);
        let h = (content_h + 12.0).min(max_h);
        let overflow = content_h + 12.0 > h;
        let w = (self.items.iter().map(|i| ui.width(&i.label, 13.0, 400) + if i.keys.is_empty() { 0.0 } else { ui.width(i.keys, 11.5, 400) + 26.0 }).fold(150.0, f32::max)
            + 62.0
            + if overflow { 12.0 } else { 0.0 })
        .min((ui.size.0 - 16.0).max(120.0));
        let x = if self.at.0 + w > ui.size.0 - 8.0 { (self.at.0 - w).max(8.0) } else { self.at.0.max(8.0) };
        let y = if self.at.1 + h > ui.size.1 - 8.0 { (ui.size.1 - h - 8.0).max(8.0) } else { self.at.1.max(8.0) };
        let t = ui.since(self.born, 0.16);
        let r = rect(x, y - (1.0 - t) * 8.0, w, h);
        ui.c.layer(t);
        ui.float(r, 16.0);
        let mut out = Picked::Nothing;
        let view = r.inset(6.0, 6.0);
        let n = self.items.len();
        let row_y = |idx: usize| -> f32 {
            let mut off = 0.0;
            for it in self.items.iter().take(idx) {
                if it.gap {
                    off += 9.0;
                }
                off += H;
            }
            if self.items.get(idx).is_some_and(|it| it.gap) {
                off += 9.0;
            }
            off
        };
        for k in &ui.i.keys {
            let step = |from: Option<usize>, by: isize| {
                let mut i = from.map_or(if by > 0 { -1 } else { n as isize }, |i| i as isize);
                (0..n).find_map(|_| {
                    i = (i + by).rem_euclid(n as isize);
                    self.items[i as usize].on.then_some(i as usize)
                })
            };
            match k {
                Key::Down => {
                    self.pick = step(self.pick, 1);
                    if let Some(p) = self.pick {
                        self.scroll.show(row_y(p), H, view.h);
                    }
                }
                Key::Up => {
                    self.pick = step(self.pick, -1);
                    if let Some(p) = self.pick {
                        self.scroll.show(row_y(p), H, view.h);
                    }
                }
                Key::Escape => out = Picked::Gone,
                Key::Enter | Key::Space => {
                    if let Some(a) = self.pick.and_then(|p| self.items[p].act.clone()) {
                        out = Picked::One(a);
                    }
                }
                _ => {}
            }
        }
        ui.clip(view);
        let mut a = rect(view.x, view.y - self.scroll.at, view.w - if overflow { 10.0 } else { 0.0 }, content_h);
        for (n, it) in self.items.iter().enumerate() {
            if it.gap {
                let l = a.cut_top(9.0);
                if l.bottom() >= view.y && l.y <= view.bottom() {
                    ui.c.fill(rect(l.x + 8.0, l.cy(), l.w - 16.0, 1.0), 0.0, ui.p.line);
                }
            }
            let row = a.cut_top(H);
            if row.bottom() < view.y || row.y > view.bottom() {
                continue;
            }
            let i = nth(id("menu"), n);
            let hit = if it.on { ui.hit(i, row) } else { Hit::default() };
            if hit.over && ui.i.mouse != self.last_mouse && ui.i.mouse != (0.0, 0.0) {
                self.pick = None;
            }
            ui.glow(i, row, 10.0, hit, self.pick == Some(n));
            let c = if !it.on {
                ui.p.faint.alpha(ui.p.faint.a * 0.6)
            } else if it.alarm {
                ui.p.bad
            } else {
                ui.p.text
            };
            let mut q = row.inset(11.0, 0.0);
            ui.c.icon(it.glyph, q.cut_left(17.0), 14.5, c.alpha(c.a * 0.9));
            q.cut_left(12.0);
            ui.say_right(it.keys, q, 11.5, 400, ui.p.faint);
            if it.on {
                let name = || if it.keys.is_empty() { it.label.to_string() } else { format!("{}, {}", it.label, it.keys) };
                ui.part_of(i, row, Part::Button, name, self.pick == Some(n), None);
            }
            ui.say(&it.label, q, 13.0, 400, c);
            if hit.click || hit.right {
                if let Some(a) = &it.act {
                    out = Picked::One(a.clone());
                }
            }
        }
        if overflow {
            let mut s = self.scroll;
            s.run(ui, "menu_scroll", view, content_h);
            self.scroll = s;
        }
        ui.unclip();
        ui.c.unlayer();
        self.last_mouse = ui.i.mouse;
        if ui.i.press.iter().any(|p| *p) && !r.contains(ui.i.mouse.0, ui.i.mouse.1) && ui.i.now > self.born {
            out = Picked::Gone;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::Nothing;

    #[test]
    fn altgr_text_is_inserted_while_plain_ctrl_is_ignored() {
        let p = Palette::new(true, Color::from_hsl(210.0, 0.7, 0.6), 0.2);
        let mut mem = Memory::default();
        let fid = id("test-field");
        mem.focus = Some(fid);
        let box_rect = rect(0.0, 0.0, 200.0, 32.0);
        let mut c = Nothing;
        let mut i = Input { now: 1.0, dt: 0.016, inside: true, focused: true, ctrl: true, alt: true, text: "ż@".into(), ..Default::default() };
        {
            let mut ui = Ui::new(&mut c, &i, &mut mem, &p, (400.0, 200.0));
            let t = ui.field(fid, box_rect, "", 13.0);
            assert!(t.changed);
        }
        assert_eq!(mem.boxes[&fid].text, "ż@");

        i.ctrl = true;
        i.alt = false;
        i.text = "a".into();
        i.now += 0.016;
        {
            let mut ui = Ui::new(&mut c, &i, &mut mem, &p, (400.0, 200.0));
            let t = ui.field(fid, box_rect, "", 13.0);
            assert!(!t.changed);
        }
        assert_eq!(mem.boxes[&fid].text, "ż@");

        // AltGr+A (`ą`) and AltGr+Z (`ż`) with Key::Char('A') / Key::Char('Z') must NOT trigger Ctrl+A (wipe) or Ctrl+Z (undo).
        i.ctrl = true;
        i.alt = true;
        i.keys = vec![Key::Char('A')];
        i.text = "ą".into();
        i.now += 0.016;
        {
            let mut ui = Ui::new(&mut c, &i, &mut mem, &p, (400.0, 200.0));
            assert!(ui.field(fid, box_rect, "", 13.0).changed);
        }
        assert_eq!(mem.boxes[&fid].text, "ż@ą");

        i.keys = vec![Key::Char('Z')];
        i.text = "ż".into();
        i.now += 0.016;
        {
            let mut ui = Ui::new(&mut c, &i, &mut mem, &p, (400.0, 200.0));
            assert!(ui.field(fid, box_rect, "", 13.0).changed);
        }
        assert_eq!(mem.boxes[&fid].text, "ż@ąż");

        // Tiny viewport Scroll::run must not draw negative-height scrollbar thumb.
        let mut s = Scroll::default();
        let tiny_i = Input { now: 2.0, dt: 0.016, ..Default::default() };
        let mut ui = Ui::new(&mut c, &tiny_i, &mut mem, &p, (400.0, 200.0));
        s.run(&mut ui, "tiny_scroll", rect(0.0, 0.0, 100.0, 6.0), 500.0);
    }

    #[test]
    fn dragging_left_in_overflowing_field_keeps_selection_stable() {
        let p = Palette::new(true, Color::from_hsl(210.0, 0.7, 0.6), 0.2);
        let mut mem = Memory::default();
        let fid = id("drag-field");
        let text = "abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
        mem.boxes.insert(fid, TextBox::new(text));
        mem.focus = Some(fid);
        let box_rect = rect(10.0, 10.0, 100.0, 32.0);

        // First frame initializes slide near the end of the text.
        let mut c = Nothing;
        let mut i = Input { now: 1.0, dt: 0.016, inside: true, focused: true, ..Default::default() };
        {
            let mut ui = Ui::new(&mut c, &i, &mut mem, &p, (400.0, 200.0));
            ui.field(fid, box_rect, "", 12.0);
        }
        // Press near the right edge of the box, then drag slightly left inside the box.
        i.mouse = (90.0, 25.0);
        (i.press[0], i.down[0]) = (true, true);
        i.now += 0.016;
        {
            let mut ui = Ui::new(&mut c, &i, &mut mem, &p, (400.0, 200.0));
            ui.field(fid, box_rect, "", 12.0);
        }
        let anchor = mem.boxes[&fid].anchor;
        assert!(anchor > 40, "pressed near the end, got {anchor}");

        i.press[0] = false;
        i.mouse = (60.0, 25.0);
        for _ in 0..10 {
            i.now += 0.016;
            let mut ui = Ui::new(&mut c, &i, &mut mem, &p, (400.0, 200.0));
            ui.field(fid, box_rect, "", 12.0);
        }
        let b = &mem.boxes[&fid];
        assert!(b.caret > 35 && b.caret < anchor, "selection should stay near drag target, got {}..{}", b.caret, b.anchor);
    }

    #[test]
    fn field_double_click_word_undo_redo_and_ime() {
        let p = Palette::new(true, Color::from_hsl(210.0, 0.7, 0.6), 0.2);
        let mut mem = Memory::default();
        let fid = id("word-undo-ime");
        mem.boxes.insert(fid, TextBox::new(r"C:\alpha\beta.txt"));
        mem.focus = Some(fid);
        let box_rect = rect(0.0, 0.0, 300.0, 32.0);
        let mut c = Nothing;
        // Double-click over "beta" (chars 9..13 -> x ~ 11 * 6 = 66)
        let mut i = Input { now: 1.0, dt: 0.016, inside: true, focused: true, mouse: (66.0, 16.0), press: [true, false, false], down: [true, false, false], double: true, ..Default::default() };
        {
            let mut ui = Ui::new(&mut c, &i, &mut mem, &p, (400.0, 200.0));
            ui.field(fid, box_rect, "", 12.0);
        }
        assert_eq!(mem.boxes[&fid].selected_str(), "beta");

        i.settle();
        i.down[0] = false;
        i.text = "gamma".into();
        i.now += 0.016;
        {
            let mut ui = Ui::new(&mut c, &i, &mut mem, &p, (400.0, 200.0));
            assert!(ui.field(fid, box_rect, "", 12.0).changed);
        }
        assert_eq!(mem.boxes[&fid].text, r"C:\alpha\gamma.txt");

        i.settle();
        i.ctrl = true;
        i.keys.push(Key::Char('Z'));
        i.now += 0.016;
        {
            let mut ui = Ui::new(&mut c, &i, &mut mem, &p, (400.0, 200.0));
            assert!(ui.field(fid, box_rect, "", 12.0).changed);
        }
        assert_eq!(mem.boxes[&fid].text, r"C:\alpha\beta.txt");

        i.settle();
        i.keys.push(Key::Char('Y'));
        i.now += 0.016;
        {
            let mut ui = Ui::new(&mut c, &i, &mut mem, &p, (400.0, 200.0));
            assert!(ui.field(fid, box_rect, "", 12.0).changed);
        }
        assert_eq!(mem.boxes[&fid].text, r"C:\alpha\gamma.txt");

        // IME preedit emits ime_rect without modifying text, then ime_commit inserts it.
        i.settle();
        i.ctrl = false;
        i.ime_preedit = Some("にほ".into());
        i.ime_caret = 2;
        i.now += 0.016;
        {
            let mut ui = Ui::new(&mut c, &i, &mut mem, &p, (400.0, 200.0));
            let t = ui.field(fid, box_rect, "", 12.0);
            assert!(!t.changed);
            assert!(ui.out.ime_rect.is_some());
        }
        i.settle();
        i.ime_preedit = None;
        i.ime_commit = Some("日本".into());
        i.now += 0.016;
        {
            let mut ui = Ui::new(&mut c, &i, &mut mem, &p, (400.0, 200.0));
            assert!(ui.field(fid, box_rect, "", 12.0).changed);
        }
        assert!(mem.boxes[&fid].text.contains("日本"));
    }

    #[test]
    fn menu_clamps_and_scrolls_on_overflow() {
        let p = Palette::new(true, Color::from_hsl(210.0, 0.7, 0.6), 0.2);
        let mut mem = Memory::default();
        let items: Vec<Item<usize>> = (0..25).map(|n| Item::new(g::FILE, &format!("Item {n}"), n)).collect();
        let mut menu = Menu::new((100.0, 50.0), items, 1.0);
        let mut c = Nothing;
        let mut i = Input { now: 1.5, dt: 0.016, inside: true, focused: true, mouse: (150.0, 100.0), ..Default::default() };
        for _ in 0..20 {
            i.keys.push(Key::Down);
            let mut ui = Ui::new(&mut c, &i, &mut mem, &p, (400.0, 240.0));
            let res = menu.run(&mut ui);
            assert!(matches!(res, Picked::Nothing));
            i.settle();
            i.now += 0.016;
        }
        assert!(menu.scroll.to > 0.0, "keyboard navigation down must scroll overflowing menu");
    }

    #[test]
    fn card_and_active_controls_emit_snapped_top_specular_sheen() {
        use crate::canvas::Picture;
        use std::sync::Arc;
        #[derive(Default)]
        struct Rec {
            clips: Vec<Rect>,
            unclips: usize,
            strokes: Vec<(Rect, f32, f32, Color)>,
            fills: Vec<(Rect, f32, Color)>,
        }
        impl Canvas for Rec {
            fn fill(&mut self, r: Rect, rad: f32, c: Color) {
                self.fills.push((r, rad, c));
            }
            fn gradient(&mut self, _: Rect, _: f32, _: &[(f32, Color)], _: bool) {}
            fn stroke(&mut self, r: Rect, rad: f32, w: f32, c: Color) {
                self.strokes.push((r, rad, w, c));
            }
            fn rim(&mut self, _: Rect, _: f32, _: f32, _: &[(f32, Color)]) {}
            fn light(&mut self, _: Rect, _: f32, _: (f32, f32), _: f32, _: Color, _: f32) {}
            fn circle(&mut self, _: f32, _: f32, _: f32, _: Color) {}
            fn arc(&mut self, _: f32, _: f32, _: f32, _: f32, _: (f32, f32), _: Color) {}
            fn chart(&mut self, _: Rect, _: &[f32], _: f32, _: Color, _: bool) {}
            fn text(&mut self, _: &str, _: Rect, _: Text) {}
            fn paragraph(&mut self, _: &str, _: Rect, _: Text) {}
            fn measure(&self, s: &str, size: f32, _: u16) -> f32 {
                s.chars().count() as f32 * size * 0.5
            }
            fn char_at(&self, _: &str, _: f32, _: u16, _: f32) -> usize {
                0
            }
            fn icon(&mut self, _: char, _: Rect, _: f32, _: Color) {}
            fn picture(&mut self, _: &Arc<Picture>, _: Rect, _: f32, _: f32, _: bool) {}
            fn clip(&mut self, r: Rect) {
                self.clips.push(r);
            }
            fn unclip(&mut self) {
                self.unclips += 1;
            }
            fn layer(&mut self, _: f32) {}
            fn unlayer(&mut self) {}
        }

        for (dark, want_alpha, scale) in [(true, 0.085f32, 1.5f32), (false, 0.62f32, 1.25f32)] {
            let p = Palette::new(dark, Color::from_hsl(210.0, 0.7, 0.6), 0.2);
            let mut mem = Memory::default();
            let mut rec = Rec::default();
            let i = Input { now: 1.0, dt: 0.016, inside: true, focused: true, ..Default::default() };
            {
                let mut ui = Ui::new(&mut rec, &i, &mut mem, &p, (500.0, 400.0)).with_scale(scale);
                ui.card(rect(10.3, 20.3, 200.0, 120.0), 16.0);
                ui.button("act_btn", rect(20.0, 160.0, 100.0, 32.0), "Go", true, true);
                ui.glow(id("act_glow"), rect(20.0, 210.0, 100.0, 32.0), 10.0, Hit::default(), true);
            }
            assert_eq!(rec.clips.len(), rec.unclips);
            assert_eq!(rec.clips.len(), 3, "card, active button, and active glow each clip top sheen");
            let px = 1.0 / scale;
            let sheen_strokes: Vec<_> = rec.strokes.iter().filter(|(_, _, w, c)| (*w - px).abs() < 1e-5 && (c.a - want_alpha).abs() < 1e-4 && c.r == 1.0 && c.g == 1.0 && c.b == 1.0).collect();
            assert_eq!(sheen_strokes.len(), 3, "expected 3 snapped 1px top sheen strokes at scale {scale}");
            // Verify physical-pixel snapping of the card's y coordinate (20.3 * 1.5 = 30.45 -> 30 / 1.5 = 20.0).
            assert!((rec.clips[0].y * scale - (rec.clips[0].y * scale).round()).abs() < 1e-4);
            assert!(rec.clips[0].h < 16.0, "sheen clip must stay inside the top corner inset");
        }

        // Clicking a button emits Tactile::Click; clicking a toggle emits ToggleOn / ToggleOff.
        let p = Palette::new(true, Color::from_hsl(210.0, 0.7, 0.6), 0.2);
        let mut mem = Memory::default();
        let mut rec = Rec::default();
        let btn_r = rect(20.0, 20.0, 100.0, 32.0);
        let press_i = Input { now: 1.0, dt: 0.016, inside: true, focused: true, mouse: (50.0, 36.0), press: [true, false, false], down: [true, false, false], ..Default::default() };
        let rel_i = Input { now: 1.05, dt: 0.016, inside: true, focused: true, mouse: (50.0, 36.0), release: [true, false, false], ..Default::default() };
        {
            let mut ui = Ui::new(&mut rec, &press_i, &mut mem, &p, (300.0, 200.0));
            assert!(!ui.button("tactile_btn", btn_r, "Go", true, true));
            assert_eq!(ui.out.tactile, None);
        }
        {
            let mut ui = Ui::new(&mut rec, &rel_i, &mut mem, &p, (300.0, 200.0));
            assert!(ui.button("tactile_btn", btn_r, "Go", true, true));
            assert_eq!(ui.out.tactile, Some(Tactile::Click));
        }
        let tog_r = rect(20.0, 80.0, 44.0, 28.0);
        let t_press = Input { mouse: (42.0, 94.0), ..press_i.clone() };
        let t_rel = Input { mouse: (42.0, 94.0), ..rel_i.clone() };
        {
            let mut ui = Ui::new(&mut rec, &t_press, &mut mem, &p, (300.0, 200.0));
            assert!(!ui.toggle(id("tactile_tog"), tog_r, false));
        }
        {
            let mut ui = Ui::new(&mut rec, &t_rel, &mut mem, &p, (300.0, 200.0));
            assert!(ui.toggle(id("tactile_tog"), tog_r, false));
            assert_eq!(ui.out.tactile, Some(Tactile::ToggleOn));
        }
        {
            let mut ui = Ui::new(&mut rec, &t_press, &mut mem, &p, (300.0, 200.0));
            assert!(!ui.toggle(id("tactile_tog"), tog_r, true));
        }
        {
            let mut ui = Ui::new(&mut rec, &t_rel, &mut mem, &p, (300.0, 200.0));
            assert!(ui.toggle(id("tactile_tog"), tog_r, true));
            assert_eq!(ui.out.tactile, Some(Tactile::ToggleOff));
        }
    }
}
