use sheen_platform::agents::{link, read, stamp};
use std::ffi::{c_char, c_int, c_void, CString};
use std::ptr::{null, null_mut};

#[link(name = "winsqlite3", kind = "raw-dylib")]
extern "system" {
    fn sqlite3_open_v2(path: *const c_char, db: *mut *mut c_void, flags: c_int, vfs: *const c_char) -> c_int;
    fn sqlite3_exec(db: *mut c_void, sql: *const c_char, cb: *const c_void, arg: *mut c_void, err: *mut *mut c_char) -> c_int;
    fn sqlite3_close(db: *mut c_void) -> c_int;
}

#[test]
fn reads_threads_detects_wal_stamp_and_builds_links() {
    let root = std::env::temp_dir().join(format!("sheen-agents-it-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let user_dir = root.join("userdata");
    std::fs::create_dir_all(&user_dir).unwrap();
    std::fs::write(user_dir.join("environment-id"), "env/1\n").unwrap();

    assert_eq!(link(&root, "thr 1"), Some("t3code://threads/env%2F1/thr%201".into()));

    let db_path = user_dir.join("statev2.sqlite");
    let c_path = CString::new(db_path.to_string_lossy().as_bytes()).unwrap();
    let mut db = null_mut();
    assert_eq!(unsafe { sqlite3_open_v2(c_path.as_ptr(), &mut db, 6, null()) }, 0);
    let schema = CString::new(
        "PRAGMA journal_mode=WAL;\
         CREATE TABLE projection_projects (project_id TEXT PRIMARY KEY, title TEXT);\
         CREATE TABLE orchestration_v2_projection_threads (thread_id TEXT PRIMARY KEY, title TEXT, project_id TEXT, payload_json TEXT, active_provider_thread_id TEXT, updated_at TEXT, archived_at TEXT, deleted_at TEXT);\
         CREATE TABLE orchestration_v2_projection_runs (run_id TEXT PRIMARY KEY, thread_id TEXT, status TEXT, ordinal INTEGER);\
         CREATE TABLE orchestration_v2_projection_runtime_requests (thread_id TEXT, kind TEXT, status TEXT, created_at TEXT);\
         CREATE TABLE orchestration_v2_projection_provider_threads (provider_thread_id TEXT PRIMARY KEY, payload_json TEXT);\
         INSERT INTO projection_projects VALUES ('p1', 'Sheen');\
         INSERT INTO orchestration_v2_projection_threads VALUES ('t1', 'Main task', 'p1', '{}', 'pt1', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), NULL, NULL);\
         INSERT INTO orchestration_v2_projection_threads VALUES ('t2', 'Sub task', 'p1', '{\"lineage\":{\"relationshipToParent\":\"subagent\",\"parentThreadId\":\"t1\"}}', '', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), NULL, NULL);\
         INSERT INTO orchestration_v2_projection_threads VALUES ('t3', 'Archived', 'p1', '{}', '', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), '2026-01-01T00:00:00Z', NULL);\
         INSERT INTO orchestration_v2_projection_runs VALUES ('r1', 't1', 'running', 1);\
         INSERT INTO orchestration_v2_projection_runs VALUES ('r2', 't1', 'queued', 2);\
         INSERT INTO orchestration_v2_projection_runtime_requests VALUES ('t1', 'approval', 'pending', '2026-12-27T00:00:00Z');\
         INSERT INTO orchestration_v2_projection_provider_threads VALUES ('pt1', '{\"pendingBackgroundTasks\":2}');",
    )
    .unwrap();
    assert_eq!(unsafe { sqlite3_exec(db, schema.as_ptr(), null(), null_mut(), null_mut()) }, 0);

    let s0 = stamp(&root).expect("db + wal stamp");
    let rows = read(&root).expect("reads rows");
    assert_eq!(rows.len(), 2);

    let main_row = rows.iter().find(|r| r.id == "t1").unwrap();
    assert_eq!(main_row.title, "Main task");
    assert_eq!(main_row.project, "Sheen");
    assert_eq!(main_row.parent, "");
    assert_eq!(main_row.run, "r1");
    assert_eq!(main_row.status, "running");
    assert!(main_row.queued);
    assert_eq!(main_row.request, "approval");
    assert_eq!(main_row.background, "2");

    let sub_row = rows.iter().find(|r| r.id == "t2").unwrap();
    assert_eq!(sub_row.parent, "t1");

    // Mutate via WAL and verify stamp updates.
    let update = CString::new("INSERT INTO orchestration_v2_projection_threads VALUES ('t4', 'Another', 'p1', '{}', '', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), NULL, NULL);").unwrap();
    assert_eq!(unsafe { sqlite3_exec(db, update.as_ptr(), null(), null_mut(), null_mut()) }, 0);
    unsafe { sqlite3_close(db) };

    let s1 = stamp(&root).expect("updated stamp");
    assert_ne!(s0, s1);

    let _ = std::fs::remove_dir_all(&root);
}
