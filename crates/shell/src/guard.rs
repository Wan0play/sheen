//! A second, tiny process that waits for the first one to end. However that happens, the
//! Windows taskbar comes back.
use sheen_core::i18n::tr;
use sheen_platform::{taskbar, util};
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::time::Duration;
use windows::core::HSTRING;
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;

/// What a program that has panicked ends with.
pub const PANIC: u32 = 101;

fn spawn(how: &str, pid: u32) {
    if let Ok(exe) = std::env::current_exe() {
        // Its own process group, so closing a console does not take it along.
        let _ = Command::new(exe).args([how, &pid.to_string()]).creation_flags(CREATE_NEW_PROCESS_GROUP.0 | DETACHED_PROCESS.0).spawn();
    }
}
pub fn start() {
    spawn("--guard", std::process::id());
}
/// The guard is started by a process that ends at once. That way it belongs to nobody, and
/// "End process tree" in Task Manager does not reach it.
pub fn detach(pid: u32) {
    spawn("--watch", pid);
}

/// Windows closes a copy from the Store to update it. This asks it to start the new one.
pub fn return_after_update() {
    use windows::Win32::System::Recovery::*;
    let _ = unsafe { RegisterApplicationRestart(None, RESTART_NO_CRASH | RESTART_NO_HANG | RESTART_NO_REBOOT) };
}
/// Before it updates or removes a copy from the Store, Windows ends all its processes, this one too. It says so a moment
/// earlier, and that is when the taskbar has to come back.
fn package_goes(main: u32) -> windows::core::Result<windows::ApplicationModel::PackageCatalog> {
    use windows::ApplicationModel::*;
    use windows::Foundation::TypedEventHandler;
    let c = PackageCatalog::OpenForCurrentPackage()?;
    c.PackageUninstalling(&TypedEventHandler::new(|_, a: windows::core::Ref<PackageUninstallingEventArgs>| {
        crate::install::trace(&format!("uninstalling {:?}", a.as_ref().and_then(|a| a.Progress().ok())));
        taskbar::restore();
        crate::install::trace("restored");
        Ok(())
    }))?;
    // An update may also wait until Sheen ends by itself. If it still runs a moment later, all is as it was.
    let busy = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    c.PackageUpdating(&TypedEventHandler::new(move |_, a: windows::core::Ref<PackageUpdatingEventArgs>| {
        use std::sync::atomic::Ordering::SeqCst;
        crate::install::trace(&format!("updating {:?}", a.as_ref().and_then(|a| a.Progress().ok())));
        if taskbar::hidden() && !busy.swap(true, SeqCst) {
            taskbar::restore();
            crate::install::trace("restored");
            let busy = busy.clone();
            util::thread("update", move || {
                if !ended(main, Duration::from_secs(4)) {
                    taskbar::hide();
                    taskbar::finish(Duration::from_secs(2));
                    crate::install::trace("hidden again");
                }
                busy.store(false, SeqCst);
            });
        }
        Ok(())
    }))?;
    Ok(c)
}

/// The guard itself.
pub fn watch(pid: u32) {
    let _catalog = sheen_core::in_store().then(|| {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let c = package_goes(pid);
        crate::install::trace(&format!("catalog {:?}", c.as_ref().map(drop)));
        c
    });
    let code = unsafe {
        let Ok(p) = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return taskbar::restore();
        };
        // Holds almost nothing in memory while it waits.
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
        let started = util::now();
        WaitForSingleObject(p, INFINITE);
        let mut code = 0;
        let _ = GetExitCodeProcess(p, &mut code);
        let _ = CloseHandle(p);
        (code, util::now() - started)
    };
    // Windows would leave the others hidden for good if it died while one window was shown in full.
    sheen_platform::peek::clear();
    // The next copy may be there already. It looks after the taskbar itself.
    if !taskbar_running() {
        taskbar::restore();
    }
    let second = Duration::from_secs(1);
    std::thread::sleep(second * 2);
    taskbar::settle();
    // If the program's file is gone, an antivirus may have taken it away. That is for the person to judge, so the version
    // before it comes back only when they say so. Their taskbar is there already.
    if !taskbar_running() {
        if let Ok(exe) = std::env::current_exe() {
            if !exe.is_file() && crate::update::has_backup(&exe) && wanted_back() {
                if let Some(restored) = crate::update::recover_from_backup(&exe, env!("CARGO_PKG_VERSION")) {
                    let _ = Command::new(&restored).creation_flags(CREATE_NEW_PROCESS_GROUP.0 | DETACHED_PROCESS.0).spawn();
                    return;
                }
            }
        }
    }
    // Come back after a crash, but not in circles, and not when somebody ended it on purpose.
    let (code, lived) = code;
    if (code == PANIC || code >= 0xC000_0000) && lived > 60 {
        if let Ok(exe) = std::env::current_exe() {
            if let Ok(mut child) = Command::new(exe).spawn() {
                std::thread::sleep(Duration::from_millis(500));
                if matches!(child.try_wait(), Ok(None)) {
                    return;
                }
            }
        }
    }
    // Explorer itself may be down, or just starting. Wait until there is a taskbar to give back,
    // unless another copy has taken over.
    for _ in 0..600 {
        if !taskbar::hidden() || taskbar_running() {
            break;
        }
        std::thread::sleep(second);
        taskbar::restore();
        if !taskbar::hidden() {
            std::thread::sleep(second * 2);
            taskbar::settle();
        }
    }
}

