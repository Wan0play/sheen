//! Compact embedded IANA & Windows timezone table with annual DST transition rules.
//! Used as a fallback when an iCalendar feed omits `VTIMEZONE` for a standard `TZID`.
use crate::date::{Date, DAY};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DstRule {
    pub month: u8,
    /// Positive (1..=5) from start of month, or negative (-1) from end of month.
    pub nth: i8,
    /// 0 = Monday .. 6 = Sunday.
    pub weekday: u8,
    /// Additional offset in days (e.g. -2 for Friday before last Sunday).
    pub day_offset: i8,
    /// Minutes after midnight.
    pub minutes: i32,
    /// True when `minutes` is UTC (e.g. EU), false when local wall-clock before transition.
    pub is_utc: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TzSpec {
    pub std_offset: i64,
    pub dst: Option<(i64, DstRule, DstRule)>,
}

const EU_START: DstRule = DstRule { month: 3, nth: -1, weekday: 6, day_offset: 0, minutes: 60, is_utc: true };
const EU_END: DstRule = DstRule { month: 10, nth: -1, weekday: 6, day_offset: 0, minutes: 60, is_utc: true };

const US_START: DstRule = DstRule { month: 3, nth: 2, weekday: 6, day_offset: 0, minutes: 120, is_utc: false };
const US_END: DstRule = DstRule { month: 11, nth: 1, weekday: 6, day_offset: 0, minutes: 120, is_utc: false };

const AU_START: DstRule = DstRule { month: 10, nth: 1, weekday: 6, day_offset: 0, minutes: 120, is_utc: false };
const AU_END: DstRule = DstRule { month: 4, nth: 1, weekday: 6, day_offset: 0, minutes: 180, is_utc: false };

const NZ_START: DstRule = DstRule { month: 9, nth: -1, weekday: 6, day_offset: 0, minutes: 120, is_utc: false };
const NZ_END: DstRule = DstRule { month: 4, nth: 1, weekday: 6, day_offset: 0, minutes: 180, is_utc: false };

const CL_START: DstRule = DstRule { month: 9, nth: 1, weekday: 6, day_offset: 0, minutes: 0, is_utc: false };
const CL_END: DstRule = DstRule { month: 4, nth: 1, weekday: 6, day_offset: 0, minutes: 0, is_utc: false };

// Israel: Friday before the last Sunday of March at 02:00 / last Sunday of October at 02:00.
const IL_START: DstRule = DstRule { month: 3, nth: -1, weekday: 6, day_offset: -2, minutes: 120, is_utc: false };
const IL_END: DstRule = DstRule { month: 10, nth: -1, weekday: 6, day_offset: 0, minutes: 120, is_utc: false };

const EG_START: DstRule = DstRule { month: 4, nth: -1, weekday: 4, day_offset: 0, minutes: 0, is_utc: false };
const EG_END: DstRule = DstRule { month: 10, nth: -1, weekday: 3, day_offset: 0, minutes: 1440, is_utc: false };

const fn fixed(hours: i64, mins: i64) -> TzSpec {
    let sign = if hours < 0 { -1 } else { 1 };
    TzSpec { std_offset: hours * 3600 + sign * mins * 60, dst: None }
}

const fn dst(std_hours: i64, std_mins: i64, dst_hours: i64, dst_mins: i64, start: DstRule, end: DstRule) -> TzSpec {
    let sign_s = if std_hours < 0 { -1 } else { 1 };
    let sign_d = if dst_hours < 0 { -1 } else { 1 };
    TzSpec { std_offset: std_hours * 3600 + sign_s * std_mins * 60, dst: Some((dst_hours * 3600 + sign_d * dst_mins * 60, start, end)) }
}

const UTC_SPEC: TzSpec = fixed(0, 0);
const WET_EU: TzSpec = dst(0, 0, 1, 0, EU_START, EU_END);
const CET_EU: TzSpec = dst(1, 0, 2, 0, EU_START, EU_END);
const EET_EU: TzSpec = dst(2, 0, 3, 0, EU_START, EU_END);
const US_EST: TzSpec = dst(-5, 0, -4, 0, US_START, US_END);
const US_CST: TzSpec = dst(-6, 0, -5, 0, US_START, US_END);
const US_MST: TzSpec = dst(-7, 0, -6, 0, US_START, US_END);
const US_PST: TzSpec = dst(-8, 0, -7, 0, US_START, US_END);
const US_AKST: TzSpec = dst(-9, 0, -8, 0, US_START, US_END);
const CA_AST: TzSpec = dst(-4, 0, -3, 0, US_START, US_END);
const CA_NST: TzSpec = dst(-3, 30, -2, 30, US_START, US_END);
const AU_AEST: TzSpec = dst(10, 0, 11, 0, AU_START, AU_END);
const AU_ACST: TzSpec = dst(9, 30, 10, 30, AU_START, AU_END);
const NZ_NZST: TzSpec = dst(12, 0, 13, 0, NZ_START, NZ_END);
const CL_CLT: TzSpec = dst(-4, 0, -3, 0, CL_START, CL_END);
const IL_IST: TzSpec = dst(2, 0, 3, 0, IL_START, IL_END);
const EG_EET: TzSpec = dst(2, 0, 3, 0, EG_START, EG_END);

const ZONES: &[(&str, TzSpec)] = &[
    // UTC / GMT
    ("UTC", UTC_SPEC),
    ("Etc/UTC", UTC_SPEC),
    ("Etc/GMT", UTC_SPEC),
    ("GMT", UTC_SPEC),
    ("Z", UTC_SPEC),
    ("Greenwich Standard Time", UTC_SPEC),
    ("UTC+00", UTC_SPEC),
    ("Coordinated Universal Time", UTC_SPEC),
    // Western Europe (UTC+0 / UTC+1)
    ("Europe/London", WET_EU),
    ("Europe/Dublin", WET_EU),
    ("Europe/Lisbon", WET_EU),
    ("Atlantic/Canary", WET_EU),
    ("WET", WET_EU),
    ("GMT Standard Time", WET_EU),
    ("Atlantic/Reykjavik", fixed(0, 0)),
    // Central Europe (UTC+1 / UTC+2)
    ("Europe/Warsaw", CET_EU),
    ("Europe/Berlin", CET_EU),
    ("Europe/Paris", CET_EU),
    ("Europe/Rome", CET_EU),
    ("Europe/Madrid", CET_EU),
    ("Europe/Amsterdam", CET_EU),
    ("Europe/Brussels", CET_EU),
    ("Europe/Vienna", CET_EU),
    ("Europe/Zurich", CET_EU),
    ("Europe/Prague", CET_EU),
    ("Europe/Budapest", CET_EU),
    ("Europe/Stockholm", CET_EU),
    ("Europe/Oslo", CET_EU),
    ("Europe/Copenhagen", CET_EU),
    ("Europe/Belgrade", CET_EU),
    ("Europe/Zagreb", CET_EU),
    ("Europe/Ljubljana", CET_EU),
    ("Europe/Bratislava", CET_EU),
    ("Europe/Luxembourg", CET_EU),
    ("CET", CET_EU),
    ("Central European Standard Time", CET_EU),
    ("Central Europe Standard Time", CET_EU),
    ("W. Europe Standard Time", CET_EU),
    ("Romance Standard Time", CET_EU),
    // Eastern Europe (UTC+2 / UTC+3)
    ("Europe/Athens", EET_EU),
    ("Europe/Bucharest", EET_EU),
    ("Europe/Sofia", EET_EU),
    ("Europe/Helsinki", EET_EU),
    ("Europe/Riga", EET_EU),
    ("Europe/Tallinn", EET_EU),
    ("Europe/Vilnius", EET_EU),
    ("Europe/Kyiv", EET_EU),
    ("Europe/Kiev", EET_EU),
    ("Europe/Chisinau", EET_EU),
    ("EET", EET_EU),
    ("GTB Standard Time", EET_EU),
    ("FLE Standard Time", EET_EU),
    ("E. Europe Standard Time", EET_EU),
    // Fixed Europe / Middle East / Africa
    ("Europe/Moscow", fixed(3, 0)),
    ("Europe/Minsk", fixed(3, 0)),
    ("Russian Standard Time", fixed(3, 0)),
    ("Belarus Standard Time", fixed(3, 0)),
    ("Europe/Istanbul", fixed(3, 0)),
    ("Asia/Istanbul", fixed(3, 0)),
    ("Turkey Standard Time", fixed(3, 0)),
    ("Asia/Jerusalem", IL_IST),
    ("Israel Standard Time", IL_IST),
    ("Africa/Cairo", EG_EET),
    ("Egypt Standard Time", EG_EET),
    ("Africa/Johannesburg", fixed(2, 0)),
    ("South Africa Standard Time", fixed(2, 0)),
    ("Africa/Lagos", fixed(1, 0)),
    ("W. Central Africa Standard Time", fixed(1, 0)),
    ("Africa/Nairobi", fixed(3, 0)),
    ("E. Africa Standard Time", fixed(3, 0)),
    // North America
    ("America/New_York", US_EST),
    ("America/Toronto", US_EST),
    ("America/Detroit", US_EST),
    ("America/Indiana/Indianapolis", US_EST),
    ("US/Eastern", US_EST),
    ("Eastern Standard Time", US_EST),
    ("America/Chicago", US_CST),
    ("America/Winnipeg", US_CST),
    ("US/Central", US_CST),
    ("Central Standard Time", US_CST),
    ("America/Denver", US_MST),
    ("America/Edmonton", US_MST),
    ("US/Mountain", US_MST),
    ("Mountain Standard Time", US_MST),
    ("America/Phoenix", fixed(-7, 0)),
    ("US/Arizona", fixed(-7, 0)),
    ("US Mountain Standard Time", fixed(-7, 0)),
    ("America/Los_Angeles", US_PST),
    ("America/Vancouver", US_PST),
    ("US/Pacific", US_PST),
    ("Pacific Standard Time", US_PST),
    ("America/Anchorage", US_AKST),
    ("US/Alaska", US_AKST),
    ("Alaskan Standard Time", US_AKST),
    ("Pacific/Honolulu", fixed(-10, 0)),
    ("US/Hawaii", fixed(-10, 0)),
    ("Hawaiian Standard Time", fixed(-10, 0)),
    ("America/Halifax", CA_AST),
    ("Atlantic Standard Time", CA_AST),
    ("America/St_Johns", CA_NST),
    ("Newfoundland Standard Time", CA_NST),
    // Latin America
    ("America/Mexico_City", fixed(-6, 0)),
    ("Central Standard Time (Mexico)", fixed(-6, 0)),
    ("America/Bogota", fixed(-5, 0)),
    ("America/Lima", fixed(-5, 0)),
    ("SA Pacific Standard Time", fixed(-5, 0)),
    ("America/Sao_Paulo", fixed(-3, 0)),
    ("E. South America Standard Time", fixed(-3, 0)),
    ("America/Argentina/Buenos_Aires", fixed(-3, 0)),
    ("Argentina Standard Time", fixed(-3, 0)),
    ("America/Santiago", CL_CLT),
    ("Pacific SA Standard Time", CL_CLT),
    // Asia
    ("Asia/Dubai", fixed(4, 0)),
    ("Asia/Muscat", fixed(4, 0)),
    ("Arabian Standard Time", fixed(4, 0)),
    ("Asia/Riyadh", fixed(3, 0)),
    ("Arab Standard Time", fixed(3, 0)),
    ("Asia/Tehran", fixed(3, 30)),
    ("Iran Standard Time", fixed(3, 30)),
    ("Asia/Karachi", fixed(5, 0)),
    ("Pakistan Standard Time", fixed(5, 0)),
    ("Asia/Kolkata", fixed(5, 30)),
    ("Asia/Calcutta", fixed(5, 30)),
    ("India Standard Time", fixed(5, 30)),
    ("Asia/Bangkok", fixed(7, 0)),
    ("Asia/Ho_Chi_Minh", fixed(7, 0)),
    ("Asia/Jakarta", fixed(7, 0)),
    ("SE Asia Standard Time", fixed(7, 0)),
    ("Asia/Shanghai", fixed(8, 0)),
    ("Asia/Hong_Kong", fixed(8, 0)),
    ("Asia/Taipei", fixed(8, 0)),
    ("Asia/Singapore", fixed(8, 0)),
    ("Asia/Kuala_Lumpur", fixed(8, 0)),
    ("China Standard Time", fixed(8, 0)),
    ("Taipei Standard Time", fixed(8, 0)),
    ("Singapore Standard Time", fixed(8, 0)),
    ("Asia/Tokyo", fixed(9, 0)),
    ("Tokyo Standard Time", fixed(9, 0)),
    ("JST", fixed(9, 0)),
    ("Asia/Seoul", fixed(9, 0)),
    ("Korea Standard Time", fixed(9, 0)),
    // Oceania
    ("Australia/Sydney", AU_AEST),
    ("Australia/Melbourne", AU_AEST),
    ("AUS Eastern Standard Time", AU_AEST),
    ("Australia/Brisbane", fixed(10, 0)),
    ("E. Australia Standard Time", fixed(10, 0)),
    ("Australia/Adelaide", AU_ACST),
    ("Cen. Australia Standard Time", AU_ACST),
    ("Australia/Perth", fixed(8, 0)),
    ("W. Australia Standard Time", fixed(8, 0)),
    ("Pacific/Auckland", NZ_NZST),
    ("New Zealand Standard Time", NZ_NZST),
];

/// Looks up an IANA or Windows `TZID` (case-insensitive, quotes trimmed).
pub fn lookup(tzid: &str) -> Option<TzSpec> {
    let key = tzid.trim().trim_matches('"');
    if key.is_empty() {
        return None;
    }
    if let Some((_, spec)) = ZONES.iter().find(|(name, _)| name.eq_ignore_ascii_case(key)) {
        return Some(*spec);
    }
    // Support POSIX/IANA fixed Etc/GMT+N / Etc/GMT-N (where sign is inverted per POSIX).
    if key.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("etc/gmt")) {
        let rest = &key[7..];
        if let Ok(h) = rest.parse::<i64>() {
            if (-14..=12).contains(&h) {
                return Some(fixed(-h, 0));
            }
        }
    }
    None
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TzConversion {
    pub from_zone: String,
    pub to_zone: String,
    pub from_minutes: i32,
    pub to_minutes: i32,
    pub day_delta: i32,
    pub formatted: String,
}

/// Resolves a city name, common timezone abbreviation, or IANA/Windows TZID to a canonical zone name.
pub fn resolve_zone(query: &str) -> Option<&'static str> {
    let key = query.trim().trim_matches('"');
    if key.is_empty() {
        return None;
    }
    if let Some((name, _)) = ZONES.iter().find(|(name, _)| name.eq_ignore_ascii_case(key)) {
        return Some(name);
    }
    let low = key.to_ascii_lowercase();
    let canonical = match low.as_str() {
        "utc" | "gmt" | "z" => "UTC",
        "est" => "Etc/GMT+5",
        "edt" => "Etc/GMT+4",
        "et" | "eastern" | "new york" | "nyc" | "boston" | "miami" | "atlanta" | "toronto" => "America/New_York",
        "cst" => "Etc/GMT+6",
        "cdt" => "Etc/GMT+5",
        "ct" | "central" | "chicago" | "dallas" | "houston" | "winnipeg" => "America/Chicago",
        "mst" => "Etc/GMT+7",
        "mdt" => "Etc/GMT+6",
        "mt" | "mountain" | "denver" | "edmonton" => "America/Denver",
        "phoenix" | "arizona" => "America/Phoenix",
        "pst" => "Etc/GMT+8",
        "pdt" => "Etc/GMT+7",
        "pt" | "pacific" | "los angeles" | "la" | "san francisco" | "sf" | "seattle" | "vancouver" => "America/Los_Angeles",
        "akst" | "anchorage" | "alaska" => "America/Anchorage",
        "hst" | "honolulu" | "hawaii" => "Pacific/Honolulu",
        "warsaw" | "warszawa" | "pl" | "poland" => "Europe/Warsaw",
        "berlin" | "munich" | "frankfurt" | "germany" => "Europe/Berlin",
        "paris" | "france" => "Europe/Paris",
        "rome" | "milan" | "italy" => "Europe/Rome",
        "madrid" | "barcelona" | "spain" => "Europe/Madrid",
        "amsterdam" | "netherlands" => "Europe/Amsterdam",
        "brussels" | "belgium" => "Europe/Brussels",
        "vienna" | "austria" => "Europe/Vienna",
        "zurich" | "geneva" | "switzerland" => "Europe/Zurich",
        "prague" | "czech" | "czechia" => "Europe/Prague",
        "budapest" | "hungary" => "Europe/Budapest",
        "stockholm" | "sweden" => "Europe/Stockholm",
        "oslo" | "norway" => "Europe/Oslo",
        "copenhagen" | "denmark" => "Europe/Copenhagen",
        "cest" => "Etc/GMT-2",
        "london" | "uk" | "britain" | "england" => "Europe/London",
        "bst" => "Etc/GMT-1",
        "dublin" | "ireland" => "Europe/Dublin",
        "lisbon" | "portugal" => "Europe/Lisbon",
        "athens" | "greece" => "Europe/Athens",
        "bucharest" | "romania" => "Europe/Bucharest",
        "helsinki" | "finland" => "Europe/Helsinki",
        "kyiv" | "kiev" | "ukraine" => "Europe/Kyiv",
        "moscow" | "russia" => "Europe/Moscow",
        "istanbul" | "turkey" => "Europe/Istanbul",
        "jerusalem" | "tel aviv" | "israel" => "Asia/Jerusalem",
        "cairo" | "egypt" => "Africa/Cairo",
        "johannesburg" | "south africa" => "Africa/Johannesburg",
        "dubai" | "uae" => "Asia/Dubai",
        "riyadh" => "Asia/Riyadh",
        "tehran" | "iran" => "Asia/Tehran",
        "karachi" => "Asia/Karachi",
        "ist" | "india" | "mumbai" | "delhi" | "kolkata" | "bangalore" => "Asia/Kolkata",
        "bangkok" | "thailand" => "Asia/Bangkok",
        "jakarta" | "indonesia" => "Asia/Jakarta",
        "singapore" | "sgt" => "Asia/Singapore",
        "hong kong" | "hkt" => "Asia/Hong_Kong",
        "shanghai" | "beijing" | "china" => "Asia/Shanghai",
        "taipei" | "taiwan" => "Asia/Taipei",
        "tokyo" | "japan" => "Asia/Tokyo",
        "seoul" | "kst" | "korea" => "Asia/Seoul",
        "sydney" | "melbourne" | "aest" => "Australia/Sydney",
        "brisbane" => "Australia/Brisbane",
        "perth" => "Australia/Perth",
        "auckland" | "nz" | "nzst" => "Pacific/Auckland",
        "mexico city" => "America/Mexico_City",
        "sao paulo" | "brazil" => "America/Sao_Paulo",
        "buenos aires" | "argentina" => "America/Argentina/Buenos_Aires",
        _ => return None,
    };
    Some(canonical)
}

