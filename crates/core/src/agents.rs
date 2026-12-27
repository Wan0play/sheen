//! What the agents of T3 Code are doing, worked out from its own records.
use crate::config::Agents;
use serde_json::Value;
use std::collections::HashMap;

/// One thread the way T3 Code keeps it. What does not apply is empty.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub id: String,
    pub title: String,
    pub project: String,
    /// The thread that started this one to do a part of its work.
    pub parent: String,
    /// The last run that has begun, and how it is going.
    pub run: String,
    pub status: String,
    /// Another message is waiting for its turn.
    pub queued: bool,
    /// What kind of answer it asks for.
    pub request: String,
    /// Work that goes on after the run, as JSON.
    pub background: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Stopped by the user, or never started.
    Idle,
    Working,
    /// It has asked something.
    Question,
    /// It wants to do something it may not do by itself.
    Approval,
    Done,
    Failed,
}
impl Phase {
    /// Nothing happens until the user does something.
    pub fn waits(self) -> bool {
        matches!(self, Phase::Question | Phase::Approval)
    }
    pub fn wanted(self, by: Agents) -> bool {
        match by {
            Agents::Off => false,
            Agents::Needed => self.waits() || self == Phase::Failed,
            Agents::All => self.waits() || matches!(self, Phase::Failed | Phase::Done),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Agent {
    pub id: String,
    pub title: String,
    pub project: String,
    pub run: String,
    pub phase: Phase,
}

/// The same rules T3 Code itself goes by.
fn phase(r: &Row) -> Phase {
    match r.request.as_str() {
        "user_input" => return Phase::Question,
        "" | "auth_refresh" => {}
        _ => return Phase::Approval,
    }
    let tasks = serde_json::from_str::<Value>(&r.background).ok();
    let tasks = tasks.as_ref().and_then(Value::as_array).map_or(&[][..], |a| a);
    let is = |t: &Value, k: &str| t[k].as_bool() == Some(true);
    if tasks.iter().any(|t| is(t, "needsUserAction")) {
        return Phase::Question;
    }
    // A command left running does not keep a thread from being done, a helper does.
    let more = r.queued || tasks.iter().any(|t| is(t, "awaited") || matches!(t["kind"].as_str(), Some("subagent" | "background_task")));
    match r.status.as_str() {
        "preparing" | "starting" | "running" | "waiting" => Phase::Working,
        "completed" if more => Phase::Working,
        "completed" => Phase::Done,
        "failed" => Phase::Failed,
        _ => Phase::Idle,
    }
}

/// The threads the user has started. When a helper of one of them waits, the thread does.
pub fn agents(rows: &[Row]) -> Vec<Agent> {
    let mut out = Vec::new();
    let mut out_idx: HashMap<&str, usize> = HashMap::new();
    let mut by_id: HashMap<&str, usize> = HashMap::with_capacity(rows.len());

    for (i, r) in rows.iter().enumerate() {
        by_id.entry(r.id.as_str()).or_insert(i);
        if r.parent.is_empty() {
            let idx = out.len();
            out.push(Agent { id: r.id.clone(), title: r.title.trim().into(), project: r.project.clone(), run: r.run.clone(), phase: phase(r) });
            out_idx.entry(r.id.as_str()).or_insert(idx);
        }
    }

    if out.is_empty() {
        return out;
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Walk {
        Unseen,
        Visiting,
        Top(Option<usize>),
    }

    let mut memo = vec![Walk::Unseen; rows.len()];
    let mut chain = Vec::new();

    for (start, r) in rows.iter().enumerate() {
        if r.parent.is_empty() {
            memo[start] = Walk::Top(Some(start));
            continue;
        }
        let asks = phase(r);
        if !asks.waits() {
            continue;
        }

        let top_idx = match memo[start] {
            Walk::Top(t) => t,
            Walk::Visiting => None,
            Walk::Unseen => {
                chain.clear();
                let mut cur = start;
                let resolved;
                loop {
                    memo[cur] = Walk::Visiting;
                    chain.push(cur);
                    if rows[cur].parent.is_empty() {
                        resolved = Some(cur);
                        break;
                    }
                    let Some(&p) = by_id.get(rows[cur].parent.as_str()) else {
                        resolved = Some(cur);
                        break;
                    };
                    match memo[p] {
                        Walk::Top(t) => {
                            resolved = t;
                            break;
                        }
                        Walk::Visiting => {
                            resolved = None;
                            break;
                        }
                        Walk::Unseen => cur = p,
                    }
                }
                for &node in &chain {
                    memo[node] = Walk::Top(resolved);
                }
                resolved
            }
        };

        if let Some(top) = top_idx {
            if let Some(&idx) = out_idx.get(rows[top].id.as_str()) {
                if out[idx].phase == Phase::Working {
                    out[idx].phase = asks;
                }
            }
        }
    }
    out
}

/// What the user may want to hear about since the last look. A thread seen for the first time is no news:
/// it has only been renamed or opened again.
pub fn news<'a>(was: &[Agent], now: &'a [Agent]) -> Vec<&'a Agent> {
    now.iter()
        .filter(|a| {
            let before = was.iter().find(|b| b.id == a.id);
            match a.phase {
                Phase::Idle | Phase::Working => false,
                Phase::Question | Phase::Approval => before.is_none_or(|b| b.phase != a.phase),
                Phase::Done | Phase::Failed => before.is_some_and(|b| b.run != a.run || b.phase == Phase::Working || b.phase.waits()),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(id: &str, status: &str) -> Row {
        Row { id: id.into(), title: format!("{id} "), run: "1".into(), status: status.into(), ..Default::default() }
    }
    fn one(r: Row) -> Phase {
        agents(&[r])[0].phase
    }
    #[test]
    fn each_state_has_its_meaning() {
        for (s, p) in [("running", Phase::Working), ("waiting", Phase::Working), ("completed", Phase::Done), ("failed", Phase::Failed), ("interrupted", Phase::Idle), ("", Phase::Idle)] {
            assert_eq!(one(row("a", s)), p, "{s}");
        }
        assert_eq!(one(Row { request: "user_input".into(), ..row("a", "running") }), Phase::Question);
        assert_eq!(one(Row { request: "command".into(), ..row("a", "running") }), Phase::Approval);
        assert_eq!(one(Row { request: "auth_refresh".into(), ..row("a", "running") }), Phase::Working);
    }
    #[test]
    fn it_is_not_done_while_something_goes_on() {
        let with = |b: &str| one(Row { background: b.into(), ..row("a", "completed") });
        assert_eq!(one(Row { queued: true, ..row("a", "completed") }), Phase::Working);
        assert_eq!(with(r#"[{"taskId":"x","kind":"subagent"}]"#), Phase::Working);
        assert_eq!(with(r#"[{"taskId":"x","kind":"command","awaited":true}]"#), Phase::Working);
        assert_eq!(with(r#"[{"taskId":"x","kind":"command","needsUserAction":true}]"#), Phase::Question);
        for quiet in [r#"[{"taskId":"x","kind":"command"}]"#, "[]", "null", "", "{", r#"{"kind":"subagent"}"#] {
            assert_eq!(with(quiet), Phase::Done, "{quiet}");
        }
    }
    #[test]
    fn a_helper_speaks_through_its_thread() {
        let asks = Row { parent: "b".into(), request: "command".into(), ..row("c", "running") };
        let v = agents(&[row("a", "running"), Row { parent: "a".into(), ..row("b", "running") }, asks.clone()]);
        assert_eq!((v.len(), v[0].phase, v[0].title.as_str()), (1, Phase::Approval, "a"));
        // One that goes in circles.
        assert!(agents(&[Row { parent: "c".into(), ..row("b", "running") }, asks]).is_empty());
    }
    #[test]
    fn only_changes_are_news() {
        let v = |s: &str, run: &str| agents(&[Row { run: run.into(), ..row("a", s) }]);
        let phases = |was: &[Agent], now: &[Agent]| news(was, now).iter().map(|a| a.phase).collect::<Vec<_>>();
        assert_eq!(phases(&v("running", "1"), &v("completed", "1")), [Phase::Done]);
        assert_eq!(phases(&v("completed", "1"), &v("completed", "2")), [Phase::Done], "it was over before the next look");
        assert_eq!(phases(&v("completed", "1"), &v("completed", "1")), []);
        assert_eq!(phases(&[], &v("completed", "1")), []);
        assert_eq!(phases(&v("running", "1"), &v("interrupted", "1")), []);
        let asks = agents(&[Row { request: "user_input".into(), ..row("a", "running") }]);
        assert_eq!(phases(&v("running", "1"), &asks), [Phase::Question]);
        assert_eq!(phases(&asks, &asks), []);
        assert!(!Phase::Done.wanted(Agents::Needed) && Phase::Done.wanted(Agents::All) && !Phase::Question.wanted(Agents::Off));
    }

    #[test]
    fn deep_chain_and_cycles_run_linearly() {
        let mut rows = vec![row("root", "running")];
        for i in 1..2000 {
            let mut r = row(&format!("n{i}"), "running");
            r.parent = if i == 1 { "root".into() } else { format!("n{}", i - 1) };
            if i == 1999 {
                r.request = "user_input".into();
            }
            rows.push(r);
        }
        // Plus a cycle attached to nothing.
        rows.push(Row { parent: "cyc2".into(), request: "command".into(), ..row("cyc1", "running") });
        rows.push(Row { parent: "cyc1".into(), ..row("cyc2", "running") });
        let v = agents(&rows);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].phase, Phase::Question);
    }
}
