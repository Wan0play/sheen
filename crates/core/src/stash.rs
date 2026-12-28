//! What was copied, newest first: texts, files, pictures, codes from messages.
use crate::color::Color;
use crate::i18n::tr;
use crate::search::{fold, fold_str};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::time::{Duration, Instant};

/// The clipboard can report the same capture more than once. Use the stash's
/// content identity, never a global cooldown that would swallow different shots.
#[derive(Default)]
pub struct ShotOffers(Option<(u64, Instant)>);

impl ShotOffers {
    pub fn accept(&mut self, id: u64, now: Instant) -> bool {
        if self.0.is_some_and(|(last, at)| last == id && now.saturating_duration_since(at) < Duration::from_millis(1250)) {
            return false;
        }
        self.0 = Some((id, now));
        true
    }

    pub fn recent(&self, now: Instant) -> bool {
        self.0.is_some_and(|(_, at)| now.saturating_duration_since(at) < Duration::from_secs(5))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum StashKind {
    Text(String),
    Files(Vec<String>),
    /// A PNG in the stash folder.
    Image(String),
    Code {
        code: String,
        from: String,
    },
}

/// What is known about a picture besides its name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Picture {
    pub w: u32,
    pub h: u32,
    pub bytes: u64,
    /// Taken of the screen, and not copied from somewhere.
    pub shot: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transform {
    PlainText,
    TrimFlatten,
    PrettyJson,
    ExtractUrls,
    UpperLower,
    MinifyJson,
    DecodeJwt,
    Base64Decode,
    CleanUrlTracking,
    CaseCycle,
}

impl Transform {
    pub const ALL: [Transform; 10] = [
        Transform::PlainText,
        Transform::TrimFlatten,
        Transform::PrettyJson,
        Transform::ExtractUrls,
        Transform::UpperLower,
        Transform::MinifyJson,
        Transform::DecodeJwt,
        Transform::Base64Decode,
        Transform::CleanUrlTracking,
        Transform::CaseCycle,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Transform::PlainText => "Plain text",
            Transform::TrimFlatten => "Trim & flatten",
            Transform::PrettyJson => "Pretty JSON",
            Transform::ExtractUrls => "Extract URLs",
            Transform::UpperLower => "Toggle case",
            Transform::MinifyJson => "Minify JSON",
            Transform::DecodeJwt => "Decode JWT",
            Transform::Base64Decode => "Base64 decode",
            Transform::CleanUrlTracking => "Clean URL tracking",
            Transform::CaseCycle => "Cycle case",
        }
    }
}

pub fn transform_text(s: &str, t: Transform) -> String {
    match t {
        Transform::PlainText => s.replace("\r\n", "\n"),
        Transform::TrimFlatten => s.split_whitespace().collect::<Vec<_>>().join(" "),
        Transform::PrettyJson => serde_json::from_str::<serde_json::Value>(s.trim()).and_then(|v| serde_json::to_string_pretty(&v)).unwrap_or_else(|_| s.to_string()),
        Transform::ExtractUrls => {
            let mut urls = Vec::new();
            for tok in s.split_whitespace() {
                let clean = tok.trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']' | '<' | '>' | '"' | '\'' | ',' | ';' | '.'));
                if (clean.starts_with("https://") || clean.starts_with("http://")) && !urls.iter().any(|u| u == clean) {
                    urls.push(clean.to_string());
                }
            }
            if urls.is_empty() {
                s.to_string()
            } else {
                urls.join("\n")
            }
        }
        Transform::UpperLower => {
            let letters: Vec<char> = s.chars().filter(|c| c.is_alphabetic()).collect();
            let mostly_upper = !letters.is_empty() && letters.iter().filter(|c| c.is_uppercase()).count() * 2 >= letters.len();
            if mostly_upper {
                s.to_lowercase()
            } else {
                s.to_uppercase()
            }
        }
        Transform::MinifyJson => serde_json::from_str::<serde_json::Value>(s.trim()).and_then(|v| serde_json::to_string(&v)).unwrap_or_else(|_| s.to_string()),
        Transform::DecodeJwt => decode_jwt(s).unwrap_or_else(|| s.to_string()),
        Transform::Base64Decode => decode_base64_utf8(s).unwrap_or_else(|| s.to_string()),
        Transform::CleanUrlTracking => clean_url_tracking(s),
        Transform::CaseCycle => cycle_case(s),
    }
}

fn b64_val(b: u8) -> Option<u8> {
    match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' | b'-' => Some(62),
        b'/' | b'_' => Some(63),
        _ => None,
    }
}

/// Decodes standard Base64 or Base64URL (padded or unpadded), ignoring ASCII whitespace.
fn decode_base64_bytes(input: &str) -> Option<Vec<u8>> {
    let raw: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if raw.is_empty() {
        return Some(Vec::new());
    }
    let pad = raw.iter().rev().take_while(|&&b| b == b'=').count();
    if pad > 2 {
        return None;
    }
    let data = &raw[..raw.len() - pad];
    if data.contains(&b'=') {
        return None;
    }
    if pad > 0 && raw.len() % 4 != 0 {
        return None;
    }
    let rem = data.len() % 4;
    if rem == 1 {
        return None;
    }
    let mut out = Vec::with_capacity((data.len() * 3) / 4);
    let (chunks, tail) = data.as_chunks::<4>();
    for c in chunks {
        let a = b64_val(c[0])?;
        let b = b64_val(c[1])?;
        let d = b64_val(c[2])?;
        let e = b64_val(c[3])?;
        out.push((a << 2) | (b >> 4));
        out.push((b << 4) | (d >> 2));
        out.push((d << 6) | e);
    }
    match tail.len() {
        0 => {}
        2 => {
            let a = b64_val(tail[0])?;
            let b = b64_val(tail[1])?;
            out.push((a << 2) | (b >> 4));
        }
        3 => {
            let a = b64_val(tail[0])?;
            let b = b64_val(tail[1])?;
            let d = b64_val(tail[2])?;
            out.push((a << 2) | (b >> 4));
            out.push((b << 4) | (d >> 2));
        }
        _ => return None,
    }
    Some(out)
}

