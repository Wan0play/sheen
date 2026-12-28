//! How much of an AI plan is used up, read from what the tools leave on this PC.
use crate::config::{Ai, Number, Seat};
use crate::date::{Date, DAY};
use serde_json::Value;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Clone, Debug, PartialEq)]
pub struct Window {
    /// What is limited, when it is not simply everything: a model, a feature.
    pub label: String,
    /// Per cent.
    pub used: f32,
    /// Unix seconds; 0 when nobody said.
    pub resets_at: i64,
    pub length: i64,
}

/// One account somewhere.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// Stays the same from one reading to the next, whoever did the reading.
    pub id: String,
    pub name: String,
    /// Whose service it is; may be the same as the name.
    pub maker: String,
    pub windows: Vec<Window>,
    /// When the numbers were written, Unix seconds.
    pub seen: i64,
    /// How often a limit can still be reset by hand.
    pub spare: u32,
}

/// Something worth telling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    NearlyOut,
    Fresh,
}
const NEARLY: f32 = 90.0;

/// What happened between two readings of the same limit, in per cent.
pub fn turn(was: f32, is: f32) -> Option<Turn> {
    match (was >= NEARLY, is >= NEARLY) {
        (false, true) => Some(Turn::NearlyOut),
        (true, false) if is < was / 2.0 => Some(Turn::Fresh),
        _ => None,
    }
}

impl Window {
    /// The window as of `now`: after its reset nothing is used.
    pub fn current(&self, now: i64) -> Window {
        let over = self.resets_at > 0 && now >= self.resets_at;
        Window { used: if over { 0.0 } else { self.used }, ..self.clone() }
    }
    /// How much of its time has gone by, 0–1.
    pub fn gone(&self, now: i64) -> Option<f32> {
        let left = self.resets_at.saturating_sub(now);
        (self.length > 0 && left > 0 && left <= self.length).then_some(1.0 - left as f32 / self.length as f32)
    }
    /// In how many seconds it will be used up, if things go on like this and that is before the reset.
    pub fn runs_out(&self, now: i64) -> Option<i64> {
        let left = self.resets_at.saturating_sub(now);
        let gone = self.length.saturating_sub(left);
        // The first moments of a window say little about the rest.
        if !self.used.is_finite() || left <= 0 || gone <= self.length / 20 || self.used <= 1.0 {
            return None;
        }
        let empty = ((100.0 - self.used) * gone as f32 / self.used) as i64;
        (empty < left).then_some(empty.max(0))
    }
}

impl Plan {
    /// The one number that stands for the whole plan.
    pub fn main(&self, which: Number, now: i64) -> Option<Window> {
        // A limit on everything says more than one on a single model.
        let whole: Vec<_> = self.windows.iter().filter(|w| w.label.is_empty()).collect();
        let from = if whole.is_empty() { self.windows.iter().collect() } else { whole };
        let from = from.into_iter().map(|w| w.current(now));
        match which {
            Number::Fullest => from.max_by(|a, b| (a.used.is_finite(), a.used).0.cmp(&(b.used.is_finite(), b.used).0).then_with(|| a.used.total_cmp(&b.used))),
            Number::Session => from.min_by_key(|w| (w.length <= 0, w.length)),
            Number::Week => from.min_by_key(|w| w.length.saturating_sub(7 * DAY).saturating_abs()),
        }
    }
}

/// Where each account is shown. Unless told otherwise, the first account of each of the first three
/// services is on the bar.
pub fn seats(cfg: &Ai, plans: &[Plan]) -> Vec<Seat> {
    let mut makers: Vec<&str> = vec![];
    plans
        .iter()
        .map(|p| {
            let first = !makers.contains(&p.maker.as_str());
            if first {
                makers.push(&p.maker);
            }
            cfg.accounts.get(&p.id).copied().unwrap_or(if first && makers.len() <= 3 { Seat::Bar } else { Seat::Panel })
        })
        .collect()
}

