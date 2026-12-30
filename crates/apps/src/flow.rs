//! Things in a list glide to their new places when the order changes, so that the eye can follow them. Nothing is drawn for it
//! while nothing changes.
use crate::ui::ease;
use sheen_shapes::Rect;
use std::collections::{HashMap, HashSet};

/// How long a change takes in all, in seconds.
const TAKES: f64 = 0.22;
/// What is gone makes room sooner.
const LEAVES: f64 = 0.12;

/// Where a thing was drawn last.
#[derive(Clone, Debug)]
pub struct Laid<E> {
    /// From the top left of the whole list, however far it is scrolled.
    pub at: (f32, f32),
    /// Its icon, in the window.
    pub sign: Rect,
    pub e: E,
    /// It was not there before the change that is under way.
    new: bool,
}
#[derive(Clone, Debug)]
pub struct Flow<E> {
    due: bool,
    since: Option<f64>,
    laid: HashMap<String, Laid<E>>,
    leaving: Vec<Laid<E>>,
}
impl<E> Default for Flow<E> {
    fn default() -> Self {
        Flow { due: false, since: None, laid: HashMap::new(), leaving: vec![] }
    }
}
/// How to draw one thing now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub at: (f32, f32),
    pub new: bool,
}
impl<E> Flow<E> {
    /// Another list altogether.
    pub fn clear(&mut self) {
        *self = Flow::default();
    }
    /// The order may have changed. Where most of what could be seen is gone at once, as with a filter, there is nothing to follow.
    pub fn due(&mut self, there: impl Fn(&str) -> bool) {
        let stay = self.laid.keys().filter(|k| there(k)).count();
        self.due = stay * 3 >= self.laid.len() && stay > 0;
        if !self.due {
            self.clear();
        }
    }
    /// Before a frame, with what can be seen in it. `still`: nothing is to move.
    pub fn begin(&mut self, now: f64, still: bool, seen: &HashSet<&str>) {
        if still {
            (self.due, self.since) = (false, None);
            self.leaving.clear();
        }
        if std::mem::take(&mut self.due) {
            self.since = Some(now);
            let gone: Vec<String> = self.laid.keys().filter(|k| !seen.contains(k.as_str())).cloned().collect();
            self.leaving = gone.iter().filter_map(|k| self.laid.remove(k)).collect();
            self.laid.values_mut().for_each(|l| l.new = false);
        }
        if self.since.is_some_and(|s| now - s >= LEAVES) {
            self.leaving.clear();
        }
    }
    /// Whether there is anything on its way.
    pub fn moving(&self) -> bool {
        self.since.is_some()
    }
    /// What just left, and how much of it is still to be seen.
    pub fn leaving(&self, now: f64) -> (&[Laid<E>], f32) {
        (&self.leaving, self.since.map_or(0.0, |s| 1.0 - ease(((now - s) / LEAVES) as f32)))
    }
    /// How much there is to see of what came.
    pub fn coming(&self, now: f64) -> f32 {
        self.since.map_or(1.0, |s| ease(((now - s) / TAKES) as f32))
    }
    pub fn place(&self, key: &str, to: (f32, f32), dt: f32) -> Place {
        let Some(_) = self.since else { return Place { at: to, new: false } };
        match self.laid.get(key) {
            Some(l) if l.new => Place { at: to, new: true },
            Some(l) => {
                let k = 1.0 - (-dt.clamp(0.0, 0.05) * 22.0).exp();
                let go = |a: f32, b: f32| if (b - a).abs() < 0.4 { b } else { a + (b - a) * k };
                Place { at: (go(l.at.0, to.0), go(l.at.1, to.1)), new: false }
            }
            None => Place { at: to, new: true },
        }
    }
    /// After a frame: what was drawn, where, and whether it has arrived. Returns whether to go on.
    pub fn end(&mut self, now: f64, drawn: Vec<(String, Place, Rect, E)>, arrived: bool) -> bool {
        self.laid = drawn.into_iter().map(|(k, p, sign, e)| (k, Laid { at: p.at, sign, e, new: p.new })).collect();
        let nothing = arrived && self.leaving.is_empty() && !self.laid.values().any(|l| l.new);
        if self.since.is_some_and(|s| nothing || arrived && now - s >= TAKES) {
            self.since = None;
            self.leaving.clear();
        }
        self.moving()
    }
    /// Where the icon of a thing is, if it can be seen.
    pub fn sign(&self, key: &str) -> Option<Rect> {
        self.laid.get(key).map(|l| l.sign)
    }
}

