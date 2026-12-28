//! Reads calendars in iCalendar form and lists what happens between two days.
use crate::date::{Date, DAY};
use crate::tz;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Event {
    pub title: String,
    pub place: String,
    /// Local seconds.
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    pub join_url: Option<String>,
}

#[derive(Default, Clone)]
struct Raw {
    title: String,
    place: String,
    url: String,
    desc: String,
    /// By the clocks of its zone. The other times are local seconds.
    start: Option<(i64, bool, Option<usize>)>,
    end: Option<i64>,
    length: Option<i64>,
    rule: String,
    rdates: Vec<i64>,
    skip: Vec<i64>,
    skip_days: Vec<Date>,
    skip_all_day: Vec<Date>,
    skip_ranges: Vec<(i64, i64)>,
    recurrence_id: Option<i64>,
    uid: String,
    cancelled: bool,
}

fn unescape(s: &str) -> String {
    s.replace("\\n", " ").replace("\\N", " ").replace("\\,", ",").replace("\\;", ";").replace("\\\\", "\\").trim().to_string()
}

/// Extracts the first supported video-meeting URL (`meet.google.com`, `zoom.us`, `teams.microsoft.com`, `discord.gg`, `webex.com`).
pub fn extract_meeting_url(text: &str) -> Option<String> {
    const HOSTS: [&str; 5] = ["meet.google.com", "zoom.us", "teams.microsoft.com", "discord.gg", "webex.com"];
    let mut rest = text;
    while let Some(pos) = rest.find("https://").or_else(|| rest.find("http://")) {
        let slice = &rest[pos..];
        let end = slice.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | ')' | ']' | ',' | ';')).unwrap_or(slice.len());
        let candidate = slice[..end].trim_end_matches('.');
        if let Some(after_scheme) = candidate.split_once("://").map(|(_, a)| a) {
            let host = after_scheme.split(['/', '?', '#']).next().unwrap_or("").to_ascii_lowercase();
            let host = host.split(':').next().unwrap_or("");
            if HOSTS.iter().any(|h| host == *h || host.ends_with(&format!(".{h}"))) {
                return Some(candidate.to_string());
            }
        }
        rest = &slice[end.max(1)..];
    }
    None
}

/// A line as name, parameters and value. A colon in quotes belongs to a parameter.
fn property(line: &str) -> Option<(String, &str, &str)> {
    let mut quoted = false;
    let at = line.find(|c| {
        quoted ^= c == '"';
        c == ':' && !quoted
    })?;
    let (name, params) = line[..at].split_once(';').unwrap_or((&line[..at], ""));
    Some((name.to_ascii_uppercase(), params, &line[at + 1..]))
}

/// `TZID=Europe/Warsaw` among the parameters.
fn tzid(params: &str) -> Option<&str> {
    params.split(';').filter_map(|p| p.split_once('=')).find(|p| p.0.eq_ignore_ascii_case("TZID")).map(|p| p.1.trim_matches('"'))
}

/// `-0500` in seconds.
fn offset(v: &str) -> Option<i64> {
    let n = |a: usize| v.get(a..a + 2)?.parse::<i64>().ok();
    let t = n(1)? * 3600 + n(3)? * 60 + n(5).unwrap_or(0);
    match v.get(..1)? {
        "+" => Some(t),
        "-" => Some(-t),
        _ => None,
    }
}

/// A time zone, the way the calendar describes it.
#[derive(Default)]
struct Zone {
    name: String,
    base: i64,
    /// When its clocks change, in UTC, and how far ahead of UTC they are before and after.
    changes: Vec<(i64, i64, i64)>,
}

impl Zone {
    fn ahead(&self, changed: usize) -> i64 {
        match changed {
            0 => self.changes.first().map_or(self.base, |c| c.1),
            n => self.changes[n - 1].2,
        }
    }
    /// What its clocks show at a moment in UTC.
    fn clock(&self, utc: i64) -> i64 {
        utc + self.ahead(self.changes.partition_point(|c| c.0 <= utc))
    }
    /// The moment in UTC when its clocks show `t`. When they are put back that happens twice, and the first time counts.
    /// When they are put forward some times never come, and are taken as if the clocks had not changed yet.
    fn utc(&self, t: i64) -> i64 {
        t - self.ahead(self.changes.partition_point(|c| c.0 + c.1.max(c.2) <= t))
    }
}

/// The time zones a calendar describes, with the changes of their clocks until `hi`.
fn zones(text: &str, hi: i64) -> Vec<Zone> {
    // UTC needs no description.
    let mut all = vec![Zone { name: "UTC".into(), base: 0, changes: vec![] }];
    for block in text.split("BEGIN:VTIMEZONE\n").skip(1) {
        let block = block.split("\nEND:VTIMEZONE").next().unwrap_or("");
        let mut zone = Zone::default();
        // Standard time and summer time have a part each.
        for part in block.split("\nBEGIN:") {
            let (mut from, mut to, mut start, mut rule, mut dates) = (None, None, None, "", vec![]);
            for (name, _, val) in part.lines().filter_map(property) {
                match name.as_str() {
                    "TZID" => zone.name = unescape(val),
                    "TZOFFSETFROM" => from = offset(val),
                    "TZOFFSETTO" => to = offset(val),
                    "DTSTART" => start = stamp(val, &|u| u),
                    "RRULE" => rule = val,
                    "RDATE" => dates.extend(val.split(',').filter_map(|v| stamp(v.trim(), &|u| u))),
                    _ => {}
                }
            }
            let (Some(from), Some(to), Some((start, _))) = (from, to, start) else { continue };
            // The clocks still show the old time when they change.
            let mut add = |t: i64| zone.changes.push((t - from, from, to));
            dates.iter().for_each(|d| add(d.0));
            repeat(rule, start, i64::MIN, hi, &|u| u + from, &mut add);
        }
        zone.changes.sort();
        if !zone.changes.is_empty() {
            all.push(zone);
        }
    }
    all
}

