//! Which programs are using the microphone or the camera right now.
use crate::util::{text, Event, RegWatchGuard, WatchGuard};
use crate::Post;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct InUse {
    /// Program paths or app ids.
    pub microphone: Vec<String>,
    pub camera: Vec<String>,
}
const STORE: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore";

static WATCH_GUARD: Mutex<Option<WatchGuard>> = Mutex::new(None);

struct KeyGuard(HKEY);
impl Drop for KeyGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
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

fn children(path: &str) -> Vec<String> {
    unsafe {
        let mut k = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(path), None, KEY_READ, &mut k).is_err() {
            return vec![];
        }
        let _guard = KeyGuard(k);
        let mut out = vec![];
        for i in 0.. {
            let (mut b, mut n) = ([0u16; 256], 256u32);
            if RegEnumKeyExW(k, i, Some(PWSTR(b.as_mut_ptr())), &mut n, None, None, None, None).is_err() {
                break;
            }
            out.push(String::from_utf16_lossy(&b[..n as usize]));
        }
        out
    }
}

#[derive(Default)]
struct Running {
    exes: HashMap<String, Vec<u32>>,
    unreadable_names: HashMap<String, Vec<u32>>,
    families: HashMap<String, Vec<u32>>,
}

impl Running {
    fn snapshot() -> Option<Self> {
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
            let mut out = Self::default();
            let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut more = Process32FirstW(snap, &mut entry).is_ok();
            let mut path_buf = [0u16; 1024];
            let mut aumid_buf = [0u16; 256];
            while more {
                let pid = entry.th32ProcessID;
                if pid > 4 {
                    if let Ok(proc_h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                        let mut plen = path_buf.len() as u32;
                        if QueryFullProcessImageNameW(proc_h, PROCESS_NAME_WIN32, PWSTR(path_buf.as_mut_ptr()), &mut plen).is_ok() {
                            let p = String::from_utf16_lossy(&path_buf[..plen as usize]).to_lowercase();
                            out.exes.entry(p).or_default().push(pid);
                        } else {
                            let name = text(&entry.szExeFile).to_lowercase();
                            if !name.is_empty() {
                                out.unreadable_names.entry(name).or_default().push(pid);
                            }
                        }
                        let mut alen = aumid_buf.len() as u32;
                        if GetApplicationUserModelId(proc_h, &mut alen, Some(PWSTR(aumid_buf.as_mut_ptr()))).is_ok() {
                            let aumid = text(&aumid_buf);
                            if let Some(family) = aumid.split('!').next() {
                                if !family.is_empty() {
                                    out.families.entry(family.to_lowercase()).or_default().push(pid);
                                }
                            }
                        }
                        let _ = CloseHandle(proc_h);
                    } else {
                        let name = text(&entry.szExeFile).to_lowercase();
                        if !name.is_empty() {
                            out.unreadable_names.entry(name).or_default().push(pid);
                        }
                    }
                }
                more = Process32NextW(snap, &mut entry).is_ok();
            }
            let _ = CloseHandle(snap);
            Some(out)
        }
    }

    fn pids_for(&self, id_or_path: &str) -> &[u32] {
        let low = id_or_path.to_lowercase();
        if let Some(pids) = self.exes.get(&low) {
            return pids;
        }
        if let Some(pids) = self.families.get(&low) {
            return pids;
        }
        let file = std::path::Path::new(&low).file_name().and_then(|n| n.to_str()).unwrap_or("");
        if !file.is_empty() {
            if let Some(pids) = self.unreadable_names.get(file) {
                return pids;
            }
        }
        &[]
    }

    fn is_live_packaged(&self, family: &str) -> bool {
        self.families.contains_key(&family.to_lowercase())
    }

    fn is_live_exe(&self, path: &str) -> bool {
        let low = path.to_lowercase();
        if self.exes.contains_key(&low) {
            return true;
        }
        let file = std::path::Path::new(&low).file_name().and_then(|n| n.to_str()).unwrap_or("");
        !file.is_empty() && self.unreadable_names.contains_key(file)
    }
}

fn using_with(what: &str, live_packaged: impl Fn(&str) -> bool, live_exe: impl Fn(&str) -> bool) -> Vec<String> {
    let base = format!("{STORE}\\{what}");
    let active = |p: &str| {
        let q = |n: &str| crate::util::reg_bytes(HKEY_CURRENT_USER, p, n).filter(|b| b.len() == 8).map(|b| u64::from_le_bytes(b.try_into().unwrap()));
        q("LastUsedTimeStart").is_some_and(|v| v > 0) && q("LastUsedTimeStop") == Some(0)
    };
    let mut out: Vec<String> = children(&base).into_iter().filter(|c| c != "NonPackaged" && active(&format!("{base}\\{c}")) && live_packaged(c)).collect();
    let desktop = format!("{base}\\NonPackaged");
    out.extend(children(&desktop).into_iter().filter(|c| active(&format!("{desktop}\\{c}"))).map(|c| c.replace('#', "\\")).filter(|p| live_exe(p)));
    // Windows' own parts are not worth an alert.
    out.retain(|p| !p.to_lowercase().contains("\\windows\\system32\\"));
    out
}

