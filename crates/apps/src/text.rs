//! Sizes, times and names the way people read them.
use sheen_core::i18n::{plural, tr};
use std::cmp::Ordering;

pub fn bytes(n: u64) -> String {
    const U: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    let (mut v, mut i) = (n as f64, 0);
    while v >= 1000.0 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    match i {
        0 => format!("{n} B"),
        _ if v >= 99.95 => format!("{v:.0} {}", U[i]),
        _ if v >= 9.995 => format!("{v:.1} {}", U[i]),
        _ => format!("{v:.2} {}", U[i]),
    }
}
/// Traffic and the like.
pub fn rate(v: f64) -> String {
    if v < 1000.0 {
        return if v < 1.0 { "0".into() } else { "< 1 KB/s".into() };
    }
    format!("{}/s", bytes(v as u64))
}
pub fn count(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push('\u{2009}');
        }
        out.push(c);
    }
    out
}
pub fn items(n: usize) -> String {
    let word = plural(n as u64, "item", "items", ["element", "elementy", "elementów"]);
    // Large numbers are easier to read in groups.
    match word.split_once(' ') {
        Some((_, w)) => format!("{} {w}", count(n as u64)),
        None => word,
    }
}

/// Year, month, day, hour, minute of seconds since 1970.
pub fn civil(secs: i64) -> (i64, u32, u32, u32, u32) {
    let (days, rest) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = ((doy - (153 * mp + 2) / 5 + 1) as u32, if mp < 10 { mp + 3 } else { mp - 9 } as u32);
    (yoe + era * 400 + (m <= 2) as i64, m, d, (rest / 3600) as u32, (rest / 60 % 60) as u32)
}
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
/// Both in local time.
pub fn when(at: i64, now: i64) -> String {
    if at <= 0 {
        return String::new();
    }
    let (y, m, d, h, min) = civil(at);
    let days = now.div_euclid(86400) - at.div_euclid(86400);
    match days {
        0 => format!("{} {h:02}:{min:02}", tr("Today")),
        1 => format!("{} {h:02}:{min:02}", tr("Yesterday")),
        _ if civil(now).0 == y => format!("{d} {} {h:02}:{min:02}", tr(MONTHS[m as usize - 1])),
        _ => format!("{d} {} {y}", tr(MONTHS[m as usize - 1])),
    }
}
pub fn long_date(at: i64) -> String {
    if at <= 0 {
        return "–".into();
    }
    let (y, m, d, h, min) = civil(at);
    format!("{d} {} {y}, {h:02}:{min:02}", tr(MONTHS[m as usize - 1]))
}
pub fn span(secs: u64) -> String {
    let (d, h, m, s) = (secs / 86400, secs / 3600 % 24, secs / 60 % 60, secs % 60);
    if d > 0 {
        format!("{d}:{h:02}:{m:02}:{s:02}")
    } else {
        format!("{h}:{m:02}:{s:02}")
    }
}

/// Names in the order people expect: `2.png` before `10.png`, whatever the case.
pub fn natural(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(p), Some(q)) if p.is_ascii_digit() && q.is_ascii_digit() => {
                let take = |i: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut s = String::new();
                    while let Some(c) = i.peek().copied().filter(char::is_ascii_digit) {
                        s.push(c);
                        i.next();
                    }
                    s
                };
                let (m, n) = (take(&mut x), take(&mut y));
                let (m, n) = (m.trim_start_matches('0'), n.trim_start_matches('0'));
                match m.len().cmp(&n.len()).then_with(|| m.cmp(n)) {
                    Ordering::Equal => {}
                    o => return o,
                }
            }
            (Some(p), Some(q)) => {
                // Signs come before letters, as in Explorer.
                let k = |c: char| (c.is_alphanumeric(), c.to_lowercase().next().unwrap_or(c));
                match k(p).cmp(&k(q)) {
                    Ordering::Equal => {
                        x.next();
                        y.next();
                    }
                    o => return o,
                }
            }
        }
    }
}

