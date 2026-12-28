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
        let dx = if dx.is_finite() { dx } else { 0.0 };
        let dy = if dy.is_finite() { dy } else { 0.0 };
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
        let gap = if gap.is_finite() { gap.max(0.0) } else { 0.0 };
        let w = ((self.w - gap * (n as f32 - 1.0)) / n as f32).max(0.0);
        (0..n).map(|i| rect(self.x + i as f32 * (w + gap), self.y, w, self.h)).collect()
    }
    pub fn center(&self, w: f32, h: f32) -> Rect {
        rect(self.cx() - w / 2.0, self.cy() - h / 2.0, w, h)
    }
    /// Concentric corner radius for an inner element inset inside an outer radius `outer_r`,
    /// clamped to half the shortest side of `self` so rounded corners never invert.
    pub fn concentric(&self, outer_r: f32, inset: f32) -> f32 {
        let r = concentric_radius(outer_r, inset);
        if r <= 0.0 {
            return 0.0;
        }
        let max_r = (self.w.min(self.h) * 0.5).max(0.0);
        r.min(max_r)
    }
}

/// Concentric inner corner radius: `(outer - inset).max(4.0)` when `outer > 0.0`, else `0.0`.
pub fn concentric_radius(outer: f32, inset: f32) -> f32 {
    if !outer.is_finite() || outer <= 0.0 {
        return 0.0;
    }
    let inset = if inset.is_finite() { inset.max(0.0) } else { 0.0 };
    (outer - inset).max(4.0)
}

#[inline]
fn cross2d(o: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
}

#[inline]
fn dist_sq(a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    dx * dx + dy * dy
}

