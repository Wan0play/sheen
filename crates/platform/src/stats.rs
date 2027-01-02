//! Processor, memory, disks, network traffic. Read only while something shows them.
use std::collections::HashMap;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Ioctl::*;
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::SystemInformation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::IO::DeviceIoControl;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Disk {
    pub letter: char,
    pub label: String,
    pub free: u64,
    pub total: u64,
    /// How much of the time the drive it is on was at work, 0–1.
    pub busy: f32,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Stats {
    pub gpu_details: crate::gpu::Details,
    pub gpu: Vec<(String, f32)>,
    /// 0–1.
    pub cpu: f32,
    pub mem_used: u64,
    pub mem_total: u64,
    pub disks: Vec<Disk>,
    /// Bytes per second.
    pub down: f64,
    pub up: f64,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Process {
    pub exe: String,
    pub cpu: f32,
    pub memory: u64,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TrimResult {
    pub trimmed_procs: u32,
    pub before_used: u64,
    pub after_used: u64,
    pub freed_bytes: u64,
}

/// Minimum interval between automatic RAM trims so background trimming cannot thrash paging.
pub const AUTO_TRIM_COOLDOWN: Duration = Duration::from_secs(300);

/// Pure decision helper for whether periodic stats should trigger an automatic working-set trim.
pub fn should_auto_trim(enabled: bool, threshold_pct: u8, mem_used: u64, mem_total: u64, last_trim: Option<Instant>, now: Instant, cooldown: Duration) -> bool {
    if !enabled || mem_total == 0 {
        return false;
    }
    if last_trim.is_some_and(|t| now.saturating_duration_since(t) < cooldown) {
        return false;
    }
    let used_pct = (mem_used as f64 / mem_total as f64) * 100.0;
    used_pct >= threshold_pct.clamp(50, 95) as f64
}

fn phys_mem_used() -> u64 {
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    if unsafe { GlobalMemoryStatusEx(&mut m) }.is_ok() {
        m.ullTotalPhys.saturating_sub(m.ullAvailPhys)
    } else {
        0
    }
}

/// Trim process working sets across accessible user processes (and the current process) using
/// documented least-privilege Win32 APIs (`PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION`
/// + `EmptyWorkingSet`). Protected/system processes are gracefully skipped.
pub fn trim_working_sets() -> TrimResult {
    let before_used = phys_mem_used();
    let self_pid = std::process::id();
    let mut trimmed_procs = 0u32;
    unsafe {
        if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut more = Process32FirstW(snap, &mut e).is_ok();
            while more {
                let pid = e.th32ProcessID;
                if pid > 4 && pid != self_pid {
                    if let Ok(h) = OpenProcess(PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                        if EmptyWorkingSet(h).is_ok() {
                            trimmed_procs += 1;
                        }
                        let _ = CloseHandle(h);
                    }
                }
                more = Process32NextW(snap, &mut e).is_ok();
            }
            let _ = CloseHandle(snap);
        }
        if EmptyWorkingSet(GetCurrentProcess()).is_ok() {
            trimmed_procs += 1;
        }
    }
    let after_used = phys_mem_used();
    TrimResult { trimmed_procs, before_used, after_used, freed_bytes: before_used.saturating_sub(after_used) }
}

#[derive(Default)]
pub struct Sampler {
    gpu: Option<crate::gpu::Gpu>,
    cpu: (u64, u64),
    net: Option<(u32, u64, u64, Instant)>,
    /// Idle time and clock of each drive, by its number.
    drives: HashMap<u32, (i64, i64)>,
    /// `(creation_time, kernel + user)` per PID for `top()`.
    per_process: HashMap<u32, (u64, u64)>,
    /// Bounded `(pid, created_ft) -> exe` cache avoiding per-tick `QueryFullProcessImageNameW`.
    exe_cache: HashMap<(u32, u64), String>,
    process_total: u64,
    top_at: Option<Instant>,
}

fn ft(t: FILETIME) -> u64 {
    (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64
}
fn cpu_times() -> (u64, u64) {
    let (mut i, mut k, mut u) = Default::default();
    unsafe {
        let _ = GetSystemTimes(Some(&mut i), Some(&mut k), Some(&mut u));
    }
    // Kernel time includes idle time.
    (ft(i), ft(k) + ft(u))
}

impl Sampler {
    pub fn sample(&mut self, disks: bool, disk_activity: bool, gpu_enabled: bool, details: bool) -> Stats {
        let (gpu, gpu_details) = if gpu_enabled {
            self.gpu.get_or_insert_default().sample(details)
        } else {
            self.gpu = None;
            Default::default()
        };
        let (idle, total) = cpu_times();
        let (di, dt) = (idle.saturating_sub(self.cpu.0), total.saturating_sub(self.cpu.1));
        let first = self.cpu.1 == 0;
        self.cpu = (idle, total);
        let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        let (mem_used, mem_total) = if unsafe { GlobalMemoryStatusEx(&mut m) }.is_ok() { (m.ullTotalPhys.saturating_sub(m.ullAvailPhys), m.ullTotalPhys) } else { (0, 0) };
        let now = Instant::now();
        let cur_net = traffic().map(|(idx, rx, tx)| (idx, rx, tx, now));
        let (down, up) = net_rates(self.net, cur_net);
        self.net = cur_net;
        let mut list = if disks { self::disks() } else { vec![] };
        if disk_activity && !list.is_empty() {
            self.activity(&mut list);
        } else {
            self.drives.clear();
        }
        Stats { gpu, gpu_details, cpu: if first || dt == 0 { 0.0 } else { 1.0 - di as f32 / dt as f32 }, mem_used, mem_total, disks: list, down, up }
    }

    /// Partitions of one drive share its activity, as in Task Manager.
    fn activity(&mut self, disks: &mut [Disk]) {
        let mut seen = std::collections::HashMap::new();
        for d in disks {
            let Some(n) = drive(d.letter) else { continue };
            let Some(now) = seen.get(&n).copied().or_else(|| drive_times(n)) else { continue };
            seen.insert(n, now);
            d.busy = self.drives.get(&n).map_or(0.0, |was| busy(*was, now));
        }
        self.drives = seen;
    }

    /// Drop cached per-process timings so reopening the widget starts fresh.
    pub fn clear_top(&mut self) {
        self.per_process.clear();
        self.exe_cache.clear();
        self.process_total = 0;
        self.top_at = None;
    }

    /// The hungriest programs, processes of one program added together.
    pub fn top(&mut self, n: usize, by_memory: bool) -> Vec<Process> {
        let now = Instant::now();
        // When the widget was closed (e.g. with no stats island on the bar), old deltas are stale.
        if self.top_at.is_some_and(|t| now.saturating_duration_since(t) > Duration::from_secs(5)) {
            self.clear_top();
        }
        let mut by_exe: HashMap<String, (f32, u64)> = HashMap::new();
        let mut seen = HashMap::with_capacity(self.per_process.len());
        let (_, total) = cpu_times();
        let dt = total.saturating_sub(self.process_total).max(1);
        let mut buf = [0u16; 1024];
        unsafe {
            let Ok(s) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return vec![] };
            let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut more = Process32FirstW(s, &mut e).is_ok();
            while more {
                let pid = e.th32ProcessID;
                if let Some(p) = (pid > 4).then(|| OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()).flatten() {
                    let mut c = PROCESS_MEMORY_COUNTERS_EX::default();
                    let mem = if GetProcessMemoryInfo(p, &mut c as *mut _ as _, size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32).is_ok() { c.PrivateUsage as u64 } else { 0 };
                    let (mut a, mut b, mut k, mut u) = Default::default();
                    let times_ok = GetProcessTimes(p, &mut a, &mut b, &mut k, &mut u).is_ok();
                    let (cpu, exe) = if times_ok {
                        let (created, used) = (ft(a), ft(k) + ft(u));
                        let c = process_cpu(self.per_process.get(&pid).copied(), created, used, dt);
                        seen.insert(pid, (created, used));
                        let exe = cached_exe(&mut self.exe_cache, pid, created, || {
                            let mut len = buf.len() as u32;
                            QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).map(|_| String::from_utf16_lossy(&buf[..len as usize])).unwrap_or_default()
                        });
                        (c, exe)
                    } else {
                        let mut len = buf.len() as u32;
                        let exe = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).map(|_| String::from_utf16_lossy(&buf[..len as usize])).unwrap_or_default();
                        (0.0, exe)
                    };
                    let _ = CloseHandle(p);
                    if !exe.is_empty() {
                        let entry = by_exe.entry(exe).or_insert((0.0, 0));
                        entry.0 += cpu;
                        entry.1 += mem;
                    }
                }
                more = Process32NextW(s, &mut e).is_ok();
            }
            let _ = CloseHandle(s);
        }
        self.exe_cache.retain(|&(pid, created), _| seen.get(&pid).is_some_and(|&(c, _)| c == created));
        self.per_process = seen;
        self.process_total = total;
        self.top_at = Some(now);
        let mut out: Vec<Process> = by_exe.into_iter().map(|(exe, (cpu, memory))| Process { exe, cpu, memory }).collect();
        if by_memory {
            out.sort_by_key(|p| std::cmp::Reverse(p.memory));
        } else {
            out.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then(b.memory.cmp(&a.memory)));
        }
        out.truncate(n);
        out
    }
}

