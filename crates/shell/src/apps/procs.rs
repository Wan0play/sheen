//! Measuring: processes, processor, memory, disks, network, graphics; what starts with Windows; services.
use sheen_apps::raw::{self, Raw};
use sheen_apps::tasks::{DiskNow, NetNow, Now, Priority, Proc, Service, Start};
use sheen_platform::stats;
use sheen_platform::util::{self, reg_bytes, reg_keys, reg_text, reg_u32};
use sheen_platform::wins;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Instant;
use windows::core::*;
use windows::Wdk::System::SystemInformation::*;
use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::System::Performance::*;
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Services::*;
use windows::Win32::System::SystemInformation::*;
use windows::Win32::System::Threading::*;

/// Without these there is no Windows.
const VITAL: &[&str] = &["system", "registry", "secure system", "memory compression", "smss.exe", "csrss.exe", "wininit.exe", "winlogon.exe", "services.exe", "lsass.exe", "lsaiso.exe"];

/// What stays the same for as long as a process lives.
#[derive(Clone)]
struct Known {
    created: u64,
    exe: String,
    name: String,
}
#[derive(Default)]
pub struct Sampler {
    known: HashMap<u32, Known>,
    names: HashMap<String, String>,
    /// Processor time, bytes read and written.
    was: HashMap<u32, (u64, u64)>,
    at: Option<Instant>,
    cores: Vec<(u64, u64)>,
    drives: HashMap<u32, stats_at::Work>,
    nets: HashMap<u64, (u64, u64)>,
    gpu: sheen_platform::gpu::Gpu,
    windows: wins::Lister,
    clock: Clock,
    cpu_name: Option<String>,
    admin: Option<bool>,
}
mod stats_at {
    #[derive(Clone, Copy)]
    pub struct Work {
        pub idle: i64,
        pub time: i64,
        pub read: i64,
        pub written: i64,
    }
}

/// Ask the kernel for a table that grows while it is asked for.
fn table(class: i32, first: usize) -> Vec<u64> {
    let mut buf = vec![0u64; first / 8];
    for _ in 0..6 {
        let mut n = 0u32;
        let r = unsafe { NtQuerySystemInformation(SYSTEM_INFORMATION_CLASS(class), buf.as_mut_ptr() as _, (buf.len() * 8) as u32, &mut n) };
        if r.is_ok() {
            return buf;
        }
        buf = vec![0u64; (n as usize).max(buf.len() * 8) / 8 * 5 / 4 + 512];
    }
    vec![]
}
fn bytes(v: &[u64]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, size_of_val(v)) }
}
fn processes() -> Vec<Raw> {
    let t = table(5, 512 << 10);
    raw::processes(bytes(&t), t.as_ptr() as usize)
}

/// How fast the processor runs just now, compared to what is written on it.
#[derive(Default)]
struct Clock {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
    base: f32,
    dead: bool,
}
impl Clock {
    fn read(&mut self) -> f32 {
        if self.dead {
            return self.base;
        }
        unsafe {
            if self.query.0.is_null() {
                self.base = reg_u32(HKEY_LOCAL_MACHINE, CPU, "~MHz").unwrap_or(0) as f32 / 1000.0;
                if PdhOpenQueryW(PCWSTR::null(), 0, &mut self.query) != 0 || PdhAddEnglishCounterW(self.query, w!(r"\Processor Information(_Total)\% Processor Performance"), 0, &mut self.counter) != 0
                {
                    self.dead = true;
                    return self.base;
                }
            }
            let mut v = PDH_FMT_COUNTERVALUE::default();
            if PdhCollectQueryData(self.query) != 0 || PdhGetFormattedCounterValue(self.counter, PDH_FMT_DOUBLE, None, &mut v) != 0 {
                return self.base;
            }
            let k = v.Anonymous.doubleValue as f32 / 100.0;
            if k.is_finite() && k > 0.05 && k < 4.0 {
                self.base * k
            } else {
                self.base
            }
        }
    }
}
const CPU: &str = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0";

