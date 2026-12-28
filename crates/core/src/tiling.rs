//! Hybrid auto-tiling, scrollable strip layout, workspace sessions, and drag-snap zones.
use crate::config::{SavedWindowCfg, WorkspaceSessionCfg};
use crate::{rect, Rect};

const MASTER_RATIO_MIN: f32 = 0.25;
const MASTER_RATIO_MAX: f32 = 0.75;
const MASTER_RATIO_DEFAULT: f32 = 0.55;
const STRIP_WIDTH_MIN: f32 = 0.25;
const STRIP_WIDTH_MAX: f32 = 1.0;
const STRIP_WIDTH_DEFAULT: f32 = 0.52;
const ULTRAWIDE_MIN_ASPECT: f32 = 2.0;

fn sanitize_gap(gap: f32) -> f32 {
    if gap.is_finite() {
        gap.max(0.0)
    } else {
        0.0
    }
}

fn sanitize_work(work: Rect) -> Option<Rect> {
    if !work.x.is_finite() || !work.y.is_finite() || !work.w.is_finite() || !work.h.is_finite() {
        return None;
    }
    Some(rect(work.x, work.y, work.w.max(0.0), work.h.max(0.0)))
}

fn padded_inner(work: Rect, gap: f32) -> (f32, f32, f32, f32, f32) {
    let g = sanitize_gap(gap);
    let outer_x = g.min(work.w / 2.0);
    let outer_y = g.min(work.h / 2.0);
    let wx = work.x + outer_x;
    let wy = work.y + outer_y;
    let ww = (work.w - 2.0 * outer_x).max(0.0);
    let wh = (work.h - 2.0 * outer_y).max(0.0);
    (wx, wy, ww, wh, g)
}

/// Solves a classic Master-Stack tiling layout inside `work`.
///
/// - `count == 0` returns an empty vector.
/// - `count == 1` fills the padded work area.
/// - `count >= 2` places window 0 on the left with `master_ratio` clamped to `[0.25, 0.75]`
///   and stacks the remaining `count - 1` windows evenly on the right.
/// - Never produces negative widths or heights.
pub fn solve_master_stack(work: Rect, count: usize, master_ratio: f32, gap: f32) -> Vec<Rect> {
    if count == 0 {
        return Vec::new();
    }
    let Some(work) = sanitize_work(work) else {
        return vec![rect(0.0, 0.0, 0.0, 0.0); count];
    };
    let (wx, wy, ww, wh, g) = padded_inner(work, gap);
    let wx_r = wx.round();
    let wy_r = wy.round();
    let ww_r = ww.round().max(0.0);
    let wh_r = wh.round().max(0.0);

    if count == 1 {
        return vec![rect(wx_r, wy_r, ww_r, wh_r)];
    }

    let ratio = if master_ratio.is_finite() { master_ratio.clamp(MASTER_RATIO_MIN, MASTER_RATIO_MAX) } else { MASTER_RATIO_DEFAULT };
    let inner_gap_x = g.round().min(ww_r);
    let avail_w = (ww_r - inner_gap_x).max(0.0);
    let master_w = (avail_w * ratio).round().clamp(0.0, avail_w);
    let stack_w = (avail_w - master_w).max(0.0);
    let stack_x = wx_r + master_w + inner_gap_x;

    let mut out = Vec::with_capacity(count);
    out.push(rect(wx_r, wy_r, master_w, wh_r));

    let stack_n = count - 1;
    let gaps_y = stack_n.saturating_sub(1) as f32;
    let step_gap_y = if stack_n > 1 { g.round().min((wh_r / gaps_y).floor().max(0.0)) } else { 0.0 };
    let avail_h = (wh_r - step_gap_y * gaps_y).max(0.0);

    for i in 0..stack_n {
        let y0 = (avail_h * (i as f32) / (stack_n as f32)).round();
        let y1 = (avail_h * ((i + 1) as f32) / (stack_n as f32)).round();
        let h = (y1 - y0).max(0.0);
        let y = wy_r + y0 + (i as f32) * step_gap_y;
        out.push(rect(stack_x, y, stack_w, h));
    }

    out
}

/// One window slot along a `niri`-style horizontal scrollable strip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StripSlot {
    pub rect: Rect,
    pub visible: bool,
    pub index: usize,
}

