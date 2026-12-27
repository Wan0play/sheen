#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub const fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

impl Rect {
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn cx(&self) -> f32 {
        self.x + self.w / 2.0
    }
    pub fn cy(&self) -> f32 {
        self.y + self.h / 2.0
    }
    pub fn center_point(&self) -> (f32, f32) {
        (self.cx(), self.cy())
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    pub fn inset(&self, dx: f32, dy: f32) -> Rect {
        rect(self.x + dx, self.y + dy, (self.w - 2.0 * dx).max(0.0), (self.h - 2.0 * dy).max(0.0))
    }
    pub fn offset(&self, dx: f32, dy: f32) -> Rect {
        rect(self.x + dx, self.y + dy, self.w, self.h)
    }
    pub fn scale(&self, k: f32) -> Rect {
        rect(self.x * k, self.y * k, self.w * k, self.h * k)
    }
    /// Take a strip off one side; `self` keeps the rest.
    pub fn cut_top(&mut self, h: f32) -> Rect {
        let h = h.max(0.0).min(self.h.max(0.0));
        let r = rect(self.x, self.y, self.w, h);
        self.y += h;
        self.h -= h;
        r
    }
    pub fn cut_bottom(&mut self, h: f32) -> Rect {
        let h = h.max(0.0).min(self.h.max(0.0));
        self.h -= h;
        rect(self.x, self.y + self.h, self.w, h)
    }
    pub fn cut_left(&mut self, w: f32) -> Rect {
        let w = w.max(0.0).min(self.w.max(0.0));
        let r = rect(self.x, self.y, w, self.h);
        self.x += w;
        self.w -= w;
        r
    }
    pub fn cut_right(&mut self, w: f32) -> Rect {
        let w = w.max(0.0).min(self.w.max(0.0));
        self.w -= w;
        rect(self.x + self.w, self.y, w, self.h)
    }
    /// `n` equal columns with `gap` between them.
    pub fn columns(&self, n: usize, gap: f32) -> Vec<Rect> {
        if n == 0 {
            return vec![];
        }
        let gap = gap.max(0.0);
        let w = ((self.w - gap * (n as f32 - 1.0)) / n as f32).max(0.0);
        (0..n).map(|i| rect(self.x + i as f32 * (w + gap), self.y, w, self.h)).collect()
    }
    pub fn center(&self, w: f32, h: f32) -> Rect {
        rect(self.cx() - w / 2.0, self.cy() - h / 2.0, w, h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cuts_and_columns_clamp_negatives_and_zero() {
        let mut r = rect(0.0, 0.0, 100.0, 50.0);
        assert_eq!(r.cut_top(-10.0), rect(0.0, 0.0, 100.0, 0.0));
        assert_eq!(r.cut_bottom(-10.0), rect(0.0, 50.0, 100.0, 0.0));
        assert_eq!(r.cut_left(-10.0), rect(0.0, 0.0, 0.0, 50.0));
        assert_eq!(r.cut_right(-10.0), rect(100.0, 0.0, 0.0, 50.0));
        assert_eq!(r, rect(0.0, 0.0, 100.0, 50.0));
        assert!(r.columns(0, 8.0).is_empty());
        let narrow = rect(0.0, 0.0, 10.0, 20.0).columns(4, 10.0);
        assert_eq!(narrow.len(), 4);
        assert!(narrow.iter().all(|c| c.w == 0.0));
    }
}