/// The same account can be read in more than one way: keep the newest numbers, in the order of first sight.
pub fn merge(all: Vec<Plan>) -> Vec<Plan> {
    let mut out: Vec<Plan> = vec![];
    for p in all {
        match out.iter_mut().find(|o| o.id == p.id) {
            Some(o) if p.seen > o.seen => *o = p,
            Some(_) => {}
            None => out.push(p),
        }
    }
    out
}

fn num(v: &Value, keys: &[&str]) -> Option<f64> {
    keys.iter().find_map(|k| v.get(k)).and_then(|x| x.as_f64().or_else(|| x.as_str()?.trim().parse().ok())).filter(|n| n.is_finite())
}
/// Whole seconds, within reason: what is read may be anything.
fn secs(n: f64) -> i64 {
    n.clamp(0.0, 1e11) as i64
}
fn length(minutes: Option<f64>) -> i64 {
    secs(minutes.unwrap_or(0.0) * 60.0)
}
/// A moment as Unix seconds, or written out: `2026-12-26T17:50:51.000Z`.
fn moment(v: &Value) -> Option<i64> {
    if let Some(n) = v.as_f64().filter(|n| n.is_finite()) {
        // Some count in thousandths.
        return Some(secs(if n > 1e11 { n / 1000.0 } else { n }));
    }
    let s = v.as_str()?.trim();
    let day = Date::parse(s.get(..10)?)?;
    let part = |r: std::ops::Range<usize>| s.get(r).and_then(|x| x.parse::<i64>().ok());
    let mut t = day.days() * DAY;
    if s.len() > 10 {
        let (h, m) = (part(11..13)?, part(14..16)?);
        let sec = if s.len() >= 19 && s.as_bytes()[16] == b':' { part(17..19)? } else { 0 };
        if !(0..24).contains(&h) || !(0..60).contains(&m) || !(0..60).contains(&sec) {
            return None;
        }
        t += h * 3600 + m * 60 + sec;
    }
    // `+02:00` at the end.
    let zone = s.len().checked_sub(6).and_then(|i| s.get(i..)).filter(|z| s.len() > 19 && z.starts_with(['+', '-']) && z.as_bytes()[3] == b':');
    if let Some(z) = zone {
        let (zh, zm) = (z.get(1..3)?.parse::<i64>().ok()?, z.get(4..6)?.parse::<i64>().ok()?);
        if !(0..24).contains(&zh) || !(0..60).contains(&zm) {
            return None;
        }
        let away = zh * 3600 + zm * 60;
        t -= if z.starts_with('-') { -away } else { away };
    }
    Some(t)
}

/// What Claude Code passes to a status line command on stdin.
pub fn claude(json: &str, seen: i64) -> Option<Plan> {
    let v: Value = serde_json::from_str(json).ok()?;
    let limits = v.get("rate_limits")?;
    let win = |k: &str, length: i64| {
        let w = limits.get(k)?;
        Some(Window { label: String::new(), used: num(w, &["used_percentage"])?.clamp(0.0, 100.0) as f32, resets_at: secs(num(w, &["resets_at"])?), length })
    };
    let windows: Vec<_> = [win("five_hour", 5 * 3600), win("seven_day", 7 * DAY)].into_iter().flatten().collect();
    (!windows.is_empty()).then(|| Plan { id: "claude".into(), name: "Claude".into(), maker: "Claude".into(), windows, seen, spare: 0 })
}

fn parse_codex_line(l: &str, seen: i64) -> Option<Plan> {
    if !l.contains("rate_limits") {
        return None;
    }
    let v: Value = serde_json::from_str(l).ok()?;
    let limits = v.pointer("/payload/rate_limits").or_else(|| v.get("rate_limits"))?;
    let mut windows = vec![];
    for k in ["primary", "secondary"] {
        let Some(w) = limits.get(k).filter(|w| w.is_object()) else { continue };
        let long = num(w, &["window_minutes"]).map(|m| length(Some(m))).unwrap_or(if k == "primary" { 5 * 3600 } else { 7 * DAY });
        let resets_at = num(w, &["resets_at", "resetsAt", "reset_at"]).map(secs).or_else(|| num(w, &["resets_in_seconds"]).map(|t| seen + secs(t)))?;
        windows.push(Window { label: String::new(), used: num(w, &["used_percent", "usedPercent"])?.clamp(0.0, 100.0) as f32, resets_at, length: long });
    }
    (!windows.is_empty()).then(|| Plan { id: "codex".into(), name: "Codex".into(), maker: "Codex".into(), windows, seen, spare: 0 })
}