fn parse_clock_tokens(s: &str) -> Option<(i32, &str)> {
    let s = s.trim();
    let mut split_at = None;
    let bytes = s.as_bytes();
    // Handle "3 pm est" vs "3pm est" vs "14:00 utc"
    if let Some((first, rest)) = s.split_once(char::is_whitespace) {
        let rest_trim = rest.trim_start();
        if let Some((ampm, tail)) = rest_trim.split_once(char::is_whitespace) {
            if ampm.eq_ignore_ascii_case("am") || ampm.eq_ignore_ascii_case("pm") {
                if let Some(m) = parse_single_clock(&format!("{first}{ampm}")) {
                    return Some((m, tail.trim()));
                }
            }
        }
        if let Some(m) = parse_single_clock(first) {
            split_at = Some((m, rest_trim));
        }
    }
    if split_at.is_none() && !bytes.is_empty() {
        return None;
    }
    split_at
}

fn parse_single_clock(tok: &str) -> Option<i32> {
    let t = tok.trim().to_ascii_lowercase();
    let (body, pm) = if let Some(b) = t.strip_suffix("pm") {
        (b, Some(true))
    } else if let Some(b) = t.strip_suffix("am") {
        (b, Some(false))
    } else {
        (t.as_str(), None)
    };
    let (h, m) = match body.split_once(':') {
        Some((h, m)) if m.len() == 2 => (h.parse::<i32>().ok()?, m.parse::<i32>().ok()?),
        Some(_) => return None,
        None if pm.is_some() => (body.parse::<i32>().ok()?, 0),
        None => return None,
    };
    let h = match pm {
        Some(p) if (1..=12).contains(&h) => h % 12 + if p { 12 } else { 0 },
        Some(_) => return None,
        None => h,
    };
    ((0..24).contains(&h) && (0..60).contains(&m)).then_some(h * 60 + m)
}

