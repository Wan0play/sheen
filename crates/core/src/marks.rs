//! What apps say about themselves on the bar: how far along something is, and the little picture on their icon.
use std::collections::HashMap;

/// Later is worse, and the worst one is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    /// At work, and nobody knows for how long.
    Busy,
    Going,
    Paused,
    Failed,
}
impl Stage {
    /// The numbers of `TBPFLAG`. 0 is that there is nothing to show.
    pub fn from_flag(n: u32) -> Option<Self> {
        Some(match n {
            1 => Stage::Busy,
            2 => Stage::Going,
            4 => Stage::Failed,
            8 => Stage::Paused,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug)]
struct Mark<B> {
    stage: Option<Stage>,
    done: f32,
    badge: Option<B>,
    label: String,
    /// When the badge came. The last one of an app is shown.
    turn: u64,
}
/// What to draw for one app.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown<B> {
    pub progress: Option<(Stage, f32)>,
    pub badge: Option<B>,
    pub label: String,
}

/// By window, since that is how apps report it.
#[derive(Debug)]
pub struct Marks<B> {
    by: HashMap<isize, Mark<B>>,
    turn: u64,
}
impl<B> Default for Marks<B> {
    fn default() -> Self {
        Marks { by: HashMap::new(), turn: 0 }
    }
}
impl<B: Clone> Marks<B> {
    fn of(&mut self, window: isize) -> &mut Mark<B> {
        self.by.entry(window).or_insert(Mark { stage: None, done: 0.0, badge: None, label: String::new(), turn: 0 })
    }
    /// From 0 to 1. Like in Windows, a value means that it is going, unless it was said to be paused or to have failed.
    pub fn value(&mut self, window: isize, done: f32) {
        let m = self.of(window);
        m.done = if done.is_finite() { done.clamp(0.0, 1.0) } else { 0.0 };
        m.stage = m.stage.filter(|s| *s > Stage::Going).or(Some(Stage::Going));
    }
    pub fn stage(&mut self, window: isize, stage: Option<Stage>) {
        let m = self.of(window);
        m.stage = stage;
        if stage.is_none() {
            m.done = 0.0;
        }
        self.tidy(window);
    }
    pub fn badge(&mut self, window: isize, badge: Option<B>) {
        self.turn += 1;
        let turn = self.turn;
        let m = self.of(window);
        // What it means comes after the picture, if at all.
        (m.badge, m.turn, m.label) = (badge, turn, String::new());
        self.tidy(window);
    }
    pub fn label(&mut self, window: isize, label: &str) {
        if let Some(m) = self.by.get_mut(&window).filter(|m| m.badge.is_some()) {
            m.label = label.trim().to_string();
        }
    }
    fn tidy(&mut self, window: isize) {
        if self.by.get(&window).is_some_and(|m| m.stage.is_none() && m.badge.is_none()) {
            self.by.remove(&window);
        }
    }
    /// Forget the windows that are gone. Returns whether there were any.
    pub fn retain(&mut self, there: impl Fn(isize) -> bool) -> bool {
        let n = self.by.len();
        self.by.retain(|w, _| there(*w));
        n != self.by.len()
    }
    pub fn clear(&mut self) {
        self.by.clear();
    }
    pub fn is_empty(&self) -> bool {
        self.by.is_empty()
    }
    /// For all windows of an app together: the worst state, the one that is least far, and the last badge.
    pub fn shown(&self, windows: &[isize]) -> Shown<B> {
        let marks = || windows.iter().filter_map(|w| self.by.get(w));
        let progress = marks().filter_map(|m| Some((m.stage?, m.done))).max_by(|a, b| a.0.cmp(&b.0).then(b.1.total_cmp(&a.1)));
        let last = marks().filter(|m| m.badge.is_some()).max_by_key(|m| m.turn);
        Shown { progress, badge: last.and_then(|m| m.badge.clone()), label: last.map(|m| m.label.clone()).unwrap_or_default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    type M = Marks<&'static str>;

    #[test]
    fn a_value_means_going_unless_it_is_stuck() {
        let mut m = M::default();
        m.stage(1, Some(Stage::Busy));
        m.value(1, 0.25);
        assert_eq!(m.shown(&[1]).progress, Some((Stage::Going, 0.25)));
        m.stage(1, Some(Stage::Paused));
        m.value(1, 0.5);
        assert_eq!(m.shown(&[1]).progress, Some((Stage::Paused, 0.5)));
        m.value(1, f32::NAN);
        assert_eq!(m.shown(&[1]).progress, Some((Stage::Paused, 0.0)));
        m.stage(1, None);
        assert_eq!(m.shown(&[1]).progress, None);
        assert!(m.is_empty(), "nothing is kept of what is over");
    }
    #[test]
    fn windows_of_one_app_share_a_mark() {
        let mut m = M::default();
        m.value(1, 0.9);
        m.value(2, 0.2);
        assert_eq!(m.shown(&[1, 2]).progress, Some((Stage::Going, 0.2)), "the one that takes longest");
        m.stage(1, Some(Stage::Failed));
        assert_eq!(m.shown(&[1, 2]).progress, Some((Stage::Failed, 0.9)));
        assert_eq!(m.shown(&[3]).progress, None);
        m.badge(1, Some("3"));
        m.label(1, " 3 new ");
        m.badge(2, Some("dot"));
        let s = m.shown(&[1, 2]);
        assert_eq!((s.badge, s.label.as_str()), (Some("dot"), ""), "the last one, and its own words");
        m.badge(2, None);
        let s = m.shown(&[1, 2]);
        assert_eq!((s.badge, s.label.as_str()), (Some("3"), "3 new"));
    }
    #[test]
    fn words_without_a_badge_say_nothing() {
        let mut m = M::default();
        m.label(1, "3 new");
        assert!(m.is_empty());
        m.badge(1, Some("3"));
        m.badge(1, None);
        m.label(1, "3 new");
        assert!(m.is_empty());
    }
    #[test]
    fn closed_windows_are_forgotten() {
        let mut m = M::default();
        m.value(1, 0.5);
        m.badge(2, Some("3"));
        assert!(!m.retain(|_| true));
        assert!(m.retain(|w| w == 2));
        assert_eq!(m.shown(&[1, 2]), Shown { progress: None, badge: Some("3"), label: String::new() });
    }
}