/// The last limits recorded in a Codex session file (one JSON object per line).
pub fn codex(jsonl: &str, seen: i64) -> Option<Plan> {
    jsonl.lines().rev().find_map(|l| parse_codex_line(l, seen))
}

/// Incremental byte-offset tail reader for multi-MB Codex `.jsonl` session logs.
/// Reads only newly appended bytes on steady polls and resets cleanly on truncation or rotation.
#[derive(Clone, Debug, Default)]
pub struct CodexTail {
    path: Option<PathBuf>,
    offset: u64,
    partial: Vec<u8>,
    last: Option<Plan>,
}

impl CodexTail {
    const CHUNK_BYTES: u64 = 64 * 1024;
    const MAX_INITIAL_SCAN: u64 = 4 * 1024 * 1024;
    const MAX_PARTIAL_BYTES: usize = 1024 * 1024;

    pub fn new() -> Self {
        Self::default()
    }

    pub fn offset(&self) -> u64 {
        self.offset
    }

    pub fn poll(&mut self, path: &Path) -> Option<&Plan> {
        let seen = std::fs::metadata(path).ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
        self.poll_at(path, seen)
    }

    pub fn poll_at(&mut self, path: &Path, seen: i64) -> Option<&Plan> {
        if self.path.as_deref() != Some(path) {
            self.path = Some(path.to_path_buf());
            self.offset = 0;
            self.partial.clear();
            self.last = None;
        }
        let mut file = std::fs::File::open(path).ok()?;
        let len = file.metadata().ok()?.len();
        if len < self.offset {
            self.offset = 0;
            self.partial.clear();
            self.last = None;
        }
        if len == self.offset {
            return self.last.as_ref();
        }

        if self.offset == 0 || len - self.offset > Self::MAX_INITIAL_SCAN {
            self.partial.clear();
            self.scan_tail(&mut file, len, seen);
        } else {
            self.read_appended(&mut file, len, seen);
        }
        self.offset = len;
        self.last.as_ref()
    }

    fn scan_tail(&mut self, file: &mut std::fs::File, len: u64, seen: i64) {
        let floor = len.saturating_sub(Self::MAX_INITIAL_SCAN);
        let mut end = len;
        let mut carry_head: Vec<u8> = Vec::new();
        let mut trailing_captured = false;

        while end > floor {
            let start = end.saturating_sub(Self::CHUNK_BYTES).max(floor);
            let want = (end - start) as usize;
            if file.seek(SeekFrom::Start(start)).is_err() {
                break;
            }
            let mut chunk = vec![0u8; want];
            if file.read_exact(&mut chunk).is_err() {
                break;
            }
            if !carry_head.is_empty() {
                chunk.extend_from_slice(&carry_head);
                carry_head.clear();
            }

            let slice = if start > 0 {
                if let Some(pos) = chunk.iter().position(|&b| b == b'\n') {
                    carry_head = chunk[..pos].to_vec();
                    &chunk[pos + 1..]
                } else {
                    carry_head = chunk;
                    end = start;
                    continue;
                }
            } else {
                &chunk[..]
            };

            if !trailing_captured {
                trailing_captured = true;
                if !slice.is_empty() && !slice.ends_with(b"\n") {
                    let raw_tail = slice.rsplit(|&b| b == b'\n').next().unwrap_or(&[]);
                    if serde_json::from_slice::<Value>(raw_tail).is_err() && raw_tail.len() <= Self::MAX_PARTIAL_BYTES {
                        self.partial = raw_tail.to_vec();
                    }
                }
            }

            let text = String::from_utf8_lossy(slice);
            if let Some(plan) = text.lines().rev().find_map(|l| parse_codex_line(l, seen)) {
                self.last = Some(plan);
                break;
            }

            end = start;
        }

        if !trailing_captured && !carry_head.is_empty() && !carry_head.ends_with(b"\n") {
            let raw_tail = carry_head.rsplit(|&b| b == b'\n').next().unwrap_or(&[]);
            if serde_json::from_slice::<Value>(raw_tail).is_err() && raw_tail.len() <= Self::MAX_PARTIAL_BYTES {
                self.partial = raw_tail.to_vec();
            }
        }
    }

