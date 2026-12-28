//! Snippet library, template expansion engine, and rolling keystroke trigger ring.
use crate::date::{Date, DAY};
use crate::search::{fold_str, score};
use serde::{Deserialize, Serialize};
use std::path::Path;

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Snippet {
    pub trigger: String,
    pub title: String,
    pub body: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl Default for Snippet {
    fn default() -> Self {
        Self { trigger: String::new(), title: String::new(), body: String::new(), enabled: true }
    }
}

impl Snippet {
    pub fn expand(&self, clip: &str, local_unix: i64) -> Expanded {
        let mut exp = expand_template(&self.body, clip, local_unix);
        exp.backspaces = self.trigger.chars().count();
        exp
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SnippetStore {
    pub items: Vec<Snippet>,
}

impl SnippetStore {
    pub fn load(path: &Path) -> Self {
        crate::store::load(path)
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        crate::store::save(path, self)
    }

    pub fn upsert(&mut self, snippet: Snippet) {
        if let Some(existing) = self.items.iter_mut().find(|s| s.trigger == snippet.trigger) {
            *existing = snippet;
        } else {
            self.items.push(snippet);
        }
    }

    pub fn remove(&mut self, trigger: &str) -> bool {
        let before = self.items.len();
        self.items.retain(|s| s.trigger != trigger);
        self.items.len() != before
    }

    /// Finds an enabled snippet matching `trigger` (exact match first, then case-insensitive fallback).
    pub fn find_trigger(&self, trigger: &str) -> Option<&Snippet> {
        if trigger.is_empty() {
            return None;
        }
        if let Some(exact) = self.items.iter().find(|s| s.enabled && s.trigger == trigger) {
            return Some(exact);
        }
        let target = trigger.to_lowercase();
        self.items.iter().find(|s| s.enabled && !s.trigger.is_empty() && s.trigger.to_lowercase() == target)
    }

    /// Searches enabled snippets for Start `;...` queries, returning highest-scoring matches first.
    pub fn search(&self, query: &str) -> Vec<&Snippet> {
        let q = query.trim();
        if q.is_empty() || q == ";" {
            return self.items.iter().filter(|s| s.enabled).collect();
        }
        let stripped = q.strip_prefix(';').unwrap_or(q).trim();
        let q_fold = fold_str(q);
        let stripped_fold = fold_str(stripped);

        let mut scored: Vec<(i32, usize, &Snippet)> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, s)| s.enabled)
            .filter_map(|(idx, s)| {
                let trig_fold = fold_str(&s.trigger);
                let mut best: Option<i32> = None;

                if trig_fold == q_fold || (!stripped_fold.is_empty() && trig_fold.trim_start_matches(';') == stripped_fold) {
                    best = best.max(Some(1400));
                } else if trig_fold.starts_with(&q_fold) || (!stripped_fold.is_empty() && trig_fold.trim_start_matches(';').starts_with(&stripped_fold)) {
                    best = best.max(Some(1100));
                }
                if let Some(sc) = score(q, &s.trigger) {
                    best = best.max(Some(sc + 200));
                }
                if !stripped.is_empty() {
                    if let Some(sc) = score(stripped, &s.trigger) {
                        best = best.max(Some(sc + 150));
                    }
                    if let Some(sc) = score(stripped, &s.title) {
                        best = best.max(Some(sc + 100));
                    }
                    if let Some(sc) = score(stripped, &s.body) {
                        best = best.max(Some(sc - 100));
                    }
                }
                best.map(|sc| (sc, idx, s))
            })
            .collect();

        scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        scored.into_iter().map(|(_, _, s)| s).collect()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Expanded {
    pub text: String,
    pub backspaces: usize,
    pub cursor_left: usize,
}

/// Expands dynamic snippet tokens in a single pass so pasted clipboard text is never re-expanded.
///
/// Supported tokens:
/// - `{date}`: `YYYY-MM-DD`
/// - `{time}`: `HH:MM`
/// - `{iso}`: `YYYY-MM-DDTHH:MM:SS`
/// - `{clip}`: clipboard text
/// - `{cursor}`: final caret placement (sets `cursor_left` to the number of cursor steps from the end)
pub fn expand_template(body: &str, clip: &str, local_unix: i64) -> Expanded {
    let date = Date::of(local_unix).key();
    let sec = local_unix.rem_euclid(DAY);
    let (hh, mm, ss) = (sec / 3600, (sec / 60) % 60, sec % 60);

    let mut out = String::with_capacity(body.len() + clip.len().min(64));
    let mut cursor_byte: Option<usize> = None;
    let mut rest = body;

    while let Some(brace) = rest.find('{') {
        out.push_str(&rest[..brace]);
        rest = &rest[brace..];
        if let Some(after) = rest.strip_prefix("{date}") {
            out.push_str(&date);
            rest = after;
        } else if let Some(after) = rest.strip_prefix("{time}") {
            use std::fmt::Write;
            let _ = write!(out, "{hh:02}:{mm:02}");
            rest = after;
        } else if let Some(after) = rest.strip_prefix("{iso}") {
            use std::fmt::Write;
            let _ = write!(out, "{date}T{hh:02}:{mm:02}:{ss:02}");
            rest = after;
        } else if let Some(after) = rest.strip_prefix("{clip}") {
            out.push_str(clip);
            rest = after;
        } else if let Some(after) = rest.strip_prefix("{cursor}") {
            if cursor_byte.is_none() {
                cursor_byte = Some(out.len());
            }
            rest = after;
        } else {
            out.push('{');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);

    let cursor_left = match cursor_byte {
        Some(pos) => count_cursor_steps(&out[pos..]),
        None => 0,
    };

    Expanded { text: out, backspaces: 0, cursor_left }
}

/// Counts Left-arrow caret steps over a suffix, treating CRLF pairs as a single step.
fn count_cursor_steps(suffix: &str) -> usize {
    let mut steps = 0usize;
    let mut chars = suffix.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\r' && chars.peek() == Some(&'\n') {
            continue;
        }
        steps += 1;
    }
    steps
}

/// Fixed-capacity 64-char stack ring buffer for zero-allocation keystroke trigger detection.
#[derive(Clone, Debug)]
pub struct TriggerRing {
    buf: [char; Self::CAP],
    head: usize,
    len: usize,
}

impl Default for TriggerRing {
    fn default() -> Self {
        Self::new()
    }
}

impl TriggerRing {
    pub const CAP: usize = 64;

    pub const fn new() -> Self {
        Self { buf: ['\0'; Self::CAP], head: 0, len: 0 }
    }

    pub fn push(&mut self, ch: char) {
        if ch == '\x08' {
            self.pop();
            return;
        }
        if self.len < Self::CAP {
            let idx = (self.head + self.len) % Self::CAP;
            self.buf[idx] = ch;
            self.len += 1;
        } else {
            self.buf[self.head] = ch;
            self.head = (self.head + 1) % Self::CAP;
        }
    }

    pub fn pop(&mut self) {
        if self.len > 0 {
            self.len -= 1;
        }
    }

    pub fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    fn get_from_end(&self, back_offset: usize) -> Option<char> {
        if back_offset >= self.len {
            return None;
        }
        let pos = self.len - 1 - back_offset;
        Some(self.buf[(self.head + pos) % Self::CAP])
    }

    /// Matches the longest enabled snippet trigger ending at the current ring position,
    /// requiring a word/delimiter boundary immediately before the trigger (or buffer start).
    pub fn match_snippet<'a>(&self, store: &'a SnippetStore) -> Option<&'a Snippet> {
        if self.len == 0 {
            return None;
        }
        let mut best: Option<(usize, &'a Snippet)> = None;
        for snippet in &store.items {
            if !snippet.enabled || snippet.trigger.is_empty() {
                continue;
            }
            let trig_len = snippet.trigger.chars().count();
            if trig_len == 0 || trig_len > self.len || trig_len > Self::CAP {
                continue;
            }
            if best.is_some_and(|(best_len, _)| trig_len <= best_len) {
                continue;
            }
            // Enforce word-boundary or start-of-buffer before the trigger so mid-word substrings
            // like `foo;email` or `show` (for `how`) never fire accidentally.
            if let Some(prev) = self.get_from_end(trig_len) {
                if prev.is_alphanumeric() || prev == '_' {
                    continue;
                }
            }
            let mut matched = true;
            for (back_idx, expected) in snippet.trigger.chars().rev().enumerate() {
                if self.get_from_end(back_idx) != Some(expected) {
                    matched = false;
                    break;
                }
            }
            if matched {
                best = Some((trig_len, snippet));
            }
        }
        best.map(|(_, s)| s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_store() -> SnippetStore {
        SnippetStore {
            items: vec![
                Snippet { trigger: ";email".into(), title: "Work Email".into(), body: "alex@sheen.dev".into(), enabled: true },
                Snippet { trigger: ";meet".into(), title: "Meeting Note".into(), body: "## Meeting {date} {time}\n- {cursor}\nRef: {clip}".into(), enabled: true },
                Snippet { trigger: ";off".into(), title: "Disabled".into(), body: "never".into(), enabled: false },
                Snippet { trigger: "omw".into(), title: "On my way".into(), body: "On my way!".into(), enabled: true },
                Snippet { trigger: ";sig".into(), title: "Signature".into(), body: "Best,\nAlex".into(), enabled: true },
                Snippet { trigger: "sig".into(), title: "Short sig".into(), body: "Alex".into(), enabled: true },
            ],
        }
    }

    #[test]
    fn expands_date_time_iso_clip_and_cursor_without_reexpanding_clip() {
        // 2026-12-28 09:05:07 local time
        let ts = Date::new(2026, 12, 28).at(9 * 60 + 5) + 7;
        let exp = expand_template("Date={date} Time={time} ISO={iso} Clip={clip}", "{date} {cursor}", ts);
        assert_eq!(exp.text, "Date=2026-12-28 Time=09:05 ISO=2026-12-28T09:05:07 Clip={date} {cursor}");
        assert_eq!(exp.cursor_left, 0);
        assert_eq!(exp.backspaces, 0);

        let with_cursor = expand_template("Hello {cursor}on {date}!", "", ts);
        assert_eq!(with_cursor.text, "Hello on 2026-12-28!");
        // "on 2026-12-28!" is 14 chars
        assert_eq!(with_cursor.cursor_left, 14);

        // Cursor at very start and very end, plus unknown braces preserved literally
        let at_start = expand_template("{cursor}abc{unknown}", "", ts);
        assert_eq!(at_start.text, "abc{unknown}");
        assert_eq!(at_start.cursor_left, "abc{unknown}".chars().count());

        let at_end = expand_template("done{cursor}", "", ts);
        assert_eq!(at_end.text, "done");
        assert_eq!(at_end.cursor_left, 0);

        // CRLF counts as 1 cursor move
        let crlf = expand_template("a{cursor}\r\nb", "", ts);
        assert_eq!(crlf.text, "a\r\nb");
        assert_eq!(crlf.cursor_left, 2);

        // Snippet::expand populates backspaces from trigger char count
        let snip = Snippet { trigger: ";zaż".into(), title: "PL".into(), body: "({cursor})".into(), enabled: true };
        let se = snip.expand("", ts);
        assert_eq!(se.text, "()");
        assert_eq!(se.backspaces, 4);
        assert_eq!(se.cursor_left, 1);
    }

    #[test]
    fn trigger_ring_boundaries_overflow_backspace_and_longest_match() {
        let store = sample_store();
        let mut ring = TriggerRing::new();

        // Start of buffer delimiter trigger
        for c in ";email".chars() {
            ring.push(c);
        }
        assert_eq!(ring.match_snippet(&store).map(|s| s.trigger.as_str()), Some(";email"));

        // Mid-word must NOT trigger (`foo;email` and `my_;email`)
        ring.clear();
        for c in "foo;email".chars() {
            ring.push(c);
        }
        assert_eq!(ring.match_snippet(&store), None);

        ring.clear();
        for c in "my_;email".chars() {
            ring.push(c);
        }
        assert_eq!(ring.match_snippet(&store), None);

        // Whitespace and punctuation boundaries DO trigger
        for prefix in ["hi ", "line\n", "(", "["] {
            ring.clear();
            for c in format!("{prefix};email").chars() {
                ring.push(c);
            }
            assert_eq!(ring.match_snippet(&store).map(|s| s.trigger.as_str()), Some(";email"), "prefix={prefix:?}");
        }

        // Disabled snippet never matches
        ring.clear();
        for c in ";off".chars() {
            ring.push(c);
        }
        assert_eq!(ring.match_snippet(&store), None);

        // Word trigger respects boundary ("show" does not trigger "omw", " omw" does)
        ring.clear();
        for c in "homw".chars() {
            ring.push(c);
        }
        assert_eq!(ring.match_snippet(&store), None);
        ring.push(' ');
        for c in "omw".chars() {
            ring.push(c);
        }
        assert_eq!(ring.match_snippet(&store).map(|s| s.trigger.as_str()), Some("omw"));

        // Longest trigger wins (";sig" over "sig")
        ring.clear();
        for c in " ;sig".chars() {
            ring.push(c);
        }
        assert_eq!(ring.match_snippet(&store).map(|s| s.trigger.as_str()), Some(";sig"));

        // Backspace edits ring cleanly and ring wraps past 64 chars without losing tail
        ring.clear();
        for _ in 0..80 {
            ring.push('x');
        }
        assert_eq!(ring.len(), TriggerRing::CAP);
        for c in " ;emaix\x08l".chars() {
            ring.push(c);
        }
        assert_eq!(ring.match_snippet(&store).map(|s| s.trigger.as_str()), Some(";email"));
    }

    #[test]
    fn store_search_find_and_atomic_json_round_trip() {
        let store = sample_store();
        assert_eq!(store.find_trigger(";email").map(|s| s.title.as_str()), Some("Work Email"));
        assert_eq!(store.find_trigger(";EMAIL").map(|s| s.title.as_str()), Some("Work Email"));
        assert_eq!(store.find_trigger(";off"), None);

        // Start `;` lists all enabled snippets
        assert_eq!(store.search(";").len(), 5);
        assert_eq!(store.search(";em").first().map(|s| s.trigger.as_str()), Some(";email"));
        assert_eq!(store.search(";meeting").first().map(|s| s.trigger.as_str()), Some(";meet"));

        let dir = std::env::temp_dir().join(format!("sheen-snippets-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("snippets.json");
        store.save(&path).unwrap();
        let loaded = SnippetStore::load(&path);
        assert_eq!(loaded, store);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