fn strip_column_widths(inner_w: f32, widths_frac: &[f32]) -> Vec<f32> {
    widths_frac
        .iter()
        .map(|&f| {
            let clamped = if f.is_finite() { f.clamp(STRIP_WIDTH_MIN, STRIP_WIDTH_MAX) } else { STRIP_WIDTH_DEFAULT };
            (inner_w * clamped).round().clamp(0.0, inner_w)
        })
        .collect()
}

/// Solves a `niri`-style scrollable horizontal strip layout.
///
/// Opening a new window appends it to the right without shrinking any existing column.
/// Each column width fraction is clamped to `[0.25, 1.0]` of the usable strip width, and
/// `visible` reports whether the column intersects `work`.
pub fn solve_scroll_strip(work: Rect, widths_frac: &[f32], scroll_x: f32, gap: f32) -> Vec<StripSlot> {
    if widths_frac.is_empty() {
        return Vec::new();
    }
    let Some(work) = sanitize_work(work) else {
        return (0..widths_frac.len()).map(|index| StripSlot { rect: rect(0.0, 0.0, 0.0, 0.0), visible: false, index }).collect();
    };
    let (wx, wy, ww, wh, g) = padded_inner(work, gap);
    let scroll = if scroll_x.is_finite() { scroll_x } else { 0.0 };
    let col_widths = strip_column_widths(ww, widths_frac);
    let wy_r = wy.round();
    let wh_r = wh.round().max(0.0);
    let step_gap = g.round();

    let mut cursor = 0.0f32;
    let mut out = Vec::with_capacity(widths_frac.len());
    for (index, col_w) in col_widths.into_iter().enumerate() {
        let x = (wx + cursor - scroll).round();
        let r = rect(x, wy_r, col_w, wh_r);
        let visible = r.w > 0.0 && r.h > 0.0 && r.right() > work.x && r.x < work.right();
        out.push(StripSlot { rect: r, visible, index });
        cursor += col_w + step_gap;
    }
    out
}

/// Computes the minimal horizontal scroll offset that brings column `focus_idx` completely
/// inside `work` (respecting outer padding `gap`).
pub fn scroll_to_reveal(work: Rect, widths_frac: &[f32], cur_scroll: f32, focus_idx: usize, gap: f32) -> f32 {
    let cur = if cur_scroll.is_finite() { cur_scroll.max(0.0) } else { 0.0 };
    if widths_frac.is_empty() || focus_idx >= widths_frac.len() {
        return cur;
    }
    let Some(work) = sanitize_work(work) else {
        return 0.0;
    };
    let (_, _, ww, _, g) = padded_inner(work, gap);
    let col_widths = strip_column_widths(ww, widths_frac);
    let step_gap = g.round();

    let mut rel_left = 0.0f32;
    for col_w in col_widths.iter().take(focus_idx) {
        rel_left += *col_w + step_gap;
    }
    let col_w = col_widths[focus_idx];
    let rel_right = rel_left + col_w;

    // Slot is fully inside [wx, wx + ww] iff:
    //   rel_right - ww <= scroll <= rel_left
    let min_scroll = (rel_right - ww).max(0.0);
    let max_scroll = rel_left.max(0.0);

    if cur < min_scroll {
        min_scroll
    } else if cur > max_scroll {
        max_scroll
    } else {
        cur
    }
}

/// A named glass drop zone on a monitor for drag-to-snap.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DragZone {
    pub id: &'static str,
    pub label: &'static str,
    pub rect: Rect,
}

