//! "Dentist tomorrow 3pm" / "Dentysta jutro 15:30" → a title, a day and maybe a time.
use crate::date::Date;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub title: String,
    pub day: Date,
    /// Minutes after midnight. `None` means a thing to do, not an appointment.
    pub minutes: Option<i64>,
}

const DAYS: [&[&str]; 7] = [
    &["monday", "mon", "poniedziałek", "poniedzialek", "pon"],
    &["tuesday", "tue", "wtorek", "wt"],
    &["wednesday", "wed", "środa", "środę", "sroda", "srode", "śr"],
    &["thursday", "thu", "czwartek", "czw"],
    &["friday", "fri", "piątek", "piatek", "pt"],
    &["saturday", "sat", "sobota", "sobotę", "sobote", "sob"],
    &["sunday", "sun", "niedziela", "niedzielę", "niedziele", "nd"],
];

fn time(tok: &str) -> Option<i64> {
    let t = tok.to_lowercase();
    let (body, pm) = if let Some(b) = t.strip_suffix("pm") {
        (b.to_string(), Some(true))
    } else if let Some(b) = t.strip_suffix("am") {
        (b.to_string(), Some(false))
    } else {
        (t, None)
    };
    let (h, m) = match body.split_once([':', '.']) {
        Some((h, m)) if m.len() == 2 => (h.parse::<i64>().ok()?, m.parse::<i64>().ok()?),
        Some(_) => return None,
        None if pm.is_some() => (body.parse().ok()?, 0),
        None => return None,
    };
    let h = match pm {
        Some(p) if (1..=12).contains(&h) => h % 12 + if p { 12 } else { 0 },
        Some(_) => return None,
        None => h,
    };
    ((0..24).contains(&h) && (0..60).contains(&m)).then_some(h * 60 + m)
}

pub fn parse(text: &str, today: Date) -> Option<Entry> {
    let mut day = today;
    let mut minutes = None;
    let mut words: Vec<&str> = Vec::new();
    let toks: Vec<&str> = text.split_whitespace().collect();
    let mut i = 0;
    while i < toks.len() {
        let raw = toks[i];
        let low = raw.trim_matches([',', ';', '.', '!', '?']).to_lowercase();
        i += 1;
        if minutes.is_none() {
            // "3 pm"
            if let Some(next) = toks.get(i).map(|t| t.trim_matches([',', ';', '.', '!', '?']).to_lowercase()).filter(|t| t == "pm" || t == "am") {
                if let Some(m) = time(&format!("{low}{next}")) {
                    minutes = Some(m);
                    i += 1;
                    drop_joiner(&mut words);
                    continue;
                }
            }
            if let Some(m) = time(&low) {
                minutes = Some(m);
                drop_joiner(&mut words);
                continue;
            }
        }
        if day == today {
            let hit = match low.as_str() {
                "today" | "dzisiaj" | "dziś" | "dzis" => Some(today),
                "tomorrow" | "jutro" => Some(today.add(1)),
                "pojutrze" => Some(today.add(2)),
                _ => DAYS.iter().position(|n| n.contains(&low.as_str())).map(|wd| {
                    let ahead = (wd as i64 - today.weekday() as i64).rem_euclid(7);
                    today.add(if ahead == 0 { 7 } else { ahead })
                }),
            };
            if let Some(d) = hit {
                day = d;
                drop_joiner(&mut words);
                continue;
            }
        }
        words.push(raw);
    }
    let title = words.join(" ").trim_matches([',', ' ']).to_string();
    (!title.is_empty()).then_some(Entry { title, day, minutes })
}

fn drop_joiner(words: &mut Vec<&str>) {
    if words.last().is_some_and(|w| ["at", "on", "o", "w", "we", "na", "@"].contains(&w.to_lowercase().as_str())) {
        words.pop();
    }
}

