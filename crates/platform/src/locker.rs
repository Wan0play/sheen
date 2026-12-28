//! File-lock inspection via Windows Restart Manager and safe process suspend/resume.
use std::collections::HashSet;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::RestartManager::*;
use windows::Win32::System::Threading::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Locker {
    pub pid: u32,
    pub name: String,
    pub exe: String,
    pub app_type: String,
}

struct RmSession(u32);
impl Drop for RmSession {
    fn drop(&mut self) {
        unsafe {
            let _ = RmEndSession(self.0);
        }
    }
}

struct HandleGuard(HANDLE);
impl Drop for HandleGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

fn app_type_label(t: RM_APP_TYPE) -> &'static str {
    if t == RmMainWindow {
        "Main window"
    } else if t == RmOtherWindow {
        "Window"
    } else if t == RmService {
        "Service"
    } else if t == RmExplorer {
        "Explorer"
    } else if t == RmConsole {
        "Console"
    } else if t == RmCritical {
        "Critical"
    } else {
        "Unknown"
    }
}

/// Identify processes currently holding a file lock on `path` via Windows Restart Manager.
pub fn who_locks(path: &str) -> std::result::Result<Vec<Locker>, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    unsafe {
        let mut handle = 0u32;
        let mut key = [0u16; (CCH_RM_SESSION_KEY as usize) + 1];
        let err = RmStartSession(&mut handle, Some(0), PWSTR(key.as_mut_ptr()));
        if err != ERROR_SUCCESS {
            return Err(format!("RmStartSession failed: {}", Error::from(err).message()));
        }
        let _guard = RmSession(handle);

        let wide = HSTRING::from(trimmed);
        let files = [PCWSTR(wide.as_ptr())];
        let reg_err = RmRegisterResources(handle, Some(&files), None, None);
        if reg_err != ERROR_SUCCESS {
            return Err(format!("RmRegisterResources failed: {}", Error::from(reg_err).message()));
        }

        let mut needed = 0u32;
        let mut count = 0u32;
        let mut reason = 0u32;
        let mut infos: Vec<RM_PROCESS_INFO> = Vec::new();

        for _ in 0..8 {
            let ptr = if count == 0 { None } else { Some(infos.as_mut_ptr()) };
            let res = RmGetList(handle, &mut needed, &mut count, ptr, &mut reason);
            if res == ERROR_SUCCESS {
                let mut seen = HashSet::new();
                let mut out = Vec::new();
                for info in infos.iter().take(count as usize) {
                    let pid = info.Process.dwProcessId;
                    if pid == 0 || !seen.insert(pid) {
                        continue;
                    }
                    let name = crate::util::text(&info.strAppName);
                    let exe = crate::util::process_path(pid).unwrap_or_default();
                    let name = if name.is_empty() { crate::util::file_stem(&exe) } else { name };
                    out.push(Locker { pid, name, exe, app_type: app_type_label(info.ApplicationType).to_string() });
                }
                return Ok(out);
            }
            if res != ERROR_MORE_DATA {
                return Err(format!("RmGetList failed: {}", Error::from(res).message()));
            }
            let cap = (needed as usize).max(infos.len().saturating_add(4));
            infos.resize(cap, RM_PROCESS_INFO::default());
            count = infos.len() as u32;
        }
        Err("RmGetList kept reporting ERROR_MORE_DATA".into())
    }
}

/// Suspend or resume a process via `ntdll.dll` (`NtSuspendProcess` / `NtResumeProcess`).
/// Refuses PID 0, the current process, and the desktop shell process.
pub fn suspend_process(pid: u32, suspend: bool) -> bool {
    if pid == 0 || pid == std::process::id() || crate::wins::is_shell(pid) {
        return false;
    }
    unsafe {
        let Ok(ntdll) = GetModuleHandleW(w!("ntdll.dll")) else {
            return false;
        };
        let proc_name = if suspend { s!("NtSuspendProcess") } else { s!("NtResumeProcess") };
        let Some(addr) = GetProcAddress(ntdll, proc_name) else {
            return false;
        };
        let Ok(handle) = OpenProcess(PROCESS_SUSPEND_RESUME, false, pid) else {
            return false;
        };
        let _guard = HandleGuard(handle);
        let f: unsafe extern "system" fn(HANDLE) -> i32 = std::mem::transmute(addr);
        f(handle) >= 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn empty_path_returns_empty_without_error() {
        assert_eq!(who_locks("   ").unwrap(), Vec::<Locker>::new());
    }

    #[test]
    fn detects_self_locked_temp_file() {
        let path = std::env::temp_dir().join(format!("sheen-locker-test-{}.tmp", std::process::id()));
        let mut file = std::fs::OpenOptions::new().create(true).write(true).truncate(true).open(&path).unwrap();
        writeln!(file, "lock").unwrap();
        file.flush().unwrap();
        let path_str = path.to_string_lossy().into_owned();
        let lockers = who_locks(&path_str).unwrap();
        let my_pid = std::process::id();
        assert!(lockers.iter().any(|l| l.pid == my_pid), "expected current pid {my_pid} in lockers: {lockers:?}");
        drop(file);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn suspend_process_refuses_self_and_zero() {
        assert!(!suspend_process(0, true));
        assert!(!suspend_process(std::process::id(), true));
        assert!(!suspend_process(std::process::id(), false));
    }
}