/// Generates monitor-adaptive drag-to-snap zones inside `work`.
///
/// - Ultrawide monitors (`work.w / work.h >= 2.0`): 3-column ultrawide thirds + center-focus zone.
/// - Standard monitors (`work.w / work.h < 2.0`): left/right halves + 4 quarters.
pub fn drag_zones_for_monitor(work: Rect, gap: f32) -> Vec<DragZone> {
    let Some(work) = sanitize_work(work) else {
        return Vec::new();
    };
    let (wx, wy, ww, wh, g) = padded_inner(work, gap);
    let wx_r = wx.round();
    let wy_r = wy.round();
    let ww_r = ww.round().max(0.0);
    let wh_r = wh.round().max(0.0);
    let gr = g.round();

    let ultrawide = work.h > 0.0 && (work.w / work.h) >= ULTRAWIDE_MIN_ASPECT;
    if ultrawide {
        let gap2 = gr.min((ww_r / 2.0).floor().max(0.0));
        let avail_w = (ww_r - 2.0 * gap2).max(0.0);
        let w0 = (avail_w / 3.0).round();
        let w1 = ((avail_w * 2.0) / 3.0).round() - w0;
        let w2 = (avail_w - w0 - w1).max(0.0);
        let x0 = wx_r;
        let x1 = x0 + w0 + gap2;
        let x2 = x1 + w1 + gap2;

        let cf_w = (ww_r * 0.60).round().clamp(0.0, ww_r);
        let cf_h = (wh_r * 0.88).round().clamp(0.0, wh_r);
        let cf_x = (wx_r + (ww_r - cf_w) / 2.0).round();
        let cf_y = (wy_r + (wh_r - cf_h) / 2.0).round();

        vec![
            DragZone { id: "third-left", label: "Left third", rect: rect(x0, wy_r, w0.max(0.0), wh_r) },
            DragZone { id: "third-center", label: "Center third", rect: rect(x1, wy_r, w1.max(0.0), wh_r) },
            DragZone { id: "third-right", label: "Right third", rect: rect(x2, wy_r, w2, wh_r) },
            DragZone { id: "center-focus", label: "Center focus", rect: rect(cf_x, cf_y, cf_w, cf_h) },
        ]
    } else {
        let gap_x = gr.min(ww_r);
        let gap_y = gr.min(wh_r);
        let left_w = ((ww_r - gap_x) / 2.0).round().max(0.0);
        let right_w = (ww_r - gap_x - left_w).max(0.0);
        let right_x = wx_r + left_w + gap_x;

        let top_h = ((wh_r - gap_y) / 2.0).round().max(0.0);
        let bot_h = (wh_r - gap_y - top_h).max(0.0);
        let bot_y = wy_r + top_h + gap_y;

        vec![
            DragZone { id: "half-left", label: "Left half", rect: rect(wx_r, wy_r, left_w, wh_r) },
            DragZone { id: "half-right", label: "Right half", rect: rect(right_x, wy_r, right_w, wh_r) },
            DragZone { id: "quarter-tl", label: "Top-left quarter", rect: rect(wx_r, wy_r, left_w, top_h) },
            DragZone { id: "quarter-tr", label: "Top-right quarter", rect: rect(right_x, wy_r, right_w, top_h) },
            DragZone { id: "quarter-bl", label: "Bottom-left quarter", rect: rect(wx_r, bot_y, left_w, bot_h) },
            DragZone { id: "quarter-br", label: "Bottom-right quarter", rect: rect(right_x, bot_y, right_w, bot_h) },
        ]
    }
}

fn rect_area(r: Rect) -> f32 {
    r.w.max(0.0) * r.h.max(0.0)
}

fn rects_overlap_interior(a: Rect, b: Rect) -> bool {
    let ix = a.right().min(b.right()) - a.x.max(b.x);
    let iy = a.bottom().min(b.bottom()) - a.y.max(b.y);
    ix > 1.0 && iy > 1.0
}

fn rect_strictly_contains(outer: Rect, inner: Rect) -> bool {
    inner.x >= outer.x - 1.0 && inner.y >= outer.y - 1.0 && inner.right() <= outer.right() + 1.0 && inner.bottom() <= outer.bottom() + 1.0 && rect_area(outer) > rect_area(inner) + 1.0
}

fn rect_distance(r: Rect, pt: (f32, f32)) -> (f32, f32) {
    let dx = if pt.0 < r.x {
        r.x - pt.0
    } else if pt.0 > r.right() {
        pt.0 - r.right()
    } else {
        0.0
    };
    let dy = if pt.1 < r.y {
        r.y - pt.1
    } else if pt.1 > r.bottom() {
        pt.1 - r.bottom()
    } else {
        0.0
    };
    (dx, dy)
}

