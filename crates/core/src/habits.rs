//! What is picked in Start, and for which letters, so that it comes first the next time.
//!
//! Every pick counts 1 and loses half of that in two weeks, so a list never has to be tidied by hand: what is no longer used sinks
//! by itself. Two numbers come out of it. How often something is opened adds a little to its score, whatever is typed. What was
//! picked for these very letters goes above everything else that is not an answer.
use crate::search::fold_str;
use serde::{Deserialize, Serialize};

/// Seconds after which a pick counts half.
const HALF: f64 = 14.0 * 86400.0;
/// Below this a habit is over: one pick after about seven weeks.
const GONE: f32 = 0.09;
/// Things remembered, and letters for each of them.
const THINGS: usize = 200;
const WORDS: usize = 8;
/// What often opened things can gain. Enough for the start of a second word (600) to pass the start of a name (800).
const OFTEN: f32 = 300.0;
/// Above a name typed in full, which gets 1000 and a little.
const FIRST: i32 = 1100;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Count {
    n: f32,
    at: i64,
}
impl Count {
    fn now(&self, now: i64) -> f32 {
        // A clock that was set back must not make a habit stronger.
        let age = (now - self.at).max(0) as f64;
        self.n * (0.5f64.powf(age / HALF)) as f32
    }
    fn add(&mut self, now: i64) {
        *self = Count { n: (self.now(now) + 1.0).min(1000.0), at: now };
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Thing {
    key: String,
    opened: Count,
    /// The letters that led to it.
    typed: Vec<(String, Count)>,
}

/// Kept in `habits.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Habits {
    things: Vec<Thing>,
}

fn letters(typed: &str) -> String {
    fold_str(typed.trim()).chars().take(24).collect()
}

impl Habits {
    /// `typed` is empty when it was opened without searching.
    pub fn picked(&mut self, key: &str, typed: &str, now: i64) {
        if key.is_empty() {
            return;
        }
        let i = self.things.iter().position(|t| t.key == key).unwrap_or_else(|| {
            self.things.push(Thing { key: key.into(), ..Default::default() });
            self.things.len() - 1
        });
        let t = &mut self.things[i];
        t.opened.add(now);
        let typed = letters(typed);
        if !typed.is_empty() {
            match t.typed.iter_mut().find(|w| w.0 == typed) {
                Some(w) => w.1.add(now),
                None => t.typed.push((typed, Count { n: 1.0, at: now })),
            }
        }
        self.tidy(now);
    }
    fn tidy(&mut self, now: i64) {
        for t in &mut self.things {
            t.typed.retain(|w| w.1.now(now) >= GONE);
            if t.typed.len() > WORDS {
                t.typed.sort_by(|a, b| b.1.now(now).total_cmp(&a.1.now(now)));
                t.typed.truncate(WORDS);
            }
        }
        self.things.retain(|t| t.opened.now(now) >= GONE);
        if self.things.len() > THINGS {
            self.things.sort_by(|a, b| b.opened.now(now).total_cmp(&a.opened.now(now)));
            self.things.truncate(THINGS);
        }
    }
    /// The score of something that was found with `score`, once it is known how it is used.
    pub fn lift(&self, key: &str, typed: &str, score: i32, now: i64) -> i32 {
        let Some(t) = self.things.iter().find(|t| t.key == key) else { return score };
        let opened = t.opened.now(now);
        let usual = score + (OFTEN * opened / (opened + 3.0)) as i32;
        let typed = letters(typed);
        // Letters that begin like the ones it was picked for count too, since people stop typing once they see it. A single
        // letter begins too many things for that.
        let begins = typed.chars().count() >= 2;
        let known: f32 = t.typed.iter().filter(|w| w.0 == typed || begins && w.0.starts_with(&typed)).map(|w| w.1.now(now)).sum();
        if typed.is_empty() || known < GONE {
            return usual;
        }
        // Every word brings a score of its own.
        let words = typed.split_whitespace().count() as i32;
        usual.max(FIRST * words + (100.0 * known / (known + 2.0)) as i32)
    }
    pub fn is_empty(&self) -> bool {
        self.things.is_empty()
    }
    pub fn clear(&mut self) {
        self.things.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::score;
    const DAY: i64 = 86400;
    const RESOLVE: &str = "DaVinci Resolve";
    const MONITOR: &str = "Resource Monitor";

    fn first(h: &Habits, q: &str, now: i64) -> &'static str {
        [RESOLVE, MONITOR, "Registry Editor"].into_iter().filter_map(|n| Some((h.lift(n, q, score(q, n)?, now), n))).max_by_key(|x| x.0).unwrap().1
    }
    #[test]
    fn one_pick_is_enough_for_the_same_letters() {
        let mut h = Habits::default();
        assert_eq!(first(&h, "res", 0), MONITOR);
        h.picked(RESOLVE, "Res ", 0);
        assert_eq!(first(&h, "res", 60), RESOLVE);
        assert_eq!(first(&h, "re", 60), RESOLVE, "the letters on the way there");
        assert_eq!(first(&h, "reso", 60), MONITOR, "one pick says nothing about other letters");
        h.picked("Resource Monitoring", "resource monitor", 0);
        assert!(h.lift("Resource Monitoring", "resource monitor", 900, 60) > score("resource monitor", MONITOR).unwrap());
    }
    #[test]
    fn what_is_opened_often_wins_without_any_letters() {
        let mut h = Habits::default();
        for d in 0..10 {
            h.picked(RESOLVE, "", d * DAY);
        }
        assert_eq!(first(&h, "res", 10 * DAY), RESOLVE);
        assert_eq!(h.lift("other", "res", 500, 0), 500);
    }
    #[test]
    fn a_slip_is_put_right_by_the_next_pick_and_fades() {
        let mut h = Habits::default();
        h.picked(MONITOR, "res", 0);
        h.picked(RESOLVE, "res", 100);
        // Both once: the later one is the stronger, by a hair, so it takes a second pick at most.
        h.picked(RESOLVE, "res", 200);
        assert_eq!(first(&h, "res", 300), RESOLVE);
        assert_eq!(first(&h, "res", 200 * DAY), MONITOR, "old habits end");
        h.picked("else", "x", 200 * DAY);
        assert_eq!(h.things.len(), 1, "and are thrown away");
    }
    #[test]
    fn it_stays_small_and_survives_a_strange_clock() {
        let mut h = Habits::default();
        for i in 0..500 {
            h.picked(&format!("app{i}"), &format!("q{i}"), i);
            h.picked("one", &format!("word{i}"), i);
        }
        assert!(h.things.len() <= THINGS && h.things.iter().all(|t| t.typed.len() <= WORDS));
        let before = h.lift("one", "", 0, 500);
        assert_eq!(h.lift("one", "", 0, -99 * DAY), h.lift("one", "", 0, 499));
        assert!(before <= OFTEN as i32);
        let text = serde_json::to_string(&h).unwrap();
        assert!(text.len() < 60_000, "{}", text.len());
        assert_eq!(serde_json::from_str::<Habits>(&text).unwrap().things.len(), h.things.len());
        assert!(serde_json::from_str::<Habits>("{}").unwrap().is_empty());
    }
}