/// For a look at everything once in a while: what each program took since the last one, its processes added together.
#[derive(Default)]
pub struct Census {
    cpu: (u64, u64),
    /// Start, processor time and bytes to and from disks of each process.
    was: HashMap<u32, (u64, u64, u64)>,
    drives: HashMap<u32, (i64, i64)>,
}
impl Census {
    pub fn look(&mut self, at: i64) -> sheen_core::slow::Look {
        let (idle, total) = cpu_times();
        let (di, dt) = (idle.saturating_sub(self.cpu.0), total.saturating_sub(self.cpu.1).max(1));
        let first = self.cpu.1 == 0;
        self.cpu = (idle, total);
        let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        let memory = if unsafe { GlobalMemoryStatusEx(&mut m) }.is_ok() { 1.0 - m.ullAvailPhys as f32 / m.ullTotalPhys.max(1) as f32 } else { 0.0 };
        let (mut drives, mut disks) = (HashMap::new(), vec![]);
        for l in fixed() {
            // Of several letters on one drive the first stands for all.
            let Some(n) = drive(l).filter(|n| !drives.contains_key(n)) else { continue };
            let Some(now) = drive_times(n) else { continue };
            if let Some(was) = self.drives.get(&n) {
                disks.push((l, busy(*was, now)));
            }
            drives.insert(n, now);
        }
        self.drives = drives;
        let mut by_exe: HashMap<String, (f64, f64, f64)> = HashMap::new();
        let mut seen = HashMap::with_capacity(self.was.len());
        unsafe {
            if let Ok(s) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
                let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
                let mut more = Process32FirstW(s, &mut e).is_ok();
                while more {
                    let pid = e.th32ProcessID;
                    if let Some(p) = (pid > 4).then(|| OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()).flatten() {
                        let (mut c, mut io) = (PROCESS_MEMORY_COUNTERS_EX::default(), IO_COUNTERS::default());
                        let (mut a, mut b, mut k, mut u) = Default::default();
                        let _ = GetProcessMemoryInfo(p, &mut c as *mut _ as _, size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32);
                        let _ = GetProcessIoCounters(p, &mut io);
                        if GetProcessTimes(p, &mut a, &mut b, &mut k, &mut u).is_ok() {
                            let now = (ft(a), ft(k) + ft(u), io.ReadTransferCount.saturating_add(io.WriteTransferCount));
                            let was = self.was.get(&pid).filter(|w| w.0 == now.0);
                            let entry = by_exe.entry(crate::util::text(&e.szExeFile)).or_default();
                            entry.0 += was.map_or(0.0, |w| now.1.saturating_sub(w.1) as f64 / dt as f64);
                            entry.1 += c.PrivateUsage as f64;
                            entry.2 += was.map_or(0.0, |w| now.2.saturating_sub(w.2) as f64);
                            seen.insert(pid, now);
                        }
                        let _ = CloseHandle(p);
                    }
                    more = Process32NextW(s, &mut e).is_ok();
                }
                let _ = CloseHandle(s);
            }
        }
        self.was = seen;
        let programs = by_exe.into_iter().map(|(n, (c, m, d))| (n, c, m, d)).collect();
        sheen_core::slow::Look { at, cpu: if first { 0.0 } else { 1.0 - di as f32 / dt as f32 }, memory, disks, programs }
    }
}