fn rect_contains_inclusive(r: Rect, pt: (f32, f32)) -> bool {
    r.w > 0.0 && r.h > 0.0 && pt.0 >= r.x && pt.0 <= r.right() && pt.1 >= r.y && pt.1 <= r.bottom()
}

fn bounding_union(zones: &[DragZone], indices: &[usize]) -> Rect {
    let first = zones[indices[0]].rect;
    let mut left = first.x;
    let mut top = first.y;
    let mut right = first.right();
    let mut bottom = first.bottom();
    for &i in &indices[1..] {
        let r = zones[i].rect;
        left = left.min(r.x);
        top = top.min(r.y);
        right = right.max(r.right());
        bottom = bottom.max(r.bottom());
    }
    rect(left, top, (right - left).max(0.0), (bottom - top).max(0.0))
}

/// Identifies composite/overlay zones (those strictly containing another zone or overlapping
/// two or more mutually disjoint zones) so border-spanning operates cleanly on atomic grid tiles.
fn is_composite_zone(zones: &[DragZone], idx: usize) -> bool {
    let r = zones[idx].rect;
    if r.w <= 0.0 || r.h <= 0.0 {
        return false;
    }
    let mut overlapped = Vec::new();
    for (j, other) in zones.iter().enumerate() {
        if j == idx || other.rect.w <= 0.0 || other.rect.h <= 0.0 {
            continue;
        }
        if rect_strictly_contains(r, other.rect) {
            return true;
        }
        if rects_overlap_interior(r, other.rect) {
            overlapped.push(j);
        }
    }
    for a in 0..overlapped.len() {
        for b in (a + 1)..overlapped.len() {
            if !rects_overlap_interior(zones[overlapped[a]].rect, zones[overlapped[b]].rect) {
                return true;
            }
        }
    }
    false
}

/// Hit-tests `pt` against `zones`, returning either a single matched zone or the bounding union
/// of adjacent zones when hovering within `span_margin` of the border between them.
pub fn hit_drag_zones(zones: &[DragZone], pt: (f32, f32), span_margin: f32) -> Option<(Vec<usize>, Rect)> {
    if zones.is_empty() || !pt.0.is_finite() || !pt.1.is_finite() {
        return None;
    }
    let m = if span_margin.is_finite() { span_margin.max(0.0) } else { 0.0 };

    let mut base = Vec::with_capacity(zones.len());
    let mut composite = Vec::new();
    for (i, z) in zones.iter().enumerate() {
        if z.rect.w <= 0.0 || z.rect.h <= 0.0 {
            continue;
        }
        if is_composite_zone(zones, i) {
            composite.push(i);
        } else {
            base.push(i);
        }
    }

    // 1. Check for multi-zone border spanning among adjacent base (atomic) zones.
    let near: Vec<usize> = base
        .iter()
        .copied()
        .filter(|&i| {
            let (dx, dy) = rect_distance(zones[i].rect, pt);
            dx <= m && dy <= m
        })
        .collect();

    if near.len() >= 2 {
        let union = bounding_union(zones, &near);
        if rect_contains_inclusive(union, pt) {
            return Some((near, union));
        }
    }

    // 2. Check for single-zone strict containment among base zones (smallest area wins on ties).
    if let Some(&best) = base.iter().filter(|&&i| rect_contains_inclusive(zones[i].rect, pt)).min_by(|&&a, &&b| rect_area(zones[a].rect).total_cmp(&rect_area(zones[b].rect)).then(a.cmp(&b))) {
        return Some((vec![best], zones[best].rect));
    }

    // 3. Fallback to composite/overlay zones if the point falls outside all base zones.
    if let Some(&best) = composite.iter().filter(|&&i| rect_contains_inclusive(zones[i].rect, pt)).min_by(|&&a, &&b| rect_area(zones[a].rect).total_cmp(&rect_area(zones[b].rect)).then(a.cmp(&b))) {
        return Some((vec![best], zones[best].rect));
    }

    None
}