/// Returns `true` when `pt` lies inside the safe hover triangle from `anchor` to the two
/// silhouette corners of `target` (or inside `target` itself), preventing premature submenu or
/// flyout dismissal while gliding diagonally toward `target`.
pub fn in_safe_triangle(pt: (f32, f32), anchor: (f32, f32), target: Rect) -> bool {
    if !(pt.0.is_finite() && pt.1.is_finite() && anchor.0.is_finite() && anchor.1.is_finite() && target.x.is_finite() && target.y.is_finite() && target.w.is_finite() && target.h.is_finite())
        || target.w <= 0.0
        || target.h <= 0.0
    {
        return false;
    }
    let in_rect = |p: (f32, f32)| p.0 >= target.x && p.0 <= target.right() && p.1 >= target.y && p.1 <= target.bottom();
    if in_rect(pt) {
        return true;
    }
    if in_rect(anchor) {
        return false;
    }

    let corners = [(target.x, target.y), (target.right(), target.y), (target.right(), target.bottom()), (target.x, target.bottom())];
    let mut c_min = corners[0];
    let mut c_max = corners[0];
    for &corner in &corners[1..] {
        let x_min = cross2d(anchor, c_min, corner);
        if x_min < 0.0 || (x_min == 0.0 && dist_sq(anchor, corner) < dist_sq(anchor, c_min)) {
            c_min = corner;
        }
        let x_max = cross2d(anchor, c_max, corner);
        if x_max > 0.0 || (x_max == 0.0 && dist_sq(anchor, corner) < dist_sq(anchor, c_max)) {
            c_max = corner;
        }
    }

    let d1 = cross2d(anchor, c_min, pt);
    let d2 = cross2d(c_min, c_max, pt);
    let d3 = cross2d(c_max, anchor, pt);
    let has_neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let has_pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(has_neg && has_pos)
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
        let inf_gap = rect(0.0, 0.0, 100.0, 20.0).columns(3, f32::INFINITY);
        assert_eq!(inf_gap.len(), 3);
        assert!(inf_gap.iter().all(|c| c.x.is_finite() && c.w >= 0.0));
        let nan_inset = rect(5.0, 5.0, 20.0, 20.0).inset(f32::NAN, f32::INFINITY);
        assert!(nan_inset.x.is_finite() && nan_inset.y.is_finite() && nan_inset.w >= 0.0 && nan_inset.h >= 0.0);
    }

    #[test]
    fn concentric_radius_and_rect_method_clamp_properly() {
        assert_eq!(concentric_radius(16.0, 6.0), 10.0);
        assert_eq!(concentric_radius(10.0, 8.0), 4.0);
        assert_eq!(concentric_radius(6.0, 20.0), 4.0);
        assert_eq!(concentric_radius(0.0, 6.0), 0.0);
        assert_eq!(concentric_radius(-4.0, 2.0), 0.0);
        assert_eq!(concentric_radius(f32::NAN, 4.0), 0.0);
        assert_eq!(concentric_radius(16.0, -5.0), 16.0);

        let card = rect(8.0, 8.0, 120.0, 40.0);
        assert_eq!(card.concentric(16.0, 6.0), 10.0);
        assert_eq!(card.concentric(8.0, 8.0), 4.0);
        assert_eq!(card.concentric(0.0, 4.0), 0.0);

        // Tiny strip clamps to half its shortest dimension so radius never exceeds pill geometry.
        let strip = rect(0.0, 0.0, 40.0, 6.0);
        assert_eq!(strip.concentric(16.0, 6.0), 3.0);
    }

    #[test]
    fn safe_triangle_handles_all_cardinal_diagonal_and_outside_points() {
        let target = rect(100.0, 100.0, 100.0, 100.0);

        // Approach from left (anchor left of submenu).
        let left_anchor = (20.0, 150.0);
        assert!(in_safe_triangle((60.0, 150.0), left_anchor, target));
        assert!(in_safe_triangle((70.0, 130.0), left_anchor, target));
        assert!(in_safe_triangle((70.0, 170.0), left_anchor, target));
        assert!(in_safe_triangle((120.0, 150.0), left_anchor, target)); // inside target
        assert!(!in_safe_triangle((10.0, 150.0), left_anchor, target)); // moving backward
        assert!(!in_safe_triangle((60.0, 90.0), left_anchor, target)); // above tunnel
        assert!(!in_safe_triangle((60.0, 210.0), left_anchor, target)); // below tunnel
        assert!(!in_safe_triangle((220.0, 150.0), left_anchor, target)); // past far edge

        // Approach from right.
        let right_anchor = (280.0, 150.0);
        assert!(in_safe_triangle((240.0, 150.0), right_anchor, target));
        assert!(in_safe_triangle((230.0, 135.0), right_anchor, target));
        assert!(!in_safe_triangle((295.0, 150.0), right_anchor, target));
        assert!(!in_safe_triangle((240.0, 80.0), right_anchor, target));

        // Approach from bottom (bottom taskbar -> flyout panel above).
        let bottom_anchor = (150.0, 260.0);
        assert!(in_safe_triangle((150.0, 230.0), bottom_anchor, target));
        assert!(in_safe_triangle((130.0, 215.0), bottom_anchor, target));
        assert!(in_safe_triangle((170.0, 215.0), bottom_anchor, target));
        assert!(!in_safe_triangle((150.0, 280.0), bottom_anchor, target));
        assert!(!in_safe_triangle((80.0, 230.0), bottom_anchor, target));

        // Approach from top (top taskbar -> flyout panel below).
        let top_anchor = (150.0, 40.0);
        assert!(in_safe_triangle((150.0, 70.0), top_anchor, target));
        assert!(in_safe_triangle((135.0, 85.0), top_anchor, target));
        assert!(!in_safe_triangle((150.0, 20.0), top_anchor, target));
        assert!(!in_safe_triangle((220.0, 70.0), top_anchor, target));

        // Diagonal approach from bottom-left (silhouette corners TL & BR).
        let diag_anchor = (20.0, 260.0);
        assert!(in_safe_triangle((80.0, 200.0), diag_anchor, target));
        assert!(in_safe_triangle((95.0, 180.0), diag_anchor, target));
        assert!(!in_safe_triangle((10.0, 260.0), diag_anchor, target));
        assert!(!in_safe_triangle((40.0, 100.0), diag_anchor, target));

        // Degenerate / non-finite inputs safely return false.
        assert!(!in_safe_triangle((50.0, 50.0), (0.0, 0.0), rect(100.0, 100.0, 0.0, 50.0)));
        assert!(!in_safe_triangle((f32::NAN, 150.0), left_anchor, target));
    }
}