const EXE_CACHE_CAP: usize = 2048;
fn cached_exe(cache: &mut HashMap<(u32, u64), String>, pid: u32, created: u64, resolve: impl FnOnce() -> String) -> String {
    if let Some(hit) = cache.get(&(pid, created)) {
        return hit.clone();
    }
    let exe = resolve();
    if !exe.is_empty() {
        if cache.len() >= EXE_CACHE_CAP {
            cache.clear();
        }
        cache.insert((pid, created), exe.clone());
    }
    exe
}

fn process_cpu(old: Option<(u64, u64)>, created: u64, used: u64, dt: u64) -> f32 {
    match old {
        // Ignore a reused PID so a new process does not inherit an old one's CPU delta.
        Some((old_created, old_used)) if old_created == created && dt > 0 => used.saturating_sub(old_used) as f32 / dt as f32,
        _ => 0.0,
    }
}

fn net_rates(prev: Option<(u32, u64, u64, Instant)>, cur: Option<(u32, u64, u64, Instant)>) -> (f64, f64) {
    match (prev, cur) {
        (Some((i0, r0, t0, at0)), Some((i1, r1, t1, at1))) if i0 == i1 => {
            let s = at1.saturating_duration_since(at0).as_secs_f64().max(0.001);
            (r1.saturating_sub(r0) as f64 / s, t1.saturating_sub(t0) as f64 / s)
        }
        _ => (0.0, 0.0),
    }
}

