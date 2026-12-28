//! Persistent per-process rules, runaway process guard, and foreground balance advisor.
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// Priority level 0..=5 matching Windows process priority classes:
/// `0 = Low (Idle)`, `1 = Below Normal`, `2 = Normal`, `3 = Above Normal`, `4 = High`, `5 = Realtime`.
pub const PRIORITY_LOW: u8 = 0;
pub const PRIORITY_BELOW: u8 = 1;
pub const PRIORITY_NORMAL: u8 = 2;
pub const PRIORITY_ABOVE: u8 = 3;
pub const PRIORITY_HIGH: u8 = 4;
pub const PRIORITY_REALTIME: u8 = 5;

/// Default CPU threshold (percentage, `0.0..=100.0`) above which a background process
/// is lowered by [`BalanceTracker`].
pub const DEFAULT_BALANCE_CPU_PCT: f32 = 25.0;

/// CPU threshold below or equal to which a lowered background process is considered quiet
/// and restored to Normal priority (provides hysteresis to prevent oscillation around 25%).
pub const DEFAULT_RESTORE_CPU_PCT: f32 = 15.0;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProcessRule {
    pub exe: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eco: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub affinity: Option<usize>,
    #[serde(default)]
    pub auto_balance: bool,
}

impl ProcessRule {
    /// Returns the priority clamped to the valid `0..=5` range, if configured.
    pub fn clamped_priority(&self) -> Option<u8> {
        self.priority.map(|p| p.min(PRIORITY_REALTIME))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RuleStore {
    pub rules: Vec<ProcessRule>,
}

fn has_path_sep(s: &str) -> bool {
    s.contains('\\') || s.contains('/')
}

fn exe_basename(s: &str) -> &str {
    s.rsplit(['\\', '/']).next().unwrap_or(s)
}

impl RuleStore {
    /// Loads a `RuleStore` from a JSON file on disk (falling back to empty default on error).
    pub fn load(path: &Path) -> Self {
        crate::store::load(path)
    }

    /// Atomically persists the `RuleStore` as pretty JSON.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        crate::store::save(path, self)
    }

    /// Serializes the rule store to pretty JSON.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Deserializes a rule store from JSON.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    /// Case-insensitive lookup by executable path or filename.
    ///
    /// Exact case-insensitive matches take precedence; if `exe` is a full path and no exact
    /// path rule exists, a bare filename rule (e.g. `"chrome.exe"`) matches its basename.
    pub fn find(&self, exe: &str) -> Option<&ProcessRule> {
        let needle = exe.trim();
        if needle.is_empty() {
            return None;
        }
        if let Some(exact) = self.rules.iter().find(|r| r.exe.eq_ignore_ascii_case(needle)) {
            return Some(exact);
        }
        if has_path_sep(needle) {
            let base = exe_basename(needle);
            if !base.is_empty() {
                return self.rules.iter().find(|r| !has_path_sep(&r.exe) && r.exe.eq_ignore_ascii_case(base));
            }
        }
        None
    }

    /// Inserts or updates a rule matching `rule.exe` case-insensitively.
    /// Rules with an empty `exe` are ignored.
    pub fn upsert(&mut self, mut rule: ProcessRule) {
        rule.exe = rule.exe.trim().to_string();
        if rule.exe.is_empty() {
            return;
        }
        if let Some(p) = rule.priority {
            rule.priority = Some(p.min(PRIORITY_REALTIME));
        }
        if let Some(existing) = self.rules.iter_mut().find(|r| r.exe.eq_ignore_ascii_case(&rule.exe)) {
            *existing = rule;
        } else {
            self.rules.push(rule);
        }
    }

    /// Removes any rule matching `exe` case-insensitively. Returns `true` if a rule was removed.
    pub fn remove(&mut self, exe: &str) -> bool {
        let needle = exe.trim();
        if needle.is_empty() {
            return false;
        }
        let before = self.rules.len();
        self.rules.retain(|r| !r.exe.eq_ignore_ascii_case(needle));
        self.rules.len() != before
    }
}

/// Snapshot of a single running process for runaway guard and foreground balance evaluation.
#[derive(Clone, Debug, PartialEq)]
pub struct ProcSample {
    pub pid: u32,
    pub exe: String,
    pub name: String,
    pub ram_bytes: u64,
    pub cpu_pct: f32,
    pub vital: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RunawayReason {
    Ram,
    Cpu,
    Both,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RunawayAlert {
    pub pid: u32,
    pub exe: String,
    pub name: String,
    pub ram_bytes: u64,
    pub cpu_pct: f32,
    pub sustained_secs: u64,
    pub reason: RunawayReason,
}

#[derive(Clone, Debug)]
struct OffenderState {
    first_seen_secs: u64,
    exe: String,
}

/// Stateful Runaway Process Guard tracker.
///
/// Flags non-foreground, non-vital processes that continuously exceed RAM or CPU limits
/// for at least `sustain_secs`. Dismissed PIDs are ignored until they exit (or the PID is reused
/// by a different executable).
#[derive(Clone, Debug, Default)]
pub struct RunawayTracker {
    offenders: HashMap<u32, OffenderState>,
    dismissed: HashMap<u32, String>,
    active: Option<RunawayAlert>,
}

const BYTES_PER_GIB: f64 = 1024.0 * 1024.0 * 1024.0;

impl RunawayTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Evaluates the latest process samples and updates the active runaway alert.
    ///
    /// Never flags `fg_pid` or any process marked `vital`.
    pub fn update(&mut self, samples: &[ProcSample], fg_pid: u32, now_secs: u64, ram_limit_gb: f32, cpu_limit_pct: f32, sustain_secs: u64) -> Option<RunawayAlert> {
        let ram_limit_bytes = if ram_limit_gb.is_finite() && ram_limit_gb > 0.0 { Some(((ram_limit_gb as f64) * BYTES_PER_GIB).min(u64::MAX as f64) as u64) } else { None };
        let cpu_limit = if cpu_limit_pct.is_finite() && cpu_limit_pct > 0.0 { Some(cpu_limit_pct) } else { None };

        let alive_by_pid: HashMap<u32, &str> = samples.iter().map(|s| (s.pid, s.exe.as_str())).collect();

        // Clear dismissals for processes that exited or whose PID was reused by a different exe.
        self.dismissed.retain(|pid, prev_exe| {
            let Some(&cur_exe) = alive_by_pid.get(pid) else {
                return false;
            };
            if prev_exe.is_empty() {
                *prev_exe = cur_exe.to_string();
                true
            } else {
                prev_exe.eq_ignore_ascii_case(cur_exe)
            }
        });

        let mut still_offending = HashSet::new();
        let mut candidates: Vec<RunawayAlert> = Vec::new();

        for sample in samples {
            if sample.vital || sample.pid == fg_pid || self.dismissed.contains_key(&sample.pid) {
                continue;
            }
            let over_ram = ram_limit_bytes.is_some_and(|lim| sample.ram_bytes >= lim);
            let over_cpu = cpu_limit.is_some_and(|lim| sample.cpu_pct.is_finite() && sample.cpu_pct >= lim);
            let reason = match (over_ram, over_cpu) {
                (true, true) => RunawayReason::Both,
                (true, false) => RunawayReason::Ram,
                (false, true) => RunawayReason::Cpu,
                (false, false) => continue,
            };

            still_offending.insert(sample.pid);
            let first_seen = match self.offenders.get_mut(&sample.pid) {
                Some(st) if st.exe.eq_ignore_ascii_case(&sample.exe) => {
                    if now_secs < st.first_seen_secs {
                        st.first_seen_secs = now_secs;
                    }
                    st.first_seen_secs
                }
                _ => {
                    self.offenders.insert(sample.pid, OffenderState { first_seen_secs: now_secs, exe: sample.exe.clone() });
                    now_secs
                }
            };

            let sustained_secs = now_secs.saturating_sub(first_seen);
            if sustained_secs >= sustain_secs {
                candidates.push(RunawayAlert { pid: sample.pid, exe: sample.exe.clone(), name: sample.name.clone(), ram_bytes: sample.ram_bytes, cpu_pct: sample.cpu_pct, sustained_secs, reason });
            }
        }

        // Drop any process that is no longer continuously offending (exited, quiet, foreground, vital, or dismissed).
        self.offenders.retain(|pid, _| still_offending.contains(pid));

        // Keep the currently active alert sticky while it continues qualifying to avoid alert flapping.
        let prev_active_pid = self.active.as_ref().map(|a| a.pid);
        self.active = if let Some(prev_pid) = prev_active_pid {
            if let Some(pos) = candidates.iter().position(|c| c.pid == prev_pid) {
                Some(candidates.swap_remove(pos))
            } else {
                pick_worst_alert(candidates)
            }
        } else {
            pick_worst_alert(candidates)
        };

        self.active.clone()
    }

    /// Suppresses alerts for `pid` until the process exits (or the PID is reused by another exe).
    pub fn dismiss(&mut self, pid: u32) {
        let exe = self.active.as_ref().filter(|a| a.pid == pid).map(|a| a.exe.clone()).or_else(|| self.offenders.get(&pid).map(|o| o.exe.clone())).unwrap_or_default();
        self.dismissed.insert(pid, exe);
        self.offenders.remove(&pid);
        if self.active.as_ref().is_some_and(|a| a.pid == pid) {
            self.active = None;
        }
    }

    /// Returns the currently active runaway alert, if any.
    pub fn active(&self) -> Option<&RunawayAlert> {
        self.active.as_ref()
    }
}

fn reason_rank(r: RunawayReason) -> u8 {
    match r {
        RunawayReason::Both => 2,
        RunawayReason::Ram | RunawayReason::Cpu => 1,
    }
}

fn pick_worst_alert(mut candidates: Vec<RunawayAlert>) -> Option<RunawayAlert> {
    if candidates.is_empty() {
        return None;
    }
    candidates.sort_by(|a, b| {
        reason_rank(b.reason)
            .cmp(&reason_rank(a.reason))
            .then_with(|| b.sustained_secs.cmp(&a.sustained_secs))
            .then_with(|| b.cpu_pct.total_cmp(&a.cpu_pct))
            .then_with(|| b.ram_bytes.cmp(&a.ram_bytes))
            .then_with(|| a.pid.cmp(&b.pid))
    });
    candidates.into_iter().next()
}

/// Priority changes recommended by [`BalanceTracker`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BalancePlan {
    pub lower_pids: Vec<u32>,
    pub restore_pids: Vec<u32>,
}

/// Foreground Balance Advisor.
///
/// Identifies background non-vital CPU hogs (`> 25%` CPU while a different foreground process
/// is active) to temporarily drop to Below Normal priority, and tracks lowered PIDs so they
/// restore cleanly once quiet or brought to the foreground.
#[derive(Clone, Debug, Default)]
pub struct BalanceTracker {
    lowered: HashMap<u32, String>,
}

impl BalanceTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Computes newly lowered and newly restored PIDs using the default `25%` hog threshold
    /// and `15%` restore hysteresis threshold.
    pub fn update(&mut self, samples: &[ProcSample], fg_pid: u32) -> BalancePlan {
        self.update_inner(samples, fg_pid, None, DEFAULT_BALANCE_CPU_PCT, DEFAULT_RESTORE_CPU_PCT)
    }

