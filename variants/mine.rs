//! Notifications that other apps show.
use crate::sqlite::Db;
use crate::util::{Event as WinEvent, WatchGuard};
use crate::Post;
use sheen_core::looks::Looks;
use sheen_core::toast::{face, lines, link, Face};
use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::{CStr, CString};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::WaitForMultipleObjects;
use windows::UI::Notifications::Management::*;
use windows::UI::Notifications::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub id: u32,
    pub app: String,
    pub aumid: String,
    pub title: String,
    pub body: String,
    /// Seconds since 1970, UTC.
    pub at: i64,
    pub face: Option<Face>,
    /// Where a click leads, when the notification says so itself.
    pub link: Option<String>,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Windows does not let us read them.
    Denied,
    /// Everything there is, and which of it is new.
    All(Vec<Note>, Vec<u32>),
}

#[derive(Clone, Copy, Debug)]
pub enum Cmd {
    Look,
    Remove(u32),
    Clear,
}

static WATCH_GUARD: Mutex<Option<WatchGuard>> = Mutex::new(None);

/// The list that Windows itself keeps.
fn database() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(r"Microsoft\Windows\Notifications\wpndatabase.db"))
}
type Stamp = (u64, SystemTime);
/// Something that changes with every write to a database.
#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    /// The first bytes of the index that readers and writers share. They change with every write and with no read.
    Index([u8; 48]),
    /// Without such an index: size and time of the database and of the file that new entries go to first.
    Files(Stamp, Option<Stamp>),
}
/// The time of a file that somebody keeps open is not to be trusted, and Windows does not tell those who watch the
/// folder about it for minutes. The index is always up to date.
pub fn mark(db: &Path) -> Option<Mark> {
    let mut index = [0u8; 48];
    if File::open(db.with_extension("db-shm")).and_then(|mut f| f.read_exact(&mut index)).is_ok() && index != [0; 48] {
        return Some(Mark::Index(index));
    }
    let of = |p: &Path| {
        let m = File::open(p).ok()?.metadata().ok()?;
        Some((m.len(), m.modified().ok()?))
    };
    Some(Mark::Files(of(db)?, of(&db.with_extension("db-wal"))))
}

/// Every notification that is there: its number, who sent it, when, and how often it was changed since. These are the same
/// ones that Windows names when it is asked. But asking makes some builds of Windows 11 write down all the settings of every
/// app that ever sent one, more than 100 MB each time. Apps whose notifications nobody else may read are left out, as Windows
/// does. `None` when the list cannot be read or looks different than expected.
pub fn there(db: &Path) -> Option<Vec<Vec<String>>> {
    const TOASTS: &CStr = c"
SELECT Id, HandlerId, ArrivalTime, DataVersion FROM Notification
WHERE Type = 'toast' AND HandlerId NOT IN (SELECT HandlerId FROM HandlerSettings WHERE SettingKey = 's:listenerEnabled' AND Value = 0)
ORDER BY Id";
    Db::open(db)?.rows(TOASTS, 0)
}

/// Between two questions whether anything was written.
const TURN: u32 = 1500;
/// Asking Windows for the list may itself make Windows write something down. Whoever then looks again at once never
/// stops, so every look in a row that finds nothing new makes the next one wait longer.
fn pause(vain: u32) -> u32 {
    TURN << vain.saturating_sub(3).min(2)
}

fn filetime_to_unix(s: &str) -> Option<i64> {
    let ticks = s.trim().parse::<i64>().ok()?;
    (ticks >= 11_644_473_600 * 10_000_000).then(|| ticks / 10_000_000 - 11_644_473_600)
}

fn batch_query(ids: &[u32]) -> Option<CString> {
    if ids.is_empty() {
        return None;
    }
    let mut sql = String::from("SELECT n.Id, n.Payload, h.PrimaryId, n.ArrivalTime FROM Notification n JOIN NotificationHandler h ON h.RecordId = n.HandlerId WHERE n.Id IN (");
    for (i, id) in ids.iter().enumerate() {
        if i > 0 {
            sql.push(',');
        }
        sql.push_str(&id.to_string());
    }
    sql.push_str(") ORDER BY n.ArrivalTime DESC");
    CString::new(sql).ok()
}

