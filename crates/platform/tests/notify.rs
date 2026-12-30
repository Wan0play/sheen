use sheen_platform::notify::{mark, read_from_db, start, stop, there, Cmd, Mark, Note};
use std::ffi::{c_char, c_int, c_void, CString};
use std::ptr::{null, null_mut};
use std::sync::Arc;

#[link(name = "winsqlite3", kind = "raw-dylib")]
extern "system" {
    fn sqlite3_open_v2(path: *const c_char, db: *mut *mut c_void, flags: c_int, vfs: *const c_char) -> c_int;
    fn sqlite3_exec(db: *mut c_void, sql: *const c_char, cb: *const c_void, arg: *mut c_void, err: *mut *mut c_char) -> c_int;
    fn sqlite3_close(db: *mut c_void) -> c_int;
}

fn create_test_wpndb(path: &std::path::Path) {
    let c_path = CString::new(path.to_string_lossy().as_bytes()).unwrap();
    let mut db = null_mut();
    assert_eq!(unsafe { sqlite3_open_v2(c_path.as_ptr(), &mut db, 6, null()) }, 0);
    let sql = CString::new(
        "CREATE TABLE NotificationHandler (RecordId INTEGER PRIMARY KEY, PrimaryId TEXT);\
         CREATE TABLE Notification (Id INTEGER PRIMARY KEY, HandlerId INTEGER, Payload TEXT, ArrivalTime INTEGER);\
         INSERT INTO NotificationHandler VALUES (1, 'Contoso.App!App');\
         INSERT INTO Notification VALUES (10, 1, '<toast><visual><binding><text>Hello</text><text>World</text></binding></visual></toast>', 133000000000000000);\
         INSERT INTO Notification VALUES (20, 1, '<toast><visual><binding><text>Second</text><text>Line A</text><text>Line B</text></binding></visual></toast>', 133000010000000000);",
    )
    .unwrap();
    assert_eq!(unsafe { sqlite3_exec(db, sql.as_ptr(), null(), null_mut(), null_mut()) }, 0);
    unsafe { sqlite3_close(db) };
}

#[test]
fn read_from_db_batches_ids_in_single_query() {
    let dir = std::env::temp_dir().join(format!("sheen-notify-it-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db_path = dir.join("wpndatabase.db");
    create_test_wpndb(&db_path);

    assert_eq!(read_from_db(&db_path, &[], &[]), Some(vec![]));

    let known = vec![Note { id: 1, app: "Contoso App".into(), aumid: "Contoso.App!App".into(), title: String::new(), body: String::new(), at: 0, face: None, link: None }];
    let notes = read_from_db(&db_path, &[20, 10, 999], &known).unwrap();
    assert_eq!(notes.len(), 2);
    assert_eq!(notes[0].id, 20);
    assert_eq!(notes[0].app, "Contoso App");
    assert_eq!(notes[0].title, "Second");
    assert_eq!(notes[0].body, "Line A\nLine B");
    assert_eq!(notes[1].id, 10);
    assert_eq!(notes[1].title, "Hello");
    assert_eq!(notes[1].body, "World");
    assert_eq!(notes[1].at, 1_655_526_400);

    let _ = std::fs::remove_dir_all(&dir);
}

/// Windows keeps its list open and writes to it all the time. Every write has to show at once, and reading must not
/// look like a write, or Sheen would answer itself for ever.
#[test]
fn a_write_shows_at_once_and_a_read_does_not() {
    let dir = std::env::temp_dir().join(format!("sheen-notify-mark-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db_path = dir.join("wpndatabase.db");
    assert_eq!(mark(&db_path), None);
    create_test_wpndb(&db_path);
    assert!(matches!(mark(&db_path), Some(Mark::Files(_, None))));

    let c_path = CString::new(db_path.to_string_lossy().as_bytes()).unwrap();
    let mut db = null_mut();
    assert_eq!(unsafe { sqlite3_open_v2(c_path.as_ptr(), &mut db, 2, null()) }, 0);
    let run = |sql: &str| {
        let sql = CString::new(sql).unwrap();
        assert_eq!(unsafe { sqlite3_exec(db, sql.as_ptr(), null(), null_mut(), null_mut()) }, 0);
    };
    run("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;");
    let mut before = None;
    for id in 100..140 {
        run(&format!("INSERT INTO Notification VALUES ({id}, 1, '<toast><visual><binding><text>N{id}</text></binding></visual></toast>', 133000010000000000)"));
        let now = mark(&db_path);
        assert!(matches!(now, Some(Mark::Index(_))));
        assert_ne!(now, before, "write {id} is not seen");
        assert_eq!(read_from_db(&db_path, &[id], &[]).unwrap()[0].title, format!("N{id}"));
        assert_eq!(mark(&db_path), now, "reading looks like a write");
        before = now;
    }
    unsafe { sqlite3_close(db) };
    let _ = std::fs::remove_dir_all(&dir);
}

/// On some builds of Windows asking for the list writes the settings of every app, which must not lead to another look.
#[test]
fn only_a_notification_changes_what_is_there() {
    let dir = std::env::temp_dir().join(format!("sheen-notify-there-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("wpndatabase.db");
    assert_eq!(there(&path), None);
    create_test_wpndb(&path);
    assert_eq!(there(&path), None, "a list that looks different is left to Windows");

    let c_path = CString::new(path.to_string_lossy().as_bytes()).unwrap();
    let mut db = null_mut();
    assert_eq!(unsafe { sqlite3_open_v2(c_path.as_ptr(), &mut db, 2, null()) }, 0);
    let run = |sql: &str| {
        let sql = CString::new(sql).unwrap();
        assert_eq!(unsafe { sqlite3_exec(db, sql.as_ptr(), null(), null_mut(), null_mut()) }, 0);
    };
    run("PRAGMA journal_mode=WAL; ALTER TABLE Notification ADD COLUMN Type TEXT DEFAULT 'toast';
         ALTER TABLE Notification ADD COLUMN DataVersion INTEGER DEFAULT 0;
         CREATE TABLE HandlerSettings (HandlerId INTEGER, SettingKey TEXT, Value INTEGER);
         INSERT INTO HandlerSettings VALUES (1, 's:toast', 1), (1, 's:audio', 1)");
    let ids = || there(&path).unwrap().iter().map(|r| r[0].clone()).collect::<Vec<_>>();
    assert_eq!(ids(), ["10", "20"]);
    let mut was = there(&path);
    for _ in 0..8 {
        let before = mark(&path);
        run("UPDATE HandlerSettings SET Value = Value + 1");
        assert_ne!(mark(&path), before);
        assert_eq!(there(&path), was);
    }
    run("INSERT INTO Notification (Id, HandlerId, Type) VALUES (30, 1, 'badge')");
    assert_eq!(there(&path), was, "a number on an icon is no notification");
    for (sql, why) in [
        ("UPDATE Notification SET DataVersion = 1 WHERE Id = 10", "changed in place"),
        ("INSERT INTO Notification (Id, HandlerId, Type) VALUES (40, 1, 'toast')", "a new one"),
        ("DELETE FROM Notification WHERE Id = 20", "one less"),
    ] {
        run(sql);
        let now = there(&path);
        assert_ne!(now, was, "{why}");
        was = now;
    }
    assert_eq!(ids(), ["10", "40"]);
    unsafe { sqlite3_close(db) };
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn notify_watcher_starts_and_stops_cleanly() {
    let tx = start(Arc::new(|_| {}));
    let _ = tx.send(Cmd::Look);
    std::thread::sleep(std::time::Duration::from_millis(50));
    stop();
    drop(tx);
}
