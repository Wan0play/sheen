//! Where the islands go: side by side, the whole row in the middle of the screen.

use crate::{rect, Rect};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Item<K> {
    pub kind: K,
    pub w: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed<K> {
    pub kind: K,
    pub x: f32,
    pub w: f32,
}

/// A row of islands, centred as a whole.
pub fn row<K: Copy>(items: &[Item<K>], width: f32, gap: f32) -> Vec<Placed<K>> {
    let total = items.iter().map(|i| i.w + gap).sum::<f32>() - gap;
    let mut x = ((width - total) / 2.0).round();
    let mut out = Vec::with_capacity(items.len());
    for i in items {
        out.push(Placed { kind: i.kind, x, w: i.w });
        x += i.w + gap;
    }
    out
}

/// One island of a row takes a different width and the others make room for it. `hold` says which
/// point of it stays where it was: 0 is the left edge, 1 the right one. Who no longer fits is left out.
pub fn grow<K: Copy + PartialEq>(row: &[Placed<K>], who: K, w: f32, hold: f32, width: f32, gap: f32, margin: f32) -> Vec<Placed<K>> {
    let Some(at) = row.iter().position(|p| p.kind == who) else { return row.to_vec() };
    let (old, last) = (row[at], (width - margin - w).max(margin));
    let new = Placed { x: (old.x + (old.w - w) * hold).round().clamp(margin, last), w, ..old };
    let mut out = vec![new];
    let mut x = new.x;
    for p in row[..at].iter().rev() {
        x -= gap + p.w;
        if x < margin {
            break;
        }
        out.insert(0, Placed { x, ..*p });
    }
    let mut x = new.x + new.w + gap;
    for p in &row[at + 1..] {
        if x + p.w > width - margin {
            break;
        }
        out.push(Placed { x, ..*p });
        x += p.w + gap;
    }
    out
}

/// How many apps fit. With overflow one slot goes to the "more" button.
pub fn fit_apps(count: usize, slot: f32, pad: f32, room: f32) -> usize {
    if !slot.is_finite() || !pad.is_finite() || !room.is_finite() || slot <= 0.0 || room < slot {
        return 0;
    }
    let slots = ((room - pad) / slot).floor().max(0.0) as usize;
    if count <= slots {
        count
    } else {
        slots.saturating_sub(1)
    }
}

/// Where a dragged thing belongs, given the centres of all things in order (its own included).
/// A neighbour gives way only once the pointer passes its centre.
pub fn drop_index(centres: &[f32], from: usize, x: f32) -> usize {
    let mut i = from;
    while i + 1 < centres.len() && x > centres[i + 1] {
        i += 1;
    }
    while i > 0 && x < centres[i - 1] {
        i -= 1;
    }
    i
}

pub fn move_item<T>(v: &mut Vec<T>, from: usize, to: usize) {
    if from != to && from < v.len() && to < v.len() {
        let x = v.remove(from);
        v.insert(to, x);
    }
}

/// Where a window of that size goes when it is dropped at a point: around it, but never over the
/// edges of `work`, and no larger than that.
pub fn land(size: (f32, f32), at: (f32, f32), work: Rect) -> Rect {
    if !work.x.is_finite() || !work.y.is_finite() || !work.w.is_finite() || !work.h.is_finite() {
        return rect(0.0, 0.0, 0.0, 0.0);
    }
    let work_w = work.w.max(0.0);
    let work_h = work.h.max(0.0);
    let sw = if size.0.is_finite() { size.0.max(0.0) } else { 0.0 };
    let sh = if size.1.is_finite() { size.1.max(0.0) } else { 0.0 };
    let ax = if at.0.is_finite() { at.0 } else { work.x };
    let ay = if at.1.is_finite() { at.1 } else { work.y };
    let (w, h) = (sw.min(work_w), sh.min(work_h));
    let within = |v: f32, a: f32, b: f32| v.clamp(a, b.max(a)).round();
    rect(within(ax - w / 2.0, work.x, work.x + work_w - w), within(ay - h / 2.0, work.y, work.y + work_h - h), w, h)
}

/// All 14 built-in window tiling/snapping zones.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SnapZone {
    HalfLeft,
    HalfRight,
    TopHalf,
    BottomHalf,
    QuarterTL,
    QuarterTR,
    QuarterBL,
    QuarterBR,
    ThirdLeft,
    ThirdCenter,
    ThirdRight,
    TwoThirdsLeft,
    TwoThirdsRight,
    CenterFocus,
}

