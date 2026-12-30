//! How a window travels to its new place. Its size changes once, at the start; after that it is only carried, which costs the
//! program inside nothing.
use crate::Rect;

/// Where a window that has just got its new size begins, so that it seems to be the same one: its middle stays where the
/// middle was, but nothing of it leaves the screen.
pub fn start(was: Rect, to: Rect, work: Rect) -> (f32, f32) {
    let on = |mid: f32, size: f32, low: f32, high: f32| (mid - size / 2.0).min(high - size).max(low);
    (on(was.cx(), to.w, work.x, work.right()), on(was.cy(), to.h, work.y, work.bottom()))
}
/// How long the way takes, in seconds: a little longer for longer ones, never long enough to wait for.
pub fn secs(from: (f32, f32), to: (f32, f32), work: Rect) -> f32 {
    let far = (to.0 - from.0).hypot(to.1 - from.1) / work.w.max(work.h).max(1.0);
    0.14 + 0.10 * far.clamp(0.0, 1.0)
}
/// The place after a part (0–1) of the time. Fast at first, then it settles.
pub fn at(from: (f32, f32), to: (f32, f32), t: f32) -> (f32, f32) {
    let left = 1.0 - t.clamp(0.0, 1.0);
    let k = 1.0 - left * left * left * left;
    ((from.0 + (to.0 - from.0) * k).round(), (from.1 + (to.1 - from.1) * k).round())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rect;
    #[test]
    fn it_begins_where_it_was_and_ends_where_it_belongs() {
        let work = rect(0.0, 0.0, 3440.0, 1392.0);
        let (was, to) = (rect(1200.0, 300.0, 900.0, 600.0), rect(0.0, 0.0, 1720.0, 1392.0));
        let from = start(was, to, work);
        assert_eq!(from, (790.0, 0.0), "around its middle, as high as the screen");
        assert_eq!(at(from, (to.x, to.y), 0.0), from);
        assert_eq!(at(from, (to.x, to.y), 1.0), (0.0, 0.0));
        assert_eq!(at(from, (to.x, to.y), 7.0), (0.0, 0.0));
        let mut last = from.0;
        for i in 1..=20 {
            let x = at(from, (to.x, to.y), i as f32 / 20.0).0;
            assert!(x <= last, "never back");
            last = x;
        }
    }
    #[test]
    fn it_stays_on_its_screen() {
        let work = rect(1920.0, 0.0, 1920.0, 1040.0);
        let from = start(rect(3700.0, 900.0, 400.0, 300.0), rect(1920.0, 0.0, 960.0, 1040.0), work);
        assert_eq!(from, (2880.0, 0.0));
        let s = secs(from, (1920.0, 0.0), work);
        assert!((0.14..=0.24).contains(&s), "{s}");
    }
}