    fn read_appended(&mut self, file: &mut std::fs::File, len: u64, seen: i64) {
        if file.seek(SeekFrom::Start(self.offset)).is_err() {
            return;
        }
        let added = (len - self.offset) as usize;
        let mut buf = Vec::with_capacity(self.partial.len().saturating_add(added));
        buf.extend_from_slice(&self.partial);
        self.partial.clear();
        let prev_len = buf.len();
        buf.resize(prev_len + added, 0);
        if file.read_exact(&mut buf[prev_len..]).is_err() {
            return;
        }

        let ends_with_nl = buf.ends_with(b"\n");
        let mut start = 0usize;
        for (idx, &b) in buf.iter().enumerate() {
            if b == b'\n' {
                let line = String::from_utf8_lossy(&buf[start..idx]);
                if let Some(plan) = parse_codex_line(line.trim_end_matches('\r'), seen) {
                    self.last = Some(plan);
                }
                start = idx + 1;
            }
        }
        if !ends_with_nl && start < buf.len() {
            let tail = &buf[start..];
            let line = String::from_utf8_lossy(tail);
            if let Some(plan) = parse_codex_line(line.trim_end_matches('\r'), seen) {
                self.last = Some(plan);
            } else if serde_json::from_str::<Value>(line.trim_end_matches('\r')).is_err() && tail.len() <= Self::MAX_PARTIAL_BYTES {
                self.partial = tail.to_vec();
            }
        }
    }
}

/// One of the files in which T3 Code keeps what it knows about a provider.
pub fn t3(json: &str) -> Option<Plan> {
    let v: Value = serde_json::from_str(json).ok()?;
    let text = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default();
    if v.get("enabled").and_then(Value::as_bool) == Some(false) {
        return None;
    }
    let limits = v.get("usageLimits")?;
    let windows: Vec<_> = limits
        .get("windows")?
        .as_array()?
        .iter()
        .filter_map(|w| {
            let label = w.get("label").and_then(Value::as_str).unwrap_or_default();
            Some(Window {
                label: if ["", "Session", "Weekly", "Monthly", "Overall"].contains(&label) { String::new() } else { label.into() },
                used: num(w, &["usedPercent"])?.clamp(0.0, 100.0) as f32,
                resets_at: w.get("resetsAt").and_then(moment).unwrap_or(0),
                length: length(num(w, &["windowDurationMins"])),
            })
        })
        .collect();
    let (driver, instance) = (text("driver"), text("instanceId"));
    let maker = match driver {
        "claudeAgent" => "Claude".into(),
        "opencode" => "OpenCode".into(),
        d => crate::i18n::capital(d),
    };
    let id = match instance {
        "claudeAgent" => "claude",
        "" => driver,
        i => i,
    };
    if windows.is_empty() || id.is_empty() {
        return None;
    }
    Some(Plan {
        id: id.into(),
        name: if text("displayName").is_empty() { maker.clone() } else { text("displayName").into() },
        maker,
        windows,
        seen: limits.get("checkedAt").and_then(moment).unwrap_or(0),
        spare: limits.pointer("/resetCredits/availableCount").and_then(Value::as_u64).map_or(0, |n| u32::try_from(n).unwrap_or(u32::MAX)),
    })
}