fn decode_base64_utf8(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Some(String::new());
    }
    let bytes = decode_base64_bytes(trimmed)?;
    String::from_utf8(bytes).ok()
}

fn format_utc_iso(unix: i64) -> String {
    let d = crate::date::Date::of(unix);
    let sec = unix.rem_euclid(crate::date::DAY);
    format!("{}T{:02}:{:02}:{:02}Z", d.key(), sec / 3600, (sec / 60) % 60, sec % 60)
}

fn decode_jwt(input: &str) -> Option<String> {
    let mut s = input.trim();
    if let Some(rest) = s.get(..7).filter(|p| p.eq_ignore_ascii_case("bearer ")).and_then(|_| s.get(7..)) {
        s = rest.trim();
    }
    let mut parts = s.split('.');
    let hdr_b64 = parts.next()?;
    let pay_b64 = parts.next()?;
    let _sig_b64 = parts.next()?;
    if parts.next().is_some() || hdr_b64.is_empty() || pay_b64.is_empty() {
        return None;
    }
    let hdr_bytes = decode_base64_bytes(hdr_b64)?;
    let pay_bytes = decode_base64_bytes(pay_b64)?;
    let header: serde_json::Value = serde_json::from_slice(&hdr_bytes).ok()?;
    let payload: serde_json::Value = serde_json::from_slice(&pay_bytes).ok()?;
    if !header.is_object() || !payload.is_object() {
        return None;
    }
    let mut root = serde_json::Map::new();
    root.insert("header".into(), header);
    if let Some(exp) = payload.get("exp").and_then(serde_json::Value::as_i64) {
        root.insert("exp_utc".into(), serde_json::Value::String(format_utc_iso(exp)));
    }
    root.insert("payload".into(), payload);
    serde_json::to_string_pretty(&serde_json::Value::Object(root)).ok()
}

fn is_tracking_param(key: &str) -> bool {
    let low = key.to_ascii_lowercase();
    low.starts_with("utm_") || matches!(low.as_str(), "fbclid" | "gclid" | "si" | "igshid" | "mc_cid" | "mc_eid" | "ref_src")
}

fn clean_single_url(url: &str) -> String {
    let (without_frag, frag) = match url.split_once('#') {
        Some((before, f)) => (before, Some(f)),
        None => (url, None),
    };
    let Some((base, query)) = without_frag.split_once('?') else {
        return url.to_string();
    };
    let kept: Vec<&str> = query
        .split('&')
        .filter(|pair| {
            if pair.is_empty() {
                return false;
            }
            let key = pair.split_once('=').map_or(*pair, |(k, _)| k);
            !is_tracking_param(key)
        })
        .collect();
    let mut out = String::with_capacity(url.len());
    out.push_str(base);
    if !kept.is_empty() {
        out.push('?');
        out.push_str(&kept.join("&"));
    }
    if let Some(f) = frag {
        out.push('#');
        out.push_str(f);
    }
    out
}

fn starts_with_http(s: &str) -> bool {
    s.get(..8).is_some_and(|p| p.eq_ignore_ascii_case("https://")) || s.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("http://"))
}

fn clean_url_tracking(input: &str) -> String {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return input.to_string();
    }
    if starts_with_http(trimmed) && !trimmed.contains(char::is_whitespace) {
        return clean_single_url(trimmed);
    }
    // Support newline-separated lists of URLs cleanly while leaving non-URL text untouched.
    let lines: Vec<&str> = input.lines().collect();
    if lines.len() > 1 && lines.iter().all(|l| l.trim().is_empty() || starts_with_http(l.trim())) {
        return lines
            .into_iter()
            .map(|l| {
                let t = l.trim();
                if t.is_empty() {
                    String::new()
                } else {
                    clean_single_url(t)
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
    }
    input.to_string()
}

fn split_case_words(s: &str) -> Vec<String> {
    let chars: Vec<char> = s.chars().collect();
    let mut words = Vec::new();
    let mut cur = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if c == '_' || c == '-' || c.is_whitespace() {
            if !cur.is_empty() {
                words.push(std::mem::take(&mut cur));
            }
            continue;
        }
        let prev = i.checked_sub(1).map(|p| chars[p]);
        let next = chars.get(i + 1).copied();
        let split_before = if cur.is_empty() {
            false
        } else if c.is_uppercase() {
            let prev_lower_or_digit = prev.is_some_and(|p| p.is_lowercase() || p.is_ascii_digit());
            let acronym_end = prev.is_some_and(char::is_uppercase) && next.is_some_and(char::is_lowercase);
            prev_lower_or_digit || acronym_end
        } else {
            false
        };
        if split_before {
            words.push(std::mem::take(&mut cur));
        }
        for lc in c.to_lowercase() {
            cur.push(lc);
        }
    }
    if !cur.is_empty() {
        words.push(cur);
    }
    words
}

fn capitalize_word(w: &str) -> String {
    let mut it = w.chars();
    match it.next() {
        Some(first) => {
            let mut out: String = first.to_uppercase().collect();
            out.push_str(it.as_str());
            out
        }
        None => String::new(),
    }
}

fn cycle_case_line(line: &str) -> String {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return line.to_string();
    }
    let words = split_case_words(trimmed);
    if words.is_empty() {
        return line.to_string();
    }
    if words.len() == 1 {
        let first_upper = trimmed.chars().next().is_some_and(char::is_uppercase);
        let has_alpha = trimmed.chars().any(char::is_alphabetic);
        let all_upper = has_alpha && trimmed.chars().filter(|c| c.is_alphabetic()).all(char::is_uppercase);
        return if first_upper || all_upper { words[0].clone() } else { capitalize_word(&words[0]) };
    }

    let has_space = trimmed.chars().any(char::is_whitespace);
    let has_under = trimmed.contains('_');
    let has_dash = trimmed.contains('-');
    let to_snake = || words.join("_");
    let to_camel = || {
        let mut out = words[0].clone();
        for w in &words[1..] {
            out.push_str(&capitalize_word(w));
        }
        out
    };
    let to_title = || words.iter().map(|w| capitalize_word(w)).collect::<Vec<_>>().join(" ");
    let to_kebab = || words.join("-");

    if has_under && !has_space && !has_dash {
        // snake_case -> camelCase
        to_camel()
    } else if !has_space && !has_under && !has_dash && trimmed.chars().next().is_some_and(char::is_lowercase) && trimmed.chars().any(char::is_uppercase) {
        // camelCase -> Title Case
        to_title()
    } else if has_space && !has_under && !has_dash && trimmed.split_whitespace().all(|w| w.chars().next().is_some_and(char::is_uppercase)) {
        // Title Case -> kebab-case
        to_kebab()
    } else if has_dash && !has_space && !has_under {
        // kebab-case -> snake_case
        to_snake()
    } else if has_space {
        // plain space-separated words -> Title Case
        to_title()
    } else {
        // PascalCase or mixed -> snake_case
        to_snake()
    }
}