fn traffic() -> Option<(u32, u64, u64)> {
    #[link(name = "iphlpapi")]
    extern "system" {
        fn GetBestInterfaceEx(p_dest_addr: *const u8, pdw_best_if_index: *mut u32) -> u32;
    }
    #[repr(C)]
    struct SockAddrIn6 {
        family: u16,
        port: u16,
        flowinfo: u32,
        addr: [u8; 16],
        scope_id: u32,
    }
    unsafe {
        // Only the interface that leads to the internet; virtual ones would count twice.
        let mut i = 0u32;
        if GetBestInterface(u32::from_le_bytes([1, 1, 1, 1]), &mut i) != 0 {
            let v6 = SockAddrIn6 {
                family: 23, // AF_INET6
                port: 0,
                flowinfo: 0,
                addr: [0x26, 0x06, 0x47, 0x00, 0x47, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0x11, 0x11],
                scope_id: 0,
            };
            if GetBestInterfaceEx(&v6 as *const _ as *const u8, &mut i) != 0 {
                return None;
            }
        }
        let mut row = MIB_IF_ROW2 { InterfaceIndex: i, ..Default::default() };
        if GetIfEntry2(&mut row).is_err() {
            return None;
        }
        Some((i, row.InOctets, row.OutOctets))
    }
}

