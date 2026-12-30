//! A task that Windows starts when somebody signs in, through the Task Scheduler itself. No other program is run for it.
use crate::util::CoInitGuard;
use windows::core::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::TaskScheduler::{ITaskFolder, ITaskService, TaskScheduler, TASK_CREATE_OR_UPDATE, TASK_LOGON_INTERACTIVE_TOKEN};
use windows::Win32::System::Variant::VARIANT;

fn root() -> Result<ITaskFolder> {
    unsafe {
        let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        let here = VARIANT::default();
        service.Connect(&here, &here, &here, &here)?;
        service.GetFolder(&BSTR::from("\\"))
    }
}

pub fn exists(name: &str) -> bool {
    let _com = CoInitGuard::mta();
    root().and_then(|f| unsafe { f.GetTask(&BSTR::from(name)) }).is_ok()
}
/// `xml` is what the Task Scheduler shows under *Export*. A task of the same name is replaced.
pub fn register(name: &str, xml: &str) -> Result<()> {
    let _com = CoInitGuard::mta();
    let none = VARIANT::default();
    unsafe { root()?.RegisterTask(&BSTR::from(name), &BSTR::from(xml), TASK_CREATE_OR_UPDATE.0, &none, &none, TASK_LOGON_INTERACTIVE_TOKEN, &none) }.map(drop)
}
pub fn remove(name: &str) -> Result<()> {
    let _com = CoInitGuard::mta();
    unsafe { root()?.DeleteTask(&BSTR::from(name), 0) }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        register(&name, xml).expect("again");
        remove(&name).expect("remove");
        assert!(!exists(&name));
    }
}