fn cycle_case(input: &str) -> String {
    if input.contains('\n') {
        input.lines().map(cycle_case_line).collect::<Vec<_>>().join("\n")
    } else {
        cycle_case_line(input)
    }
}

/// Detects OTP codes and password-manager/API high-entropy secrets that should never persist to disk.
pub fn looks_sensitive(s: &str) -> bool {
    let t = s.trim();
    if t.is_empty() || t.len() > 256 {
        return false;
    }
    // 6-digit OTP or "123-456" / "123 456"
    if t.len() == 6 && t.bytes().all(|b| b.is_ascii_digit()) {
        return true;
    }
    if t.len() == 7 && (t.as_bytes()[3] == b'-' || t.as_bytes()[3] == b' ') && t[..3].bytes().all(|b| b.is_ascii_digit()) && t[4..].bytes().all(|b| b.is_ascii_digit()) {
        return true;
    }
    // Known secret/token headers and prefixes.
    const PREFIXES: [&str; 12] = ["sk-", "sk_live_", "pk_live_", "ghp_", "gho_", "github_pat_", "glpat-", "xoxb-", "xoxp-", "AIza", "AKIA", "Bearer "];
    if PREFIXES.iter().any(|p| t.starts_with(p)) || t.contains("-----BEGIN ") && t.contains("PRIVATE KEY-----") {
        return true;
    }
    // Single-line high-entropy secret (e.g. generated password), excluding URLs, paths, and #hex.
    if t.contains(char::is_whitespace) || t.starts_with("http://") || t.starts_with("https://") || t.contains(":\\") || t.starts_with('#') {
        return false;
    }
    if t.len() >= 14 {
        let has_lower = t.chars().any(|c| c.is_ascii_lowercase());
        let has_upper = t.chars().any(|c| c.is_ascii_uppercase());
        let has_digit = t.chars().any(|c| c.is_ascii_digit());
        let has_sym = t.chars().any(|c| !c.is_ascii_alphanumeric());
        let classes = has_lower as u8 + has_upper as u8 + has_digit as u8 + has_sym as u8;
        if classes >= 3 {
            // Shannon entropy check to reject simple camelCase words like "MySpecialApp12".
            let mut freq = [0usize; 128];
            let mut count = 0usize;
            for b in t.bytes() {
                if (b as usize) < 128 {
                    freq[b as usize] += 1;
                    count += 1;
                }
            }
            if count > 0 {
                let entropy: f64 = freq
                    .iter()
                    .filter(|&&c| c > 0)
                    .map(|&c| {
                        let p = c as f64 / count as f64;
                        -p * p.log2()
                    })
                    .sum();
                if entropy >= 3.2 || (has_sym && entropy >= 2.8) {
                    return true;
                }
            }
        }
    }
    false
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StashItem {
    pub id: u64,
    pub at: i64,
    pub pinned: bool,
    pub kind: StashKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<Picture>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(skip)]
    pub sensitive: bool,
    #[serde(skip)]
    pub expires_at: Option<i64>,
    #[serde(skip)]
    pub revealed: bool,
    #[serde(skip)]
    pub(crate) folded: String,
}

impl PartialEq for StashItem {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.at == other.at && self.pinned == other.pinned && self.folder == other.folder && self.kind == other.kind && self.picture == other.picture
    }
}

/// A part of the list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    All,
    Pictures,
    Texts,
    Files,
}
impl Sort {
    pub const ALL: [Sort; 4] = [Sort::All, Sort::Pictures, Sort::Texts, Sort::Files];
}