/// The part of the time between two readings of (idle time, clock) that was not idle.
fn busy(was: (i64, i64), now: (i64, i64)) -> f32 {
    let (idle, time) = (now.0 - was.0, now.1 - was.1);
    if time <= 0 {
        return 0.0;
    }
    (1.0 - idle as f64 / time as f64).clamp(0.0, 1.0) as f32
}
/// Ask a drive something that needs no rights and does not wake it up.
fn ask<T: Default>(path: &str, code: u32) -> Option<T> {
    unsafe {
        let h = CreateFileW(&HSTRING::from(path), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, Default::default(), None).ok()?;
        let (mut out, mut n) = (T::default(), 0u32);
        let done = DeviceIoControl(h, code, None, 0, Some(&mut out as *mut T as _), size_of::<T>() as u32, Some(&mut n), None);
        let _ = CloseHandle(h);
        done.ok().map(|_| out)
    }
}
/// The number of the drive a letter is on. A volume over several drives has none.
pub fn drive(letter: char) -> Option<u32> {
    ask::<STORAGE_DEVICE_NUMBER>(&format!(r"\\.\{letter}:"), IOCTL_STORAGE_GET_DEVICE_NUMBER).map(|d| d.DeviceNumber)
}
fn drive_times(n: u32) -> Option<(i64, i64)> {
    drive_work(n).map(|p| (p.IdleTime, p.QueryTime))
}
/// All a drive has done since Windows started.
pub fn drive_work(n: u32) -> Option<DISK_PERFORMANCE> {
    ask(&format!(r"\\.\PhysicalDrive{n}"), IOCTL_DISK_PERFORMANCE)
}