fn wanted_back() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::*;
    let text = [
        tr("The file of Sheen is no longer on this PC. An antivirus program may have removed it."),
        tr("If it named a threat, look at that first."),
        tr("The version before it is still here. Do you want to go back to it?"),
    ]
    .join("\n\n");
    unsafe { MessageBoxW(None, &HSTRING::from(text), &HSTRING::from(sheen_core::APP), MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2 | MB_SETFOREGROUND) == IDYES }
}

/// Each data folder has its own instance.
fn mutex_name(prefix: &str, dir: &std::path::Path) -> String {
    let id = dir.to_string_lossy().to_lowercase().bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
    format!("Local\\{prefix}-{id:016x}")
}
fn name() -> HSTRING {
    HSTRING::from(mutex_name("SheenShell", &util::instance_dir()))
}
fn taskbar_name() -> HSTRING {
    HSTRING::from(mutex_name("SheenTaskbar", &util::instance_dir()))
}
fn taskbar_running() -> bool {
    unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &taskbar_name()).map(|m| CloseHandle(m)).is_ok() }
}
static TASKBAR_MUTEX: std::sync::Mutex<Option<isize>> = std::sync::Mutex::new(None);
/// Hold a separate mutex while this instance owns the taskbar, so `--try` or `replace_taskbar = false`
/// does not stop a crashed copy's guard from restoring the taskbar.
pub fn claim_taskbar(on: bool) {
    let mut held = TASKBAR_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
    if on {
        if held.is_none() {
            unsafe {
                if let Ok(m) = CreateMutexW(None, false, &taskbar_name()) {
                    *held = Some(m.0 as isize);
                }
            }
        }
    } else if let Some(h) = held.take() {
        unsafe {
            let _ = CloseHandle(HANDLE(h as _));
        }
    }
}
/// `true` when this is the only instance using this data folder.
pub fn alone() -> bool {
    unsafe {
        let Ok(m) = CreateMutexW(None, false, &name()) else { return false };
        // Kept open until the process ends, but not if it belongs to somebody else: it would outlive them.
        let ours = GetLastError() != ERROR_ALREADY_EXISTS;
        if !ours {
            let _ = CloseHandle(m);
        }
        ours
    }
}
/// Wait for a process to end, but not for longer than that.
pub fn ended(pid: u32, time: Duration) -> bool {
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else { return true };
        let gone = WaitForSingleObject(p, u32::try_from(time.as_millis()).unwrap_or(u32::MAX - 1)) == WAIT_OBJECT_0;
        let _ = CloseHandle(p);
        gone
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn taskbar_and_instance_mutex_names_are_distinct_and_case_insensitive() {
        let a = Path::new(r"E:\apps\Sheen\data");
        let b = Path::new(r"e:\APPS\sheen\DATA");
        assert_eq!(mutex_name("SheenShell", a), mutex_name("SheenShell", b));
        assert_eq!(mutex_name("SheenTaskbar", a), mutex_name("SheenTaskbar", b));
        assert_ne!(mutex_name("SheenShell", a), mutex_name("SheenTaskbar", a));
    }
}