/// The last part of a path, and what is before it.
pub fn name_of(path: &str) -> &str {
    let p = path.strip_prefix(r"\\?\UNC\").or_else(|| path.strip_prefix(r"\\?\unc\")).or_else(|| path.strip_prefix(r"\\?\")).unwrap_or(path);
    let p = p.trim_end_matches(['\\', '/']);
    p.rsplit(['\\', '/']).next().filter(|s| !s.is_empty()).unwrap_or(p)
}
pub fn parent_of(path: &str) -> Option<String> {
    let clean = crate::raw::display_path(path);
    let p = clean.trim_end_matches(['\\', '/']);
    let at = p.rfind(['\\', '/'])?;
    let up = &p[..at];
    if up.is_empty() {
        return (p.len() > 1).then(|| "/".into());
    }
    // `\\server` and `C:` are as far as it goes.
    if up == "\\" || p.starts_with("\\\\") && !up[2..].contains('\\') {
        return None;
    }
    Some(if up.ends_with(':') { format!("{up}\\") } else { up.into() })
}
pub fn join(dir: &str, name: &str) -> String {
    let sep = if dir.contains('\\') || dir.contains(':') { '\\' } else { '/' };
    format!("{}{sep}{name}", dir.trim_end_matches(['\\', '/']))
}
/// Without the dot, in small letters.
pub fn ext_of(name: &str) -> String {
    match name.rfind('.') {
        Some(i) if i > 0 => name[i + 1..].to_lowercase(),
        _ => String::new(),
    }
}
/// The parts of a path, each with the path that leads there.
pub fn crumbs(path: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    let mut at = Some(crate::raw::display_path(path));
    while let Some(p) = at {
        let up = parent_of(&p);
        out.push((name_of(&p).to_string(), p));
        at = up;
    }
    out.reverse();
    out
}
/// What Windows does not allow in names.
pub fn bad_name(n: &str) -> Option<&'static str> {
    if n.trim().is_empty() {
        return Some(tr("A name cannot be empty"));
    }
    if n == "." || n == ".." || n.ends_with(['.', ' ']) {
        return Some(tr("A name cannot end with a dot or space"));
    }
    if n.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) || n.chars().any(char::is_control) {
        return Some(tr("A name cannot contain \\ / : * ? \" < > |"));
    }
    let stem = n.split('.').next().unwrap_or("").trim().to_uppercase();
    let kept = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str()) || stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.ends_with(|c: char| ('1'..='9').contains(&c));
    kept.then_some(tr("Windows keeps that name for itself"))
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Everything in here and in the windows of the shell that goes through the translation has one.
    #[test]
    fn every_text_is_known_in_polish() {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
        let mut missing = vec![];
        for dir in ["apps/src", "shell/src/apps"] {
            for f in std::fs::read_dir(format!("{root}/{dir}")).unwrap().flatten().filter(|f| f.path().extension().is_some_and(|e| e == "rs")) {
                let s = std::fs::read_to_string(f.path()).unwrap();
                for call in ["tr(\"", "trf!(\"", "tr_ctx(\""] {
                    for (at, _) in s.match_indices(call) {
                        let rest = &s[at + call.len()..];
                        let mut end = 0;
                        while !rest[end..].starts_with('"') {
                            end += if rest[end..].starts_with('\\') { 2 } else { rest[end..].chars().next().unwrap().len_utf8() };
                        }
                        let key = rest[..end].replace("\\\"", "\"").replace("\\\\", "\\");
                        if !sheen_core::i18n::known(&key) {
                            missing.push(key);
                        }
                    }
                }
            }
        }
        missing.extend(MONTHS.iter().filter(|m| !sheen_core::i18n::known(m)).map(|m| m.to_string()));
        assert!(missing.is_empty(), "no Polish for {missing:#?}");
    }
    #[test]
    fn names_in_natural_order() {
        let mut v = ["shot 10.png", "Shot 2.png", "shot 1.png", "_a", "b", "A", "shot 02b"];
        v.sort_by(|a, b| natural(a, b));
        assert_eq!(v, ["_a", "A", "b", "shot 1.png", "Shot 2.png", "shot 02b", "shot 10.png"]);
        assert_eq!(natural("x", "x"), Ordering::Equal);
    }
    #[test]
    fn paths_come_apart() {
        assert_eq!((name_of(r"C:\Users\me\"), name_of(r"C:\"), name_of("/a/b")), ("me", "C:", "b"));
        assert_eq!(parent_of(r"C:\Users").as_deref(), Some(r"C:\"));
        assert_eq!(parent_of(r"C:\Users\me").as_deref(), Some(r"C:\Users"));
        assert_eq!(parent_of(r"C:\"), None);
        assert_eq!(parent_of(r"\\nas\films\new").as_deref(), Some(r"\\nas\films"));
        assert_eq!(parent_of(r"\\nas\films"), None);
        assert_eq!(join(r"C:\", "a"), r"C:\a");
        assert_eq!(join(r"E:\x", "a"), r"E:\x\a");
        assert_eq!(crumbs(r"E:\apps\Sheen").iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), ["E:", "apps", "Sheen"]);
        assert_eq!((ext_of("a.TAR.gz"), ext_of(".gitignore"), ext_of("x")), ("gz".into(), String::new(), String::new()));
    }
    #[test]
    fn numbers_read_well() {
        assert_eq!([0, 999, 1000, 1536, 10_485_760, 1 << 40].map(bytes), ["0 B", "999 B", "0.98 KB", "1.50 KB", "10.0 MB", "1.00 TB"]);
        assert_eq!(civil(1_798_272_000), (2026, 12, 26, 8, 0));
        assert_eq!(when(1_798_272_000, 1_798_275_000), "Today 08:00");
        assert_eq!(when(1_798_272_000 - 86400, 1_798_275_000), "Yesterday 08:00");
        assert_eq!(when(1_700_000_000, 1_798_275_000), "14 Nov 2023");
        assert_eq!((span(3725), span(90061)), ("1:02:05".into(), "1:01:01:01".into()));
        assert_eq!(items(12345), "12\u{2009}345 items");
    }
    #[test]
    fn names_windows_refuses() {
        assert!(["", " ", ".", "..", "foo.", "foo ", "a/b", "con", "COM1.txt", "a?"].iter().all(|n| bad_name(n).is_some()));
        assert!(["a.txt", "console", "com", "ąę", ".env"].iter().all(|n| bad_name(n).is_none()));
    }
}