/// Somewhere between two boxes.
pub fn between(a: Rect, b: Rect, t: f32) -> Rect {
    let go = |a: f32, b: f32| a + (b - a) * t;
    Rect { x: go(a.x, b.x), y: go(a.y, b.y), w: go(a.w, b.w), h: go(a.h, b.h) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sheen_shapes::rect;

    /// One frame with rows of 30. Returns where they were drawn, and whether another frame is wanted.
    fn frame(f: &mut Flow<()>, now: f64, rows: &[&str]) -> (Vec<f32>, bool) {
        f.begin(now, false, &rows.iter().copied().collect());
        let places: Vec<Place> = rows.iter().enumerate().map(|(n, k)| f.place(k, (0.0, n as f32 * 30.0), 0.016)).collect();
        let arrived = places.iter().enumerate().all(|(n, p)| p.at.1 == n as f32 * 30.0);
        let ys = places.iter().map(|p| p.at.1).collect();
        let more = f.end(now, rows.iter().zip(places).map(|(k, p)| (k.to_string(), p, rect(0.0, 0.0, 1.0, 1.0), ())).collect(), arrived);
        (ys, more)
    }
    #[test]
    fn rows_glide_to_their_new_places_and_rest() {
        let mut f = Flow::default();
        assert_eq!(frame(&mut f, 0.0, &["a", "b", "c"]), (vec![0.0, 30.0, 60.0], false));
        f.due(|_| true);
        let (ys, more) = frame(&mut f, 1.0, &["c", "a", "b"]);
        assert!(more && ys[0] > 30.0 && ys[0] < 60.0 && ys[1] > 0.0 && ys[1] < 30.0, "{ys:?}");
        let (mut now, mut n) = (1.0, 0);
        while frame(&mut f, now, &["c", "a", "b"]).1 {
            now += 0.016;
            n += 1;
        }
        assert!((10..25).contains(&n), "about a fifth of a second, not {n} frames");
        assert_eq!(frame(&mut f, now, &["c", "a", "b"]), (vec![0.0, 30.0, 60.0], false));
    }
    #[test]
    fn nothing_moves_when_nothing_changed() {
        let mut f = Flow::default();
        frame(&mut f, 0.0, &["a", "b"]);
        f.due(|_| true);
        assert!(!frame(&mut f, 1.0, &["a", "b"]).1, "the same order takes no second frame");
    }
    #[test]
    fn what_is_gone_fades_where_it_was() {
        let mut f = Flow::default();
        frame(&mut f, 0.0, &["a", "b", "c"]);
        f.due(|k| k != "b");
        let (ys, more) = frame(&mut f, 1.0, &["a", "c"]);
        assert!(more && ys[1] > 30.0);
        let (gone, k) = f.leaving(1.0);
        assert_eq!((gone.len(), gone[0].at.1, k), (1, 30.0, 1.0));
        frame(&mut f, 1.13, &["a", "c"]);
        assert!(f.leaving(1.13).0.is_empty());
    }
    #[test]
    fn what_came_fades_in_at_its_place() {
        let mut f = Flow::default();
        frame(&mut f, 0.0, &["a", "c"]);
        f.due(|_| true);
        frame(&mut f, 1.0, &["a", "b", "c"]);
        assert_eq!(f.place("b", (0.0, 30.0), 0.016), Place { at: (0.0, 30.0), new: true });
        assert_eq!(f.coming(1.0), 0.0);
        assert!(f.coming(1.1) > 0.5);
    }
    #[test]
    fn a_filter_just_switches() {
        let mut f = Flow::default();
        frame(&mut f, 0.0, &["a", "b", "c", "d"]);
        f.due(|k| k == "d");
        assert_eq!(frame(&mut f, 1.0, &["d"]), (vec![0.0], false));
        f.due(|_| false);
        assert!(!frame(&mut f, 2.0, &["x"]).1);
    }
    #[test]
    fn a_change_during_a_change_goes_on_from_there() {
        let mut f = Flow::default();
        frame(&mut f, 0.0, &["a", "b"]);
        f.due(|_| true);
        frame(&mut f, 1.0, &["b", "a"]);
        let (was, _) = frame(&mut f, 1.016, &["b", "a"]);
        f.due(|_| true);
        let (ys, _) = frame(&mut f, 1.032, &["a", "b"]);
        assert!((ys[0] - was[1]).abs() < 12.0 && (ys[1] - was[0]).abs() < 12.0, "{was:?} {ys:?}");
    }
    #[test]
    fn it_can_be_told_to_be_still() {
        let mut f = Flow::default();
        frame(&mut f, 0.0, &["a", "b"]);
        f.due(|_| true);
        f.begin(1.0, true, &["b", "a"].into_iter().collect());
        assert_eq!(f.place("b", (0.0, 0.0), 0.016).at, (0.0, 0.0));
        assert!(!f.moving());
    }
}