/// Read notifications from the Windows notification database in a single batched `WHERE Id IN (...)` query.
pub fn read_from_db(db_path: &Path, ids: &[u32], known: &[Note]) -> Option<Vec<Note>> {
    if ids.is_empty() {
        return Some(vec![]);
    }
    let sql = batch_query(ids)?;
    let db = Db::open(db_path)?;
    let rows = db.rows(&sql, 0)?;
    let mut by_id: HashMap<u32, Note> = HashMap::with_capacity(rows.len());
    for row in rows {
        let Ok([id_str, xml, sender, at]) = <[String; 4]>::try_from(row) else { continue };
        let Ok(id) = id_str.trim().parse::<u32>() else { continue };
        if by_id.contains_key(&id) {
            continue;
        }
        let mut lines = lines(&xml);
        let title = if lines.is_empty() { String::new() } else { lines.remove(0) };
        by_id.insert(
            id,
            Note {
                id,
                app: known.iter().find(|n| n.aumid == sender).map_or_else(|| crate::apps::sender_name(&sender), |n| n.app.clone()),
                aumid: sender,
                title,
                body: lines.join("\n"),
                at: filetime_to_unix(&at).unwrap_or(0),
                face: face(&xml),
                link: link(&xml),
            },
        );
    }
    Some(ids.iter().filter_map(|id| by_id.remove(id)).collect())
}

/// Read them from the list that Windows itself keeps. The official way to the words of a notification brings
/// some builds of Windows 11 down, along with whoever asked, as soon as there are three of them. It also leaves
/// out the pictures. `None` when the list cannot be read or looks different than expected. `known` are those
/// from the last time.
fn read(ids: &[u32], known: &[Note]) -> Option<Vec<Note>> {
    read_from_db(&database()?, ids, known)
}
/// The official way, in case the other one stops working.
fn ask(n: &UserNotification) -> Result<Note> {
    // Windows does not say who sent it when the program was not installed as a package.
    let info = n.AppInfo().ok();
    let mut lines = vec![];
    for b in n.Notification()?.Visual()?.Bindings()? {
        for t in b.GetTextElements()? {
            let t = t.Text()?.to_string();
            if !t.trim().is_empty() {
                lines.push(t.trim().to_string());
            }
        }
    }
    let title = if lines.is_empty() { String::new() } else { lines.remove(0) };
    Ok(Note {
        id: n.Id()?,
        app: info.as_ref().and_then(|i| i.DisplayInfo().ok()?.DisplayName().ok()).map(|s| s.to_string()).unwrap_or_default(),
        aumid: info.and_then(|i| i.AppUserModelId().ok()).map(|s| s.to_string()).unwrap_or_default(),
        title,
        body: lines.join("\n"),
        at: n.CreationTime()?.UniversalTime / 10_000_000 - 11_644_473_600,
        face: None,
        link: None,
    })
}