/// Every process there is just now.
pub(crate) fn pids() -> Vec<u32> {
    let mut out = vec![];
    unsafe {
        let Ok(s) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(s, &mut e).is_ok();
        while more {
            out.push(e.th32ProcessID);
            more = Process32NextW(s, &mut e).is_ok();
        }
        let _ = CloseHandle(s);
    }
    out
}
/// The letters of the disks that are built in, or behave like it.
pub(crate) fn fixed() -> Vec<char> {
    const FIXED: u32 = 3;
    let mask = unsafe { GetLogicalDrives() };
    let letters = (0..26u32).filter(|i| mask & (1 << i) != 0).map(|i| (b'A' + i as u8) as char);
    letters.filter(|l| unsafe { GetDriveTypeW(&HSTRING::from(format!("{l}:\\"))) == FIXED }).collect()
}
pub fn disks() -> Vec<Disk> {
    fixed()
        .into_iter()
        .filter_map(|letter| unsafe {
            let root = HSTRING::from(format!("{letter}:\\"));
            let (mut free, mut total) = (0u64, 0u64);
            GetDiskFreeSpaceExW(&root, Some(&mut free), Some(&mut total), None).ok()?;
            let mut b = [0u16; 64];
            let _ = GetVolumeInformationW(&root, Some(&mut b), None, None, None, None);
            (total > 0).then(|| Disk { letter, label: crate::util::text(&b), free, total, busy: 0.0 })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn activity_is_the_time_not_idle() {
        assert_eq!(busy((0, 0), (75, 100)), 0.25);
        assert_eq!(busy((50, 100), (50, 200)), 1.0);
        // The two clocks are not read at the very same moment.
        assert_eq!(busy((0, 0), (101, 100)), 0.0);
        assert_eq!(busy((10, 100), (10, 100)), 0.0);
        // After a drive was taken out and another has its number.
        assert_eq!(busy((500, 900), (1, 2)), 0.0);
    }
    #[test]
    fn process_cpu_ignores_reused_pids_and_clears_state() {
        assert_eq!(process_cpu(None, 10, 50, 100), 0.0);
        assert_eq!(process_cpu(Some((10, 20)), 10, 45, 100), 0.25);
        assert_eq!(process_cpu(Some((10, 20)), 99, 45, 100), 0.0);
        let mut s = Sampler { process_total: 123, top_at: Some(Instant::now()), ..Default::default() };
        s.per_process.insert(42, (10, 20));
        s.clear_top();
        assert!(s.per_process.is_empty());
        assert_eq!(s.process_total, 0);
        assert!(s.top_at.is_none());
    }
    #[test]
    fn sample_skips_disks_and_clears_drive_history_when_unused() {
        let mut s = Sampler::default();
        s.drives.insert(0, (10, 20));
        let out = s.sample(false, false, false, false);
        assert!(out.disks.is_empty() && out.gpu.is_empty());
        assert!(s.drives.is_empty());
    }
    #[test]
    fn net_rates_reset_without_spike_when_interface_changes() {
        let t0 = Instant::now();
        let t1 = t0 + Duration::from_secs(2);
        assert_eq!(net_rates(Some((5, 1_000, 500, t0)), Some((5, 3_000, 1_500, t1))), (1_000.0, 500.0));
        assert_eq!(net_rates(Some((5, 1_000, 500, t0)), Some((9, 999_999, 888_888, t1))), (0.0, 0.0));
        assert_eq!(net_rates(Some((5, 1_000, 500, t0)), None), (0.0, 0.0));
    }
    #[test]
    fn exe_cache_hits_and_distinguishes_reused_pids() {
        let mut cache = HashMap::new();
        let mut calls = 0usize;
        let first = cached_exe(&mut cache, 42, 1000, || {
            calls += 1;
            "C:\\app1.exe".into()
        });
        let second = cached_exe(&mut cache, 42, 1000, || {
            calls += 1;
            "C:\\wrong.exe".into()
        });
        let reused = cached_exe(&mut cache, 42, 2000, || {
            calls += 1;
            "C:\\app2.exe".into()
        });
        assert_eq!(first, "C:\\app1.exe");
        assert_eq!(second, "C:\\app1.exe");
        assert_eq!(reused, "C:\\app2.exe");
        assert_eq!(calls, 2);
    }
    #[test]
    fn should_auto_trim_respects_flag_threshold_and_cooldown() {
        let t0 = Instant::now();
        let total = 16 * 1024 * 1024 * 1024u64;
        let used_80 = (total * 80) / 100;
        let used_86 = (total * 86) / 100;
        // Disabled never trims.
        assert!(!should_auto_trim(false, 85, used_86, total, None, t0, AUTO_TRIM_COOLDOWN));
        // Zero total never trims.
        assert!(!should_auto_trim(true, 85, used_86, 0, None, t0, AUTO_TRIM_COOLDOWN));
        // Below threshold does not trim.
        assert!(!should_auto_trim(true, 85, used_80, total, None, t0, AUTO_TRIM_COOLDOWN));
        // At/above threshold with no previous trim triggers.
        assert!(should_auto_trim(true, 85, used_86, total, None, t0, AUTO_TRIM_COOLDOWN));
        // Within cooldown does not trigger again.
        assert!(!should_auto_trim(true, 85, used_86, total, Some(t0), t0 + Duration::from_secs(120), AUTO_TRIM_COOLDOWN));
        // After cooldown expires it triggers again.
        assert!(should_auto_trim(true, 85, used_86, total, Some(t0), t0 + AUTO_TRIM_COOLDOWN, AUTO_TRIM_COOLDOWN));
        // Clamped threshold boundaries (below 50 clamps to 50).
        let used_49 = (total * 49) / 100;
        assert!(!should_auto_trim(true, 10, used_49, total, None, t0, AUTO_TRIM_COOLDOWN));
    }
    #[test]
    fn trim_working_sets_succeeds_on_current_process() {
        let res = trim_working_sets();
        assert!(res.trimmed_procs >= 1, "expected at least the current process to be trimmed");
        assert!(res.before_used > 0 && res.after_used > 0);
        assert_eq!(res.freed_bytes, res.before_used.saturating_sub(res.after_used));
    }
}