/// Numbers somebody writes down for us: one account, a list of them, or `{"accounts": […]}`.
/// `{"name": "…", "windows": [{"label": "…", "used": 42, "of": 100, "resets_at": …, "minutes": 10080}]}`
pub fn own(json: &str, from: &str, seen: i64) -> Vec<Plan> {
    if let Some(p) = t3(json) {
        return vec![p];
    }
    let Ok(v) = serde_json::from_str::<Value>(json) else { return vec![] };
    let list = match v.get("accounts").unwrap_or(&v) {
        Value::Array(a) => a.clone(),
        one => vec![one.clone()],
    };
    let plan = |v: &Value| {
        let name = v.get("name")?.as_str()?.to_string();
        let one = |w: &Value| {
            let of = num(w, &["of"]).filter(|o| *o > 0.0).unwrap_or(100.0);
            Some(Window {
                label: w.get("label").and_then(Value::as_str).unwrap_or_default().into(),
                used: (num(w, &["used"])? / of * 100.0).clamp(0.0, 100.0) as f32,
                resets_at: w.get("resets_at").and_then(moment).unwrap_or(0),
                length: length(num(w, &["minutes"])),
            })
        };
        let windows: Vec<_> = v.get("windows")?.as_array()?.iter().filter_map(one).collect();
        let seen = v.get("seen").and_then(moment).unwrap_or(seen);
        (!windows.is_empty()).then(|| Plan { id: format!("{from}#{name}"), maker: name.clone(), name, windows, seen, spare: 0 })
    };
    list.iter().filter_map(plan).collect()
}

/// What the command line tool of Antigravity says (`agy usage --json`): what is left of the limits of each group of models.
/// Gemini is a service of its own to those who use it; the other models there count as Antigravity.
pub fn antigravity(json: &str, seen: i64) -> Vec<Plan> {
    let Ok(v) = serde_json::from_str::<Value>(json) else { return vec![] };
    let groups = v.pointer("/command/data/groups").or_else(|| v.get("groups")).and_then(Value::as_array);
    let mut out: Vec<Plan> = vec![];
    for g in groups.into_iter().flatten() {
        let windows: Vec<Window> = g
            .get("buckets")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|b| {
                let left = num(b, &["remaining_fraction", "remainingFraction"])?;
                let length = match b.get("window").and_then(Value::as_str)? {
                    "5h" => 5 * 3600,
                    "weekly" => 7 * DAY,
                    _ => return None,
                };
                let resets_at = b.get("reset_time").or_else(|| b.get("resetTime")).and_then(moment).unwrap_or(0);
                Some(Window { label: String::new(), used: ((1.0 - left) * 100.0).clamp(0.0, 100.0) as f32, resets_at, length })
            })
            .collect();
        let gemini = g.get("name").and_then(Value::as_str).is_some_and(|n| n.to_lowercase().contains("gemini"));
        let (id, name) = if gemini { ("gemini", "Gemini") } else { ("antigravity", "Antigravity") };
        if windows.is_empty() || out.iter().any(|p| p.id == id) {
            continue;
        }
        out.push(Plan { id: id.into(), name: name.into(), maker: name.into(), windows, seen, spare: 0 });
    }
    out
}

/// Records completed focus minutes into `ScreenTime`.
pub fn record_focus(screen: &mut crate::store::ScreenTime, day: Date, minutes: i64) {
    screen.record_focus(day, minutes);
}

/// Returns completed focus minutes for `day`.
pub fn focus_minutes(screen: &crate::store::ScreenTime, day: Date) -> i64 {
    screen.focus_on(day)
}