impl SnapZone {
    pub const ALL: [SnapZone; 14] = [
        SnapZone::HalfLeft,
        SnapZone::HalfRight,
        SnapZone::TopHalf,
        SnapZone::BottomHalf,
        SnapZone::QuarterTL,
        SnapZone::QuarterTR,
        SnapZone::QuarterBL,
        SnapZone::QuarterBR,
        SnapZone::ThirdLeft,
        SnapZone::ThirdCenter,
        SnapZone::ThirdRight,
        SnapZone::TwoThirdsLeft,
        SnapZone::TwoThirdsRight,
        SnapZone::CenterFocus,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            SnapZone::HalfLeft => "Left half",
            SnapZone::HalfRight => "Right half",
            SnapZone::TopHalf => "Top half",
            SnapZone::BottomHalf => "Bottom half",
            SnapZone::QuarterTL => "Top-left quarter",
            SnapZone::QuarterTR => "Top-right quarter",
            SnapZone::QuarterBL => "Bottom-left quarter",
            SnapZone::QuarterBR => "Bottom-right quarter",
            SnapZone::ThirdLeft => "Left third",
            SnapZone::ThirdCenter => "Center third",
            SnapZone::ThirdRight => "Right third",
            SnapZone::TwoThirdsLeft => "Left two-thirds",
            SnapZone::TwoThirdsRight => "Right two-thirds",
            SnapZone::CenterFocus => "Center focus",
        }
    }
}