/// Captures a window rectangle normalized to `[0.0..=1.0]` relative to its monitor `work` area
/// so restoring adapts cleanly across DPI and resolution changes.
pub fn snapshot_window(exe: &str, aumid: &str, monitor: usize, win_rect: Rect, work: Rect, maximized: bool) -> SavedWindowCfg {
    let (x, y, w, h) = match sanitize_work(work) {
        Some(work) if work.w > 0.0 && work.h > 0.0 => {
            let wr = sanitize_work(win_rect).unwrap_or(work);
            (((wr.x - work.x) / work.w).clamp(0.0, 1.0), ((wr.y - work.y) / work.h).clamp(0.0, 1.0), (wr.w / work.w).clamp(0.0, 1.0), (wr.h / work.h).clamp(0.0, 1.0))
        }
        _ => (0.0, 0.0, 1.0, 1.0),
    };
    SavedWindowCfg { exe: exe.to_string(), aumid: aumid.to_string(), monitor, x, y, w, h, maximized }
}

/// Denormalizes a saved window rectangle onto `work`, clamping cleanly inside `work`.
pub fn restore_window_rect(saved: &SavedWindowCfg, work: Rect) -> Rect {
    let Some(work) = sanitize_work(work) else {
        return rect(0.0, 0.0, 0.0, 0.0);
    };
    if work.w <= 0.0 || work.h <= 0.0 {
        return rect(work.x, work.y, 0.0, 0.0);
    }
    let sx = if saved.x.is_finite() { saved.x.clamp(0.0, 1.0) } else { 0.0 };
    let sy = if saved.y.is_finite() { saved.y.clamp(0.0, 1.0) } else { 0.0 };
    let sw = if saved.w.is_finite() { saved.w.clamp(0.0, 1.0) } else { 0.0 };
    let sh = if saved.h.is_finite() { saved.h.clamp(0.0, 1.0) } else { 0.0 };

    if saved.maximized && sw <= 0.0 && sh <= 0.0 {
        return work;
    }

    let w = (sw * work.w).round().clamp(0.0, work.w);
    let h = (sh * work.h).round().clamp(0.0, work.h);
    let max_x = (work.right() - w).max(work.x);
    let max_y = (work.bottom() - h).max(work.y);
    let x = (work.x + sx * work.w).round().clamp(work.x, max_x);
    let y = (work.y + sy * work.h).round().clamp(work.y, max_y);
    rect(x, y, w, h)
}

/// Inserts or replaces a named `WorkspaceSessionCfg` (case-insensitive name match).
pub fn upsert_session(sessions: &mut Vec<WorkspaceSessionCfg>, session: WorkspaceSessionCfg) {
    if let Some(slot) = sessions.iter_mut().find(|s| s.name.eq_ignore_ascii_case(&session.name)) {
        *slot = session;
    } else {
        sessions.push(session);
    }
}

