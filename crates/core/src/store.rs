//! Things the user keeps: to-dos, own events, screen time. Plain JSON files, written atomically.
use crate::date::Date;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn is_sharing_violation(err: &std::io::Error) -> bool {
    matches!(err.raw_os_error(), Some(32 | 33))
}

fn quarantine_bad(path: &Path, move_file: bool) {
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("file");
    let ts = unix_now();
    let mut stamped = dir.join(format!("{stem}.bad.{ts}"));
    let mut seq = 1u32;
    while stamped.exists() {
        stamped = dir.join(format!("{stem}.bad.{ts}.{seq}"));
        seq += 1;
    }
    if move_file {
        if std::fs::rename(path, &stamped).is_err() {
            return;
        }
        let _ = std::fs::copy(&stamped, path.with_extension("bad"));
    } else {
        if std::fs::copy(path, &stamped).is_err() {
            return;
        }
        let _ = std::fs::copy(path, path.with_extension("bad"));
    }

    // Keep at most 5 recent timestamped `.bad.<unix_ts>` backups per stem.
    let prefix = format!("{stem}.bad.");
    if let Ok(entries) = std::fs::read_dir(dir) {
        let mut backups: Vec<((u64, u32), PathBuf)> = entries
            .flatten()
            .filter_map(|e| {
                let name = e.file_name();
                let s = name.to_str()?;
                let tail = s.strip_prefix(&prefix)?;
                let (t, n) = match tail.split_once('.') {
                    Some((a, b)) => (a.parse::<u64>().ok()?, b.parse::<u32>().ok().unwrap_or(0)),
                    None => (tail.parse::<u64>().ok()?, 0),
                };
                Some(((t, n), e.path()))
            })
            .collect();
        if backups.len() > 5 {
            backups.sort_by_key(|(k, _)| *k);
            for (_, old) in &backups[..backups.len() - 5] {
                let _ = std::fs::remove_file(old);
            }
        }
    }
}

/// The text of a file, or `None` if there is no such file. Never stalls the UI thread;
/// differentiates `NotFound` from transient sharing violations (at most one 2ms retry),
/// and quarantines invalid UTF-8 to a timestamped `.bad.<unix_ts>` backup.
pub fn read(path: &Path) -> Option<String> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) if is_sharing_violation(&e) => {
            std::thread::sleep(Duration::from_millis(2));
            std::fs::read(path).ok()?
        }
        Err(_) => return None,
    };
    if let Some(b) = bytes.strip_prefix(&[0xff, 0xfe]) {
        // What Notepad calls Unicode.
        return Some(String::from_utf16_lossy(&b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect::<Vec<_>>()));
    }
    let b = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
    if std::str::from_utf8(b).is_err() {
        quarantine_bad(path, false);
    }
    Some(String::from_utf8_lossy(b).into_owned())
}

/// Reads a file, or gives the default. A file that makes no sense is kept as `.bad.<unix_ts>`.
pub fn load<T: DeserializeOwned + Default>(path: &Path) -> T {
    let Some(text) = read(path) else { return T::default() };
    serde_json::from_str(&text).unwrap_or_else(|_| {
        quarantine_bad(path, true);
        T::default()
    })
}