    /// Computes balance transitions while respecting persisted [`RuleStore`] preferences:
    /// processes with an explicit fixed priority rule and `auto_balance == false` are skipped.
    pub fn update_with_rules(&mut self, samples: &[ProcSample], fg_pid: u32, rules: &RuleStore) -> BalancePlan {
        self.update_inner(samples, fg_pid, Some(rules), DEFAULT_BALANCE_CPU_PCT, DEFAULT_RESTORE_CPU_PCT)
    }

    fn update_inner(&mut self, samples: &[ProcSample], fg_pid: u32, rules: Option<&RuleStore>, hog_pct: f32, restore_pct: f32) -> BalancePlan {
        let mut plan = BalancePlan::default();
        let by_pid: HashMap<u32, &ProcSample> = samples.iter().map(|s| (s.pid, s)).collect();

        // Remove exited or PID-reused entries without attempting to restore dead/different processes.
        self.lowered.retain(|pid, prev_exe| by_pid.get(pid).is_some_and(|s| s.exe.eq_ignore_ascii_case(prev_exe)));

        // Evaluate currently lowered processes for restoration.
        let mut to_restore = Vec::new();
        for &pid in self.lowered.keys() {
            let Some(sample) = by_pid.get(&pid) else {
                continue;
            };
            let rule_blocks = rules.and_then(|r| r.find(&sample.exe)).is_some_and(|r| r.priority.is_some() && !r.auto_balance);
            let quiet = !sample.cpu_pct.is_finite() || sample.cpu_pct <= restore_pct;
            let no_fg = fg_pid == 0;
            if sample.vital || sample.pid == fg_pid || no_fg || quiet || rule_blocks {
                to_restore.push(pid);
            }
        }
        for pid in to_restore {
            self.lowered.remove(&pid);
            plan.restore_pids.push(pid);
        }

        // Only lower background hogs while an active foreground process exists.
        if fg_pid != 0 {
            for sample in samples {
                if sample.vital || sample.pid == fg_pid || self.lowered.contains_key(&sample.pid) {
                    continue;
                }
                if !sample.cpu_pct.is_finite() || sample.cpu_pct <= hog_pct {
                    continue;
                }
                let rule_blocks = rules.and_then(|r| r.find(&sample.exe)).is_some_and(|r| r.priority.is_some() && !r.auto_balance);
                if rule_blocks {
                    continue;
                }
                self.lowered.insert(sample.pid, sample.exe.clone());
                plan.lower_pids.push(sample.pid);
            }
        }

        plan.lower_pids.sort_unstable();
        plan.restore_pids.sort_unstable();
        plan
    }