fn resolve_zone(zones: &mut Vec<Zone>, name: &str, min_year: i32, max_year: i32) -> Option<usize> {
    if let Some(idx) = zones.iter().position(|z| z.name.eq_ignore_ascii_case(name)) {
        return Some(idx);
    }
    let (base, changes) = tz::changes(name, min_year, max_year)?;
    let idx = zones.len();
    zones.push(Zone { name: name.to_string(), base, changes });
    Some(idx)
}

/// `20261224T150000Z`, `20261224T150000`, `20261224`. Returns local seconds and "is a whole day".
fn stamp(v: &str, to_local: &dyn Fn(i64) -> i64) -> Option<(i64, bool)> {
    let n = |a: usize, b: usize| v.get(a..b)?.parse::<i64>().ok();
    let d = Date::new(n(0, 4)? as i32, n(4, 6)? as u8, n(6, 8)? as u8);
    if !(1..=12).contains(&d.m) || d.d == 0 || d.d > d.month_len() {
        return None;
    }
    if v.len() < 15 {
        return Some((d.days() * DAY, true));
    }
    let t = d.days() * DAY + n(9, 11)? * 3600 + n(11, 13)? * 60 + n(13, 15)?;
    Some((if v.ends_with('Z') { to_local(t) } else { t }, false))
}

/// `PT1H30M`, `P2D`, `P1W` → seconds. Negative lengths and months are not lengths an event can have.
fn length(v: &str) -> Option<i64> {
    let v = v.trim();
    let v = v.strip_prefix('+').unwrap_or(v).strip_prefix('P')?;
    let (mut total, mut num, mut time, mut any) = (0i64, String::new(), false, false);
    for c in v.chars() {
        let k = match c {
            '0'..='9' => {
                num.push(c);
                continue;
            }
            'T' if num.is_empty() && !time => {
                time = true;
                continue;
            }
            'W' | 'D' if !time => DAY * if c == 'W' { 7 } else { 1 },
            'H' if time => 3600,
            'M' if time => 60,
            'S' if time => 1,
            _ => return None,
        };
        total = total.checked_add(num.parse::<i64>().ok()?.checked_mul(k)?)?;
        num.clear();
        any = true;
    }
    (any && num.is_empty()).then_some(total)
}

fn has_value_date(params: &str) -> bool {
    params.split(';').filter_map(|p| p.split_once('=')).any(|(k, v)| k.eq_ignore_ascii_case("VALUE") && v.trim_matches('"').eq_ignore_ascii_case("DATE"))
}

/// Everything touching `from..to` (days, `to` excluded). `to_local` turns UTC seconds into local ones.
pub fn events(text: &str, from: Date, to: Date, to_local: &dyn Fn(i64) -> i64) -> Vec<Event> {
    let unfolded = text.replace("\r\n", "\n").replace("\n ", "").replace("\n\t", "");
    let (lo, hi) = (from.days() * DAY, to.days() * DAY);
    // No two clocks in the world are further apart.
    const APART: i64 = 2 * DAY;
    let mut zones = zones(&unfolded, hi + APART);
    let min_year = 1970.min(from.y - 2);
    let max_year = to.y.max(2040) + 2;
    // A time, whether it is a whole day, and the zone it is written in. Whole days are the same everywhere, and an
    // unknown zone nobody has described falls back to local time after checking VTIMEZONE and the embedded tz table.
    let read = |zones: &mut Vec<Zone>, params: &str, val: &str| {
        let val = val.trim();
        let (t, day) = stamp(val, &|u| u)?;
        let z_idx = if day {
            None
        } else if val.ends_with('Z') {
            Some(0)
        } else {
            let y = Date::of(t).y;
            tzid(params).and_then(|name| resolve_zone(zones, name, min_year.min(y - 1), max_year.max(y + 1)))
        };
        Some((t, day, z_idx))
    };
    let here = |zones: &[Zone], t: i64, z_idx: Option<usize>| z_idx.map_or(t, |i| to_local(zones[i].utc(t)));
    let local = |zones: &mut Vec<Zone>, params: &str, val: &str| read(zones, params, val).map(|(t, _, z_idx)| here(zones, t, z_idx));
    let mut raws: Vec<Raw> = Vec::new();
    let mut cur: Option<Raw> = None;
    let mut nested = 0usize;
    for (name, params, val) in unfolded.lines().filter_map(property) {
        match (name.as_str(), val) {
            ("BEGIN", "VEVENT") => {
                cur = Some(Raw::default());
                nested = 0;
            }
            ("END", "VEVENT") => {
                raws.extend(cur.take());
                nested = 0;
            }
            ("BEGIN", _) if cur.is_some() => nested += 1,
            ("END", _) if cur.is_some() => nested = nested.saturating_sub(1),
            _ => {}
        }
        let Some(r) = cur.as_mut().filter(|_| nested == 0) else { continue };
        match name.as_str() {
            "SUMMARY" => r.title = unescape(val),
            "LOCATION" => r.place = unescape(val),
            "URL" => r.url = unescape(val),
            "DESCRIPTION" => r.desc = unescape(val),
            "DTSTART" => r.start = read(&mut zones, params, val),
            "DTEND" => r.end = local(&mut zones, params, val),
            "DURATION" => r.length = length(val),
            "RRULE" => r.rule = val.to_string(),
            "RDATE" => {
                for v in val.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    if let Some(s) = local(&mut zones, params, v) {
                        r.rdates.push(s);
                    }
                }
            }
            "EXDATE" => {
                for v in val.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    if let Some((t, day, z_idx)) = read(&mut zones, params, v) {
                        if day || has_value_date(params) {
                            let d = Date::of(t);
                            let ex_z = tzid(params).and_then(|name| resolve_zone(&mut zones, name, min_year.min(d.y - 1), max_year.max(d.y + 1)));
                            if let Some(zi) = ex_z {
                                let start_day = here(&zones, d.days() * DAY, Some(zi));
                                let end_day = here(&zones, d.add(1).days() * DAY, Some(zi));
                                r.skip_ranges.push((start_day, end_day));
                                r.skip_all_day.push(d);
                            } else {
                                r.skip_days.push(d);
                            }
                            r.skip.push(here(&zones, t, z_idx));
                        } else {
                            r.skip.push(here(&zones, t, z_idx));
                        }
                    }
                }
            }
            "RECURRENCE-ID" => r.recurrence_id = local(&mut zones, params, val),
            "UID" => r.uid = val.to_string(),
            "STATUS" => r.cancelled = val.eq_ignore_ascii_case("CANCELLED"),
            _ => {}
        }
    }
    let moved: Vec<(String, i64)> = raws.iter().filter_map(|r| r.recurrence_id.map(|t| (r.uid.clone(), t))).collect();
    let mut out = Vec::new();
    for r in &raws {
        let Some((first, all_day, z_idx)) = r.start else { continue };
        if r.cancelled {
            continue;
        }
        let start = here(&zones, first, z_idx);
        let len = (r.end.or(r.length.map(|l| start + l)).unwrap_or(start + if all_day { DAY } else { 0 }) - start).max(0);
        let join_url = extract_meeting_url(&r.url).or_else(|| extract_meeting_url(&r.place)).or_else(|| extract_meeting_url(&r.desc));
        let mut emitted: Vec<i64> = Vec::new();
        let mut emit_local = |s: i64| {
            let gone = r.skip.contains(&s)
                || r.skip_days.contains(&Date::of(s))
                || (all_day && r.skip_all_day.contains(&Date::of(s)))
                || (!all_day && r.skip_ranges.iter().any(|&(a, b)| s >= a && s < b))
                || r.recurrence_id.is_none() && moved.iter().any(|m| m.0 == r.uid && m.1 == s);
            if !gone && s < hi && (s + len > lo || s >= lo) && !emitted.contains(&s) {
                emitted.push(s);
                out.push(Event { title: r.title.clone(), place: r.place.clone(), start: s, end: s + len, all_day, join_url: join_url.clone() });
            }
        };
        if r.rule.is_empty() || r.recurrence_id.is_some() {
            emit_local(start);
        } else {
            // It repeats by the clocks of its zone. Those here may change on another day, so each one is translated by itself.
            repeat(&r.rule, first, lo - len - APART, hi + APART, &|u| z_idx.map_or_else(|| to_local(u), |i| zones[i].clock(u)), &mut |t| {
                emit_local(here(&zones, t, z_idx));
            });
        }
        if r.recurrence_id.is_none() {
            for &rs in &r.rdates {
                emit_local(rs);
            }
        }
    }
    out.sort_by(|a, b| (a.start, &a.title).cmp(&(b.start, &b.title)));
    out
}

