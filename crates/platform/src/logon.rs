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

/// Everything that `f` holds of the Task Scheduler is let go before COM is. The other way round, in a program that has no
/// other use for COM, its library is gone by then, and the program ends right there.
fn ask<T>(f: impl FnOnce(ITaskFolder) -> Result<T>) -> Result<T> {
    let _com = CoInitGuard::mta();
    root().and_then(f)
}

pub fn exists(name: &str) -> bool {
    ask(|f| unsafe { f.GetTask(&BSTR::from(name)) }.map(drop)).is_ok()
}
/// The program that a task starts. `None` if there is no such task.
pub fn program(name: &str) -> Option<String> {
    let xml = ask(|f| {
        let task = unsafe { f.GetTask(&BSTR::from(name)) }?;
        let xml = unsafe { task.Xml() }?;
        Ok(xml.to_string())
    });
    command(&xml.ok()?)
}
fn command(xml: &str) -> Option<String> {
    let line = xml.split_once("<Command>")?.1.split_once("</Command>")?.0;
    Some([("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&apos;", "'"), ("&amp;", "&")].iter().fold(line.trim().trim_matches('"').to_string(), |s, (a, b)| s.replace(a, b)))
}
/// `xml` is what the Task Scheduler shows under *Export*. A task of the same name is replaced.
pub fn register(name: &str, xml: &str) -> Result<()> {
    let none = VARIANT::default();
    ask(|f| unsafe { f.RegisterTask(&BSTR::from(name), &BSTR::from(xml), TASK_CREATE_OR_UPDATE.0, &none, &none, TASK_LOGON_INTERACTIVE_TOKEN, &none) }.map(drop))
}
pub fn remove(name: &str) -> Result<()> {
    ask(|f| unsafe { f.DeleteTask(&BSTR::from(name), 0) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_program_of_a_task_is_read_as_it_was_written() {
        assert_eq!(command("<Exec>\r\n<Command>E:\\Apps &amp; Games\\Sheen&apos;s\\sheen.exe</Command></Exec>").as_deref(), Some("E:\\Apps & Games\\Sheen's\\sheen.exe"));
        assert_eq!(command("<Actions/>"), None);
    }
}
