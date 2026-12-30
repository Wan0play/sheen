//! What kept the PC busy: a look every half minute, of which only the stretches are kept when something was full.
use crate::store;
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const EVERY: u64 = 30;
pub const KEPT: i64 = 3 * 86400;
/// Longer than any three days have moments worth reading about.
const MOST: usize = 400;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Full {
    Cpu,
    Memory,
    Disk(char),
}
/// A program and its part: of the processor (0–1), of the memory (bytes) or of what went to and from disks (bytes).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Who {
    pub exe: String,
    pub part: f64,
}
/// The time since the last look.
#[derive(Clone, Debug, Default)]
pub struct Look {
    /// Seconds since 1970.
    pub at: i64,
    pub cpu: f32,
    pub memory: f32,
    pub disks: Vec<(char, f32)>,
    /// Programs with their parts of the processor, the memory and the disks.
    pub programs: Vec<(String, f64, f64, f64)>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Slow {
    pub what: Full,
    pub from: i64,
    pub to: i64,
    /// 0–1.
    pub most: f32,
    /// The hungriest first.
    pub who: Vec<Who>,
}
impl Slow {
    pub fn secs(&self) -> i64 {
        self.to - self.from
    }
}

#[derive(Default)]
pub struct Watch {
    /// What is full now, with everybody's parts and the number of looks they come from.
    going: Vec<(Slow, Vec<Who>, u32)>,
    last: i64,
    pub past: Vec<Slow>,
}
impl Watch {
    pub fn load(file: &Path, now: i64) -> Watch {
        let mut w = Watch { past: store::load(file), ..Watch::default() };
        w.forget(now);
        w
    }
    pub fn save(&self, file: &Path) -> bool {
        store::save(file, &self.past).is_ok()
    }
    fn forget(&mut self, now: i64) {
        self.past.retain(|s| now - s.to < KEPT && s.to >= s.from);
        let n = self.past.len().saturating_sub(MOST);
        self.past.drain(..n);
    }
    /// Take one more look. True when something is over and there is a new entry.
    pub fn look(&mut self, l: &Look) -> bool {
        // The PC was asleep, or the clock was set: nobody knows what was in between.
        let gap = l.at - self.last > EVERY as i64 * 3 || l.at < self.last;
        let from = if gap { l.at - EVERY as i64 } else { self.last };
        let before = self.past.len();
        if gap {
            self.going.drain(..).for_each(|g| self.past.push(done(g)));
        }
        let mut full = vec![];
        if l.cpu >= 0.90 {
            full.push((Full::Cpu, l.cpu));
        }
        if l.memory >= 0.93 {
            full.push((Full::Memory, l.memory));
        }
        full.extend(l.disks.iter().filter(|d| d.1 >= 0.95).map(|d| (Full::Disk(d.0), d.1)));
        for i in (0..self.going.len()).rev() {
            if !full.iter().any(|f| f.0 == self.going[i].0.what) {
                let g = self.going.remove(i);
                self.past.push(done(g));
            }
        }
        for (what, most) in full {
            let i = self.going.iter().position(|g| g.0.what == what).unwrap_or_else(|| {
                self.going.push((Slow { what, from, to: l.at, most, who: vec![] }, vec![], 0));
                self.going.len() - 1
            });
            let (s, who, looks) = &mut self.going[i];
            (s.to, s.most) = (l.at, s.most.max(most));
            *looks += 1;
            for (exe, cpu, memory, disk) in &l.programs {
                let part = match what {
                    Full::Cpu => *cpu,
                    Full::Memory => *memory,
                    Full::Disk(_) => *disk,
                };
                if part > 0.0 {
                    match who.iter_mut().find(|w| w.exe == *exe) {
                        Some(w) => w.part += part,
                        None => who.push(Who { exe: exe.clone(), part }),
                    }
                }
            }
        }
        self.last = l.at;
        let new = self.past.len() > before;
        self.forget(l.at);
        new
    }
    /// The end of the program: what is still full is over as far as anybody knows.
    pub fn close(&mut self) -> bool {
        let any = !self.going.is_empty();
        self.going.drain(..).for_each(|g| self.past.push(done(g)));
        any
    }
}
fn done((mut s, mut who, looks): (Slow, Vec<Who>, u32)) -> Slow {
    who.sort_by(|a, b| b.part.total_cmp(&a.part));
    who.truncate(3);
    // What went to a disk adds up; the others are how much there was at a time.
    if !matches!(s.what, Full::Disk(_)) {
        who.iter_mut().for_each(|w| w.part /= looks.max(1) as f64);
    }
    s.who = who;
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    fn look(at: i64, cpu: f32, disk: f32) -> Look {
        let programs = vec![("render.exe".into(), cpu as f64 * 0.8, 5e9, 1e6), ("backup.exe".into(), 0.05, 1e8, 9e8), ("idle.exe".into(), 0.0, 1e7, 0.0), ("a.exe".into(), 0.01, 1e6, 1.0)];
        Look { at, cpu, memory: 0.5, disks: vec![('C', disk), ('E', 0.1)], programs }
    }
    #[test]
    fn a_stretch_becomes_one_entry_with_its_programs() {
        let mut w = Watch::default();
        assert!(!w.look(&look(1000, 0.2, 0.0)));
        assert!(!w.look(&look(1030, 0.95, 0.0)));
        assert!(!w.look(&look(1060, 0.99, 0.0)));
        assert!(w.look(&look(1090, 0.3, 0.0)), "it is over");
        assert_eq!(w.past.len(), 1);
        let s = &w.past[0];
        assert_eq!((s.what, s.from, s.to, s.most), (Full::Cpu, 1000, 1060, 0.99));
        assert_eq!(s.who.iter().map(|w| w.exe.as_str()).collect::<Vec<_>>(), ["render.exe", "backup.exe", "a.exe"]);
        assert!((s.who[0].part - 0.776).abs() < 1e-3, "an average");
    }
    #[test]
    fn a_disk_is_blamed_on_who_used_it() {
        let mut w = Watch::default();
        w.look(&look(1000, 0.1, 1.0));
        w.look(&look(1030, 0.1, 1.0));
        assert!(w.close());
        assert_eq!((w.past[0].what, w.past[0].who[0].exe.as_str(), w.past[0].who[0].part), (Full::Disk('C'), "backup.exe", 1.8e9));
    }
    #[test]
    fn sleep_ends_it_and_old_entries_go() {
        let mut w = Watch::default();
        w.look(&look(1000, 1.0, 0.0));
        assert!(w.look(&look(9000, 1.0, 0.0)), "nothing is known of the time asleep");
        assert_eq!((w.past[0].to, w.past[0].secs()), (1000, 30));
        w.look(&look(9030, 0.0, 0.0));
        assert_eq!(w.past[1].from, 8970);
        w.look(&look(9030 + KEPT, 0.0, 0.0));
        assert!(w.past.is_empty());
        // A clock that was set back breaks nothing.
        w.look(&look(5, 1.0, 0.0));
        assert!(!w.close() || w.past.iter().all(|s| s.to >= s.from));
    }
    #[test]
    fn it_comes_back_from_its_file() {
        let f = std::env::temp_dir().join(format!("sheen-slow-{}.json", std::process::id()));
        let mut w = Watch::default();
        w.look(&look(1000, 1.0, 1.0));
        w.close();
        assert!(w.save(&f));
        assert_eq!(Watch::load(&f, 2000).past, w.past);
        assert!(Watch::load(&f, 2000 + KEPT).past.is_empty());
        std::fs::write(&f, "not this").unwrap();
        assert!(Watch::load(&f, 2000).past.is_empty());
        let _ = std::fs::remove_file(&f);
    }
}