pub fn start(post: Post<Event>) -> Sender<Cmd> {
    stop();
    let (user_tx, user_rx) = channel::<Cmd>();
    let Ok(stop_evt) = WinEvent::new_manual(None) else {
        return user_tx;
    };
    let Ok(cmd_wake) = WinEvent::new_auto(None) else {
        return user_tx;
    };
    let stop_evt = Arc::new(stop_evt);
    let cmd_wake = Arc::new(cmd_wake);
    let queue: Arc<Mutex<VecDeque<Option<Cmd>>>> = Arc::new(Mutex::new(VecDeque::new()));

    let q_relay = queue.clone();
    let wake_relay = cmd_wake.clone();
    let _ = std::thread::Builder::new().name("notifications-rx".into()).stack_size(128 * 1024).spawn(move || {
        while let Ok(cmd) = user_rx.recv() {
            q_relay.lock().unwrap_or_else(|e| e.into_inner()).push_back(Some(cmd));
            let _ = wake_relay.set();
        }
        q_relay.lock().unwrap_or_else(|e| e.into_inner()).push_back(None);
        let _ = wake_relay.set();
    });

    let stop_w = stop_evt.clone();
    let wake_w = cmd_wake.clone();
    let stopped = Arc::new(AtomicBool::new(false));
    let stopped_w = stopped.clone();
    let Ok(handle) = std::thread::Builder::new().name("notifications".into()).stack_size(512 * 1024).spawn(move || {
        let _com = crate::util::CoInitGuard::mta();
        let Ok(l) = UserNotificationListener::Current() else {
            post(Event::Denied);
            return;
        };
        let allowed = |s: Result<UserNotificationListenerAccessStatus>| s.is_ok_and(|s| s == UserNotificationListenerAccessStatus::Allowed);
        if !allowed(l.GetAccessStatus()) && !allowed(l.RequestAccessAsync().and_then(|a| a.join())) {
            post(Event::Denied);
        }
        let db = database();
        let mut last: Vec<Note> = vec![];
        let (mut looked, mut late): (Vec<u32>, u32) = (vec![], 0);
        let mut seen: Option<HashSet<u32>> = None;
        let mut looks = Looks::default();
        let mut known = None;
        let mut first = true;
        // Looks in a row that found nothing new.
        let mut vain = 0;
        while !stopped_w.load(Relaxed) {
            if !first {
                // Windows tells only packaged apps that there is a new one.
                let r = unsafe { WaitForMultipleObjects(&[stop_w.handle(), wake_w.handle()], false, if late > 0 { 150 } else { pause(vain) }) };
                if r == WAIT_OBJECT_0 || stopped_w.load(Relaxed) {
                    break;
                }
            }
            first = false;
            let mut disconnected = false;
            loop {
                let cmd = queue.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
                match cmd {
                    Some(Some(Cmd::Remove(id))) => {
                        let _ = l.RemoveNotification(id);
                        looks.again();
                    }
                    Some(Some(Cmd::Clear)) => {
                        // Windows clears them all only for packaged apps.
                        if l.ClearNotifications().is_err() {
                            for n in &last {
                                let _ = l.RemoveNotification(n.id);
                            }
                        }
                        looks.again();
                    }
                    Some(Some(Cmd::Look)) => looks.again(),
                    Some(None) => {
                        disconnected = true;
                        break;
                    }
                    None => break,
                }
            }
            if disconnected || stopped_w.load(Relaxed) {
                break;
            }
            if !looks.due(db.as_deref().and_then(mark)) {
                vain = 0;
                continue;
            }
            vain += 1;
            if !allowed(l.GetAccessStatus()) {
                known = None;
                continue;
            }
            let ask_windows = || l.GetNotificationsAsync(NotificationKinds::Toast).and_then(|a| a.join()).inspect(|_| asked()).ok();
            let rows = db.as_deref().and_then(there);
            let ids: Vec<u32> = if let Some(rows) = &rows {
                // Reading writes nothing, so there is no need to look less often.
                vain = 0;
                if late == 0 && known.as_ref() == Some(rows) {
                    continue;
                }
                rows.iter().filter_map(|r| r.first()?.parse().ok()).collect()
            } else {
                let Some(list) = ask_windows() else {
                    continue;
                };
                let ids: Vec<u32> = (&list).into_iter().filter_map(|n| n.Id().ok()).collect();
                if seen.is_some() && ids.len() == looked.len() && ids.iter().all(|i| looked.contains(i)) {
                    continue;
                }
                ids
            };
            let mut now = match read(&ids, &last) {
                Some(v) => v,
                None if late < 5 => {
                    late += 1;
                    looks.again();
                    continue;
                }
                None => {
                    let Some(list) = ask_windows() else {
                        late = 0;
                        continue;
                    };
                    list.into_iter().filter_map(|n| ask(&n).ok()).collect()
                }
            };
            late = if now.len() < ids.len() && late < 5 { late + 1 } else { 0 };
            looked = if late == 0 {
                known = rows;
                ids
            } else {
                looks.again();
                vec![]
            };
            now.retain(|n| !n.title.is_empty() || !n.body.is_empty());
            now.sort_by_key(|n| std::cmp::Reverse(n.at));
            let ids: HashSet<u32> = now.iter().map(|n| n.id).collect();
            let new = seen.as_ref().map_or(vec![], |s| ids.difference(s).copied().collect());
            seen = Some(ids);
            if now != last {
                vain = 0;
                last = now.clone();
                post(Event::All(now, new));
            }
        }
    }) else {
        return user_tx;
    };
    *WATCH_GUARD.lock().unwrap_or_else(|e| e.into_inner()) = Some(WatchGuard::new(handle, move || {
        stopped.store(true, Relaxed);
        let _ = stop_evt.set();
    }));
    user_tx
}

/// Stop the notification watcher and join its worker thread.
pub fn stop() {
    if let Some(g) = WATCH_GUARD.lock().unwrap_or_else(|e| e.into_inner()).take() {
        g.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_that_find_nothing_get_rarer_but_never_stop() {
        assert_eq!((0..=3).map(pause).collect::<Vec<_>>(), [TURN; 4], "the looks that follow every change cost no time");
        assert!(pause(4) > pause(3) && pause(5) > pause(4));
        assert_eq!(pause(u32::MAX), 6000, "a new one is never more than a few seconds late");
    }

    #[test]
    fn invalid_arrival_times_never_produce_year_1601() {
        assert_eq!(filetime_to_unix("not-a-number"), None);
        assert_eq!(filetime_to_unix("0"), None);
        assert_eq!(filetime_to_unix("116444736000000000"), Some(0));
        assert_eq!(filetime_to_unix(" 133000000000000000 "), Some(1_655_526_400));
    }

    #[test]
    fn batch_query_builds_single_in_clause() {
        assert!(batch_query(&[]).is_none());
        let sql = batch_query(&[10, 42, 7]).unwrap().into_string().unwrap();
        assert!(sql.contains("WHERE n.Id IN (10,42,7)"));
        assert!(sql.contains("ORDER BY n.ArrivalTime DESC"));
    }
}

pub static ASKED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
pub static HOOK: Mutex<Option<fn()>> = Mutex::new(None);
fn asked() {
    ASKED.fetch_add(1, Relaxed);
    if let Some(f) = *HOOK.lock().unwrap() {
        f();
    }
}