fn using(what: &str, running: Option<&Running>) -> Vec<String> {
    match running {
        Some(r) => using_with(what, |f| r.is_live_packaged(f), |e| r.is_live_exe(e)),
        None => using_with(what, |_| true, |_| true),
    }
}

fn open_active_process_handles(now: &InUse, running: Option<&Running>) -> (Vec<HandleGuard>, bool) {
    const MAX_PROC_HANDLES: usize = 62;
    let Some(r) = running else {
        return (Vec::new(), false);
    };
    let mut seen_pids = HashSet::new();
    let mut guards = Vec::new();
    let mut all_covered = true;

    for entry in now.microphone.iter().chain(&now.camera) {
        let pids = r.pids_for(entry);
        if pids.is_empty() {
            all_covered = false;
            continue;
        }
        let mut any_opened_for_entry = false;
        for &pid in pids {
            if !seen_pids.insert(pid) {
                any_opened_for_entry = true;
                continue;
            }
            if guards.len() >= MAX_PROC_HANDLES {
                all_covered = false;
                break;
            }
            if let Ok(h) = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) } {
                guards.push(HandleGuard(h));
                any_opened_for_entry = true;
            }
        }
        if !any_opened_for_entry {
            all_covered = false;
        }
    }
    (guards, all_covered)
}

/// Reports now and on every change; returns an RAII `WatchGuard` that stops and joins on drop.
pub fn watch_guarded(post: Post<InUse>) -> WatchGuard {
    let Ok(stop_evt) = Event::new_manual(None) else { return WatchGuard::empty() };
    let stop_evt = Arc::new(stop_evt);
    let stop_w = stop_evt.clone();
    let stopped = Arc::new(AtomicBool::new(false));
    let stopped_w = stopped.clone();
    let Ok(handle) = std::thread::Builder::new().name("privacy".into()).stack_size(512 * 1024).spawn(move || unsafe {
        let _com = crate::util::CoInitGuard::mta();
        let Ok(reg) = RegWatchGuard::open(HKEY_CURRENT_USER, STORE, true, REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET) else {
            return;
        };
        let mut last = InUse::default();
        loop {
            let running = Running::snapshot();
            let now = InUse { microphone: using("microphone", running.as_ref()), camera: using("webcam", running.as_ref()) };
            if now != last {
                last = now.clone();
                post(now.clone());
            }
            if stopped_w.load(Relaxed) {
                break;
            }
            let (proc_guards, timeout) = if now.microphone.is_empty() && now.camera.is_empty() {
                (Vec::new(), INFINITE)
            } else {
                let (guards, all_covered) = open_active_process_handles(&now, running.as_ref());
                (guards, if all_covered { INFINITE } else { 2000 })
            };
            let mut handles = Vec::with_capacity(2 + proc_guards.len());
            handles.push(stop_w.handle());
            handles.push(reg.handle());
            handles.extend(proc_guards.iter().map(|g| g.0));

            let r = WaitForMultipleObjects(&handles, false, timeout);
            drop(proc_guards);
            if r == WAIT_OBJECT_0 || r == WAIT_FAILED || stopped_w.load(Relaxed) {
                break;
            }
            if r.0 == WAIT_OBJECT_0.0 + 1 && reg.arm().is_err() {
                break;
            }
        }
    }) else {
        return WatchGuard::empty();
    };
    WatchGuard::new(handle, move || {
        stopped.store(true, Relaxed);
        let _ = stop_evt.set();
    })
}

/// Reports now and on every change; sleeps in between.
pub fn watch(post: Post<InUse>) {
    stop();
    let guard = watch_guarded(post);
    *WATCH_GUARD.lock().unwrap_or_else(|e| e.into_inner()) = Some(guard);
}

/// Stop the active privacy registry watcher and join its thread.
pub fn stop() {
    if let Some(g) = WATCH_GUARD.lock().unwrap_or_else(|e| e.into_inner()).take() {
        g.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn running_cross_check_filters_crashed_apps() {
        let mut r = Running::default();
        r.exes.insert(r"c:\program files\obs\obs64.exe".into(), vec![101]);
        r.unreadable_names.insert("elevated_cam.exe".into(), vec![202]);
        r.families.insert("microsoft.windows.camera_8wekyb3d8bbwe".into(), vec![303]);

        assert!(r.is_live_exe(r"C:\Program Files\OBS\obs64.exe"));
        assert!(!r.is_live_exe(r"C:\Temp\crashed_mic.exe"));
        assert!(r.is_live_exe(r"C:\Tools\elevated_cam.exe"));
        assert!(r.is_live_packaged("Microsoft.Windows.Camera_8wekyb3d8bbwe"));
        assert!(!r.is_live_packaged("Crashed.StoreApp_12345"));
        assert_eq!(r.pids_for(r"C:\Program Files\OBS\obs64.exe"), &[101]);
        assert_eq!(r.pids_for("Microsoft.Windows.Camera_8wekyb3d8bbwe"), &[303]);
    }

    #[test]
    fn watch_guarded_stops_cleanly() {
        let g = watch_guarded(Arc::new(|_| {}));
        g.stop();
    }
}