/// Converts `"3pm est in warsaw"`, `"now in tokyo"`, `"14:00 utc in pst"`, `"9:30am london to nyc"`.
pub fn parse_query(query: &str, now_utc: i64) -> Option<TzConversion> {
    let q = query.trim();
    if q.is_empty() {
        return None;
    }
    let lower = q.to_ascii_lowercase();
    let (lhs, rhs) = [lower.rfind(" in "), lower.rfind(" to ")].into_iter().flatten().max().map(|i| (&q[..i], &q[i + 4..]))?;
    let to_zone = resolve_zone(rhs)?;
    let lhs_trim = lhs.trim();

    let (from_zone, utc_secs, from_minutes) = if lhs_trim.eq_ignore_ascii_case("now") || lhs_trim.eq_ignore_ascii_case("time") || lhs_trim.eq_ignore_ascii_case("current time") {
        let mins = (now_utc.rem_euclid(DAY) / 60) as i32;
        ("UTC", now_utc, mins)
    } else {
        let (mins, from_str) = parse_clock_tokens(lhs_trim)?;
        let from_zone = resolve_zone(from_str)?;
        let from_local = from_utc(from_zone, now_utc)?;
        let from_date = Date::of(from_local);
        let wall_secs = from_date.at(mins as i64);
        let utc_secs = to_utc(from_zone, wall_secs)?;
        (from_zone, utc_secs, mins)
    };

    let to_local = from_utc(to_zone, utc_secs)?;
    let from_local_ref = from_utc(from_zone, utc_secs)?;
    let day_delta = (Date::of(to_local).days() - Date::of(from_local_ref).days()) as i32;
    let to_minutes = (to_local.rem_euclid(DAY) / 60) as i32;
    let h = to_minutes / 60;
    let m = to_minutes % 60;
    let delta_suffix = match day_delta {
        d if d > 0 => format!(" +{d}d"),
        d if d < 0 => format!(" {d}d"),
        _ => String::new(),
    };
    let formatted = format!("{h:02}:{m:02}{delta_suffix} ({to_zone})");
    Some(TzConversion { from_zone: from_zone.to_string(), to_zone: to_zone.to_string(), from_minutes, to_minutes, day_delta, formatted })
}