pub fn save<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    write_atomic(path, serde_json::to_string_pretty(value)?.as_bytes())
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    static NEXT_TMP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let id = NEXT_TMP.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut tmp_os = path.as_os_str().to_os_string();
    tmp_os.push(format!(".tmp.{}.{id}", std::process::id()));
    let tmp = std::path::PathBuf::from(tmp_os);
    let mut f = std::fs::File::create(&tmp)?;
    if let Err(e) = f.write_all(bytes).and_then(|()| f.sync_all()) {
        drop(f);
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    drop(f);
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

/// A timer that outlives a restart of the program.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeptTimer {
    pub total: i64,
    /// Milliseconds that were left when it was written down.
    pub left: i64,
    /// That moment, in seconds since 1970.
    pub at: i64,
    pub paused: bool,
    pub focus: bool,
}
impl KeptTimer {
    /// Milliseconds left now, if it still runs.
    pub fn now(&self, utc: i64) -> Option<i64> {
        let gone = if self.paused { 0 } else { (utc - self.at).max(0) * 1000 };
        Some(self.left - gone).filter(|l| self.total > 0 && *l > 0)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Todo {
    pub text: String,
    pub done: bool,
    pub day: Date,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OwnEvent {
    pub title: String,
    pub start: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ScreenTime {
    /// Day → app → seconds.
    pub days: BTreeMap<String, BTreeMap<String, i64>>,
    /// Day → completed focus session minutes.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub focus_minutes: BTreeMap<String, i64>,
}

fn day_key_buf(day: Date, buf: &mut [u8; 10]) -> Option<&str> {
    if !(0..=9999).contains(&day.y) {
        return None;
    }
    let y = day.y as u32;
    let m = day.m;
    let d = day.d;
    buf[0] = b'0' + ((y / 1000) % 10) as u8;
    buf[1] = b'0' + ((y / 100) % 10) as u8;
    buf[2] = b'0' + ((y / 10) % 10) as u8;
    buf[3] = b'0' + (y % 10) as u8;
    buf[4] = b'-';
    buf[5] = b'0' + (m / 10) % 10;
    buf[6] = b'0' + (m % 10);
    buf[7] = b'-';
    buf[8] = b'0' + (d / 10) % 10;
    buf[9] = b'0' + (d % 10);
    std::str::from_utf8(buf).ok()
}

impl ScreenTime {
    pub fn add(&mut self, day: Date, app: &str, secs: i64) {
        let mut buf = [0u8; 10];
        if let Some(day_str) = day_key_buf(day, &mut buf) {
            if let Some(map) = self.days.get_mut(day_str) {
                if let Some(v) = map.get_mut(app) {
                    *v += secs;
                } else {
                    map.insert(app.to_string(), secs);
                }
            } else {
                let mut map = BTreeMap::new();
                map.insert(app.to_string(), secs);
                self.days.insert(day_str.to_string(), map);
            }
        } else {
            *self.days.entry(day.key()).or_default().entry(app.to_string()).or_default() += secs;
        }
        let oldest_day = day.add(-60);
        let mut old_buf = [0u8; 10];
        if let Some(oldest) = day_key_buf(oldest_day, &mut old_buf) {
            while self.days.first_key_value().is_some_and(|(k, _)| k.as_str() < oldest) {
                self.days.pop_first();
            }
        } else {
            let oldest = oldest_day.key();
            self.days.retain(|k, _| *k >= oldest);
        }
    }
    pub fn total(&self, day: Date) -> i64 {
        let mut buf = [0u8; 10];
        let Some(k) = day_key_buf(day, &mut buf) else {
            return self.days.get(&day.key()).map_or(0, |d| d.values().sum());
        };
        self.days.get(k).map_or(0, |d| d.values().sum())
    }
    pub fn top(&self, day: Date, n: usize) -> Vec<(String, i64)> {
        let mut buf = [0u8; 10];
        let map = if let Some(k) = day_key_buf(day, &mut buf) { self.days.get(k) } else { self.days.get(&day.key()) };
        let mut v: Vec<_> = map.into_iter().flatten().map(|(a, s)| (a.clone(), *s)).collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        v.truncate(n);
        v
    }
    pub fn record_focus(&mut self, day: Date, minutes: i64) {
        if minutes <= 0 {
            return;
        }
        let mut buf = [0u8; 10];
        if let Some(day_str) = day_key_buf(day, &mut buf) {
            if let Some(v) = self.focus_minutes.get_mut(day_str) {
                *v += minutes;
            } else {
                self.focus_minutes.insert(day_str.to_string(), minutes);
            }
        } else {
            *self.focus_minutes.entry(day.key()).or_default() += minutes;
        }
        let oldest_day = day.add(-60);
        let mut old_buf = [0u8; 10];
        if let Some(oldest) = day_key_buf(oldest_day, &mut old_buf) {
            while self.focus_minutes.first_key_value().is_some_and(|(k, _)| k.as_str() < oldest) {
                self.focus_minutes.pop_first();
            }
        } else {
            let oldest = oldest_day.key();
            self.focus_minutes.retain(|k, _| *k >= oldest);
        }
    }
    pub fn focus_on(&self, day: Date) -> i64 {
        let mut buf = [0u8; 10];
        let Some(k) = day_key_buf(day, &mut buf) else {
            return self.focus_minutes.get(&day.key()).copied().unwrap_or(0);
        };
        self.focus_minutes.get(k).copied().unwrap_or(0)
    }
    pub fn total_focus(&self) -> i64 {
        self.focus_minutes.values().sum()
    }
    pub fn focus_streak(&self, today: Date) -> u32 {
        let mut cur = if self.focus_on(today) > 0 { today } else { today.add(-1) };
        let mut streak = 0u32;
        while streak < 366 && self.focus_on(cur) > 0 {
            streak += 1;
            cur = cur.add(-1);
        }
        streak
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_timer_goes_on() {
        let t = KeptTimer { total: 600, left: 90_000, at: 1000, paused: false, focus: true };
        assert_eq!((t.now(1002), t.now(990), t.now(1090)), (Some(88_000), Some(90_000), None));
        assert_eq!(KeptTimer { paused: true, ..t }.now(5000), Some(90_000));
        assert_eq!(KeptTimer::default().now(0), None);
    }
    #[test]
    fn broken_file_is_kept() {
        let dir = std::env::temp_dir().join(format!("sheen-test-bad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("state.json");
        std::fs::write(&p, "{oops").unwrap();
        let v: Vec<Todo> = load(&p);
        assert!(v.is_empty() && p.with_extension("bad").exists());
        save(&p, &vec![Todo { text: "x".into(), done: true, day: Date::new(2026, 1, 2) }]).unwrap();
        assert_eq!(load::<Vec<Todo>>(&p).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn keeps_up_to_five_timestamped_bad_backups() {
        let dir = std::env::temp_dir().join(format!("sheen-bad-cap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("data.json");
        for i in 0..8 {
            std::fs::write(&p, format!("{{bad {i}")).unwrap();
            let _: Vec<Todo> = load(&p);
        }
        let stamped: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().filter(|e| e.file_name().to_str().is_some_and(|n| n.starts_with("data.bad."))).collect();
        assert_eq!(stamped.len(), 5);
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn reads_what_editors_write() {
        let dir = std::env::temp_dir().join(format!("sheen-read-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("read.txt");
        let bad = p.with_extension("bad");
        assert_eq!(read(&p), None);
        for (bytes, text, kept) in [(&b"\xef\xbb\xbf\xc5\xbb"[..], "Ż", false), (b"\xff\xfe\x7b\x01a\0", "Ża", false), (b"a = \xaf", "a = \u{fffd}", true)] {
            std::fs::write(&p, bytes).unwrap();
            assert_eq!((read(&p).as_deref(), bad.exists()), (Some(text), kept));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn screen_time() {
        let mut s = ScreenTime::default();
        let d = Date::new(2026, 12, 24);
        s.add(d.add(-100), "Old", 5);
        s.add(d, "Edge", 60);
        s.add(d, "Notepad", 90);
        s.add(d, "Edge", 60);
        assert_eq!((s.total(d), s.top(d, 1)), (210, vec![("Edge".into(), 120)]));
        assert_eq!(s.days.len(), 1);
        s.record_focus(d.add(-2), 25);
        s.record_focus(d.add(-1), 25);
        s.record_focus(d, 50);
        assert_eq!(s.focus_on(d), 50);
        assert_eq!(s.total_focus(), 100);
        assert_eq!(s.focus_streak(d), 3);
    }
    #[test]
    fn write_atomic_handles_bare_relative_filename() {
        let name = format!("sheen-rel-{}.tmpcheck", std::process::id());
        let old = std::env::current_dir().unwrap();
        let dir = std::env::temp_dir();
        std::env::set_current_dir(&dir).unwrap();
        let res = write_atomic(Path::new(&name), b"ok");
        let content = std::fs::read(&name);
        let _ = std::fs::remove_file(&name);
        let _ = std::env::set_current_dir(old);
        res.unwrap();
        assert_eq!(content.unwrap(), b"ok");
    }
}