impl Sampler {
    pub fn read(&mut self) -> Now {
        let now = Instant::now();
        let secs = self.at.replace(now).map(|t| (now - t).as_secs_f64().max(0.05));
        let cores_now = raw::cores(bytes(&table(8, 48 * 256))).into_iter().take_while(|c| c.1 > 0).collect::<Vec<_>>();
        let load = |a: (u64, u64), b: (u64, u64)| {
            let (idle, all) = (b.0.saturating_sub(a.0) as f64, b.1.saturating_sub(a.1) as f64);
            if all > 0.0 {
                (1.0 - idle / all).clamp(0.0, 1.0) as f32
            } else {
                0.0
            }
        };
        let cores: Vec<f32> = if self.cores.len() == cores_now.len() { self.cores.iter().zip(&cores_now).map(|(a, b)| load(*a, *b)).collect() } else { vec![0.0; cores_now.len()] };
        let whole: u64 = if self.cores.len() == cores_now.len() { self.cores.iter().zip(&cores_now).map(|(a, b)| b.1.saturating_sub(a.1)).sum() } else { 0 };
        let cpu = if cores.is_empty() { 0.0 } else { cores.iter().sum::<f32>() / cores.len() as f32 };
        self.cores = cores_now;

        let (engines, gpu) = self.gpu.sample(true);
        let mut titles: HashMap<u32, (Vec<String>, bool)> = HashMap::new();
        for w in self.windows.list() {
            let e = titles.entry(w.pid).or_default();
            e.0.push(w.title);
            e.1 |= wins::hung(w.hwnd);
        }
        let raw = processes();
        let alive: HashSet<u32> = raw.iter().map(|r| r.pid).collect();
        self.known.retain(|p, _| alive.contains(p));
        let mut was = HashMap::with_capacity(raw.len());
        let mut procs = Vec::with_capacity(raw.len());
        let (mut threads, mut handles) = (0, 0);
        for r in raw {
            // The time nothing is done is no process.
            if r.pid == 0 {
                continue;
            }
            threads += r.threads;
            handles += r.handles;
            let k = self.known(&r);
            let old = self.was.get(&r.pid).filter(|_| k.1);
            let k = k.0;
            let io = r.read.wrapping_add(r.written);
            let cpu = old.map_or(0.0, |o| if whole > 0 { (r.used.saturating_sub(o.0) as f64 / whole as f64).min(1.0) as f32 } else { 0.0 });
            let disk = old.zip(secs).map_or(0.0, |(o, s)| io.saturating_sub(o.1) as f64 / s);
            was.insert(r.pid, (r.used, io));
            let (windows, hung) = titles.remove(&r.pid).unwrap_or_default();
            procs.push(Proc {
                pid: r.pid,
                parent: r.parent,
                vital: r.pid <= 4 || VITAL.contains(&r.name.to_lowercase().as_str()),
                exe: k.exe,
                name: k.name,
                windows,
                hung,
                cpu,
                memory: r.memory,
                disk,
                gpu: self.gpu.by_process.get(&r.pid).copied().unwrap_or(0.0),
                threads: r.threads,
                handles: r.handles,
                eco: eco(r.pid),
            });
        }
        self.was = was;
        let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        let mut p = PERFORMANCE_INFORMATION { cb: size_of::<PERFORMANCE_INFORMATION>() as u32, ..Default::default() };
        unsafe {
            let _ = GlobalMemoryStatusEx(&mut m);
            let _ = GetPerformanceInfo(&mut p, p.cb);
        }
        let page = p.PageSize as u64;
        Now {
            procs,
            cpu,
            cores,
            cpu_name: self.cpu_name.get_or_insert_with(|| reg_text(HKEY_LOCAL_MACHINE, CPU, "ProcessorNameString").unwrap_or_default().trim().to_string()).clone(),
            clock: self.clock.read(),
            memory: m.ullTotalPhys - m.ullAvailPhys,
            memory_total: m.ullTotalPhys,
            committed: p.CommitTotal as u64 * page,
            commit_limit: p.CommitLimit as u64 * page,
            cached: p.SystemCache as u64 * page,
            disks: self.disks(),
            nets: self.nets(secs),
            gpu: engines,
            gpu_name: gpu.name,
            gpu_memory: gpu.used.unwrap_or(0),
            gpu_total: gpu.total,
            gpu_heat: gpu.temperature,
            threads,
            handles,
            uptime: unsafe { GetTickCount64() } / 1000,
            admin: *self.admin.get_or_insert_with(|| wins::elevated(std::process::id())),
        }
    }
    /// Its file and name, and whether it was there the last time: numbers of processes are used again.
    fn known(&mut self, r: &Raw) -> (Known, bool) {
        if let Some(k) = self.known.get(&r.pid).filter(|k| k.created == r.created) {
            return (k.clone(), true);
        }
        let exe = util::process_path(r.pid).unwrap_or_default();
        let name = if exe.is_empty() {
            match r.name.strip_suffix(".exe") {
                Some("svchost") => "Service Host".into(),
                Some("dwm") => "Desktop Window Manager".into(),
                Some("csrss") => "Client Server Runtime Process".into(),
                Some("winlogon") => "Windows Logon".into(),
                Some("lsass") => "Local Security Authority Process".into(),
                Some("services") => "Services and Controller app".into(),
                Some("smss") => "Windows Session Manager".into(),
                Some("wininit") => "Windows Start-Up Application".into(),
                Some("fontdrvhost") => "Usermode Font Driver Host".into(),
                Some("MsMpEng") => "Antimalware Service Executable".into(),
                Some(n) => n.to_string(),
                None => r.name.clone(),
            }
        } else {
            self.names.entry(exe.to_lowercase()).or_insert_with(|| wins::describe(&exe)).clone()
        };
        let k = Known { created: r.created, exe, name };
        self.known.insert(r.pid, k.clone());
        (k, false)
    }
    fn disks(&mut self) -> Vec<DiskNow> {
        let mut seen: HashMap<u32, stats_at::Work> = HashMap::new();
        let out = stats::disks()
            .into_iter()
            .map(|d| {
                let mut now = DiskNow { name: format!("{} ({}:)", if d.label.is_empty() { "Local Disk" } else { &d.label }, d.letter), free: d.free, total: d.total, ..Default::default() };
                let Some(n) = stats::drive(d.letter) else { return now };
                let Some(w) = seen.get(&n).copied().or_else(|| stats::drive_work(n).map(|p| stats_at::Work { idle: p.IdleTime, time: p.QueryTime, read: p.BytesRead, written: p.BytesWritten })) else {
                    return now;
                };
                seen.insert(n, w);
                if let Some(o) = self.drives.get(&n) {
                    let time = w.time - o.time;
                    if time > 0 {
                        let dt = time as f64;
                        now.busy = (1.0 - (w.idle - o.idle) as f64 / dt).clamp(0.0, 1.0) as f32;
                        now.read = (w.read - o.read).max(0) as f64 / (dt / 1e7);
                        now.write = (w.written - o.written).max(0) as f64 / (dt / 1e7);
                    }
                }
                now
            })
            .collect();
        self.drives = seen;
        out
    }
    fn nets(&mut self, secs: Option<f64>) -> Vec<NetNow> {
        let mut out = vec![];
        let mut seen = HashMap::new();
        unsafe {
            let mut t: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
            if GetIfTable2(&mut t).is_err() || t.is_null() {
                return out;
            }
            let rows = std::slice::from_raw_parts((*t).Table.as_ptr(), (*t).NumEntries as usize);
            let mut aliases: HashMap<String, usize> = HashMap::new();
            for r in rows {
                // Real hardware that is connected; everything else only passes on what goes through it.
                let real = r.InterfaceAndOperStatusFlags._bitfield & 0b11 == 0b01;
                if !real || r.OperStatus != IfOperStatusUp || !matches!(r.Type, 6 | 71 | 243 | 244) {
                    continue;
                }
                let id = r.InterfaceLuid.Value;
                let (down, up) = match (self.nets.get(&id), secs) {
                    (Some(o), Some(s)) => (r.InOctets.saturating_sub(o.0) as f64 / s, r.OutOctets.saturating_sub(o.1) as f64 / s),
                    _ => (0.0, 0.0),
                };
                seen.insert(id, (r.InOctets, r.OutOctets));
                let alias = util::text(&r.Alias);
                let occ = aliases.entry(alias.to_lowercase()).and_modify(|c| *c += 1).or_insert(1);
                let name = if *occ > 1 { format!("{alias} ({occ})") } else { alias };
                out.push(NetNow { name, down, up, speed: r.ReceiveLinkSpeed });
            }
            FreeMibTable(t as _);
        }
        self.nets = seen;
        out
    }
}
impl Drop for Clock {
    fn drop(&mut self) {
        if !self.query.0.is_null() {
            unsafe {
                PdhCloseQuery(self.query);
            }
        }
    }
}