fn rule_date(y: i32, r: DstRule) -> Date {
    let base = if r.nth > 0 {
        let first = Date::new(y, r.month, 1);
        let delta = (r.weekday as i64 - first.weekday() as i64).rem_euclid(7);
        first.add(delta + (r.nth as i64 - 1) * 7)
    } else {
        let len = Date::new(y, r.month, 1).month_len();
        let last = Date::new(y, r.month, len);
        let delta = (last.weekday() as i64 - r.weekday as i64).rem_euclid(7);
        last.add(-delta - ((-r.nth as i64) - 1) * 7)
    };
    base.add(r.day_offset as i64)
}

pub type Transition = (i64, i64, i64);

/// Generates `(base_offset, [(utc_transition, offset_before, offset_after)])` sorted chronologically for `from_year..=to_year`.
pub fn changes(tzid: &str, from_year: i32, to_year: i32) -> Option<(i64, Vec<Transition>)> {
    let spec = lookup(tzid)?;
    let Some((dst_offset, start, end)) = spec.dst else {
        return Some((spec.std_offset, Vec::new()));
    };
    let mut out = Vec::with_capacity(((to_year - from_year + 1).max(0) as usize) * 2);
    for y in from_year..=to_year {
        let sd = rule_date(y, start);
        let s_utc = sd.days() * DAY + start.minutes as i64 * 60 - if start.is_utc { 0 } else { spec.std_offset };
        out.push((s_utc, spec.std_offset, dst_offset));

        let ed = rule_date(y, end);
        let e_utc = ed.days() * DAY + end.minutes as i64 * 60 - if end.is_utc { 0 } else { dst_offset };
        out.push((e_utc, dst_offset, spec.std_offset));
    }
    out.sort_unstable_by_key(|c| c.0);
    Some((spec.std_offset, out))
}