/// The times are by the clocks the rule goes by, and `to_local` turns UTC seconds into those.
fn repeat(rule: &str, start: i64, lo: i64, hi: i64, to_local: &dyn Fn(i64) -> i64, push: &mut dyn FnMut(i64)) {
    let get = |k: &str| rule.split(';').find_map(|p| p.split_once('=').filter(|x| x.0.eq_ignore_ascii_case(k)).map(|x| x.1));
    let step = get("INTERVAL").and_then(|v| v.parse::<i64>().ok()).unwrap_or(1).max(1);
    let mut left = get("COUNT").and_then(|v| v.parse::<i64>().ok()).unwrap_or(i64::MAX);
    let until = get("UNTIL").and_then(|v| stamp(v, to_local)).map(|(t, day)| if day { t + DAY - 1 } else { t }).unwrap_or(i64::MAX);
    let (d0, tod) = (Date::of(start), start.rem_euclid(DAY));
    let names = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];
    let wkst = get("WKST").and_then(|w| names.iter().position(|m| m.eq_ignore_ascii_case(w.trim()))).unwrap_or(0);
    let by: Vec<(i64, usize)> = get("BYDAY")
        .map(|v| {
            v.split(',')
                .filter_map(|x| {
                    let x = x.trim();
                    let (n, d) = x.split_at_checked(x.len().checked_sub(2)?)?;
                    let ord = if n.is_empty() { 0 } else { n.parse::<i64>().ok()? };
                    Some((ord, names.iter().position(|m| m.eq_ignore_ascii_case(d))?))
                })
                .collect()
        })
        .unwrap_or_default();
    let numbers = |k: &str| -> Vec<i64> { get(k).map(|v| v.split(',').filter_map(|n| n.trim().parse().ok()).collect()).unwrap_or_default() };
    let (places, mut dates, mut months) = (numbers("BYSETPOS"), numbers("BYMONTHDAY"), numbers("BYMONTH"));
    let explicit_dates = !dates.is_empty();
    if by.is_empty() && dates.is_empty() {
        dates.push(d0.d as i64);
    }
    months.retain(|m| (1..=12).contains(m));
    months.sort();
    months.dedup();
    let freq = get("FREQ").unwrap_or("");
    let apply_setpos = |days: Vec<Date>| -> Vec<Date> {
        if places.is_empty() {
            return days;
        }
        let n = days.len() as i64;
        days.into_iter().zip(1..).filter(|(_, i)| places.contains(i) || places.contains(&(i - n - 1))).map(|d| d.0).collect()
    };
    let day_matches_monthday = |d: Date| -> bool {
        let len = d.month_len() as i64;
        dates.contains(&(d.d as i64)) || dates.contains(&(d.d as i64 - len - 1))
    };
    // The days of these months that fit, each once and in order, before COUNT and UNTIL are applied.
    let fitting = |months: &[Date]| -> Vec<Date> {
        let fits = |first: &Date, day: i64| {
            let len = first.month_len() as i64;
            let w = (first.weekday() + day as usize) % 7;
            let nth = day / 7 + 1;
            let from_end = -((len - 1 - day) / 7 + 1);
            (by.is_empty() || by.iter().any(|&(n, weekday)| w == weekday && (n == 0 || n == nth || n == from_end))) && (dates.is_empty() || dates.contains(&(day + 1)) || dates.contains(&(day - len)))
        };
        let days: Vec<Date> = months.iter().flat_map(|first| (0..first.month_len() as i64).filter(|&day| fits(first, day)).map(|day| first.add(day))).collect();
        // "The second Tuesday" is `BYDAY=TU;BYSETPOS=2` in some programs, "the last working day" in all of them.
        apply_setpos(days)
    };
    let before_hi = |d: Date| d.days().checked_mul(DAY).is_some_and(|s| s < hi);
    let mut emit = |d: Date| -> bool {
        let Some(t) = d.days().checked_mul(DAY).and_then(|s| s.checked_add(tod)) else {
            return false;
        };
        if t < start {
            return true;
        }
        if t > until || t >= hi || left <= 0 {
            return false;
        }
        left -= 1;
        if t >= lo {
            push(t);
        }
        true
    };
    // Bounded: 200 years of daily events.
    for i in 0..73_000i64 {
        let Some(k) = i.checked_mul(step) else { break };
        let go = match freq {
            // A daily rule with weekdays keeps to them: "every weekday" is `FREQ=DAILY;BYDAY=MO,TU,WE,TH,FR` in some programs.
            "DAILY" => {
                let Some(days) = d0.days().checked_add(k) else { break };
                if days > i64::MAX / DAY - 1_000_000 {
                    break;
                }
                let d = Date::from_days(days);
                let ok = (by.is_empty() || by.iter().any(|b| b.1 == d.weekday()))
                    && (months.is_empty() || months.contains(&(d.m as i64)))
                    && (!explicit_dates || day_matches_monthday(d))
                    && (places.is_empty() || places.contains(&1) || places.contains(&-1));
                if ok {
                    emit(d)
                } else {
                    before_hi(d)
                }
            }
            "WEEKLY" if by.is_empty() && !explicit_dates && months.is_empty() && places.is_empty() => {
                let Some(days) = k.checked_mul(7).and_then(|x| d0.days().checked_add(x)) else { break };
                if days > i64::MAX / DAY - 1_000_000 {
                    break;
                }
                emit(Date::from_days(days))
            }
            "WEEKLY" => {
                let back = (d0.weekday() + 7 - wkst) % 7;
                let w0 = d0.add(-(back as i64));
                let Some(days) = k.checked_mul(7).and_then(|x| w0.days().checked_add(x)) else { break };
                if days > i64::MAX / DAY - 1_000_000 {
                    break;
                }
                let week_start = Date::from_days(days);
                if !before_hi(week_start) {
                    false
                } else {
                    let candidates: Vec<Date> = (0..7i64)
                        .map(|off| week_start.add(off))
                        .filter(|&d| {
                            let wd_ok = if by.is_empty() && !explicit_dates { d.weekday() == d0.weekday() } else { by.is_empty() || by.iter().any(|b| b.1 == d.weekday()) };
                            wd_ok && (months.is_empty() || months.contains(&(d.m as i64))) && (!explicit_dates || day_matches_monthday(d))
                        })
                        .collect();
                    apply_setpos(candidates).into_iter().all(&mut emit)
                }
            }
            "MONTHLY" => {
                let Ok(k_i32) = i32::try_from(k) else { break };
                let Some(total_m) = (d0.y as i64 * 12 + d0.m as i64 - 1).checked_add(k) else { break };
                if total_m < i32::MIN as i64 || total_m > i32::MAX as i64 {
                    break;
                }
                let first = Date { d: 1, ..d0 }.add_months(k_i32);
                if !before_hi(first) {
                    false
                } else if !months.is_empty() && !months.contains(&(first.m as i64)) {
                    true
                } else {
                    fitting(&[first]).into_iter().all(&mut emit)
                }
            }
            // "The fourth Thursday of November". Time zones say in the same way when their clocks change.
            "YEARLY" => {
                let Some(y) = i32::try_from(k).ok().and_then(|k| d0.y.checked_add(k)) else { break };
                if !months.is_empty() {
                    let firsts: Vec<Date> = months.iter().map(|&m| Date { y, m: m as u8, d: 1 }).collect();
                    before_hi(firsts[0]) && fitting(&firsts).into_iter().all(&mut emit)
                } else if !by.is_empty() || explicit_dates || !places.is_empty() {
                    let firsts: Vec<Date> = (1..=12).map(|m| Date { y, m, d: 1 }).collect();
                    before_hi(firsts[0]) && fitting(&firsts).into_iter().all(&mut emit)
                } else {
                    let first = Date { y, m: d0.m, d: 1 };
                    if !before_hi(first) {
                        false
                    } else {
                        let d = Date { y, ..d0 };
                        if d.d <= d.month_len() {
                            emit(d)
                        } else {
                            true
                        }
                    }
                }
            }
            _ => {
                emit(d0);
                false
            }
        };
        if !go {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn list(body: &str, from: Date, days: i64) -> Vec<(String, String)> {
        let t = format!("BEGIN:VCALENDAR\r\n{}\r\nEND:VCALENDAR", body.replace('\n', "\r\n"));
        events(&t, from, from.add(days), &|u| u + 3600).into_iter().map(|e| (e.title, format!("{} {}", Date::of(e.start).key(), crate::date::clock(crate::date::minutes(e.start), true)))).collect()
    }
    #[test]
    fn single_folded_and_utc() {
        let r = list("BEGIN:VEVENT\nSUMMARY:Design\\, rev\n iew\nDTSTART:20261224T130000Z\nDTEND:20261224T140000Z\nBEGIN:VALARM\nSUMMARY:no\nEND:VALARM\nEND:VEVENT", Date::new(2026, 12, 24), 1);
        assert_eq!(r, [("Design, review".to_string(), "2026-12-24 14:00".to_string())]);
    }
    /// The way Google writes it.
    const NEW_YORK: &str = "BEGIN:VTIMEZONE\nTZID:America/New_York\nBEGIN:DAYLIGHT\nTZOFFSETFROM:-0500\nTZOFFSETTO:-0400\nDTSTART:19700308T020000\nRRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=2SU\nEND:DAYLIGHT\nBEGIN:STANDARD\nTZOFFSETFROM:-0400\nTZOFFSETTO:-0500\nDTSTART:19701101T020000\nRRULE:FREQ=YEARLY;BYMONTH=11;BYDAY=1SU\nEND:STANDARD\nEND:VTIMEZONE";
    #[test]
    fn other_time_zones() {
        let at = |event: &str, from: Date, days| list(&format!("{NEW_YORK}\nBEGIN:VEVENT\nUID:a\nSUMMARY:x\n{event}\nEND:VEVENT"), from, days).into_iter().map(|e| e.1).collect::<Vec<_>>();
        let standup = "DTSTART;TZID=America/New_York:20261207T093000\nRRULE:FREQ=WEEKLY;BYDAY=MO";
        assert_eq!(at(standup, Date::new(2026, 12, 21), 7), ["2026-12-21 15:30"]);
        assert_eq!(at(standup, Date::new(2027, 3, 8), 14), ["2027-03-08 15:30", "2027-03-15 14:30"], "they change their clocks, we do not");
        assert_eq!(at("DTSTART;TZID=America/New_York:20261204T200000\nRRULE:FREQ=WEEKLY;BYDAY=FR", Date::new(2026, 12, 12), 7), ["2026-12-12 2:00"], "still Friday over there");
        assert_eq!(
            at(
                "DTSTART;TZID=America/New_York:20261207T093000\nRRULE:FREQ=DAILY;UNTIL=20261211T143000Z\nEXDATE;TZID=America/New_York:20261208T093000\nEXDATE:20261209T143000Z\nEND:VEVENT\nBEGIN:VEVENT\nUID:a\nRECURRENCE-ID;TZID=America/New_York:20261210T093000\nDTSTART;TZID=America/New_York:20261210T110000",
                Date::new(2026, 12, 7), 7),
            ["2026-12-07 15:30", "2026-12-10 17:00", "2026-12-11 15:30"]
        );
        assert_eq!(at("DTSTART;VALUE=DATE;TZID=America/New_York:20261224", Date::new(2026, 12, 24), 1), ["2026-12-24 0:00"], "a whole day stays one");
        assert_eq!(at("DTSTART;TZID=Nowhere:20261224T093000", Date::new(2026, 12, 24), 1), ["2026-12-24 9:30"]);
    }
    #[test]
    fn time_zones_of_outlook() {
        let zone = "BEGIN:VTIMEZONE\nTZID:(UTC-05:00) Eastern Time\\, US\nBEGIN:STANDARD\nDTSTART:16010101T020000\nTZOFFSETFROM:-0400\nTZOFFSETTO:-0500\nRRULE:FREQ=YEARLY;INTERVAL=1;BYDAY=1SU;BYMONTH=11\nEND:STANDARD\nBEGIN:DAYLIGHT\nDTSTART:16010101T020000\nTZOFFSETFROM:-0500\nTZOFFSETTO:-0400\nRRULE:FREQ=YEARLY;INTERVAL=1;BYDAY=2SU;BYMONTH=3\nEND:DAYLIGHT\nEND:VTIMEZONE";
        let r =
            list(&format!("{zone}\nBEGIN:VEVENT\nSUMMARY:x\nDTSTART;TZID=\"(UTC-05:00) Eastern Time, US\":20260601T093000\nRRULE:FREQ=MONTHLY;BYMONTHDAY=1\nEND:VEVENT"), Date::new(2026, 10, 15), 60);
        assert_eq!(r.iter().map(|e| e.1.as_str()).collect::<Vec<_>>(), ["2026-11-01 15:30", "2026-12-01 15:30"]);
    }
    #[test]
    fn clocks_that_change() {
        let zones = zones(&format!("\n{NEW_YORK}\n"), Date::new(2030, 1, 1).at(0));
        let ny = &zones[1];
        let utc = |m, d, minutes| crate::date::clock(crate::date::minutes(ny.utc(Date::new(2007, m, d).at(minutes))), true);
        // Both examples are from RFC 5545, 3.3.5.
        assert_eq!(utc(11, 4, 90), "5:30", "twice that night, and the first time is meant");
        assert_eq!(utc(3, 11, 150), "7:30", "never that night, so it is an hour later");
        for (m, d) in [(1, 1), (3, 10), (3, 12), (7, 1), (11, 3), (11, 5)] {
            let t = Date::new(2027, m, d).at(720);
            assert_eq!(ny.clock(ny.utc(t)), t);
        }
    }
    #[test]
    fn utc_does_not_follow_the_clocks_here() {
        let summer = Date::new(2026, 10, 25).at(60);
        let here = |utc| utc + if utc < summer { 7200 } else { 3600 };
        let t = "BEGIN:VEVENT\nDTSTART:20261019T130000Z\nRRULE:FREQ=WEEKLY\nEND:VEVENT";
        let hours: Vec<_> = events(t, Date::new(2026, 10, 19), Date::new(2026, 11, 1), &here).iter().map(|e| crate::date::minutes(e.start) / 60).collect();
        assert_eq!(hours, [15, 14]);
    }
    #[test]
    fn rules_that_name_months_and_days() {
        let days = |rule: &str, start: &str, n| {
            let r = list(&format!("BEGIN:VEVENT\nSUMMARY:x\nDTSTART:{start}\nRRULE:{rule}\nEND:VEVENT"), Date::new(2026, 11, 1), n);
            r.into_iter().map(|e| e.1.split(' ').next().unwrap().to_string()).collect::<Vec<_>>()
        };
        assert_eq!(days("FREQ=YEARLY;BYMONTH=11;BYDAY=4TH", "20251127T090000", 400), ["2026-11-26", "2027-11-25"], "Thanksgiving");
        assert_eq!(days("FREQ=YEARLY;BYMONTH=12,11;BYMONTHDAY=24", "20251124T090000", 60), ["2026-11-24", "2026-12-24"]);
        assert_eq!(days("FREQ=MONTHLY;BYMONTHDAY=1,-1", "20251101T090000", 61), ["2026-11-01", "2026-11-30", "2026-12-01", "2026-12-31"]);
        assert_eq!(days("FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=30", "20260101T090000", 400), [""; 0]);
    }
    #[test]
    fn weekly_with_exceptions_and_moves() {
        let r = list(
            "BEGIN:VEVENT\nUID:a\nSUMMARY:Standup\nDTSTART;TZID=Europe/Warsaw:20261130T093000\nRRULE:FREQ=WEEKLY;BYDAY=MO,WE,FR\nEXDATE;TZID=Europe/Warsaw:20261225T093000\nEND:VEVENT\nBEGIN:VEVENT\nUID:a\nRECURRENCE-ID:20261223T093000\nSUMMARY:Standup late\nDTSTART:20261223T110000\nEND:VEVENT",
            Date::new(2026, 12, 21), 7);
        assert_eq!(r.iter().map(|x| x.1.as_str()).collect::<Vec<_>>(), ["2026-12-21 9:30", "2026-12-23 11:00"]);
    }
    #[test]
    fn rules() {
        let one =
            |rule: &str, start: &str, from: Date, days| list(&format!("BEGIN:VEVENT\nSUMMARY:x\nDTSTART:{start}\nRRULE:{rule}\nEND:VEVENT"), from, days).into_iter().map(|x| x.1).collect::<Vec<_>>();
        assert_eq!(one("FREQ=DAILY;COUNT=3", "20261224T100000", Date::new(2026, 12, 20), 30).len(), 3);
        assert_eq!(one("FREQ=DAILY;INTERVAL=2;UNTIL=20261230", "20261224T100000", Date::new(2026, 12, 20), 30).len(), 4);
        assert_eq!(one("FREQ=MONTHLY;BYDAY=-1FR", "20261127T100000", Date::new(2026, 12, 1), 31), ["2026-12-25 10:00"]);
        assert_eq!(one("FREQ=MONTHLY;BYDAY=2TU", "20261110T100000", Date::new(2026, 12, 1), 31), ["2026-12-08 10:00"]);
        assert_eq!(one("FREQ=MONTHLY", "20260131T100000", Date::new(2026, 3, 1), 31), ["2026-03-31 10:00"]);
        assert_eq!(one("FREQ=YEARLY", "19900315", Date::new(2027, 3, 1), 31), ["2027-03-15 0:00"]);
        assert_eq!(one("FREQ=SECONDLY", "20261224T100000", Date::new(2026, 12, 24), 1).len(), 1);
    }
    #[test]
    fn monthly_plain_weekdays_include_every_match() {
        let r = list("BEGIN:VEVENT\nSUMMARY:x\nDTSTART:20261207T090000\nRRULE:FREQ=MONTHLY;BYDAY=MO;COUNT=5\nEND:VEVENT", Date::new(2026, 12, 1), 50);
        assert_eq!(r.iter().map(|e| e.1.as_str()).collect::<Vec<_>>(), ["2026-12-07 9:00", "2026-12-14 9:00", "2026-12-21 9:00", "2026-12-28 9:00", "2027-01-04 9:00",]);
    }
    #[test]
    fn monthly_weekdays_are_counted_in_date_order() {
        let r = list("BEGIN:VEVENT\nSUMMARY:x\nDTSTART:20261207T090000\nRRULE:FREQ=MONTHLY;BYDAY=-1FR,1MO;COUNT=3\nEND:VEVENT", Date::new(2026, 12, 1), 62);
        assert_eq!(r.iter().map(|e| e.1.as_str()).collect::<Vec<_>>(), ["2026-12-07 9:00", "2026-12-25 9:00", "2027-01-04 9:00"]);
    }
    #[test]
    fn monthly_overlapping_weekdays_count_once() {
        let r = list("BEGIN:VEVENT\nSUMMARY:x\nDTSTART:20260803T090000\nRRULE:FREQ=MONTHLY;BYDAY=1MO,-5MO;COUNT=3\nEXDATE:20260907T090000\nEND:VEVENT", Date::new(2026, 8, 1), 92);
        assert_eq!(r.iter().map(|e| e.1.as_str()).collect::<Vec<_>>(), ["2026-08-03 9:00", "2026-10-05 9:00"]);
    }
    #[test]
    fn monthly_weekdays_respect_start_and_until() {
        let r = list("BEGIN:VEVENT\nSUMMARY:x\nDTSTART:20261209T090000\nRRULE:FREQ=MONTHLY;BYDAY=WE,MO;UNTIL=20270104T090000\nEND:VEVENT", Date::new(2026, 12, 1), 45);
        assert_eq!(
            r.iter().map(|e| e.1.as_str()).collect::<Vec<_>>(),
            ["2026-12-09 9:00", "2026-12-14 9:00", "2026-12-16 9:00", "2026-12-21 9:00", "2026-12-23 9:00", "2026-12-28 9:00", "2026-12-30 9:00", "2027-01-04 9:00",]
        );
    }
    #[test]
    fn monthly_places_among_the_weekdays() {
        let days = |rule: &str| {
            let r = list(&format!("BEGIN:VEVENT\nSUMMARY:x\nDTSTART:20261201T090000\nRRULE:FREQ=MONTHLY;{rule}\nEND:VEVENT"), Date::new(2026, 12, 1), 62);
            r.into_iter().map(|e| e.1.split(' ').next().unwrap().to_string()).collect::<Vec<_>>()
        };
        assert_eq!(days("BYDAY=TU;BYSETPOS=2"), ["2026-12-08", "2027-01-12"], "the second Tuesday");
        assert_eq!(days("BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1"), ["2026-12-31", "2027-01-29"], "the last working day");
        assert_eq!(days("BYDAY=SA,SU;BYSETPOS=1,-1;COUNT=3"), ["2026-12-05", "2026-12-27", "2027-01-02"]);
    }
    #[test]
    fn daily_keeps_to_its_weekdays() {
        let r = list("BEGIN:VEVENT\nSUMMARY:x\nDTSTART:20261221T090000\nRRULE:FREQ=DAILY;BYDAY=MO,TU,WE,TH,FR;COUNT=7\nEND:VEVENT", Date::new(2026, 12, 21), 14);
        assert_eq!(
            r.iter().map(|e| e.1.as_str()).collect::<Vec<_>>(),
            ["2026-12-21 9:00", "2026-12-22 9:00", "2026-12-23 9:00", "2026-12-24 9:00", "2026-12-25 9:00", "2026-12-28 9:00", "2026-12-29 9:00"]
        );
    }
    #[test]
    fn length_from_duration() {
        let len = |body: &str| {
            let t = format!("BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nSUMMARY:x\r\n{body}\r\nEND:VEVENT\r\nEND:VCALENDAR");
            events(&t, Date::new(2026, 12, 20), Date::new(2026, 12, 31), &|u| u).into_iter().map(|e| (e.end - e.start) / 60).collect::<Vec<_>>()
        };
        assert_eq!(len("DTSTART:20261222T090000\r\nDURATION:PT1H30M"), [90]);
        assert_eq!(len("DTSTART;VALUE=DATE:20261222\r\nDURATION:P2D"), [2 * 24 * 60]);
        assert_eq!(len("DTSTART:20261222T090000\r\nDURATION:P1W"), [7 * 24 * 60]);
        assert_eq!(len("DTSTART:20261222T090000\r\nDTEND:20261222T100000\r\nDURATION:PT5H"), [60], "DTEND wins");
        for bad in ["P1M", "PT", "P", "-PT1H", "PT1H5", "PTXH"] {
            assert_eq!(len(&format!("DTSTART:20261222T090000\r\nDURATION:{bad}")), [0], "{bad}");
        }
    }
    #[test]
    fn garbage_is_harmless() {
        assert!(events("BEGIN:VEVENT\nDTSTART:2026\nDTSTART:ąąąąąąąąąąąą\nRRULE:FREQ=WEEKLY;BYDAY=X\nRRULE:FREQ=WEEKLY;BYDAY=€\nEND:VEVENT", Date::new(2026, 1, 1), Date::new(2026, 2, 1), &|x| x)
            .is_empty());
    }
    #[test]
    fn recurrence_edge_cases_and_stray_end() {
        // Huge INTERVAL without overflow/panic across all frequencies.
        for freq in ["DAILY", "WEEKLY", "MONTHLY", "YEARLY"] {
            let r = list(&format!("BEGIN:VEVENT\nSUMMARY:x\nDTSTART:20261201T090000\nRRULE:FREQ={freq};INTERVAL=99999999999999999\nEND:VEVENT"), Date::new(2026, 12, 1), 30);
            assert_eq!(r.len(), 1, "{freq}");
        }
        // Duplicate WEEKLY BYDAY should not emit twice or double-consume COUNT.
        let dup = list("BEGIN:VEVENT\nSUMMARY:x\nDTSTART:20261207T090000\nRRULE:FREQ=WEEKLY;BYDAY=MO,MO;COUNT=3\nEND:VEVENT", Date::new(2026, 12, 1), 30);
        assert_eq!(dup.iter().map(|e| e.1.as_str()).collect::<Vec<_>>(), ["2026-12-07 9:00", "2026-12-14 9:00", "2026-12-21 9:00"]);
        // MONTHLY with BYMONTH.
        let mbm = list("BEGIN:VEVENT\nSUMMARY:x\nDTSTART:20260115T090000\nRRULE:FREQ=MONTHLY;BYMONTH=1,6\nEND:VEVENT", Date::new(2026, 1, 1), 365);
        assert_eq!(mbm.iter().map(|e| e.1.as_str()).collect::<Vec<_>>(), ["2026-01-15 9:00", "2026-06-15 9:00"]);
        // YEARLY with BYDAY and no BYMONTH.
        let ybd = list("BEGIN:VEVENT\nSUMMARY:x\nDTSTART:20261101T090000\nRRULE:FREQ=YEARLY;BYDAY=1MO\nEND:VEVENT", Date::new(2026, 11, 1), 61);
        assert_eq!(ybd.iter().map(|e| e.1.as_str()).collect::<Vec<_>>(), ["2026-11-02 9:00", "2026-12-07 9:00"]);
        // Feb 29 YEARLY hits leap years and terminates cleanly at hi.
        let feb29 = list("BEGIN:VEVENT\nSUMMARY:x\nDTSTART:20240229T090000\nRRULE:FREQ=YEARLY\nEND:VEVENT", Date::new(2024, 1, 1), 2000);
        assert_eq!(feb29.iter().map(|e| e.1.as_str()).collect::<Vec<_>>(), ["2024-02-29 9:00", "2028-02-29 9:00"]);
        // Stray END:VALARM before DTSTART/SUMMARY must not underflow nested.
        let stray = list("BEGIN:VEVENT\nEND:VALARM\nSUMMARY:Kept\nDTSTART:20261224T090000\nEND:VEVENT", Date::new(2026, 12, 24), 1);
        assert_eq!(stray, [("Kept".to_string(), "2026-12-24 9:00".to_string())]);
    }

    #[test]
    fn wkst_rdate_exdate_and_embedded_tz_fallback() {
        // WKST=SU vs WKST=MO with INTERVAL=2;BYDAY=SU,MO starting Wednesday 2026-12-09.
        let wkst_mo = list("BEGIN:VEVENT\nSUMMARY:x\nDTSTART:20261209T090000\nRRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=SU,MO;WKST=MO;COUNT=3\nEND:VEVENT", Date::new(2026, 12, 9), 21);
        assert_eq!(wkst_mo.iter().map(|e| e.1.as_str()).collect::<Vec<_>>(), ["2026-12-13 9:00", "2026-12-21 9:00", "2026-12-27 9:00"]);
        let wkst_su = list("BEGIN:VEVENT\nSUMMARY:x\nDTSTART:20261209T090000\nRRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=SU,MO;WKST=SU;COUNT=3\nEND:VEVENT", Date::new(2026, 12, 9), 28);
        assert_eq!(wkst_su.iter().map(|e| e.1.as_str()).collect::<Vec<_>>(), ["2026-12-20 9:00", "2026-12-21 9:00", "2027-01-03 9:00"]);

        // VEVENT RDATE + EXDATE (lists, multi-line, TZID, VALUE=DATE, UTC Z) + embedded IANA/Windows TZID without VTIMEZONE.
        let r = list(
            "BEGIN:VEVENT\nSUMMARY:Sync\nDTSTART;TZID=Eastern Standard Time:20261207T093000\nRRULE:FREQ=DAILY;COUNT=4\nRDATE;TZID=America/New_York:20261212T100000,20261213T100000\nEXDATE;TZID=America/New_York:20261208T093000\nEXDATE:20261209T143000Z\nEXDATE;VALUE=DATE:20261210\nEND:VEVENT",
            Date::new(2026, 12, 7), 10,
        );
        assert_eq!(r.iter().map(|e| e.1.as_str()).collect::<Vec<_>>(), ["2026-12-07 15:30", "2026-12-12 16:00", "2026-12-13 16:00"]);

        // DST transition in embedded America/New_York without VTIMEZONE.
        let dst = list("BEGIN:VEVENT\nSUMMARY:NY\nDTSTART;TZID=America/New_York:20270308T093000\nRRULE:FREQ=WEEKLY;BYDAY=MO\nEND:VEVENT", Date::new(2027, 3, 8), 14);
        assert_eq!(dst.iter().map(|e| e.1.as_str()).collect::<Vec<_>>(), ["2027-03-08 15:30", "2027-03-15 14:30"]);

        // Explicit VTIMEZONE overrides embedded tz table when present.
        let custom_vtz = "BEGIN:VTIMEZONE\nTZID:America/New_York\nBEGIN:STANDARD\nTZOFFSETFROM:+0000\nTZOFFSETTO:+0000\nDTSTART:19700101T000000\nEND:STANDARD\nEND:VTIMEZONE\nBEGIN:VEVENT\nSUMMARY:Custom\nDTSTART;TZID=America/New_York:20261207T093000\nEND:VEVENT";
        assert_eq!(list(custom_vtz, Date::new(2026, 12, 7), 1), [("Custom".to_string(), "2026-12-07 10:30".to_string())]);

        // EXDATE;VALUE=DATE;TZID=... resolves across local timezone boundary (20:00 NY on Dec 24 is 02:00 UTC+1 on Dec 25).
        let exdate_tzid_date = list(
            "BEGIN:VEVENT\nSUMMARY:LateNY\nDTSTART;TZID=America/New_York:20261224T200000\nRRULE:FREQ=DAILY;COUNT=3\nEXDATE;VALUE=DATE;TZID=America/New_York:20261224\nEND:VEVENT",
            Date::new(2026, 12, 24),
            5,
        );
        assert_eq!(exdate_tzid_date.iter().map(|e| e.1.as_str()).collect::<Vec<_>>(), ["2026-12-26 2:00", "2026-12-27 2:00"]);
    }

    #[test]
    fn extracts_meeting_urls_from_url_location_and_description() {
        let cal = concat!(
            "BEGIN:VCALENDAR\r\n",
            "BEGIN:VEVENT\r\nSUMMARY:Meet\r\nDTSTART:20261224T100000\r\nURL:https://meet.google.com/abc-defg-hij\r\nEND:VEVENT\r\n",
            "BEGIN:VEVENT\r\nSUMMARY:Zoom\r\nDTSTART:20261224T110000\r\nLOCATION:https://us05web.zoom.us/j/123456?pwd=xyz\r\nEND:VEVENT\r\n",
            "BEGIN:VEVENT\r\nSUMMARY:Teams\r\nDTSTART:20261224T120000\r\nDESCRIPTION:Join here: <https://teams.microsoft.com/l/meetup-join/19%3aabc>\r\nEND:VEVENT\r\n",
            "BEGIN:VEVENT\r\nSUMMARY:Discord\r\nDTSTART:20261224T130000\r\nDESCRIPTION:https://discord.gg/sheen\r\nEND:VEVENT\r\n",
            "BEGIN:VEVENT\r\nSUMMARY:Webex\r\nDTSTART:20261224T140000\r\nLOCATION:https://company.webex.com/meet/alex\r\nEND:VEVENT\r\n",
            "BEGIN:VEVENT\r\nSUMMARY:None\r\nDTSTART:20261224T150000\r\nDESCRIPTION:See https://example.com\r\nEND:VEVENT\r\n",
            "END:VCALENDAR\r\n",
        );
        let evs = events(cal, Date::new(2026, 12, 24), Date::new(2026, 12, 25), &|u| u);
        assert_eq!(evs[0].join_url.as_deref(), Some("https://meet.google.com/abc-defg-hij"));
        assert_eq!(evs[1].join_url.as_deref(), Some("https://us05web.zoom.us/j/123456?pwd=xyz"));
        assert_eq!(evs[2].join_url.as_deref(), Some("https://teams.microsoft.com/l/meetup-join/19%3aabc"));
        assert_eq!(evs[3].join_url.as_deref(), Some("https://discord.gg/sheen"));
        assert_eq!(evs[4].join_url.as_deref(), Some("https://company.webex.com/meet/alex"));
        assert_eq!(evs[5].join_url, None);
    }
}