/// Computes restored `(monitor_index, Rect)` pairs for every window in `session`, safely
/// falling back to the primary monitor (`0`) when a saved monitor index is no longer connected.
pub fn restore_session_rects(session: &WorkspaceSessionCfg, monitor_works: &[Rect]) -> Vec<(usize, Rect)> {
    if monitor_works.is_empty() {
        return Vec::new();
    }
    session
        .windows
        .iter()
        .map(|w| {
            let idx = if w.monitor < monitor_works.len() { w.monitor } else { 0 };
            (idx, restore_window_rect(w, monitor_works[idx]))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn master_stack_handles_zero_one_two_and_many_windows() {
        let work = rect(0.0, 0.0, 1920.0, 1080.0);
        assert!(solve_master_stack(work, 0, 0.55, 8.0).is_empty());

        let one = solve_master_stack(work, 1, 0.55, 8.0);
        assert_eq!(one, vec![rect(8.0, 8.0, 1904.0, 1064.0)]);

        let two = solve_master_stack(work, 2, 0.5, 8.0);
        assert_eq!(two.len(), 2);
        assert_eq!(two[0].x, 8.0);
        assert_eq!(two[1].x, two[0].right() + 8.0);
        assert_eq!(two[1].right(), 1912.0);
        assert_eq!(two[0].h, 1064.0);
        assert_eq!(two[1].h, 1064.0);

        let four = solve_master_stack(work, 4, 0.55, 8.0);
        assert_eq!(four.len(), 4);
        assert_eq!(four[0].y, 8.0);
        assert_eq!(four[0].bottom(), 1072.0);
        assert_eq!(four[1].y, 8.0);
        assert_eq!(four[2].y, four[1].bottom() + 8.0);
        assert_eq!(four[3].y, four[2].bottom() + 8.0);
        assert_eq!(four[3].bottom(), 1072.0);
        for r in &four {
            assert!(r.w > 0.0 && r.h > 0.0);
            assert!(r.x >= work.x && r.y >= work.y && r.right() <= work.right() && r.bottom() <= work.bottom());
        }
    }

    #[test]
    fn master_stack_clamps_ratio_and_never_produces_negative_dimensions() {
        let work = rect(100.0, 50.0, 1000.0, 800.0);
        let lo = solve_master_stack(work, 2, 0.01, 0.0);
        let hi = solve_master_stack(work, 2, 0.99, 0.0);
        assert_eq!(lo[0].w, 250.0);
        assert_eq!(lo[1].w, 750.0);
        assert_eq!(hi[0].w, 750.0);
        assert_eq!(hi[1].w, 250.0);

        // Extreme gap & tiny/degenerate work rects must never yield negative widths or heights.
        for tiny in [rect(0.0, 0.0, 10.0, 10.0), rect(0.0, 0.0, 0.0, 0.0), rect(0.0, 0.0, -50.0, -20.0)] {
            for r in solve_master_stack(tiny, 5, f32::NAN, 40.0) {
                assert!(r.w >= 0.0 && r.h >= 0.0 && r.x.is_finite() && r.y.is_finite(), "bad rect: {r:?}");
            }
        }
    }

    #[test]
    fn scroll_strip_does_not_shrink_existing_windows_and_clamps_widths() {
        let work = rect(0.0, 0.0, 1016.0, 800.0); // inner_w = 1000 with gap = 8
        let two = solve_scroll_strip(work, &[0.5, 0.6], 0.0, 8.0);
        let three = solve_scroll_strip(work, &[0.5, 0.6, 0.5], 0.0, 8.0);
        assert_eq!(two.len(), 2);
        assert_eq!(three.len(), 3);
        assert_eq!(two[0].rect, three[0].rect, "appending must not shrink window 0");
        assert_eq!(two[1].rect, three[1].rect, "appending must not shrink window 1");
        assert_eq!(three[0].rect.w, 500.0);
        assert_eq!(three[1].rect.w, 600.0);
        assert_eq!(three[2].rect.x, three[1].rect.right() + 8.0);
        assert!(three[0].visible);
        assert!(three[1].visible);
        assert!(!three[2].visible, "third column starts past work.right()");

        // Width clamping to [0.25, 1.0].
        let clamped = solve_scroll_strip(work, &[0.05, 2.5], 0.0, 8.0);
        assert_eq!(clamped[0].rect.w, 250.0);
        assert_eq!(clamped[1].rect.w, 1000.0);
    }

    #[test]
    fn scroll_to_reveal_minimally_pans_into_view() {
        let work = rect(0.0, 0.0, 1016.0, 800.0); // inner_w = 1000, wx = 8
        let widths = [0.6, 0.6, 0.5];

        // Column 0 is already fully inside at scroll = 0.
        assert_eq!(scroll_to_reveal(work, &widths, 0.0, 0, 8.0), 0.0);

        // Column 1 ends at 600 + 8 + 600 = 1208 -> minimal scroll right is 208.
        let s1 = scroll_to_reveal(work, &widths, 0.0, 1, 8.0);
        assert_eq!(s1, 208.0);
        let slots1 = solve_scroll_strip(work, &widths, s1, 8.0);
        assert!(slots1[1].rect.x >= work.x + 8.0 && slots1[1].rect.right() <= work.right() - 8.0);
        assert!(slots1[1].visible);

        // Column 2 ends at 1208 + 8 + 500 = 1716 -> minimal scroll right is 716.
        let s2 = scroll_to_reveal(work, &widths, s1, 2, 8.0);
        assert_eq!(s2, 716.0);
        let slots2 = solve_scroll_strip(work, &widths, s2, 8.0);
        assert!(slots2[2].rect.x >= work.x + 8.0 && slots2[2].rect.right() <= work.right() - 8.0);
        assert!(!slots2[0].visible);
        assert!(slots2[2].visible);

        // Focusing back to column 1 from 716 pans minimally left to rel_left(1) = 608.
        let s_back1 = scroll_to_reveal(work, &widths, s2, 1, 8.0);
        assert_eq!(s_back1, 608.0);
        let slots_back1 = solve_scroll_strip(work, &widths, s_back1, 8.0);
        assert_eq!(slots_back1[1].rect.x, work.x + 8.0);

        // Already visible stays unchanged (zero extra motion).
        assert_eq!(scroll_to_reveal(work, &widths, s_back1, 1, 8.0), s_back1);

        // Focusing column 0 pans back to 0.
        assert_eq!(scroll_to_reveal(work, &widths, s_back1, 0, 8.0), 0.0);
    }

    #[test]
    fn drag_zones_adapt_between_ultrawide_and_standard_monitors() {
        let uw_work = rect(0.0, 0.0, 3440.0, 1440.0);
        let uw = drag_zones_for_monitor(uw_work, 8.0);
        let uw_ids: Vec<&str> = uw.iter().map(|z| z.id).collect();
        assert_eq!(uw_ids, vec!["third-left", "third-center", "third-right", "center-focus"]);
        for z in &uw {
            assert!(z.rect.w > 0.0 && z.rect.h > 0.0);
            assert!(z.rect.x >= uw_work.x && z.rect.y >= uw_work.y && z.rect.right() <= uw_work.right() && z.rect.bottom() <= uw_work.bottom());
        }

        let std_work = rect(0.0, 0.0, 1920.0, 1080.0);
        let std = drag_zones_for_monitor(std_work, 8.0);
        let std_ids: Vec<&str> = std.iter().map(|z| z.id).collect();
        assert_eq!(std_ids, vec!["half-left", "half-right", "quarter-tl", "quarter-tr", "quarter-bl", "quarter-br"]);
        for z in &std {
            assert!(z.rect.w > 0.0 && z.rect.h > 0.0);
            assert!(z.rect.x >= std_work.x && z.rect.y >= std_work.y && z.rect.right() <= std_work.right() && z.rect.bottom() <= std_work.bottom());
        }
    }

    #[test]
    fn hit_drag_zones_supports_single_hit_and_multi_zone_border_spanning() {
        // Ultrawide: single third hit and two-thirds border span.
        let uw_work = rect(0.0, 0.0, 3440.0, 1440.0);
        let uw = drag_zones_for_monitor(uw_work, 8.0);

        let (ids, r) = hit_drag_zones(&uw, (400.0, 720.0), 24.0).expect("left third");
        assert_eq!(ids, vec![0]);
        assert_eq!(r, uw[0].rect);

        // Hover on divider between left third and center third -> spans [0, 1].
        let divider_01 = (uw[0].rect.right() + uw[1].rect.x) / 2.0;
        let (ids, r) = hit_drag_zones(&uw, (divider_01, 720.0), 24.0).expect("span 0+1");
        assert_eq!(ids, vec![0, 1]);
        assert_eq!(r.x, uw[0].rect.x);
        assert_eq!(r.right(), uw[1].rect.right());
        assert_eq!(r.h, uw[0].rect.h);

        // Hover slightly inside center third but within span_margin of right third -> spans [1, 2].
        let near_12 = uw[1].rect.right() - 4.0;
        let (ids, r) = hit_drag_zones(&uw, (near_12, 720.0), 24.0).expect("span 1+2");
        assert_eq!(ids, vec![1, 2]);
        assert_eq!(r.x, uw[1].rect.x);
        assert_eq!(r.right(), uw[2].rect.right());

        // Standard 16:9: quarter hit, vertical border span -> left half, horizontal -> top half, center -> full.
        let std_work = rect(0.0, 0.0, 1920.0, 1080.0);
        let std = drag_zones_for_monitor(std_work, 8.0);

        let (ids, r) = hit_drag_zones(&std, (300.0, 200.0), 20.0).expect("quarter-tl");
        assert_eq!(ids, vec![2]);
        assert_eq!(r, std[2].rect);

        // Border between quarter-tl (2) and quarter-bl (4) -> exact half-left (0) rect.
        let mid_y = (std[2].rect.bottom() + std[4].rect.y) / 2.0;
        let (ids, r) = hit_drag_zones(&std, (300.0, mid_y), 20.0).expect("left half span");
        assert_eq!(ids, vec![2, 4]);
        assert_eq!(r, std[0].rect);

        // Border between quarter-tl (2) and quarter-tr (3) -> top half.
        let mid_x = (std[2].rect.right() + std[3].rect.x) / 2.0;
        let (ids, r) = hit_drag_zones(&std, (mid_x, 200.0), 20.0).expect("top half span");
        assert_eq!(ids, vec![2, 3]);
        assert_eq!(r.x, std[2].rect.x);
        assert_eq!(r.right(), std[3].rect.right());
        assert_eq!(r.h, std[2].rect.h);

        // Center intersection -> spans all 4 quarters.
        let (ids, r) = hit_drag_zones(&std, (mid_x, mid_y), 20.0).expect("all 4 quarters");
        assert_eq!(ids, vec![2, 3, 4, 5]);
        assert_eq!(r, rect(8.0, 8.0, 1904.0, 1064.0));

        // Outside monitor returns None.
        assert!(hit_drag_zones(&std, (-50.0, 500.0), 20.0).is_none());
        assert!(hit_drag_zones(&std, (mid_x, -5.0), 20.0).is_none());
    }

    #[test]
    fn workspace_session_snapshot_and_restore_roundtrip_across_resolutions() {
        let fhd = rect(0.0, 0.0, 1920.0, 1080.0);
        let uhd = rect(0.0, 0.0, 3840.0, 2160.0);
        let left_mon = rect(-1920.0, 100.0, 1920.0, 1000.0);

        let win = rect(240.0, 135.0, 960.0, 540.0);
        let saved = snapshot_window("code.exe", "Microsoft.VSCode", 0, win, fhd, false);
        assert_eq!(saved.exe, "code.exe");
        assert_eq!(saved.aumid, "Microsoft.VSCode");
        assert!((saved.x - 0.125).abs() < 1e-5);
        assert!((saved.y - 0.125).abs() < 1e-5);
        assert!((saved.w - 0.5).abs() < 1e-5);
        assert!((saved.h - 0.5).abs() < 1e-5);

        // Same monitor round-trip.
        assert_eq!(restore_window_rect(&saved, fhd), win);
        // Scaled cleanly to 4K monitor.
        assert_eq!(restore_window_rect(&saved, uhd), rect(480.0, 270.0, 1920.0, 1080.0));
        // Secondary monitor with negative origin.
        let left_win = rect(-1440.0, 350.0, 960.0, 500.0);
        let saved_left = snapshot_window("wt.exe", "", 1, left_win, left_mon, false);
        assert_eq!(restore_window_rect(&saved_left, left_mon), left_win);

        // Overflowing normalized coords clamp inside work.
        let bad = SavedWindowCfg { exe: "a.exe".into(), aumid: String::new(), monitor: 0, x: 0.85, y: 0.9, w: 0.5, h: 0.4, maximized: false };
        let clamped = restore_window_rect(&bad, fhd);
        assert!(clamped.x >= fhd.x && clamped.y >= fhd.y && clamped.right() <= fhd.right() && clamped.bottom() <= fhd.bottom());

        // Session upsert & multi-monitor restore fallback.
        let mut sessions = Vec::new();
        upsert_session(&mut sessions, WorkspaceSessionCfg { name: "Dev".into(), profile: None, windows: vec![saved.clone(), saved_left], files_tabs: vec![] });
        upsert_session(&mut sessions, WorkspaceSessionCfg { name: "dev".into(), profile: Some("Work".into()), windows: vec![saved], files_tabs: vec![r"E:\apps".into()] });
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].profile.as_deref(), Some("Work"));

        // Disconnected monitor index falls back to monitor 0 safely.
        let missing_mon_session = WorkspaceSessionCfg {
            name: "Multi".into(),
            profile: None,
            windows: vec![SavedWindowCfg { exe: "app.exe".into(), aumid: String::new(), monitor: 3, x: 0.0, y: 0.0, w: 0.5, h: 1.0, maximized: false }],
            files_tabs: vec![],
        };
        let restored = restore_session_rects(&missing_mon_session, &[fhd]);
        assert_eq!(restored, vec![(0, rect(0.0, 0.0, 960.0, 1080.0))]);
    }
}