/// `25`, `10m`, `1h 30m`, `90s`, `1:30` → seconds.
pub fn duration(text: &str) -> Option<i64> {
    let t = text.trim().to_lowercase();
    if let Ok(m) = t.parse::<i64>() {
        return (1..=1440).contains(&m).then(|| m * 60);
    }
    if let Some((m, s)) = t.split_once(':') {
        let (m, s) = (m.trim(), s.trim());
        if !m.bytes().all(|b| b.is_ascii_digit()) || !s.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let m = m.parse::<i64>().ok()?;
        let s = s.parse::<i64>().ok()?;
        if !(0..60).contains(&s) {
            return None;
        }
        let v = m.checked_mul(60)?.checked_add(s)?;
        return (v > 0 && v <= DAY_MAX).then_some(v);
    }
    let (mut total, mut num) = (0i64, String::new());
    let mut unit = String::new();
    let mut flush = |num: &mut String, unit: &mut String| -> Option<()> {
        if num.is_empty() && unit.is_empty() {
            return Some(());
        }
        let k = match unit.as_str() {
            "h" | "hr" | "hour" | "hours" | "godz" | "g" => 3600,
            "m" | "min" | "mins" | "minutes" | "minut" => 60,
            "s" | "sec" | "secs" | "sek" => 1,
            _ => return None,
        };
        let secs = (num.replace(',', ".").parse::<f64>().ok()? * k as f64).round();
        if !(0.0..=DAY_MAX as f64).contains(&secs) {
            return None;
        }
        total = total.checked_add(secs as i64)?;
        num.clear();
        unit.clear();
        Some(())
    };
    for c in t.chars() {
        if c.is_ascii_digit() {
            if !unit.is_empty() {
                flush(&mut num, &mut unit)?;
            }
            num.push(c);
        } else if matches!(c, '.' | ',') && !num.is_empty() && unit.is_empty() {
            // "1.5h", or "2,5 min" the way it is written in Polish.
            num.push(c);
        } else if c.is_alphabetic() {
            unit.push(c);
        } else if !c.is_whitespace() {
            return None;
        }
    }
    flush(&mut num, &mut unit)?;
    (total > 0 && total <= DAY_MAX).then_some(total)
}
const DAY_MAX: i64 = 86_400;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuickTime {
    Timer { secs: i64, label: String },
    RelativeReminder { secs: i64, text: String },
    Alarm { minutes: i64, text: String, next_day: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedReminder {
    pub kind: QuickTime,
    pub title: String,
    pub trigger_in_secs: i64,
    pub target_minutes: Option<i64>,
}

fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then(|| &s[prefix.len()..])
}

fn extract_leading_duration(rest: &str) -> Option<(i64, String)> {
    let toks: Vec<&str> = rest.split_whitespace().collect();
    if toks.is_empty() {
        return None;
    }
    let mut best: Option<(usize, i64)> = None;
    for end in 1..=toks.len().min(4) {
        let joined = toks[..end].join(" ");
        if let Some(secs) = duration(&joined) {
            best = Some((end, secs));
        }
    }
    let (used, secs) = best?;
    let label = toks[used..].join(" ").trim().to_string();
    Some((secs, label))
}

fn extract_leading_time(rest: &str) -> Option<(i64, String)> {
    let toks: Vec<&str> = rest.split_whitespace().collect();
    if toks.is_empty() {
        return None;
    }
    if let Some(next) = toks.get(1).map(|t| t.to_ascii_lowercase()).filter(|t| t == "am" || t == "pm") {
        if let Some(m) = time(&format!("{}{next}", toks[0])) {
            return Some((m, toks[2..].join(" ").trim().to_string()));
        }
    }
    let m = time(toks[0])?;
    Some((m, toks[1..].join(" ").trim().to_string()))
}

fn alarm_delta_secs(target_mins: i64, now_minutes: i64) -> (i64, bool) {
    let now_m = now_minutes.rem_euclid(1440);
    if target_mins > now_m {
        ((target_mins - now_m) * 60, false)
    } else {
        ((1440 - now_m + target_mins) * 60, true)
    }
}

/// Parses natural-language timers, relative reminders, and wall-clock alarms:
/// `"timer 15m pasta"`, `"remind me in 20m check oven"`, `"remind me at 16:30 call Alex"`, `"alarm 7:30am"`.
pub fn parse_quick_time(input: &str, now_minutes: i64) -> Option<ParsedReminder> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }

    // 1) Timers: "timer 15m pasta", "minutnik 10m"
    if let Some(rest) = strip_prefix_ci(s, "timer ").or_else(|| strip_prefix_ci(s, "minutnik ")) {
        let (secs, label) = extract_leading_duration(rest.trim())?;
        let title = if label.is_empty() { "Timer".to_string() } else { label.clone() };
        return Some(ParsedReminder { kind: QuickTime::Timer { secs, label }, title, trigger_in_secs: secs, target_minutes: None });
    }

    // 2) Relative reminders: "remind me in 20m check oven", "przypomnij mi za 20m ..."
    if let Some(rest) =
        strip_prefix_ci(s, "remind me in ").or_else(|| strip_prefix_ci(s, "remind in ")).or_else(|| strip_prefix_ci(s, "przypomnij mi za ")).or_else(|| strip_prefix_ci(s, "przypomnij za "))
    {
        let (secs, text) = extract_leading_duration(rest.trim())?;
        let title = if text.is_empty() { "Reminder".to_string() } else { text.clone() };
        return Some(ParsedReminder { kind: QuickTime::RelativeReminder { secs, text: title.clone() }, title, trigger_in_secs: secs, target_minutes: None });
    }

    // 3) Wall-clock reminders: "remind me at 16:30 call Alex", "przypomnij o 16:30 ..."
    if let Some(rest) = strip_prefix_ci(s, "remind me at ")
        .or_else(|| strip_prefix_ci(s, "remind at "))
        .or_else(|| strip_prefix_ci(s, "przypomnij mi o "))
        .or_else(|| strip_prefix_ci(s, "przypomnij o "))
        .or_else(|| strip_prefix_ci(s, "remind me "))
        .or_else(|| strip_prefix_ci(s, "przypomnij mi "))
    {
        let (minutes, text) = extract_leading_time(rest.trim())?;
        let (trigger_in_secs, next_day) = alarm_delta_secs(minutes, now_minutes);
        let title = if text.is_empty() { "Reminder".to_string() } else { text.clone() };
        return Some(ParsedReminder { kind: QuickTime::Alarm { minutes, text: title.clone(), next_day }, title, trigger_in_secs, target_minutes: Some(minutes) });
    }

    // 4) Alarms: "alarm 7:30am", "budzik 7:30"
    if let Some(rest) = strip_prefix_ci(s, "alarm ").or_else(|| strip_prefix_ci(s, "budzik ")) {
        let (minutes, text) = extract_leading_time(rest.trim())?;
        let (trigger_in_secs, next_day) = alarm_delta_secs(minutes, now_minutes);
        let title = if text.is_empty() { "Alarm".to_string() } else { text.clone() };
        return Some(ParsedReminder { kind: QuickTime::Alarm { minutes, text: title.clone(), next_day }, title, trigger_in_secs, target_minutes: Some(minutes) });
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn understands() {
        let t = Date::new(2026, 12, 24); // Thursday
        let p = |s: &str| parse(s, t).map(|e| (e.title, e.day, e.minutes));
        assert_eq!(p("Dentist 3pm"), Some(("Dentist".into(), t, Some(900))));
        assert_eq!(p("Dentist at 3 pm tomorrow"), Some(("Dentist".into(), t.add(1), Some(900))));
        assert_eq!(p("Dentysta jutro o 15:30"), Some(("Dentysta".into(), t.add(1), Some(930))));
        assert_eq!(p("Call Sam on Friday"), Some(("Call Sam".into(), t.add(1), None)));
        assert_eq!(p("Obiad w czwartek 12.00"), Some(("Obiad".into(), t.add(7), Some(720))));
        assert_eq!(p("Dentist tomorrow."), Some(("Dentist".into(), t.add(1), None)));
        assert_eq!(p("Buy 2 tickets"), Some(("Buy 2 tickets".into(), t, None)));
        assert_eq!(p("15:00"), None);
        assert_eq!(p("  "), None);
    }
    #[test]
    fn durations() {
        for (s, v) in [
            ("25", 1500),
            ("10m", 600),
            ("1h 30m", 5400),
            ("1h30", 0),
            ("90s", 90),
            ("1:30", 90),
            ("5 min", 300),
            ("0", 0),
            ("abc", 0),
            ("99999999999999999999h", 0),
            ("1.5h", 5400),
            ("2,5 min", 150),
            ("0.5 h 10m", 2400),
            ("1..5h", 0),
            ("1.5", 0),
            ("-10m", 0),
            ("10-20m", 0),
            ("2:-30", 0),
            ("1:90", 0),
        ] {
            assert_eq!(duration(s).unwrap_or(0), v, "{s}");
        }
    }

    #[test]
    fn parses_natural_language_timers_reminders_and_alarms() {
        let now_14_00 = 14 * 60;
        let t1 = parse_quick_time("timer 15m pasta", now_14_00).unwrap();
        assert_eq!(t1.kind, QuickTime::Timer { secs: 900, label: "pasta".into() });
        assert_eq!(t1.trigger_in_secs, 900);

        let t2 = parse_quick_time("remind me in 20m check oven", now_14_00).unwrap();
        assert_eq!(t2.kind, QuickTime::RelativeReminder { secs: 1200, text: "check oven".into() });

        let t3 = parse_quick_time("remind me at 16:30 call Alex", now_14_00).unwrap();
        assert_eq!(t3.kind, QuickTime::Alarm { minutes: 16 * 60 + 30, text: "call Alex".into(), next_day: false });
        assert_eq!(t3.trigger_in_secs, 150 * 60);

        let t4 = parse_quick_time("alarm 7:30am", now_14_00).unwrap();
        assert_eq!(t4.kind, QuickTime::Alarm { minutes: 7 * 60 + 30, text: "Alarm".into(), next_day: true });
        assert_eq!(t4.target_minutes, Some(7 * 60 + 30));
    }
}