/// Computes the snapped window rectangle inside `work` with `gap` spacing.
pub fn snap_rect(work: Rect, zone: SnapZone, gap: f32) -> Rect {
    if !work.x.is_finite() || !work.y.is_finite() || !work.w.is_finite() || !work.h.is_finite() {
        return rect(0.0, 0.0, 0.0, 0.0);
    }
    let work_w = work.w.max(0.0);
    let work_h = work.h.max(0.0);
    let g = if gap.is_finite() { gap.max(0.0) } else { 0.0 };
    let gx = g.min(work_w / 2.0);
    let gy = g.min(work_h / 2.0);
    let wx = work.x + gx;
    let wy = work.y + gy;
    let ww = (work_w - 2.0 * gx).max(0.0);
    let wh = (work_h - 2.0 * gy).max(0.0);
    let igx = g.min(ww);
    let igy = g.min(wh);
    let third_g = g.min(ww / 2.0);
    let half_w = ((ww - igx) / 2.0).max(0.0);
    let half_h = ((wh - igy) / 2.0).max(0.0);
    let third_w = ((ww - 2.0 * third_g) / 3.0).max(0.0);
    let r = match zone {
        SnapZone::HalfLeft => rect(wx, wy, half_w, wh),
        SnapZone::HalfRight => rect(wx + half_w + igx, wy, (ww - half_w - igx).max(0.0), wh),
        SnapZone::TopHalf => rect(wx, wy, ww, half_h),
        SnapZone::BottomHalf => rect(wx, wy + half_h + igy, ww, (wh - half_h - igy).max(0.0)),
        SnapZone::QuarterTL => rect(wx, wy, half_w, half_h),
        SnapZone::QuarterTR => rect(wx + half_w + igx, wy, (ww - half_w - igx).max(0.0), half_h),
        SnapZone::QuarterBL => rect(wx, wy + half_h + igy, half_w, (wh - half_h - igy).max(0.0)),
        SnapZone::QuarterBR => rect(wx + half_w + igx, wy + half_h + igy, (ww - half_w - igx).max(0.0), (wh - half_h - igy).max(0.0)),
        SnapZone::ThirdLeft => rect(wx, wy, third_w, wh),
        SnapZone::ThirdCenter => rect(wx + third_w + third_g, wy, third_w, wh),
        SnapZone::ThirdRight => rect(wx + 2.0 * (third_w + third_g), wy, (ww - 2.0 * (third_w + third_g)).max(0.0), wh),
        SnapZone::TwoThirdsLeft => rect(wx, wy, (2.0 * third_w + third_g).min(ww), wh),
        SnapZone::TwoThirdsRight => rect(wx + third_w + third_g, wy, (ww - third_w - third_g).max(0.0), wh),
        SnapZone::CenterFocus => {
            let cw = (ww * 0.72).round();
            let ch = (wh * 0.86).round();
            rect(wx + (ww - cw) / 2.0, wy + (wh - ch) / 2.0, cw, ch)
        }
    };
    rect(r.x.round(), r.y.round(), r.w.round().max(0.0), r.h.round().max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_dropped_window_stays_on_its_screen() {
        let work = rect(-1920.0, 360.0, 1920.0, 1040.0);
        assert_eq!(land((800.0, 600.0), (-960.0, 880.0), work), rect(-1360.0, 580.0, 800.0, 600.0));
        assert_eq!(land((800.0, 600.0), (-1919.0, 361.0), work), rect(-1920.0, 360.0, 800.0, 600.0));
        assert_eq!(land((800.0, 600.0), (-1.0, 1399.0), work), rect(-800.0, 800.0, 800.0, 600.0));
        assert_eq!(land((2560.0, 1400.0), (-5.0, 900.0), work), work);
    }
    fn it(k: char, w: f32) -> Item<char> {
        Item { kind: k, w }
    }
    fn even(p: &[Placed<char>]) -> bool {
        p.windows(2).all(|w| (w[1].x - w[0].x - w[0].w - 8.0).abs() < 1e-3)
    }
    #[test]
    fn the_row_is_centred_whatever_is_in_it() {
        for items in [vec![it('p', 230.0)], vec![it('s', 232.0), it('p', 230.0), it('a', 346.0), it('i', 96.0)], vec![it('p', 200.0), it('a', 300.0)]] {
            let p = row(&items, 1920.0, 8.0);
            let last = p.last().unwrap();
            assert!(even(&p) && p.len() == items.len(), "{p:?}");
            assert!((p[0].x - (1920.0 - last.x - last.w)).abs() <= 1.0, "{p:?}");
        }
    }
    #[test]
    fn neighbours_step_back_from_the_one_that_grows() {
        let r = row(&[it('s', 200.0), it('p', 200.0), it('a', 300.0)], 1200.0, 8.0);
        let p = grow(&r, 'p', 400.0, 0.5, 1200.0, 8.0, 8.0);
        assert!(even(&p) && p.len() == 3);
        assert_eq!(p[1].x + 200.0, r[1].x + 100.0, "it stays over the same place");
        // The one at the end grows outwards and nobody has to move.
        let p = grow(&r, 's', 300.0, 1.0, 1200.0, 8.0, 8.0);
        assert_eq!((p[0].x + p[0].w, p[1], p[2]), (r[0].x + r[0].w, r[1], r[2]));
    }
    #[test]
    fn what_grows_stays_on_the_screen() {
        let r = row(&[it('w', 100.0), it('s', 200.0), it('p', 200.0), it('a', 300.0)], 1000.0, 8.0);
        let p = grow(&r, 's', 400.0, 1.0, 1000.0, 8.0, 8.0);
        assert_eq!(p[0], Placed { kind: 's', x: 8.0, w: 400.0 });
        assert!(even(&p) && p.last().unwrap().x + p.last().unwrap().w <= 992.0);
        assert_eq!(p.iter().map(|p| p.kind).collect::<String>(), "spa", "the outermost gives way");
    }
    #[test]
    fn overflow_keeps_room_for_more() {
        assert_eq!(fit_apps(5, 40.0, 10.0, 210.0), 5);
        assert_eq!(fit_apps(6, 40.0, 10.0, 210.0), 4);
        assert_eq!(fit_apps(3, 40.0, 10.0, 0.0), 0);
        assert_eq!(fit_apps(1, 40.0, 10.0, 0.0), 0);
        assert_eq!(fit_apps(1, 0.0, 10.0, 200.0), 0);
    }
    #[test]
    fn neighbours_wait_for_the_pointer() {
        let c = [20.0, 60.0, 100.0, 140.0];
        assert_eq!(drop_index(&c, 1, 95.0), 1);
        assert_eq!(drop_index(&c, 1, 101.0), 2);
        assert_eq!(drop_index(&c, 1, 500.0), 3);
        assert_eq!(drop_index(&c, 3, 19.0), 0);
        let mut v = vec![1, 2, 3, 4];
        move_item(&mut v, 0, 2);
        assert_eq!(v, [2, 3, 1, 4]);
    }
    #[test]
    fn snap_rect_covers_all_14_zones() {
        let work = rect(0.0, 0.0, 1920.0, 1080.0);
        for zone in SnapZone::ALL {
            let r = snap_rect(work, zone, 8.0);
            assert!(r.x >= work.x && r.y >= work.y && r.right() <= work.right() && r.bottom() <= work.bottom(), "{zone:?}: {r:?}");
            assert!(r.w > 100.0 && r.h > 100.0, "{zone:?}: {r:?}");
        }
        let l = snap_rect(work, SnapZone::HalfLeft, 0.0);
        let r = snap_rect(work, SnapZone::HalfRight, 0.0);
        assert_eq!(l.w + r.w, 1920.0);
        assert_eq!(l.right(), r.x);

        // Large gap on tiny work rect stays clamped inside work.
        let tiny = rect(10.0, 20.0, 12.0, 12.0);
        for zone in SnapZone::ALL {
            let sr = snap_rect(tiny, zone, 40.0);
            assert!(sr.x >= tiny.x && sr.y >= tiny.y && sr.right() <= tiny.right() && sr.bottom() <= tiny.bottom(), "{zone:?}: {sr:?}");
            assert!(sr.w >= 0.0 && sr.h >= 0.0);
        }
    }
}
