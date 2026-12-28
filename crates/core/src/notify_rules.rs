//! Notification stacking, keyword VIP/mute rules, snooze queue, and 24h archive.
use crate::config::NotifyRuleCfg;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

/// Maximum retained notifications in the 24-hour archive.
pub const MAX_HISTORY_ITEMS: usize = 200;

/// Retention horizon for archived notifications (24 hours in seconds).
pub const HISTORY_RETENTION_SECS: i64 = 24 * 60 * 60;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NoteEntry {
    pub id: u32,
    pub app: String,
    pub title: String,
    pub body: String,
    pub at_unix: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleAction {
    Allow,
    VipBreakDnd,
    Mute,
}

/// Linear-time iterative case-insensitive `*` wildcard matcher (safe against ReDoS/deep recursion).
fn glob_match_ci(pattern: &str, text: &str) -> bool {
    let pat: Vec<char> = pattern.to_lowercase().chars().collect();
    let txt: Vec<char> = text.to_lowercase().chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star_pi, mut star_ti) = (None, 0usize);

    while ti < txt.len() {
        if pi < pat.len() && pat[pi] == '*' {
            star_pi = Some(pi);
            star_ti = ti;
            pi += 1;
        } else if pi < pat.len() && pat[pi] == txt[ti] {
            pi += 1;
            ti += 1;
        } else if let Some(sp) = star_pi {
            pi = sp + 1;
            star_ti += 1;
            ti = star_ti;
        } else {
            return false;
        }
    }
    while pi < pat.len() && pat[pi] == '*' {
        pi += 1;
    }
    pi == pat.len()
}

/// Matches `pattern` against `text` case-insensitively:
/// - If `pattern` contains `*`, performs full `*`-glob matching.
/// - Otherwise performs substring containment matching.
fn matches_pattern(pattern: &str, text: &str) -> bool {
    let pat = pattern.trim();
    if pat.is_empty() {
        return true;
    }
    if pat.contains('*') {
        glob_match_ci(pat, text)
    } else {
        text.to_lowercase().contains(&pat.to_lowercase())
    }
}

