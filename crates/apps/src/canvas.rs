//! What a window is drawn on. Units are device-independent pixels.
use sheen_shapes::color::Color;
use sheen_shapes::Rect;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Text {
    pub size: f32,
    pub weight: u16,
    pub color: Color,
    pub align: Align,
}

/// Premultiplied BGRA. The number tells pictures apart, so a canvas can keep what it made of them.
pub struct Picture {
    pub id: u64,
    pub w: u32,
    pub h: u32,
    pub bgra: Vec<u8>,
}
impl Picture {
    pub fn new(w: u32, h: u32, bgra: Vec<u8>) -> Arc<Picture> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Arc::new(Picture { id: NEXT.fetch_add(1, Relaxed), w, h, bgra })
    }
}
impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "picture {} ({}x{})", self.id, self.w, self.h)
    }
}

pub trait Canvas {
    fn fill(&mut self, r: Rect, radius: f32, c: Color);
    /// From top to bottom, or from left to right.
    fn gradient(&mut self, r: Rect, radius: f32, stops: &[(f32, Color)], sideways: bool);
    fn stroke(&mut self, r: Rect, radius: f32, width: f32, c: Color);
    /// A line around a box that changes its colour from top to bottom.
    fn rim(&mut self, r: Rect, radius: f32, width: f32, stops: &[(f32, Color)]);
    /// Round light around a point, seen through a rounded box: its edge if `line` is not 0, else the inside.
    fn light(&mut self, r: Rect, radius: f32, at: (f32, f32), reach: f32, c: Color, line: f32);
    fn circle(&mut self, x: f32, y: f32, radius: f32, c: Color);
    /// An arc from twelve o'clock, clockwise; both ends in 0..=1.
    fn arc(&mut self, x: f32, y: f32, radius: f32, width: f32, ends: (f32, f32), c: Color);
    /// A smooth line through `values` (0..=1), with a soft fill below if wanted.
    fn chart(&mut self, r: Rect, values: &[f32], width: f32, c: Color, fill: bool);
    /// One line, centred from top to bottom, with an ellipsis if it is too long.
    fn text(&mut self, s: &str, r: Rect, t: Text);
    /// Several lines from the top, cut off at the bottom.
    fn paragraph(&mut self, s: &str, r: Rect, t: Text);
    fn measure(&self, s: &str, size: f32, weight: u16) -> f32;
    /// The place between two characters nearest to `x`.
    fn char_at(&self, s: &str, size: f32, weight: u16, x: f32) -> usize;
    fn icon(&mut self, glyph: char, r: Rect, size: f32, c: Color);
    /// `cover`: fill the box and cut off what sticks out, otherwise show all of it.
    fn picture(&mut self, p: &Arc<Picture>, r: Rect, radius: f32, opacity: f32, cover: bool);
    fn clip(&mut self, r: Rect);
    fn unclip(&mut self);
    /// Everything until `unlayer` is drawn together and then laid over the rest.
    fn layer(&mut self, opacity: f32);
    fn unlayer(&mut self);
    /// Soft drop shadow behind a rounded rectangle (cached 9-slice bitmap on GPU backends).
    fn shadow(&mut self, _r: Rect, _radius: f32, _dark: bool) {}
}

/// Draws nothing, and thinks every letter is as wide as half its size.
#[cfg(test)]
pub struct Nothing;
#[cfg(test)]
impl Canvas for Nothing {
    fn fill(&mut self, r: Rect, _: f32, c: Color) {
        assert!([r.x, r.y, r.w, r.h, c.a].iter().all(|v| v.is_finite()), "{r:?} {c:?}");
    }
    fn gradient(&mut self, _: Rect, _: f32, _: &[(f32, Color)], _: bool) {}
    fn stroke(&mut self, _: Rect, _: f32, _: f32, _: Color) {}
    fn rim(&mut self, _: Rect, _: f32, _: f32, _: &[(f32, Color)]) {}
    fn light(&mut self, _: Rect, _: f32, _: (f32, f32), _: f32, _: Color, _: f32) {}
    fn circle(&mut self, _: f32, _: f32, _: f32, _: Color) {}
    fn arc(&mut self, _: f32, _: f32, _: f32, _: f32, _: (f32, f32), _: Color) {}
    fn chart(&mut self, _: Rect, v: &[f32], _: f32, _: Color, _: bool) {
        assert!(v.iter().all(|v| v.is_finite()));
    }
    fn text(&mut self, _: &str, _: Rect, _: Text) {}
    fn paragraph(&mut self, _: &str, _: Rect, _: Text) {}
    fn measure(&self, s: &str, size: f32, _: u16) -> f32 {
        s.chars().count() as f32 * size * 0.5
    }
    fn char_at(&self, s: &str, size: f32, _: u16, x: f32) -> usize {
        ((x / size * 2.0).round().max(0.0) as usize).min(s.chars().count())
    }
    fn icon(&mut self, _: char, _: Rect, _: f32, _: Color) {}
    fn picture(&mut self, _: &Arc<Picture>, _: Rect, _: f32, _: f32, _: bool) {}
    fn clip(&mut self, _: Rect) {}
    fn unclip(&mut self) {}
    fn layer(&mut self, _: f32) {}
    fn unlayer(&mut self) {}
}