fn open<T>(pid: u32, rights: PROCESS_ACCESS_RIGHTS, f: impl FnOnce(HANDLE) -> Result<T>) -> Result<T> {
    unsafe {
        let p = OpenProcess(rights, false, pid)?;
        let r = f(p);
        let _ = CloseHandle(p);
        r
    }
}
fn eco(pid: u32) -> bool {
    let mut s = PROCESS_POWER_THROTTLING_STATE { Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION, ..Default::default() };
    open(pid, PROCESS_QUERY_LIMITED_INFORMATION, |p| unsafe { GetProcessInformation(p, ProcessPowerThrottling, &mut s as *mut _ as _, size_of_val(&s) as u32) }).is_ok()
        && s.StateMask & PROCESS_POWER_THROTTLING_EXECUTION_SPEED != 0
}
pub fn set_eco(pid: u32, on: bool) -> Result<()> {
    let s = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: if on { PROCESS_POWER_THROTTLING_EXECUTION_SPEED } else { 0 },
    };
    open(pid, PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION, |p| unsafe {
        if on {
            SetPriorityClass(p, IDLE_PRIORITY_CLASS)?;
        } else if GetPriorityClass(p) == IDLE_PRIORITY_CLASS.0 {
            SetPriorityClass(p, NORMAL_PRIORITY_CLASS)?;
        }
        SetProcessInformation(p, ProcessPowerThrottling, &s as *const _ as _, size_of_val(&s) as u32)
    })
}
pub fn set_priority(pid: u32, to: Priority) -> Result<()> {
    let c = match to {
        Priority::Realtime => REALTIME_PRIORITY_CLASS,
        Priority::High => HIGH_PRIORITY_CLASS,
        Priority::Above => ABOVE_NORMAL_PRIORITY_CLASS,
        Priority::Normal => NORMAL_PRIORITY_CLASS,
        Priority::Below => BELOW_NORMAL_PRIORITY_CLASS,
        Priority::Low => IDLE_PRIORITY_CLASS,
    };
    open(pid, PROCESS_SET_INFORMATION, |p| unsafe { SetPriorityClass(p, c) })
}
pub fn end(pid: u32) -> Result<()> {
    open(pid, PROCESS_TERMINATE, |p| unsafe { TerminateProcess(p, 1) })
}
/// A process and all it has started, the last ones first. A parent's number may have been given to a newer process,
/// which has started nobody that is older than itself.
pub fn tree(root: u32) -> Vec<u32> {
    let all = processes();
    if root <= 4 || all.iter().any(|r| r.pid == root && VITAL.contains(&r.name.to_lowercase().as_str())) {
        return vec![];
    }
    let born: HashMap<u32, u64> = all.iter().map(|r| (r.pid, r.created)).collect();
    let mut out = vec![root];
    let mut i = 0;
    while i < out.len() {
        let me = out[i];
        for r in &all {
            let later = born.get(&me).is_some_and(|b| r.created >= *b);
            if r.parent == me && later && r.pid > 4 && !out.contains(&r.pid) && !VITAL.contains(&r.name.to_lowercase().as_str()) {
                out.push(r.pid);
            }
        }
        i += 1;
    }
    out.reverse();
    out
}