    /// Returns whether `pid` is currently tracked as lowered.
    pub fn is_lowered(&self, pid: u32) -> bool {
        self.lowered.contains_key(&pid)
    }

    /// Clears all tracked lowered PIDs and returns them sorted so the caller can restore them
    /// (for example, when disabling Foreground Balance).
    pub fn clear(&mut self) -> Vec<u32> {
        let mut pids: Vec<u32> = self.lowered.keys().copied().collect();
        self.lowered.clear();
        pids.sort_unstable();
        pids
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    fn sample(pid: u32, exe: &str, ram_gb: u64, cpu_pct: f32, vital: bool) -> ProcSample {
        ProcSample { pid, exe: exe.into(), name: exe_basename(exe).into(), ram_bytes: ram_gb * GIB, cpu_pct, vital }
    }

    #[test]
    fn rule_store_upsert_find_remove_and_json_roundtrip() {
        let mut store = RuleStore::default();
        store.upsert(ProcessRule { exe: "Chrome.exe".into(), priority: Some(PRIORITY_BELOW), eco: Some(true), affinity: Some(0x0F), auto_balance: true });
        store.upsert(ProcessRule { exe: r"C:\Games\Game.exe".into(), priority: Some(99), eco: Some(false), affinity: None, auto_balance: false });
        // Blank exe is ignored.
        store.upsert(ProcessRule { exe: "   ".into(), priority: Some(1), eco: None, affinity: None, auto_balance: false });
        assert_eq!(store.rules.len(), 2);

        // Priority clamped to 5.
        assert_eq!(store.find(r"c:\games\game.exe").unwrap().priority, Some(PRIORITY_REALTIME));

        // Basename rule matches both bare name and full path case-insensitively.
        let found_bare = store.find("CHROME.EXE").unwrap();
        assert_eq!(found_bare.priority, Some(PRIORITY_BELOW));
        let found_full = store.find(r"C:\Program Files\Google\Chrome\chrome.exe").unwrap();
        assert_eq!(found_full.eco, Some(true));

        // Full-path rule does NOT match an unrelated path with the same basename.
        assert!(store.find(r"D:\Other\Game.exe").is_none());

        // Case-insensitive upsert replaces in place without duplicating.
        store.upsert(ProcessRule { exe: "chrome.exe".into(), priority: Some(PRIORITY_NORMAL), eco: Some(false), affinity: None, auto_balance: false });
        assert_eq!(store.rules.len(), 2);
        assert_eq!(store.find("CHROME.EXE").unwrap().priority, Some(PRIORITY_NORMAL));

        // JSON round-trip.
        let json = store.to_json().unwrap();
        let back = RuleStore::from_json(&json).unwrap();
        assert_eq!(back, store);

        // Case-insensitive remove.
        assert!(store.remove("CHROME.EXE"));
        assert!(!store.remove("chrome.exe"));
        assert_eq!(store.rules.len(), 1);
    }

    #[test]
    fn runaway_tracker_sustained_threshold_dismissal_and_fg_vital_exclusion() {
        let mut tracker = RunawayTracker::new();
        let fg_hog = sample(10, "game.exe", 12, 95.0, false);
        let vital_hog = sample(20, "csrss.exe", 10, 99.0, true);
        let bg_ram = sample(30, "leak.exe", 7, 5.0, false);
        let bg_both = sample(40, "miner.exe", 8, 92.0, false);

        // t=100: initial breach -> sustained 0 < 30 -> no alert yet.
        let list = vec![fg_hog.clone(), vital_hog.clone(), bg_ram.clone()];
        assert!(tracker.update(&list, 10, 100, 6.0, 85.0, 30).is_none());
        assert!(tracker.active().is_none());

        // t=120: sustained 20 < 30 -> still none.
        assert!(tracker.update(&list, 10, 120, 6.0, 85.0, 30).is_none());

        // t=130: sustained 30 >= 30 -> flags pid 30 (never fg pid 10 or vital pid 20).
        let alert = tracker.update(&list, 10, 130, 6.0, 85.0, 30).unwrap();
        assert_eq!(alert.pid, 30);
        assert_eq!(alert.reason, RunawayReason::Ram);
        assert_eq!(alert.sustained_secs, 30);
        assert_eq!(tracker.active(), Some(&alert));

        // If pid 30 becomes the foreground window, alert clears immediately and timer resets.
        assert!(tracker.update(&list, 30, 135, 6.0, 85.0, 30).is_none());
        assert!(tracker.active().is_none());

        // Returning pid 30 to background restarts the sustained timer.
        assert!(tracker.update(&list, 10, 140, 6.0, 85.0, 30).is_none());
        assert!(tracker.update(&list, 10, 170, 6.0, 85.0, 30).is_some());

        // Dismissing pid 30 suppresses it while it stays running.
        tracker.dismiss(30);
        assert!(tracker.active().is_none());
        assert!(tracker.update(&list, 10, 210, 6.0, 85.0, 30).is_none());

        // Once pid 30 exits, dismissal clears; a fresh run with pid 30 can alert again after sustain_secs.
        assert!(tracker.update(&[fg_hog.clone(), vital_hog.clone()], 10, 220, 6.0, 85.0, 30).is_none());
        assert!(tracker.update(std::slice::from_ref(&bg_ram), 10, 230, 6.0, 85.0, 30).is_none());
        let again = tracker.update(std::slice::from_ref(&bg_ram), 10, 260, 6.0, 85.0, 30).unwrap();
        assert_eq!(again.pid, 30);

        // Both RAM + CPU reason is detected and preferred when no prior alert is active.
        tracker.dismiss(30);
        assert!(tracker.update(std::slice::from_ref(&bg_both), 10, 300, 6.0, 85.0, 10).is_none());
        let both_alert = tracker.update(&[bg_both], 10, 315, 6.0, 85.0, 10).unwrap();
        assert_eq!(both_alert.pid, 40);
        assert_eq!(both_alert.reason, RunawayReason::Both);
        assert_eq!(both_alert.sustained_secs, 15);
    }

    #[test]
    fn balance_tracker_lowers_bg_hogs_and_restores_on_quiet_fg_or_clear() {
        let mut bal = BalanceTracker::new();

        // Background hog (> 25%) lowered; foreground, vital, and quiet processes untouched.
        let tick1 = vec![sample(10, "game.exe", 2, 60.0, false), sample(20, "system", 1, 50.0, true), sample(30, "indexer.exe", 1, 42.0, false), sample(40, "chat.exe", 1, 12.0, false)];
        let p1 = bal.update(&tick1, 10);
        assert_eq!(p1.lower_pids, vec![30]);
        assert!(p1.restore_pids.is_empty());
        assert!(bal.is_lowered(30));

        // Second tick while still hogging (even in hysteresis band 20%) does not re-emit lower or flap restore.
        let tick2 = vec![sample(10, "game.exe", 2, 60.0, false), sample(30, "indexer.exe", 1, 20.0, false)];
        let p2 = bal.update(&tick2, 10);
        assert!(p2.lower_pids.is_empty());
        assert!(p2.restore_pids.is_empty());

        // Becoming quiet (<= 15%) restores pid 30.
        let tick3 = vec![sample(10, "game.exe", 2, 60.0, false), sample(30, "indexer.exe", 1, 8.0, false)];
        let p3 = bal.update(&tick3, 10);
        assert!(p3.lower_pids.is_empty());
        assert_eq!(p3.restore_pids, vec![30]);
        assert!(!bal.is_lowered(30));

        // Lower again, then bring pid 30 to foreground -> restores immediately even while CPU is high.
        let p4 = bal.update(&[sample(10, "game.exe", 2, 30.0, false), sample(30, "indexer.exe", 1, 55.0, false)], 10);
        assert_eq!(p4.lower_pids, vec![30]);
        let p5 = bal.update(&[sample(10, "game.exe", 2, 10.0, false), sample(30, "indexer.exe", 1, 55.0, false)], 30);
        assert_eq!(p5.restore_pids, vec![30]);

        // RuleStore with fixed priority and auto_balance=false is skipped.
        let mut rules = RuleStore::default();
        rules.upsert(ProcessRule { exe: "encoder.exe".into(), priority: Some(PRIORITY_HIGH), eco: None, affinity: None, auto_balance: false });
        let p6 = bal.update_with_rules(&[sample(10, "game.exe", 2, 20.0, false), sample(50, "encoder.exe", 2, 80.0, false), sample(60, "backup.exe", 1, 45.0, false)], 10, &rules);
        assert_eq!(p6.lower_pids, vec![60]);
        assert_eq!(bal.clear(), vec![60]);
        assert!(!bal.is_lowered(60));
    }
}