/// Converts a wall-clock timestamp (seconds since 1970-01-01 in `tzid`) into UTC seconds.
pub fn to_utc(tzid: &str, wall_secs: i64) -> Option<i64> {
    let y = Date::of(wall_secs).y;
    let (base, ch) = changes(tzid, y.saturating_sub(1), y.saturating_add(1))?;
    let idx = ch.partition_point(|c| c.0 + c.1.max(c.2) <= wall_secs);
    let offset = if idx == 0 { ch.first().map_or(base, |c| c.1) } else { ch[idx - 1].2 };
    Some(wall_secs - offset)
}

/// Converts a UTC timestamp into wall-clock seconds in `tzid`.
pub fn from_utc(tzid: &str, utc_secs: i64) -> Option<i64> {
    let y = Date::of(utc_secs).y;
    let (base, ch) = changes(tzid, y.saturating_sub(1), y.saturating_add(1))?;
    let idx = ch.partition_point(|c| c.0 <= utc_secs);
    let offset = if idx == 0 { ch.first().map_or(base, |c| c.1) } else { ch[idx - 1].2 };
    Some(utc_secs + offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_iana_and_windows_dst() {
        // Europe/Warsaw: winter (+1h), summer (+2h)
        let winter = Date::new(2026, 1, 15).at(9 * 60 + 30);
        let summer = Date::new(2026, 7, 15).at(9 * 60 + 30);
        assert_eq!(to_utc("Europe/Warsaw", winter), Some(winter - 3600));
        assert_eq!(to_utc("Europe/Warsaw", summer), Some(summer - 7200));
        assert_eq!(to_utc("Central European Standard Time", summer), Some(summer - 7200));

        // America/New_York: 2nd Sunday of March 2026 is Mar 8; 1st Sunday of Nov 2026 is Nov 1.
        let ny_winter = Date::new(2026, 3, 7).at(9 * 60);
        let ny_summer = Date::new(2026, 3, 9).at(9 * 60);
        assert_eq!(to_utc("America/New_York", ny_winter), Some(ny_winter + 5 * 3600));
        assert_eq!(to_utc("Eastern Standard Time", ny_summer), Some(ny_summer + 4 * 3600));

        // Fixed offset without DST.
        let tokyo = Date::new(2026, 7, 1).at(12 * 60);
        assert_eq!(to_utc("Asia/Tokyo", tokyo), Some(tokyo - 9 * 3600));
        assert_eq!(to_utc("Tokyo Standard Time", tokyo), Some(tokyo - 9 * 3600));

        // Southern hemisphere DST (Australia/Sydney: Jan is DST +11h, Jul is STD +10h).
        let syd_jan = Date::new(2026, 1, 15).at(10 * 60);
        let syd_jul = Date::new(2026, 7, 15).at(10 * 60);
        assert_eq!(to_utc("Australia/Sydney", syd_jan), Some(syd_jan - 11 * 3600));
        assert_eq!(to_utc("AUS Eastern Standard Time", syd_jul), Some(syd_jul - 10 * 3600));

        // Israel DST: Friday before the last Sunday of March (in 2028: last Sun is Mar 26, so Fri Mar 24).
        let il_before = Date::new(2028, 3, 23).at(10 * 60);
        let il_after = Date::new(2028, 3, 26).at(10 * 60);
        assert_eq!(to_utc("Asia/Jerusalem", il_before), Some(il_before - 2 * 3600));
        assert_eq!(to_utc("Israel Standard Time", il_after), Some(il_after - 3 * 3600));

        // Unknown returns None.
        assert_eq!(lookup("Mars/Olympus_Mons"), None);
    }

    #[test]
    fn parses_natural_timezone_queries() {
        let now_winter = Date::new(2026, 1, 15).at(12 * 60); // 12:00 UTC
        let q1 = parse_query("3pm est in warsaw", now_winter).unwrap();
        assert_eq!(q1.to_zone, "Europe/Warsaw");
        assert_eq!(q1.to_minutes, 21 * 60); // 15:00 EST (UTC-5) = 20:00 UTC = 21:00 CET (UTC+1)

        let q2 = parse_query("now in tokyo", now_winter).unwrap();
        assert_eq!(q2.to_zone, "Asia/Tokyo");
        assert_eq!(q2.to_minutes, 21 * 60); // 12:00 UTC = 21:00 JST

        let q3 = parse_query("14:00 utc in pst", now_winter).unwrap();
        assert_eq!(q3.to_minutes, 6 * 60);

        let q4 = parse_query("10pm warsaw in tokyo", now_winter).unwrap();
        assert_eq!(q4.day_delta, 1);
        assert_eq!(q4.to_minutes, 6 * 60);

        assert_eq!(parse_query("hello world", now_winter), None);
        assert_eq!(lookup("ETC/GMT+5"), lookup("Etc/GMT+5"));
    }
}