impl StashItem {
    /// The picture that stands for it: itself, or the first one among copied files.
    pub fn face(&self) -> Option<&str> {
        match &self.kind {
            StashKind::Image(p) => Some(p),
            StashKind::Files(f) => f.iter().find(|f| is_picture(f)).map(String::as_str),
            _ => None,
        }
    }
    pub fn shot(&self) -> bool {
        self.picture.is_some_and(|p| p.shot)
    }
    /// The address, when the text is nothing else.
    pub fn link(&self) -> Option<&str> {
        let StashKind::Text(t) = &self.kind else { return None };
        let t = t.trim();
        ((t.starts_with("https://") || t.starts_with("http://")) && t.len() > 10 && !t.contains(char::is_whitespace)).then_some(t)
    }
    /// The colour, when the text is `#rrggbb` and nothing else.
    pub fn color(&self) -> Option<Color> {
        let StashKind::Text(t) = &self.kind else { return None };
        let t = t.trim();
        (t.len() == 7 && t.starts_with('#')).then(|| Color::parse(t)).flatten()
    }
    /// The beginning of a text in one line.
    pub fn line(&self) -> String {
        let t = match &self.kind {
            StashKind::Text(t) => t,
            StashKind::Code { code, .. } => code,
            _ => return String::new(),
        };
        // Someone may have copied a book.
        let head: String = t.trim_start().chars().take(400).collect();
        head.split_whitespace().collect::<Vec<_>>().join(" ")
    }
    /// Masked preview for sensitive items until explicitly revealed.
    pub fn display_preview(&self) -> String {
        if self.sensitive && !self.revealed {
            "••••••••".to_string()
        } else {
            self.line()
        }
    }
    pub fn is(&self, s: Sort) -> bool {
        match s {
            Sort::All => true,
            Sort::Pictures => self.face().is_some(),
            Sort::Texts => matches!(self.kind, StashKind::Text(_) | StashKind::Code { .. }),
            Sort::Files => matches!(self.kind, StashKind::Files(_)),
        }
    }
    /// Pre-folds the searchable text blob once so `Stash::find` does zero per-item allocation.
    pub fn hydrate(&mut self) {
        self.folded = self.compute_words();
    }
    /// What a search looks through.
    fn compute_words(&self) -> String {
        const FAR: usize = 20_000;
        let mut out = String::new();
        let push_folded = |out: &mut String, s: &str| {
            out.extend(s.chars().map(fold));
        };
        if self.sensitive {
            out.push_str("sensitive\n");
            push_folded(&mut out, tr("Sensitive"));
            return out;
        }
        match &self.kind {
            StashKind::Text(t) => {
                out.extend(t.chars().take(FAR).map(fold));
            }
            StashKind::Files(f) => {
                for p in f {
                    push_folded(&mut out, p);
                    out.push('\n');
                }
            }
            StashKind::Code { code, from } => {
                push_folded(&mut out, code);
                out.push('\n');
                push_folded(&mut out, from);
                out.push_str("\ncode\n");
                push_folded(&mut out, tr("Code"));
            }
            StashKind::Image(_) => {}
        }
        if let Some(folder) = &self.folder {
            out.push('\n');
            push_folded(&mut out, folder);
        }
        if self.face().is_some() {
            out.push_str("\npicture\n");
            push_folded(&mut out, tr("Picture"));
        }
        if self.shot() {
            out.push_str("\nscreenshot\n");
            push_folded(&mut out, tr("Screenshot"));
        }
        if self.link().is_some() {
            out.push_str("\nlink");
        }
        out
    }
    fn words(&self) -> Cow<'_, str> {
        if !self.folded.is_empty() {
            Cow::Borrowed(&self.folded)
        } else {
            Cow::Owned(self.compute_words())
        }
    }
    fn weight(&self) -> u64 {
        match &self.kind {
            StashKind::Image(_) => self.picture.map_or(0, |p| p.bytes),
            StashKind::Text(t) => t.len() as u64,
            _ => 0,
        }
    }
    fn is_image(&self) -> bool {
        matches!(self.kind, StashKind::Image(_))
    }
}

/// Is this file a picture, by its name?
pub fn is_picture(path: &str) -> bool {
    let end = path.rsplit(['\\', '/']).next().and_then(|n| n.rsplit_once('.')).map(|(_, e)| e.to_ascii_lowercase());
    matches!(end.as_deref(), Some("png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "tif" | "tiff" | "heic" | "avif" | "ico"))
}

/// Did a picture on the clipboard come from a program that takes screenshots? Windows does some of it
/// through helpers; for those `keys` counts, the seconds since the keys for a screenshot were pressed.
pub fn is_shot(program: &str, keys: Option<u64>) -> bool {
    let p = program.rsplit(['\\', '/']).next().unwrap_or("").to_ascii_lowercase();
    let p = p.strip_suffix(".exe").unwrap_or(&p);
    const TAKERS: [&str; 16] = [
        "snippingtool",
        "screenclippinghost",
        "screensketch",
        "sharex",
        "greenshot",
        "lightshot",
        "flameshot",
        "picpick",
        "snagit",
        "snipaste",
        "pixpin",
        "ksnip",
        "gyazo",
        "monosnap",
        "fscapture",
        "winsnap",
    ];
    const HELPERS: [&str; 7] = ["", "explorer", "csrss", "svchost", "dllhost", "shellexperiencehost", "applicationframehost"];
    TAKERS.iter().any(|t| p.starts_with(t)) || HELPERS.contains(&p) && keys.is_some_and(|s| s <= 60)
}

#[derive(Clone, Debug, Default)]
pub struct Stash {
    pub items: Vec<StashItem>,
    next: u64,
}

impl Serialize for Stash {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Raw<'a> {
            items: Vec<&'a StashItem>,
            next: u64,
        }
        // Sensitive and expiring ephemeral items MUST NEVER persist to stash.json.
        let items: Vec<&StashItem> = self.items.iter().filter(|i| !i.sensitive && i.expires_at.is_none()).collect();
        Raw { items, next: self.next }.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Stash {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize, Default)]
        #[serde(default)]
        struct Raw {
            items: Vec<StashItem>,
            next: u64,
        }
        let mut raw = Raw::deserialize(deserializer)?;
        let mut max_id = 0u64;
        for item in &mut raw.items {
            max_id = max_id.max(item.id);
            item.hydrate();
        }
        Ok(Self { items: raw.items, next: raw.next.max(max_id) })
    }
}