/// Evaluates user notification rules against a notification's app, title, and body.
///
/// Matching semantics:
/// - Rules with neither `vip` nor `mute`, or with both `app` and `keyword` blank, are ignored.
/// - Non-empty `app` matches `app` (case-insensitive substring, or `*` glob if `*` is present).
/// - Non-empty `keyword` matches either `title` or `body` (case-insensitive substring or `*` glob).
/// - When both `app` and `keyword` are set, both must match.
///
/// Precedence (deterministic):
/// 1. If **any** matching rule has `vip == true`, returns [`RuleAction::VipBreakDnd`] (VIP beats Mute).
/// 2. Otherwise, if **any** matching rule has `mute == true`, returns [`RuleAction::Mute`].
/// 3. Otherwise, returns [`RuleAction::Allow`].
pub fn evaluate_rules(rules: &[NotifyRuleCfg], app: &str, title: &str, body: &str) -> RuleAction {
    let mut muted = false;
    for rule in rules {
        if !rule.vip && !rule.mute {
            continue;
        }
        let app_pat = rule.app.trim();
        let kw_pat = rule.keyword.trim();
        if app_pat.is_empty() && kw_pat.is_empty() {
            continue;
        }
        let app_ok = app_pat.is_empty() || matches_pattern(app_pat, app);
        if !app_ok {
            continue;
        }
        let kw_ok = kw_pat.is_empty() || matches_pattern(kw_pat, title) || matches_pattern(kw_pat, body);
        if !kw_ok {
            continue;
        }
        if rule.vip {
            return RuleAction::VipBreakDnd;
        }
        if rule.mute {
            muted = true;
        }
    }
    if muted {
        RuleAction::Mute
    } else {
        RuleAction::Allow
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppStack {
    pub app: String,
    pub ids: Vec<u32>,
    pub latest_at: i64,
}

/// Groups notifications into per-app stacks ordered newest stack first.
///
/// Within each stack, notification IDs are ordered newest first (`at_unix` descending).
/// App names are grouped case-insensitively while retaining the display name of the newest entry.
pub fn group_stacks(notes: &[NoteEntry]) -> Vec<AppStack> {
    let mut ordered: Vec<&NoteEntry> = notes.iter().collect();
    ordered.sort_by(|a, b| b.at_unix.cmp(&a.at_unix).then_with(|| b.id.cmp(&a.id)));

    let mut stacks: Vec<AppStack> = Vec::new();
    let mut by_key: HashMap<String, usize> = HashMap::new();

    for note in ordered {
        let key = note.app.trim().to_lowercase();
        if let Some(&idx) = by_key.get(&key) {
            stacks[idx].ids.push(note.id);
            if note.at_unix > stacks[idx].latest_at {
                stacks[idx].latest_at = note.at_unix;
            }
        } else {
            let idx = stacks.len();
            by_key.insert(key, idx);
            stacks.push(AppStack { app: note.app.clone(), ids: vec![note.id], latest_at: note.at_unix });
        }
    }

    stacks.sort_by(|a, b| b.latest_at.cmp(&a.latest_at).then_with(|| a.app.to_lowercase().cmp(&b.app.to_lowercase())));
    stacks
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SnoozedNote {
    pub entry: NoteEntry,
    pub wake_unix: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotifyHistory {
    pub items: Vec<NoteEntry>,
    pub snoozed: Vec<SnoozedNote>,
}

impl NotifyHistory {
    /// Loads history from JSON on disk (falling back to empty default on error).
    pub fn load(path: &Path) -> Self {
        crate::store::load(path)
    }

    /// Atomically persists history as pretty JSON.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        crate::store::save(path, self)
    }

    /// Serializes history to pretty JSON.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Deserializes history from JSON.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    /// Prunes entries older than 24 hours relative to `now_unix` and enforces the 200-item cap.
    pub fn prune(&mut self, now_unix: i64) {
        let cutoff = now_unix.saturating_sub(HISTORY_RETENTION_SECS);
        self.items.retain(|item| item.at_unix >= cutoff);
        self.items.sort_by(|a, b| b.at_unix.cmp(&a.at_unix).then_with(|| b.id.cmp(&a.id)));
        self.items.truncate(MAX_HISTORY_ITEMS);
    }

    /// Records a notification in the 24-hour archive, deduplicating matching non-zero IDs,
    /// pruning entries older than 24 hours relative to the newest timestamp, and capping at 200 items.
    pub fn push(&mut self, entry: NoteEntry) {
        if entry.id != 0 {
            if let Some(pos) = self.items.iter().position(|e| e.id == entry.id) {
                self.items[pos] = entry;
            } else {
                self.items.push(entry);
            }
        } else {
            self.items.push(entry);
        }
        let ref_now = self.items.iter().map(|i| i.at_unix).max().unwrap_or(0);
        self.prune(ref_now);
    }

    /// Searches archived notifications case-insensitively across `app`, `title`, and `body`.
    /// All whitespace-separated query tokens must match.
    pub fn search(&self, query: &str) -> Vec<&NoteEntry> {
        let terms: Vec<String> = query.split_whitespace().map(|t| t.to_lowercase()).collect();
        if terms.is_empty() {
            return self.items.iter().collect();
        }
        self.items
            .iter()
            .filter(|n| {
                let app = n.app.to_lowercase();
                let title = n.title.to_lowercase();
                let body = n.body.to_lowercase();
                terms.iter().all(|t| app.contains(t) || title.contains(t) || body.contains(t))
            })
            .collect()
    }

    /// Schedules a notification to wake at `wake_unix` (replacing any existing snooze with the same non-zero ID).
    pub fn snooze(&mut self, entry: NoteEntry, wake_unix: i64) {
        if entry.id != 0 {
            self.snoozed.retain(|s| s.entry.id != entry.id);
        }
        self.snoozed.push(SnoozedNote { entry, wake_unix });
        self.snoozed.sort_by(|a, b| a.wake_unix.cmp(&b.wake_unix).then_with(|| a.entry.id.cmp(&b.entry.id)));
    }

    /// Removes and returns all snoozed notifications due at or before `now_unix`.
    pub fn take_due(&mut self, now_unix: i64) -> Vec<NoteEntry> {
        let mut due = Vec::new();
        let mut keep = Vec::with_capacity(self.snoozed.len());
        for s in self.snoozed.drain(..) {
            if s.wake_unix <= now_unix {
                due.push(s.entry);
            } else {
                keep.push(s);
            }
        }
        self.snoozed = keep;
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(id: u32, app: &str, title: &str, body: &str, at_unix: i64) -> NoteEntry {
        NoteEntry { id, app: app.into(), title: title.into(), body: body.into(), at_unix }
    }

    #[test]
    fn evaluate_rules_substring_glob_and_vip_beats_mute() {
        let rules = vec![
            NotifyRuleCfg { app: "Discord".into(), keyword: "".into(), vip: false, mute: true },
            NotifyRuleCfg { app: "Discord".into(), keyword: "*urgent*".into(), vip: true, mute: false },
            NotifyRuleCfg { app: "Slack*".into(), keyword: "deploy*failed".into(), vip: true, mute: false },
            NotifyRuleCfg { app: "".into(), keyword: "newsletter".into(), vip: false, mute: true },
            // Blank / inert rules must not match anything.
            NotifyRuleCfg::default(),
            NotifyRuleCfg { app: "Mail".into(), keyword: "".into(), vip: false, mute: false },
        ];

        assert_eq!(evaluate_rules(&rules, "Discord", "General", "hello world"), RuleAction::Mute);
        assert_eq!(evaluate_rules(&rules, "Discord", "General", "URGENT: prod outage"), RuleAction::VipBreakDnd);
        assert_eq!(evaluate_rules(&rules, "Slack Desktop", "Deploy #42 failed", "check logs"), RuleAction::VipBreakDnd);
        assert_eq!(evaluate_rules(&rules, "Mail", "Weekly Newsletter", "deals"), RuleAction::Mute);
        assert_eq!(evaluate_rules(&rules, "Mail", "Receipt", "order #9"), RuleAction::Allow);
    }

    #[test]
    fn glob_handles_adversarial_stars_without_backtracking_hang() {
        let pattern = "*a*a*a*a*a*a*a*a*a*a*a*a*a*a*b";
        let text = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaac";
        assert!(!glob_match_ci(pattern, text));
        assert!(glob_match_ci("pre*mid*suf", "PRE_123_MID_456_SUF"));
        assert!(!glob_match_ci("pre*suf", "xpre_suf"));
    }

    #[test]
    fn group_stacks_orders_newest_stack_and_newest_ids_first() {
        let notes = vec![note(1, "Slack", "old", "", 100), note(2, "Discord", "mid", "", 200), note(3, "slack", "newest", "", 300), note(4, "Discord", "earlier", "", 150)];
        let stacks = group_stacks(&notes);
        assert_eq!(stacks.len(), 2);
        assert_eq!(stacks[0].app, "slack");
        assert_eq!(stacks[0].ids, vec![3, 1]);
        assert_eq!(stacks[0].latest_at, 300);
        assert_eq!(stacks[1].app, "Discord");
        assert_eq!(stacks[1].ids, vec![2, 4]);
        assert_eq!(stacks[1].latest_at, 200);
    }

    #[test]
    fn history_prunes_24h_caps_200_searches_snoozes_and_roundtrips_json() {
        let mut hist = NotifyHistory::default();
        let base = 1_700_000_000i64;

        // Entry older than 24h gets pruned when newer notification arrives.
        hist.push(note(1, "Mail", "Stale", "old news", base - HISTORY_RETENTION_SECS - 10));
        hist.push(note(2, "Mail", "Fresh", "invoice paid", base));
        assert_eq!(hist.items.len(), 1);
        assert_eq!(hist.items[0].id, 2);

        // Push 220 recent entries -> capped at 200 newest.
        for i in 10..230u32 {
            hist.push(note(i, "Chat", &format!("Msg {i}"), "hello", base + i as i64));
        }
        assert_eq!(hist.items.len(), MAX_HISTORY_ITEMS);
        assert_eq!(hist.items[0].id, 229);
        assert_eq!(hist.items[MAX_HISTORY_ITEMS - 1].id, 30);

        // Search across app + title + body (multi-word, case-insensitive).
        let hits = hist.search("chat 225");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, 225);

        // Snooze queue wakeups.
        hist.snooze(note(500, "Calendar", "Standup", "Join call", base), base + 900);
        hist.snooze(note(501, "Mail", "Follow up", "Reply", base), base + 3600);
        assert!(hist.take_due(base + 899).is_empty());
        let due = hist.take_due(base + 900);
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].id, 500);
        assert_eq!(hist.snoozed.len(), 1);

        // JSON round-trip.
        let json = hist.to_json().unwrap();
        let back = NotifyHistory::from_json(&json).unwrap();
        assert_eq!(back, hist);

        // Explicit prune against far future drops everything older than 24h.
        hist.prune(base + HISTORY_RETENTION_SECS + 10_000);
        assert!(hist.items.is_empty());
    }
}
