//! On its own on purpose: nothing else in this program uses COM, just as when Sheen is started only to make or remove its task.
use sheen_platform::logon::{exists, program, register, remove};

#[test]
fn a_task_can_be_made_found_and_removed() {
    let name = format!("SheenTest{}", std::process::id());
    assert!(!exists(&name));
    // Starts nothing: it has no trigger.
    let xml = "<Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\"><Actions><Exec><Command>whoami.exe</Command></Exec></Actions></Task>";
    match register(&name, xml) {
        Ok(()) => {}
        // Some accounts may not make tasks at all.
        Err(e) if e.code().0 as u32 == 0x8007_0005 => return,
        Err(e) => panic!("{e}"),
    }
    assert!(exists(&name));
    assert_eq!(program(&name).as_deref(), Some("whoami.exe"));
    register(&name, xml).expect("again");
    remove(&name).expect("remove");
    assert!(!exists(&name));
    assert_eq!(program(&name), None);
}