impl Stash {
    /// How many are kept, not counting pinned ones: pictures, and everything else.
    pub const PICTURES: usize = 60;
    pub const OTHERS: usize = 150;
    pub const SENSITIVE_TTL_SECS: i64 = 60;
    /// How much all of them may take.
    const PICTURE_BYTES: u64 = 400_000_000;
    const TEXT_BYTES: u64 = 1_500_000;

    /// Re-hydrates all cached search blobs (e.g. after a UI language switch).
    pub fn hydrate_all(&mut self) {
        for item in &mut self.items {
            item.hydrate();
        }
    }

    pub fn add(&mut self, kind: StashKind, at: i64, picture: Option<Picture>) -> Vec<String> {
        self.push(kind, at, picture)
    }

    pub fn pin(&mut self, id: u64, pinned: bool) -> bool {
        let Some(item) = self.items.iter_mut().find(|i| i.id == id) else {
            return false;
        };
        if item.sensitive || item.expires_at.is_some() {
            return false;
        }
        item.pinned = pinned;
        item.hydrate();
        true
    }

    pub fn set_folder(&mut self, id: u64, folder: Option<String>) -> bool {
        let Some(item) = self.items.iter_mut().find(|i| i.id == id) else {
            return false;
        };
        let clean = folder.map(|f| f.trim().to_string()).filter(|f| !f.is_empty());
        item.folder = clean;
        item.hydrate();
        true
    }

    pub fn folders(&self) -> Vec<String> {
        let mut out: Vec<String> = self.items.iter().filter_map(|i| i.folder.clone()).collect();
        out.sort();
        out.dedup();
        out
    }

    pub fn reveal(&mut self, id: u64, revealed: bool) -> bool {
        let Some(item) = self.items.iter_mut().find(|i| i.id == id) else {
            return false;
        };
        item.revealed = revealed;
        true
    }

    pub fn sweep_expired(&mut self, now: i64) -> Vec<String> {
        let (gone, keep) = std::mem::take(&mut self.items).into_iter().partition(|i| i.expires_at.is_some_and(|exp| now >= exp));
        self.items = keep;
        images(&gone)
    }

    /// The same thing copied again moves up. Returns image files that fell out.
    pub fn push(&mut self, kind: StashKind, at: i64, picture: Option<Picture>) -> Vec<String> {
        self.push_with_privacy(kind, at, picture, false)
    }

    /// Inserts an item while marking clipboard-privacy or OTP/password secrets as ephemeral (60s TTL, never saved).
    pub fn push_with_privacy(&mut self, kind: StashKind, at: i64, picture: Option<Picture>, privacy_flag: bool) -> Vec<String> {
        let max_id = self.items.iter().map(|i| i.id).max().unwrap_or(0);
        if self.next < max_id {
            self.next = max_id;
        }
        let is_sensitive = privacy_flag || matches!(&kind, StashKind::Text(t) if looks_sensitive(t));
        let mut new = match self.items.iter().position(|x| x.kind == kind) {
            Some(i) => self.items.remove(i),
            None => {
                self.next += 1;
                StashItem { id: self.next, at, pinned: false, kind, picture: None, folder: None, sensitive: false, expires_at: None, revealed: false, folded: String::new() }
            }
        };
        new.at = at;
        if is_sensitive || new.sensitive {
            new.sensitive = true;
            new.expires_at = Some(at + Self::SENSITIVE_TTL_SECS);
            new.pinned = false;
            new.revealed = false;
        }
        if let Some(p) = picture {
            new.picture = Some(Picture { shot: p.shot || new.shot(), ..p });
        }
        new.hydrate();
        let image = new.is_image();
        self.items.insert(0, new);
        self.trim(image)
    }
    /// Let go of the oldest ones of a kind while there are too many. The newest always stays.
    fn trim(&mut self, image: bool) -> Vec<String> {
        let (most, bytes) = if image { (Self::PICTURES, Self::PICTURE_BYTES) } else { (Self::OTHERS, Self::TEXT_BYTES) };
        let mut count = 0usize;
        let mut sum = 0u64;
        let mut capped = false;
        let mut kept = Vec::with_capacity(self.items.len());
        let mut gone = Vec::new();
        for item in self.items.drain(..) {
            if item.pinned || item.is_image() != image {
                kept.push(item);
                continue;
            }
            let w = item.weight();
            if count == 0 || (!capped && count < most && sum.saturating_add(w) <= bytes) {
                count += 1;
                sum = sum.saturating_add(w);
                kept.push(item);
            } else {
                capped = true;
                gone.push(item);
            }
        }
        self.items = kept;
        // Preserve oldest-first order for dropped image filenames.
        gone.reverse();
        images(&gone)
    }
    pub fn get(&self, id: u64) -> Option<&StashItem> {
        self.items.iter().find(|i| i.id == id)
    }
    pub fn remove(&mut self, id: u64) -> Vec<String> {
        let (gone, keep) = std::mem::take(&mut self.items).into_iter().partition(|i| i.id == id);
        self.items = keep;
        images(&gone)
    }
    /// Pinned things survive.
    pub fn clear(&mut self) -> Vec<String> {
        let (keep, gone) = std::mem::take(&mut self.items).into_iter().partition(|i| i.pinned);
        self.items = keep;
        images(&gone)
    }
    /// What fits a query, pinned ones first, then the newest. Every word has to be in there somewhere.
    pub fn find(&self, query: &str, sort: Sort) -> Vec<u64> {
        self.find_in_folder(query, sort, None)
    }