/// Returns the consecutive-day focus streak ending at `today` (or yesterday if `today` has none yet).
pub fn focus_streak(screen: &crate::store::ScreenTime, today: Date) -> u32 {
    screen.focus_streak(today)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn win(used: f32, resets_at: i64, length: i64) -> Window {
        Window { label: String::new(), used, resets_at, length }
    }
    #[test]
    fn antigravity_is_gemini_and_the_rest() {
        let json = r#"{"command":{"data":{"groups":[
            {"name":"Gemini Models","buckets":[{"window":"weekly","remaining_fraction":0.5,"reset_time":"1970-01-02T00:00:00Z"},{"window":"5h","remaining_fraction":1}]},
            {"name":"Claude and GPT models","buckets":[{"window":"5h","remaining_fraction":0.25},{"window":"never"}]},
            {"name":"Empty","buckets":[]}]}}}"#;
        let p = antigravity(json, 3);
        assert_eq!(p.iter().map(|p| (p.id.as_str(), p.name.as_str(), p.windows.len())).collect::<Vec<_>>(), [("gemini", "Gemini", 2), ("antigravity", "Antigravity", 1)]);
        assert_eq!((p[0].windows[0].used, p[0].windows[0].resets_at, p[0].windows[0].length), (50.0, DAY, 7 * DAY));
        assert_eq!((p[1].windows[0].used, p[1].windows[0].length, p[1].seen), (75.0, 5 * 3600, 3));
        assert!(antigravity("nope", 0).is_empty() && antigravity(r#"{"command":{"data":{"groups":7}}}"#, 0).is_empty());
    }
    #[test]
    fn reads_claude() {
        let p = claude(r#"{"model":{},"rate_limits":{"five_hour":{"used_percentage":34,"resets_at":1000},"seven_day":{"used_percentage":58.5,"resets_at":2000}}}"#, 5).unwrap();
        assert_eq!(p.windows, [win(34.0, 1000, 18000), win(58.5, 2000, 7 * DAY)]);
        assert_eq!(claude(r#"{"rate_limits":{}}"#, 0), None);
        assert_eq!(claude("nope", 0), None);
    }
    #[test]
    fn reads_the_last_codex_line() {
        let f = "{\"payload\":{\"type\":\"token_count\",\"rate_limits\":{\"primary\":{\"used_percent\":10.0,\"window_minutes\":300,\"resets_at\":50}}}}\n{\"x\":1}\n{\"payload\":{\"rate_limits\":{\"primary\":{\"used_percent\":46.0,\"window_minutes\":300,\"resets_at\":99},\"secondary\":{\"used_percent\":61.0,\"window_minutes\":10080,\"resets_in_seconds\":10}}}}\nbroken rate_limits";
        assert_eq!(codex(f, 100).unwrap().windows, [win(46.0, 99, 18000), win(61.0, 110, 7 * DAY)]);
    }
    const T3: &str = r#"{"displayName":"Work","driver":"cursor","instanceId":"cursor_work","enabled":true,"auth":{"x":1},"usageLimits":{"checkedAt":"1970-01-02T00:00:10.500Z","windows":[
        {"id":"a","kind":"monthly","label":"Other Models","usedPercent":100,"resetsAt":"1970-01-03T01:00:00.000Z","windowDurationMins":44640},
        {"id":"t","kind":"monthly","label":"Overall","usedPercent":66.6,"resetsAt":"1970-01-03T01:00:00.000Z","windowDurationMins":44640}],"resetCredits":{"availableCount":2}}}"#;
    #[test]
    fn reads_t3_code() {
        let p = t3(T3).unwrap();
        assert_eq!((p.id.as_str(), p.name.as_str(), p.maker.as_str(), p.seen, p.spare), ("cursor_work", "Work", "Cursor", DAY + 10, 2));
        assert_eq!(p.windows[1], win(66.6, 2 * DAY + 3600, 44640 * 60));
        assert_eq!(p.main(Number::Fullest, 0).unwrap().used, 66.6, "one model being used up is not the whole plan");
        assert_eq!(t3(r#"{"driver":"claudeAgent","instanceId":"claudeAgent","usageLimits":{"windows":[{"label":"Weekly","usedPercent":3}]}}"#).unwrap().id, "claude");
        for bad in ["", "[]", "{}", r#"{"driver":"x","usageLimits":{"windows":[],"unavailable":{}}}"#, &T3.replace("true", "false")] {
            assert_eq!(t3(bad), None, "{bad}");
        }
    }
    #[test]
    fn reads_what_people_write() {
        let p = own(r#"[{"name":"Budget","windows":[{"label":"Tokens","used":5,"of":20,"resets_at":"1970-01-02","minutes":60}]},{"name":"empty","windows":[]},7]"#, "f", 9);
        assert_eq!((p.len(), p[0].id.as_str(), p[0].windows[0].used, p[0].windows[0].resets_at, p[0].seen), (1, "f#Budget", 25.0, DAY, 9));
        assert_eq!(own(r#"{"accounts":[{"name":"A","windows":[{"used":300}]}]}"#, "f", 0)[0].windows[0].used, 100.0);
        assert_eq!(own(T3, "f", 0)[0].id, "cursor_work");
        assert!(own("{", "f", 0).is_empty() && own("{}", "f", 0).is_empty());
    }
    #[test]
    fn knows_moments() {
        let m = |s: &str| moment(&Value::String(s.into()));
        assert_eq!(m("1970-01-01T02:00:00+02:00"), Some(0));
        assert_eq!(m("1970-01-01T00:00:05.250Z"), Some(5));
        assert_eq!(moment(&serde_json::json!(1_700_000_000_000i64)), Some(1_700_000_000));
        assert_eq!((m("soon"), m("1970-01-01T"), m("ąęśćżźółnń")), (None, None, None));
    }
    #[test]
    fn the_newest_reading_counts() {
        let p = |id: &str, seen| Plan { id: id.into(), seen, ..Default::default() };
        let m = merge(vec![p("a", 1), p("b", 5), p("a", 3), p("b", 2)]);
        assert_eq!(m.iter().map(|p| (p.id.as_str(), p.seen)).collect::<Vec<_>>(), [("a", 3), ("b", 5)]);
    }
    #[test]
    fn one_account_of_each_service_is_on_the_bar() {
        let p = |id: &str, maker: &str| Plan { id: id.into(), maker: maker.into(), ..Default::default() };
        let all = [p("a", "A"), p("a2", "A"), p("b", "B"), p("c", "C"), p("d", "D")];
        let mut cfg = Ai::default();
        assert_eq!(seats(&cfg, &all), [Seat::Bar, Seat::Panel, Seat::Bar, Seat::Bar, Seat::Panel]);
        cfg.accounts = [("a".to_string(), Seat::Hidden), ("a2".to_string(), Seat::Bar)].into();
        assert_eq!(seats(&cfg, &all)[..2], [Seat::Hidden, Seat::Bar]);
    }
    #[test]
    fn predicts() {
        let w = win(80.0, 18000, 18000);
        assert!(w.runs_out(9000).is_some_and(|s| (s - 2250).abs() < 3));
        assert_eq!((w.current(18000).used, win(80.0, 0, 0).current(5).used), (0.0, 80.0));
        assert_eq!((w.gone(9000), w.gone(-1), w.gone(18000)), (Some(0.5), None, None));
        assert_eq!((win(30.0, 7 * DAY, 7 * DAY).runs_out(5 * DAY), win(9.0, 18000, 18000).runs_out(10), win(50.0, 0, 0).runs_out(5)), (None, None, None));
    }
    #[test]
    fn says_it_once() {
        assert_eq!([turn(89.0, 91.0), turn(91.0, 95.0), turn(95.0, 89.0), turn(95.0, 0.0), turn(0.0, 10.0)], [Some(Turn::NearlyOut), None, None, Some(Turn::Fresh), None]);
    }
    #[test]
    fn guards_nan_inf_clamping_session_and_moments() {
        assert_eq!(claude(r#"{"rate_limits":{"five_hour":{"used_percentage":"NaN","resets_at":1000}}}"#, 0), None);
        assert_eq!(claude(r#"{"rate_limits":{"five_hour":{"used_percentage":"Infinity","resets_at":1000}}}"#, 0), None);
        let clamped = claude(r#"{"rate_limits":{"five_hour":{"used_percentage":"150","resets_at":1000}}}"#, 0).unwrap();
        assert_eq!(clamped.windows[0].used, 100.0);
        assert_eq!(win(f32::NAN, 18000, 18000).runs_out(9000), None);

        let plan = Plan { windows: vec![win(10.0, 1000, 0), win(40.0, 1000, 18000), win(20.0, 1000, 7 * DAY)], ..Default::default() };
        assert_eq!(plan.main(Number::Session, 0).unwrap().length, 18000);
        let zero_only = Plan { windows: vec![win(10.0, 1000, 0)], ..Default::default() };
        assert_eq!(zero_only.main(Number::Session, 0).unwrap().length, 0);

        let big_t3 = r#"{"driver":"cursor","instanceId":"c","usageLimits":{"windows":[{"label":"Overall","usedPercent":"125"}],"resetCredits":{"availableCount":4294967296}}}"#;
        let parsed = t3(big_t3).unwrap();
        assert_eq!((parsed.windows[0].used, parsed.spare), (100.0, u32::MAX));

        assert_eq!(moment(&Value::String("2026-12-26T25:99:00Z".into())), None);
        assert_eq!(moment(&Value::String("1970-01-02 ".into())), Some(DAY));

        // Finite windows beat NaN in Number::Fullest, and Week handles extreme lengths without overflow.
        let nan_mix = Plan { windows: vec![win(f32::NAN, 1000, i64::MIN), win(42.0, 1000, 7 * DAY)], ..Default::default() };
        assert_eq!(nan_mix.main(Number::Fullest, 0).unwrap().used, 42.0);
        assert_eq!(nan_mix.main(Number::Week, 0).unwrap().length, 7 * DAY);
    }

    #[test]
    fn codex_tail_streams_appends_partials_truncation_and_rotation() {
        let dir = std::env::temp_dir().join(format!("sheen-codex-tail-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p1 = dir.join("a.jsonl");
        let p2 = dir.join("b.jsonl");

        let mut content = String::new();
        for _ in 0..1000 {
            content.push_str("{\"type\":\"noise\",\"pad\":\"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\"}\n");
        }
        content.push_str("{\"payload\":{\"rate_limits\":{\"primary\":{\"used_percent\":25.0,\"window_minutes\":300,\"resets_at\":500}}}}\n");
        std::fs::write(&p1, &content).unwrap();

        let mut tail = CodexTail::new();
        assert_eq!(tail.poll_at(&p1, 100).unwrap().windows[0].used, 25.0);
        assert_eq!(tail.offset(), content.len() as u64);

        // Append a partial line without '\n', then complete it.
        let half = "{\"payload\":{\"rate_limits\":{\"primary\":{\"used_percent\":42.0,";
        let rest = "\"window_minutes\":300,\"resets_at\":600}}}}\n";
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().append(true).open(&p1).unwrap();
        f.write_all(half.as_bytes()).unwrap();
        assert_eq!(tail.poll_at(&p1, 110).unwrap().windows[0].used, 25.0);
        f.write_all(rest.as_bytes()).unwrap();
        assert_eq!(tail.poll_at(&p1, 120).unwrap().windows[0].used, 42.0);

        // Truncate to a shorter log with a new value.
        std::fs::write(&p1, "{\"payload\":{\"rate_limits\":{\"primary\":{\"used_percent\":7.0,\"window_minutes\":300,\"resets_at\":700}}}}\n").unwrap();
        assert_eq!(tail.poll_at(&p1, 130).unwrap().windows[0].used, 7.0);

        // Rotate to a different file path.
        std::fs::write(&p2, "{\"payload\":{\"rate_limits\":{\"primary\":{\"used_percent\":88.0,\"window_minutes\":300,\"resets_at\":800}}}}\n").unwrap();
        assert_eq!(tail.poll_at(&p2, 140).unwrap().windows[0].used, 88.0);

        // Initial file with 20 valid lines + a ~70 KB incomplete trailing line (> CHUNK_BYTES).
        let p3 = dir.join("big_partial.jsonl");
        let mut big = String::new();
        for i in 0..20 {
            big.push_str(&format!("{{\"type\":\"noise\",\"i\":{i}}}\n"));
        }
        let pad = "x".repeat(70 * 1024);
        big.push_str(&format!("{{\"pad\":\"{pad}\",\"payload\":{{\"rate_limits\":{{\"primary\":{{\"used_percent\":77.0,"));
        std::fs::write(&p3, &big).unwrap();

        let mut tail2 = CodexTail::new();
        assert!(tail2.poll_at(&p3, 150).is_none());

        let mut f3 = std::fs::OpenOptions::new().append(true).open(&p3).unwrap();
        f3.write_all(b"\"window_minutes\":300,\"resets_at\":900}}}}\n").unwrap();
        let plan = tail2.poll_at(&p3, 160).expect("completed >64KB initial partial line must parse");
        assert_eq!(plan.windows[0].used, 77.0);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