// What starts with Windows.

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";
const PACKAGES: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData";

fn values(root: HKEY, path: &str) -> Vec<String> {
    let mut out = vec![];
    unsafe {
        let mut k = HKEY::default();
        if RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ, &mut k).is_ok() {
            loop {
                let (mut b, mut n) = (vec![0u16; 16384], 16384);
                if RegEnumValueW(k, out.len() as u32, Some(PWSTR(b.as_mut_ptr())), &mut n, None, None, None, None).is_err() {
                    break;
                }
                out.push(String::from_utf16_lossy(&b[..n as usize]));
            }
            let _ = RegCloseKey(k);
        }
    }
    out
}
fn expand(s: &str) -> String {
    unsafe {
        let s = HSTRING::from(s);
        let mut b = vec![0u16; 4096];
        let n = windows::Win32::System::Environment::ExpandEnvironmentStringsW(&s, Some(&mut b)) as usize;
        if n == 0 || n > b.len() {
            s.to_string()
        } else {
            util::text(&b)
        }
    }
}
/// `key` says where it is switched: who it is for, the place of the switch, and its name there.
pub fn starts() -> Vec<Start> {
    let mut out = vec![];
    for (root, who, path, place) in [(HKEY_CURRENT_USER, "user", RUN, "Run"), (HKEY_LOCAL_MACHINE, "all", RUN, "Run"), (HKEY_LOCAL_MACHINE, "all", RUN32, "Run32")] {
        for v in values(root, path) {
            let Some(line) = reg_text(root, path, &v).filter(|l| !l.is_empty()) else { continue };
            let (exe, _) = raw::command(&expand(&line), |p| Path::new(p).is_file());
            let on = raw::approved(reg_bytes(root, &format!("{APPROVED}\\{place}"), &v).as_deref());
            let name = if Path::new(&exe).is_file() { wins::describe(&exe) } else { v.clone() };
            // Many programs share one that starts them.
            let name = if ["cmd", "powershell", "rundll32", "wscript", "explorer"].contains(&util::file_stem(&exe).to_lowercase().as_str()) { v.clone() } else { name };
            out.push(Start { name, command: line, exe, key: format!("{who}|{place}|{v}"), on, admin: who == "all" });
        }
    }
    let dir = |var: &str| std::env::var(var).ok().map(|d| format!("{d}\\Microsoft\\Windows\\Start Menu\\Programs\\Startup"));
    for (root, who, d) in [(HKEY_CURRENT_USER, "user", dir("APPDATA")), (HKEY_LOCAL_MACHINE, "all", dir("ProgramData"))] {
        for f in d.iter().flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten()) {
            let v = f.file_name().to_string_lossy().into_owned();
            if v.eq_ignore_ascii_case("desktop.ini") {
                continue;
            }
            let path = f.path().to_string_lossy().into_owned();
            let on = raw::approved(reg_bytes(root, &format!("{APPROVED}\\StartupFolder"), &v).as_deref());
            out.push(Start { name: util::file_stem(&v), command: path.clone(), exe: path, key: format!("{who}|StartupFolder|{v}"), on, admin: who == "all" });
        }
    }
    // Apps from the store keep it with themselves: 2 and 4 are on, 0, 1 and 3 are off, and 3 and 4 are not for us to change.
    for p in reg_keys(HKEY_CURRENT_USER, PACKAGES) {
        for t in reg_keys(HKEY_CURRENT_USER, &format!("{PACKAGES}\\{p}")) {
            let at = format!("{PACKAGES}\\{p}\\{t}");
            let Some(state) = reg_u32(HKEY_CURRENT_USER, &at, "State") else { continue };
            if reg_bytes(HKEY_CURRENT_USER, &at, "LastDisabledTime").is_none() && reg_bytes(HKEY_CURRENT_USER, &at, "UserEnabledStartupOnce").is_none() {
                continue;
            }
            let name = p.split('_').next().unwrap_or(&p).rsplit('.').next().unwrap_or(&p).to_string();
            out.push(Start { name, command: "Store app".into(), exe: String::new(), key: format!("app|{p}|{t}"), on: matches!(state, 2 | 4), admin: matches!(state, 3 | 4) });
        }
    }
    out.sort_by_key(|s| s.name.to_lowercase());
    out
}
pub fn set_start(s: &Start, on: bool) -> bool {
    let mut parts = s.key.splitn(3, '|');
    let (Some(who), Some(place), Some(name)) = (parts.next(), parts.next(), parts.next()) else { return false };
    if who == "app" {
        return util::reg_set_u32(HKEY_CURRENT_USER, &format!("{PACKAGES}\\{place}\\{name}"), "State", if on { 2 } else { 1 }).is_ok();
    }
    let now = unsafe { GetSystemTimeAsFileTime() };
    let b = raw::approve(on, (now.dwHighDateTime as u64) << 32 | now.dwLowDateTime as u64);
    let root = if who == "user" { HKEY_CURRENT_USER } else { HKEY_LOCAL_MACHINE };
    unsafe { RegSetKeyValueW(root, &HSTRING::from(format!("{APPROVED}\\{place}")), &HSTRING::from(name), REG_BINARY.0, Some(b.as_ptr() as _), b.len() as u32) }.is_ok()
}