    pub fn find_in_folder(&self, query: &str, sort: Sort, folder: Option<&str>) -> Vec<u64> {
        let folded_query = fold_str(query);
        let words: Vec<&str> = folded_query.split_whitespace().collect();
        let mut pinned_ids = Vec::new();
        let mut other_ids = Vec::new();
        for item in &self.items {
            if !item.is(sort) {
                continue;
            }
            if let Some(f) = folder {
                if item.folder.as_deref() != Some(f) {
                    continue;
                }
            }
            if !words.is_empty() {
                let hay = item.words();
                if !words.iter().all(|w| hay.contains(w)) {
                    continue;
                }
            }
            if item.pinned {
                pinned_ids.push(item.id);
            } else {
                other_ids.push(item.id);
            }
        }
        pinned_ids.extend(other_ids);
        pinned_ids
    }
}

fn images(v: &[StashItem]) -> Vec<String> {
    v.iter()
        .filter_map(|i| match &i.kind {
            StashKind::Image(f) => Some(f.clone()),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_flight_per_capture_not_one_per_clipboard_message() {
        let mut offers = ShotOffers::default();
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        assert!(!offers.recent(now));
        assert!(offers.accept(1, now));
        assert!(!offers.accept(1, at(140)));
        assert!(!offers.accept(1, at(600)));
        assert!(offers.accept(2, at(610)));
        assert!(!offers.accept(2, at(700)));
        assert!(offers.accept(2, at(1910)));
        assert!(offers.recent(at(1920)));
        assert!(!offers.recent(at(6910)));
    }

    fn text(t: &str) -> StashKind {
        StashKind::Text(t.into())
    }
    fn image(n: impl std::fmt::Display) -> StashKind {
        StashKind::Image(format!("{n}.png"))
    }
    const SHOT: Picture = Picture { w: 8, h: 6, bytes: 900, shot: true };

    #[test]
    fn moves_up_and_forgets() {
        let mut s = Stash::default();
        for i in 0..Stash::OTHERS {
            assert!(s.push(text(&format!("{i}")), 2, None).is_empty());
        }
        let id = s.items[5].id;
        let again = s.items[5].kind.clone();
        s.push(again, 3, None);
        assert_eq!((s.items.len(), s.items[0].id, s.items[0].at), (Stash::OTHERS, id, 3), "the same thing, higher up");
        s.push(text("one more"), 4, None);
        assert_eq!((s.items.len(), s.items.iter().any(|i| i.kind == text("0"))), (Stash::OTHERS, false));
        s.items[0].pinned = true;
        s.clear();
        assert_eq!(s.items.len(), 1);
    }
    #[test]
    fn texts_do_not_push_pictures_out() {
        let mut s = Stash::default();
        s.push(image("a"), 1, Some(SHOT));
        for i in 0..Stash::OTHERS + 5 {
            assert!(s.push(text(&format!("{i}")), 2, None).is_empty());
        }
        let gone: Vec<_> = (0..Stash::PICTURES).flat_map(|i| s.push(image(i), 3, Some(SHOT))).collect();
        assert_eq!(gone, ["a.png"]);
    }
    #[test]
    fn big_pictures_make_room() {
        let big = Some(Picture { bytes: Stash::PICTURE_BYTES / 2, ..SHOT });
        let mut s = Stash::default();
        assert!(s.push(image(1), 1, big).is_empty() && s.push(image(2), 2, big).is_empty());
        s.items[1].pinned = true;
        assert!(s.push(image(3), 3, big).is_empty(), "what is pinned does not count");
        assert_eq!(s.push(image(4), 4, big), ["2.png"]);
        assert_eq!(s.push(image(5), 5, Some(Picture { bytes: Stash::PICTURE_BYTES * 2, ..SHOT })), ["3.png", "4.png"], "the newest stays, whatever it weighs");
    }
    #[test]
    fn a_picture_stays_a_screenshot() {
        let mut s = Stash::default();
        s.push(image(1), 1, Some(SHOT));
        s.push(image(1), 2, Some(Picture { shot: false, ..SHOT }));
        s.push(image(1), 3, None);
        assert_eq!((s.items.len(), s.items[0].picture), (1, Some(SHOT)));
    }
    #[test]
    fn finds() {
        let mut s = Stash::default();
        s.push(text("Zażółć gęślą jaźń"), 1, None);
        s.push(image(1), 2, Some(SHOT));
        s.push(image(2), 3, Some(Picture { shot: false, ..SHOT }));
        s.push(StashKind::Files(vec![r"C:\Trip\Beach.JPG".into(), r"C:\Trip\plan.pdf".into()]), 4, None);
        s.push(text("https://example.com/plan"), 5, None);
        s.items[4].pinned = true;
        let all: Vec<u64> = s.find("", Sort::All);
        assert_eq!(all, [1, 5, 4, 3, 2], "pinned first, then the newest");
        assert_eq!(s.find("gesla ZAZ", Sort::All), [1]);
        assert_eq!(s.find("screenshot", Sort::All), [2]);
        assert_eq!(s.find("picture", Sort::All), [4, 3, 2]);
        assert_eq!(s.find("plan", Sort::All), [5, 4]);
        assert_eq!(s.find("plan", Sort::Files), [4]);
        assert_eq!(s.find("", Sort::Pictures), [4, 3, 2]);
        assert_eq!(s.find("", Sort::Texts), [1, 5]);
        assert!(s.find("plan nothing", Sort::All).is_empty());
    }
    #[test]
    fn knows_what_it_is() {
        let of = |k| StashItem { id: 1, at: 0, pinned: false, kind: k, picture: None, folder: None, sensitive: false, expires_at: None, revealed: false, folded: String::new() };
        assert_eq!(of(text(" https://a.example/x \n")).link(), Some("https://a.example/x"));
        assert_eq!(of(text("see https://a.example/x")).link(), None);
        assert!(of(text("#7aa2f7")).color().is_some() && of(text("#7aa2f")).color().is_none() && of(text("#general")).color().is_none());
        assert_eq!(of(text("  one\r\n\ttwo  ")).line(), "one two");
        assert_eq!(of(StashKind::Files(vec!["a.txt".into(), "b.png".into()])).face(), Some("b.png"));
        assert!(is_picture(r"C:\a.b\c.PnG") && !is_picture(r"C:\a.png\c") && !is_picture("png"));
    }
    #[test]
    fn screenshots() {
        for (program, keys, is) in [
            (r"C:\Program Files\WindowsApps\Microsoft.ScreenSketch\SnippingTool\SnippingTool.exe", None, true),
            ("ShareX.exe", None, true),
            (r"C:\Windows\explorer.exe", Some(3), true),
            ("", Some(60), true),
            ("", Some(61), false),
            ("", None, false),
            // Someone pressed the keys, gave up, and copied a picture from a page.
            ("msedge.exe", Some(5), false),
        ] {
            assert_eq!(is_shot(program, keys), is, "{program}");
        }
    }
    #[test]
    fn reads_what_older_versions_wrote() {
        let mut s: Stash = serde_json::from_str(r#"{"items":[{"id":7,"at":5,"pinned":true,"kind":{"Image":"x.png"}}],"next":2}"#).unwrap();
        assert_eq!((s.items[0].picture, s.items[0].pinned), (None, true));
        assert!(!serde_json::to_string(&s).unwrap().contains("picture"));
        s.push(text("new"), 6, None);
        assert_ne!(s.items[0].id, s.items[1].id);
        assert!(s.items[0].id >= 8);
        assert!(!s.items[0].folded.is_empty());
        assert!(!s.items[1].folded.is_empty());
    }

    #[test]
    fn hydrates_pins_and_trims_linearly() {
        let mut s = Stash::default();
        for i in 0..1000 {
            s.add(text(&format!("item {i} żółć")), i as i64, None);
        }
        assert_eq!(s.items.len(), Stash::OTHERS);
        let top_id = s.items[0].id;
        assert!(s.pin(top_id, true));
        assert!(s.items[0].pinned);
        assert_eq!(s.find("zolc 999", Sort::All), [top_id]);
    }

    #[test]
    fn transforms_sensitive_exclusion_expiry_and_folders() {
        assert_eq!(transform_text("  hello \r\n\t world  ", Transform::TrimFlatten), "hello world");
        assert_eq!(transform_text("{\"a\":1,\"b\":2}", Transform::PrettyJson), "{\n  \"a\": 1,\n  \"b\": 2\n}");
        assert_eq!(transform_text("visit https://sheen.dev and http://example.org/x.", Transform::ExtractUrls), "https://sheen.dev\nhttp://example.org/x");
        assert_eq!(transform_text("hello", Transform::UpperLower), "HELLO");
        assert_eq!(transform_text("HELLO", Transform::UpperLower), "hello");

        assert!(looks_sensitive("482910"));
        assert!(looks_sensitive("482-910"));
        assert!(looks_sensitive("ghp_1234567890abcdefABCDEF"));
        assert!(looks_sensitive("xK9#mP2$vL8@qR4!"));
        assert!(!looks_sensitive("https://example.com/plan"));
        assert!(!looks_sensitive("#7aa2f7"));
        assert!(!looks_sensitive("hello world"));

        let mut s = Stash::default();
        s.push(text("keep me"), 100, None);
        let keep_id = s.items[0].id;
        s.set_folder(keep_id, Some("Work".into()));
        assert_eq!(s.folders(), vec!["Work".to_string()]);
        assert_eq!(s.find_in_folder("", Sort::All, Some("Work")), vec![keep_id]);

        s.push_with_privacy(text("my-secret-password"), 100, None, true);
        let sec_id = s.items[0].id;
        assert!(s.items[0].sensitive);
        assert_eq!(s.items[0].display_preview(), "••••••••");
        assert!(s.reveal(sec_id, true));
        assert_eq!(s.items[0].display_preview(), "my-secret-password");

        // Serialization MUST omit sensitive/expiring items.
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains("keep me"));
        assert!(!json.contains("my-secret-password"));

        // Sweep removes expired items at t >= 160.
        s.sweep_expired(159);
        assert!(s.get(sec_id).is_some());
        s.sweep_expired(160);
        assert!(s.get(sec_id).is_none());
    }

    #[test]
    fn transform_all_and_labels() {
        assert_eq!(Transform::ALL.len(), 10);
        for t in Transform::ALL {
            assert!(!t.label().is_empty());
        }
        assert_eq!(Transform::MinifyJson.label(), "Minify JSON");
        assert_eq!(Transform::DecodeJwt.label(), "Decode JWT");
        assert_eq!(Transform::Base64Decode.label(), "Base64 decode");
        assert_eq!(Transform::CleanUrlTracking.label(), "Clean URL tracking");
        assert_eq!(Transform::CaseCycle.label(), "Cycle case");
    }

    #[test]
    fn minify_json_and_invalid_passthrough() {
        let pretty = "{\n  \"name\": \"Sheen\",\n  \"ver\": 2,\n  \"items\": [1, 2, 3]\n}";
        assert_eq!(transform_text(pretty, Transform::MinifyJson), "{\"name\":\"Sheen\",\"ver\":2,\"items\":[1,2,3]}");
        assert_eq!(transform_text("not json at all", Transform::MinifyJson), "not json at all");
    }

    #[test]
    fn base64_decode_standard_url_safe_and_edge_cases() {
        // Standard padded & unpadded
        assert_eq!(transform_text("SGVsbG8sIFNoZWVuIQ==", Transform::Base64Decode), "Hello, Sheen!");
        assert_eq!(transform_text("SGVsbG8sIFNoZWVuIQ", Transform::Base64Decode), "Hello, Sheen!");
        // Multi-line MIME base64
        assert_eq!(transform_text("SGVs\nbG8=", Transform::Base64Decode), "Hello");
        // URL-safe alphabet (- and _) encoding UTF-8 with bytes > 0xFB (`~` / `>` / `?`)
        // ">>>???" -> Pj4+Pz8/ (std) or Pj4-Pz8_ (url)
        assert_eq!(transform_text("Pj4-Pz8_", Transform::Base64Decode), ">>>???");
        assert_eq!(transform_text("Pj4+Pz8/", Transform::Base64Decode), ">>>???");
        // Invalid characters, bad length (rem==1), bad padding, or non-UTF8 fall back unchanged
        assert_eq!(transform_text("not!base64@", Transform::Base64Decode), "not!base64@");
        assert_eq!(transform_text("A", Transform::Base64Decode), "A");
        assert_eq!(transform_text("SG=VsbG8=", Transform::Base64Decode), "SG=VsbG8=");
        // 0xFF 0xFE is invalid UTF-8 -> "/+4="
        assert_eq!(transform_text("/+4=", Transform::Base64Decode), "/+4=");
        assert_eq!(transform_text("", Transform::Base64Decode), "");
    }

    #[test]
    fn decode_jwt_with_exp_and_bearer_prefix() {
        // header: {"alg":"HS256","typ":"JWT"} -> eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9
        // payload: {"sub":"42","name":"Ada","exp":1798459200} -> eyJzdWIiOiI0MiIsIm5hbWUiOiJBZGEiLCJleHAiOjE3OTg0NTkyMDB9
        // 1798459200 = 2026-12-28T12:00:00Z
        let token = "Bearer eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiI0MiIsIm5hbWUiOiJBZGEiLCJleHAiOjE3OTg0NTkyMDB9.sig_ignored";
        let decoded = transform_text(token, Transform::DecodeJwt);
        let parsed: serde_json::Value = serde_json::from_str(&decoded).unwrap();
        assert_eq!(parsed["header"]["alg"], "HS256");
        assert_eq!(parsed["payload"]["sub"], "42");
        assert_eq!(parsed["payload"]["name"], "Ada");
        assert_eq!(parsed["exp_utc"], "2026-12-28T12:00:00Z");

        // Non-JWT falls back unchanged
        assert_eq!(transform_text("just.two", Transform::DecodeJwt), "just.two");
        assert_eq!(transform_text("not_a_jwt", Transform::DecodeJwt), "not_a_jwt");
        assert_eq!(transform_text("a.b.c.d", Transform::DecodeJwt), "a.b.c.d");
        // Valid base64 JSON scalars (not objects) must not decode as JWT
        assert_eq!(transform_text("MTIz.NDU2.Nzg5", Transform::DecodeJwt), "MTIz.NDU2.Nzg5");
    }

    #[test]
    fn clean_url_tracking_preserves_params_and_fragment() {
        let dirty = "https://example.com/post?id=42&utm_source=newsletter&utm_medium=email&fbclid=abc&gclid=xyz&si=123&igshid=99&mc_cid=1&mc_eid=2&ref_src=tw&page=3#comments";
        assert_eq!(transform_text(dirty, Transform::CleanUrlTracking), "https://example.com/post?id=42&page=3#comments");

        // All params stripped removes `?` while keeping `#fragment`
        let all_tracking = "https://youtu.be/abc123?si=trackme&UTM_CAMPAIGN=promo#t=42";
        assert_eq!(transform_text(all_tracking, Transform::CleanUrlTracking), "https://youtu.be/abc123#t=42");

        // Multi-line URLs
        let multi = "https://a.test/?utm_source=x&q=1\nhttps://b.test/p?fbclid=z";
        assert_eq!(transform_text(multi, Transform::CleanUrlTracking), "https://a.test/?q=1\nhttps://b.test/p");

        // Plain non-URL text stays intact
        assert_eq!(transform_text("hello world?utm_source=x", Transform::CleanUrlTracking), "hello world?utm_source=x");
    }

    #[test]
    fn case_cycle_full_loop_and_edge_cases() {
        let s0 = "hello_world_test";
        let s1 = transform_text(s0, Transform::CaseCycle);
        assert_eq!(s1, "helloWorldTest");
        let s2 = transform_text(&s1, Transform::CaseCycle);
        assert_eq!(s2, "Hello World Test");
        let s3 = transform_text(&s2, Transform::CaseCycle);
        assert_eq!(s3, "hello-world-test");
        let s4 = transform_text(&s3, Transform::CaseCycle);
        assert_eq!(s4, "hello_world_test");

        // Acronyms & PascalCase
        assert_eq!(transform_text("HTTPServer", Transform::CaseCycle), "http_server");
        assert_eq!(transform_text("plain lower words", Transform::CaseCycle), "Plain Lower Words");

        // Single word & empty
        assert_eq!(transform_text("hello", Transform::CaseCycle), "Hello");
        assert_eq!(transform_text("Hello", Transform::CaseCycle), "hello");
        assert_eq!(transform_text("", Transform::CaseCycle), "");
    }
}