// Services.

pub fn services() -> Vec<Service> {
    let read = || -> Result<Vec<Service>> {
        unsafe {
            let m = OpenSCManagerW(None, None, SC_MANAGER_CONNECT | SC_MANAGER_ENUMERATE_SERVICE)?;
            let (mut need, mut n, mut from) = (0, 0, 0);
            let _ = EnumServicesStatusExW(m, SC_ENUM_PROCESS_INFO, SERVICE_WIN32, SERVICE_STATE_ALL, None, &mut need, &mut n, Some(&mut from), None);
            // As numbers of eight bytes, so that what is in it lies where it may be read.
            let mut b = vec![0u64; need as usize / 8 + 1024];
            let room = std::slice::from_raw_parts_mut(b.as_mut_ptr() as *mut u8, b.len() * 8);
            from = 0;
            let r = EnumServicesStatusExW(m, SC_ENUM_PROCESS_INFO, SERVICE_WIN32, SERVICE_STATE_ALL, Some(room), &mut need, &mut n, Some(&mut from), None);
            let mut out = vec![];
            if r.is_ok() {
                for s in std::slice::from_raw_parts(b.as_ptr() as *const ENUM_SERVICE_STATUS_PROCESSW, n as usize) {
                    let name = s.lpServiceName.to_string().unwrap_or_default();
                    let running = s.ServiceStatusProcess.dwCurrentState == SERVICE_RUNNING;
                    out.push(Service { title: s.lpDisplayName.to_string().unwrap_or_default(), pid: s.ServiceStatusProcess.dwProcessId, running, mode: mode(m, s.lpServiceName), name });
                }
            }
            let _ = CloseServiceHandle(m);
            r.map(|_| out)
        }
    };
    let mut v = read().unwrap_or_default();
    v.sort_by_key(|s| s.title.to_lowercase());
    v
}
fn mode(m: SC_HANDLE, name: PWSTR) -> String {
    unsafe {
        let Ok(s) = OpenServiceW(m, PCWSTR(name.0), SERVICE_QUERY_CONFIG) else { return String::new() };
        let mut b = vec![0u64; 1024];
        let mut need = 0;
        let ok = QueryServiceConfigW(s, Some(b.as_mut_ptr() as _), 8192, &mut need).is_ok();
        let _ = CloseServiceHandle(s);
        if !ok {
            return String::new();
        }
        match (*(b.as_ptr() as *const QUERY_SERVICE_CONFIGW)).dwStartType {
            SERVICE_AUTO_START => "Automatic",
            SERVICE_DEMAND_START => "Manual",
            SERVICE_DISABLED => "Disabled",
            _ => "",
        }
        .into()
    }
}
/// Start or stop one. Most of them need the shield, which Windows then shows.
pub fn set_service(name: &str, on: bool) -> bool {
    let direct = || -> Result<()> {
        unsafe {
            let m = OpenSCManagerW(None, None, SC_MANAGER_CONNECT)?;
            let r = (|| {
                let s = OpenServiceW(m, &HSTRING::from(name), if on { SERVICE_START } else { SERVICE_STOP })?;
                let r = if on {
                    StartServiceW(s, None)
                } else {
                    let mut st = SERVICE_STATUS::default();
                    ControlService(s, SERVICE_CONTROL_STOP, &mut st)
                };
                let _ = CloseServiceHandle(s);
                r
            })();
            let _ = CloseServiceHandle(m);
            r
        }
    };
    match direct() {
        Ok(()) => true,
        Err(e) if e.code() == HRESULT::from_win32(ERROR_ACCESS_DENIED.0) => util::run("sc.exe", &format!("{} \"{name}\"", if on { "start" } else { "stop" }), true),
        Err(_) => false,
    }
}
