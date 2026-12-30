//! Measuring: processes, processor, memory, disks, network, graphics; what starts with Windows; services.
use sheen_apps::raw::{self, Raw};
use sheen_apps::tasks::{DiskNow, NetNow, Now, Priority, Proc, Service, ServiceMode, Start};
use sheen_core::i18n::tr;
use sheen_core::rules::{RuleStore, PRIORITY_ABOVE, PRIORITY_BELOW, PRIORITY_HIGH, PRIORITY_LOW, PRIORITY_NORMAL, PRIORITY_REALTIME};
use sheen_platform::stats;
use sheen_platform::util::{self, reg_bytes, reg_keys, reg_text, reg_u32};
use sheen_platform::wins;
use std::collections::{HashMap, HashSet, VecDeque};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Instant;
use windows::core::*;
use windows::Wdk::Graphics::Direct3D::*;
use windows::Wdk::System::SystemInformation::*;
use windows::Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::System::Diagnostics::Debug::*;
use windows::Win32::System::Performance::*;
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Services::*;
use windows::Win32::System::SystemInformation::*;
use windows::Win32::System::Threading::*;

/// Without these there is no Windows.
const VITAL: &[&str] = &["system", "registry", "secure system", "memory compression", "smss.exe", "csrss.exe", "wininit.exe", "winlogon.exe", "services.exe", "lsass.exe", "lsaiso.exe"];
const MAX_NAMES: usize = 2048;

static ECO_DIRTY: AtomicBool = AtomicBool::new(false);
static SUSPENDED: Mutex<Option<HashSet<(u32, u64)>>> = Mutex::new(None);

/// What stays the same for as long as a process lives (plus incrementally refreshed `eco` & `priority`).
#[derive(Clone)]
struct Known {
    created: u64,
    exe: String,
    name: String,
    cmd: String,
    eco: bool,
    priority: Option<u8>,
    eco_tick: u64,
}

#[derive(Default)]
struct NameLru {
    map: HashMap<String, String>,
    order: VecDeque<String>,
}
impl NameLru {
    fn get_or_insert(&mut self, key: String, f: impl FnOnce(&str) -> String) -> String {
        if let Some(v) = self.map.get(&key).cloned() {
            if self.order.back().is_none_or(|b| b != &key) {
                if let Some(pos) = self.order.iter().position(|k| k == &key) {
                    self.order.remove(pos);
                    self.order.push_back(key);
                }
            }
            return v;
        }
        let val = f(&key);
        while self.map.len() >= MAX_NAMES {
            if let Some(old) = self.order.pop_front() {
                self.map.remove(&old);
            } else {
                break;
            }
        }
        self.order.push_back(key.clone());
        self.map.insert(key, val.clone());
        val
    }
}

#[derive(Default)]
pub struct MultiGpu {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
    memory: PDH_HCOUNTER,
    d3d_handles: HashMap<u64, u32>,
    pub selected: usize,
    pub by_process: HashMap<u32, f32>,
}
impl Drop for MultiGpu {
    fn drop(&mut self) {
        if !self.query.0.is_null() {
            unsafe {
                PdhCloseQuery(self.query);
            }
        }
        for (_, h) in self.d3d_handles.drain() {
            unsafe {
                let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: h });
            }
        }
    }
}

struct AdapterInfo {
    id: String,
    name: String,
    total: u64,
    luid: LUID,
    software: bool,
}

#[derive(Default)]
struct GpuSample {
    engines: Vec<(String, f32)>,
    name: String,
    memory: u64,
    total: u64,
    heat: Option<u32>,
    adapters: Vec<String>,
    index: usize,
}

impl MultiGpu {
    fn adapters() -> Vec<AdapterInfo> {
        let mut out = Vec::new();
        unsafe {
            let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else { return out };
            while let Ok(a) = factory.EnumAdapters1(out.len() as u32) {
                let Ok(d) = a.GetDesc1() else { break };
                let luid = d.AdapterLuid;
                let software = d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 || (d.VendorId == 0x1414 && d.DeviceId == 0x8c);
                out.push(AdapterInfo { id: format!("0x{:08X}_0x{:08X}", luid.HighPart as u32, luid.LowPart), name: util::text(&d.Description), total: d.DedicatedVideoMemory as u64, luid, software });
            }
        }
        let hw: Vec<_> = out.into_iter().filter(|a| !a.software).collect();
        hw
    }
    fn read_pdh(&mut self) -> Option<Vec<(String, f64)>> {
        unsafe {
            if self.query.0.is_null() {
                if PdhOpenQueryW(PCWSTR::null(), 0, &mut self.query) != 0 {
                    return None;
                }
                if PdhAddEnglishCounterW(self.query, w!(r"\GPU Engine(*)\Utilization Percentage"), 0, &mut self.counter) != 0 {
                    PdhCloseQuery(self.query);
                    self.query = PDH_HQUERY::default();
                    return None;
                }
                PdhAddEnglishCounterW(self.query, w!(r"\GPU Adapter Memory(*)\Dedicated Usage"), 0, &mut self.memory);
            }
            if PdhCollectQueryData(self.query) != 0 {
                return None;
            }
            pdh_values(self.counter)
        }
    }
    fn sample(&mut self, index: usize) -> GpuSample {
        let mut adapters = Self::adapters();
        if adapters.is_empty() {
            self.by_process.clear();
            return Default::default();
        }
        adapters.sort_by(|a, b| b.total.cmp(&a.total).then_with(|| a.name.cmp(&b.name)));
        let names: Vec<String> = adapters.iter().map(|a| a.name.clone()).collect();
        let idx = index.min(adapters.len().saturating_sub(1));
        self.selected = idx;
        let dev = &adapters[idx];
        let samples = self.read_pdh().unwrap_or_default();
        let mut phys_index = 0u32;
        let filtered: Vec<(String, f64)> = samples
            .into_iter()
            .filter(|(name, _)| {
                name.split_once("_luid_").and_then(|(_, k)| k.split_once("_phys_")).is_some_and(|(id, rest)| {
                    if id.eq_ignore_ascii_case(&dev.id) {
                        if let Some(p) = rest.split_once("_eng_").and_then(|(p, _)| p.parse::<u32>().ok()) {
                            phys_index = phys_index.min(p);
                        }
                        true
                    } else {
                        false
                    }
                })
            })
            .collect();
        self.by_process.clear();
        let mut totals: HashMap<&str, f64> = HashMap::new();
        for (name, val) in &filtered {
            if let Some(pid) = name.strip_prefix("pid_").and_then(|r| r.split('_').next()?.parse::<u32>().ok()) {
                let v = (*val as f32 / 100.0).clamp(0.0, 1.0);
                let e = self.by_process.entry(pid).or_default();
                *e = e.max(v);
            }
            if val.is_finite() && *val >= 0.0 {
                if let Some((_, eng)) = name.split_once("_luid_") {
                    *totals.entry(eng).or_insert(0.0) += *val;
                }
            }
        }
        let mut types: HashMap<String, f32> = HashMap::new();
        for (eng, val) in totals {
            if let Some((_, kind)) = eng.split_once("_engtype_") {
                let peak = types.entry(kind.replace('_', " ")).or_insert(0.0f32);
                *peak = peak.max((val as f32 / 100.0).min(1.0));
            }
        }
        let mut engines: Vec<_> = types.into_iter().collect();
        engines.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));

        let mem_prefix = format!("luid_{}_phys_", dev.id);
        let used = pdh_values(self.memory).and_then(|rows| rows.into_iter().find(|(k, _)| k.to_ascii_lowercase().starts_with(&mem_prefix.to_ascii_lowercase())).map(|(_, v)| v as u64)).unwrap_or(0);
        let heat = self.query_temp(dev.luid, phys_index);
        GpuSample { engines, name: dev.name.clone(), memory: used, total: dev.total, heat, adapters: names, index: idx }
    }
    fn query_temp(&mut self, luid: LUID, phys: u32) -> Option<u32> {
        let key = ((luid.HighPart as u32 as u64) << 32) | (luid.LowPart as u64);
        let h = *self.d3d_handles.entry(key).or_insert_with(|| unsafe {
            let mut open = D3DKMT_OPENADAPTERFROMLUID { AdapterLuid: luid, ..Default::default() };
            if D3DKMTOpenAdapterFromLuid(&mut open).is_ok() {
                open.hAdapter
            } else {
                0
            }
        });
        if h == 0 {
            self.d3d_handles.remove(&key);
            return None;
        }
        let mut data = D3DKMT_ADAPTER_PERFDATA { PhysicalAdapterIndex: phys, ..Default::default() };
        let mut req = D3DKMT_QUERYADAPTERINFO { hAdapter: h, Type: KMTQAITYPE_ADAPTERPERFDATA, pPrivateDriverData: (&raw mut data).cast(), PrivateDriverDataSize: size_of_val(&data) as u32 };
        if unsafe { D3DKMTQueryAdapterInfo(&mut req) }.is_ok() {
            if (1..=1500).contains(&data.Temperature) {
                return Some((data.Temperature + 5) / 10);
            }
            return None;
        }
        if let Some(old) = self.d3d_handles.remove(&key) {
            unsafe {
                let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: old });
            }
        }
        None
    }
}

fn pdh_values(counter: PDH_HCOUNTER) -> Option<Vec<(String, f64)>> {
    if counter.0.is_null() {
        return None;
    }
    unsafe {
        let (mut bytes, mut count) = (0u32, 0u32);
        let mut items = Vec::new();
        let mut status = PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, None);
        for _ in 0..3 {
            if status != PDH_MORE_DATA || bytes == 0 {
                break;
            }
            items.resize((bytes as usize).div_ceil(size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>()), PDH_FMT_COUNTERVALUE_ITEM_W::default());
            status = PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, Some(items.as_mut_ptr()));
        }
        if status != 0 {
            return None;
        }
        Some(
            items
                .get(..count as usize)?
                .iter()
                .filter_map(|item| {
                    if item.FmtValue.CStatus > 1 || item.szName.is_null() {
                        return None;
                    }
                    Some((item.szName.to_string().ok()?, item.FmtValue.Anonymous.doubleValue))
                })
                .collect(),
        )
    }
}

#[derive(Default)]
pub struct Sampler {
    known: HashMap<u32, Known>,
    names: NameLru,
    /// Processor time, bytes read and written.
    was: HashMap<u32, (u64, u64)>,
    at: Option<Instant>,
    tick: u64,
    cores: Vec<(u64, u64)>,
    drives: HashMap<u32, stats_at::Work>,
    nets: HashMap<u64, (u64, u64)>,
    gpu: MultiGpu,
    pub gpu_index: usize,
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

        self.tick = self.tick.saturating_add(1);
        let eco_dirty = ECO_DIRTY.swap(false, Ordering::AcqRel);
        let gpu = self.gpu.sample(self.gpu_index);
        let mut titles: HashMap<u32, (Vec<String>, bool)> = HashMap::new();
        for w in self.windows.list() {
            let e = titles.entry(w.pid).or_default();
            e.0.push(w.title);
            e.1 |= wins::hung(w.hwnd);
        }
        let raw = processes();
        let alive: HashSet<u32> = raw.iter().map(|r| r.pid).collect();
        self.known.retain(|p, _| alive.contains(p));
        let alive_keys: HashSet<(u32, u64)> = raw.iter().map(|r| (r.pid, r.created)).collect();
        let mut susp_guard = SUSPENDED.lock().unwrap_or_else(|e| e.into_inner());
        let susp = susp_guard.get_or_insert_default();
        susp.retain(|k| alive_keys.contains(k));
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
            let k = self.known(&r, eco_dirty);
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
                cmd: k.cmd,
                name: k.name,
                windows,
                hung,
                cpu,
                memory: r.memory,
                disk,
                gpu: self.gpu.by_process.get(&r.pid).copied().unwrap_or(0.0),
                threads: r.threads,
                handles: r.handles,
                eco: k.eco,
                priority: k.priority,
                suspended: susp.contains(&(r.pid, r.created)),
            });
        }
        drop(susp_guard);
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
            gpu: gpu.engines,
            gpu_name: gpu.name,
            gpu_memory: gpu.memory,
            gpu_total: gpu.total,
            gpu_heat: gpu.heat,
            gpu_adapters: gpu.adapters,
            gpu_index: gpu.index,
            threads,
            handles,
            uptime: unsafe { GetTickCount64() } / 1000,
            admin: *self.admin.get_or_insert_with(|| wins::elevated(std::process::id())),
        }
    }
    /// Its file, command line, name, and incrementally cached `eco` / `priority` state by `(pid, created_ft)`.
    fn known(&mut self, r: &Raw, eco_dirty: bool) -> (Known, bool) {
        let tick = self.tick;
        if let Some(k) = self.known.get_mut(&r.pid).filter(|k| k.created == r.created) {
            // Query eco & priority incrementally (on dirty signal or staggered 1/16th slice) instead of OpenProcess on all ~300 PIDs every second.
            if r.pid > 4 && (eco_dirty || (tick.saturating_sub(k.eco_tick) >= 16 && (r.pid % 16) as u64 == (tick % 16))) {
                let (eco_now, prio_now) = eco_and_priority(r.pid);
                k.eco = eco_now;
                k.priority = prio_now;
                k.eco_tick = tick;
            }
            return (k.clone(), true);
        }
        let exe = util::process_path(r.pid).unwrap_or_default();
        let cmd = if r.pid > 4 { process_command_line(r.pid) } else { String::new() };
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
            self.names.get_or_insert(exe.to_lowercase(), |_| wins::describe(&exe))
        };
        let (eco_now, prio_now) = if r.pid > 4 { eco_and_priority(r.pid) } else { (false, None) };
        let k = Known { created: r.created, exe, name, cmd, eco: eco_now, priority: prio_now, eco_tick: tick };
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

fn process_command_line(pid: u32) -> String {
    open(pid, PROCESS_QUERY_LIMITED_INFORMATION, |p| unsafe {
        let mut need = 0u32;
        let mut buf = vec![0u64; 256];
        let mut st = NtQueryInformationProcess(p, ProcessCommandLineInformation, buf.as_mut_ptr() as _, (buf.len() * 8) as u32, &mut need);
        if st.is_err() && need as usize > buf.len() * 8 && need <= 256 * 1024 {
            buf.resize((need as usize).div_ceil(8) + 8, 0);
            st = NtQueryInformationProcess(p, ProcessCommandLineInformation, buf.as_mut_ptr() as _, (buf.len() * 8) as u32, &mut need);
        }
        st.ok()?;
        let base = buf.as_ptr() as usize;
        let end = base + buf.len() * 8;
        let us = &*(buf.as_ptr() as *const UNICODE_STRING);
        let ptr = us.Buffer.0 as usize;
        let len_bytes = us.Length as usize;
        if us.Buffer.is_null() || len_bytes == 0 || ptr < base || ptr.saturating_add(len_bytes) > end {
            return Ok(String::new());
        }
        let words = std::slice::from_raw_parts(us.Buffer.0, len_bytes / 2);
        Ok(String::from_utf16_lossy(words))
    })
    .unwrap_or_default()
}
pub fn get_affinity(pid: u32) -> Result<(usize, usize)> {
    open(pid, PROCESS_QUERY_LIMITED_INFORMATION, |p| unsafe {
        let (mut proc_mask, mut sys_mask) = (0usize, 0usize);
        GetProcessAffinityMask(p, &mut proc_mask, &mut sys_mask)?;
        Ok((proc_mask, sys_mask))
    })
}
pub fn set_affinity(pid: u32, mask: usize) -> Result<()> {
    open(pid, PROCESS_SET_INFORMATION, |p| unsafe { SetProcessAffinityMask(p, mask) })
}
pub fn dump(pid: u32) -> std::result::Result<String, String> {
    let exe_name = util::process_path(pid).map(|p| util::file_stem(&p)).filter(|s| !s.is_empty()).unwrap_or_else(|| format!("pid-{pid}"));
    let dumps_dir = util::data_dir().join("dumps");
    std::fs::create_dir_all(&dumps_dir).map_err(|e| e.to_string())?;
    let out_path = dumps_dir.join(format!("{exe_name}-{pid}-{}.dmp", util::now()));
    let file = std::fs::File::create(&out_path).map_err(|e| e.to_string())?;
    let res = open(pid, PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, |p| unsafe {
        let kind = MiniDumpWithFullMemoryInfo | MiniDumpWithHandleData | MiniDumpWithUnloadedModules | MiniDumpNormal;
        MiniDumpWriteDump(p, pid, HANDLE(file.as_raw_handle() as _), kind, None, None, None)
    });
    drop(file);
    match res {
        Ok(()) => Ok(out_path.to_string_lossy().into_owned()),
        Err(e) => {
            let _ = std::fs::remove_file(&out_path);
            Err(if e.code() == HRESULT::from_win32(ERROR_ACCESS_DENIED.0) { tr("Creating this dump needs administrator rights").into() } else { e.message() })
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
pub fn rules_path() -> PathBuf {
    util::data_dir().join("process_rules.json")
}
pub fn load_rules() -> RuleStore {
    RuleStore::load(&rules_path())
}
pub fn save_rules(store: &RuleStore) -> std::io::Result<()> {
    store.save(&rules_path())
}
pub fn mark_eco_dirty() {
    ECO_DIRTY.store(true, Ordering::Release);
}
pub fn foreground_pid() -> u32 {
    let fg = wins::foreground();
    if fg == 0 {
        0
    } else {
        wins::pid(util::hwnd(fg))
    }
}
fn eco_and_priority(pid: u32) -> (bool, Option<u8>) {
    open(pid, PROCESS_QUERY_LIMITED_INFORMATION, |p| unsafe {
        let mut s = PROCESS_POWER_THROTTLING_STATE { Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION, ..Default::default() };
        let is_eco = GetProcessInformation(p, ProcessPowerThrottling, &mut s as *mut _ as _, size_of_val(&s) as u32).is_ok() && s.StateMask & PROCESS_POWER_THROTTLING_EXECUTION_SPEED != 0;
        let prio = match GetPriorityClass(p) {
            x if x == IDLE_PRIORITY_CLASS.0 => Some(PRIORITY_LOW),
            x if x == BELOW_NORMAL_PRIORITY_CLASS.0 => Some(PRIORITY_BELOW),
            x if x == NORMAL_PRIORITY_CLASS.0 => Some(PRIORITY_NORMAL),
            x if x == ABOVE_NORMAL_PRIORITY_CLASS.0 => Some(PRIORITY_ABOVE),
            x if x == HIGH_PRIORITY_CLASS.0 => Some(PRIORITY_HIGH),
            x if x == REALTIME_PRIORITY_CLASS.0 => Some(PRIORITY_REALTIME),
            _ => None,
        };
        Ok((is_eco, prio))
    })
    .unwrap_or((false, None))
}
pub fn set_eco(pid: u32, on: bool) -> Result<()> {
    let s = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: if on { PROCESS_POWER_THROTTLING_EXECUTION_SPEED } else { 0 },
    };
    let r = open(pid, PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION, |p| unsafe {
        if on {
            SetPriorityClass(p, IDLE_PRIORITY_CLASS)?;
        } else if GetPriorityClass(p) == IDLE_PRIORITY_CLASS.0 {
            SetPriorityClass(p, NORMAL_PRIORITY_CLASS)?;
        }
        SetProcessInformation(p, ProcessPowerThrottling, &s as *const _ as _, size_of_val(&s) as u32)
    });
    if r.is_ok() {
        ECO_DIRTY.store(true, Ordering::Release);
    }
    r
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
    let r = open(pid, PROCESS_SET_INFORMATION, |p| unsafe { SetPriorityClass(p, c) });
    if r.is_ok() {
        ECO_DIRTY.store(true, Ordering::Release);
    }
    r
}
pub fn is_vital(pid: u32) -> bool {
    if pid <= 4 || pid == std::process::id() {
        return true;
    }
    if let Some(p) = util::process_path(pid) {
        let name = Path::new(&p).file_name().and_then(|n| n.to_str()).unwrap_or("").to_lowercase();
        if VITAL.contains(&name.as_str()) {
            return true;
        }
    }
    processes().into_iter().any(|r| r.pid == pid && VITAL.contains(&r.name.to_lowercase().as_str()))
}

pub fn suspend(pid: u32, on: bool) -> std::result::Result<(), String> {
    if on && is_vital(pid) {
        return Err(tr("Cannot suspend a vital system process").into());
    }
    if !sheen_platform::locker::suspend_process(pid, on) {
        return Err(tr("Suspending this needs administrator rights").into());
    }
    if let Some(created) = processes().into_iter().find(|r| r.pid == pid).map(|r| r.created) {
        let mut g = SUSPENDED.lock().unwrap_or_else(|e| e.into_inner());
        let set = g.get_or_insert_default();
        if on {
            set.insert((pid, created));
        } else {
            set.remove(&(pid, created));
        }
    }
    Ok(())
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
            out.push(Start { name, command: tr("Store app").into(), exe: String::new(), key: format!("app|{p}|{t}"), on: matches!(state, 2 | 4), admin: matches!(state, 3 | 4) });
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
        let start_type = if ok { (*(b.as_ptr() as *const QUERY_SERVICE_CONFIGW)).dwStartType } else { SERVICE_START_TYPE(u32::MAX) };
        let mut delayed = SERVICE_DELAYED_AUTO_START_INFO::default();
        let is_delayed = ok
            && start_type == SERVICE_AUTO_START
            && QueryServiceConfig2W(
                s,
                SERVICE_CONFIG_DELAYED_AUTO_START_INFO,
                Some(std::slice::from_raw_parts_mut((&raw mut delayed).cast(), size_of::<SERVICE_DELAYED_AUTO_START_INFO>())),
                &mut need,
            )
            .is_ok()
            && delayed.fDelayedAutostart.as_bool();
        let _ = CloseServiceHandle(s);
        if !ok {
            return String::new();
        }
        match start_type {
            SERVICE_AUTO_START if is_delayed => tr("Automatic (Delayed)"),
            SERVICE_AUTO_START => tr("Automatic"),
            SERVICE_DEMAND_START => tr("Manual"),
            SERVICE_DISABLED => tr("Disabled"),
            _ => "",
        }
        .into()
    }
}
pub fn set_service_mode(name: &str, mode: ServiceMode) -> bool {
    let start_type = match mode {
        ServiceMode::Automatic | ServiceMode::Delayed => SERVICE_AUTO_START,
        ServiceMode::Manual => SERVICE_DEMAND_START,
        ServiceMode::Disabled => SERVICE_DISABLED,
    };
    let direct = || -> Result<()> {
        unsafe {
            let m = OpenSCManagerW(None, None, SC_MANAGER_CONNECT)?;
            let r = (|| {
                let s = OpenServiceW(m, &HSTRING::from(name), SERVICE_CHANGE_CONFIG)?;
                let r = ChangeServiceConfigW(s, ENUM_SERVICE_TYPE(SERVICE_NO_CHANGE), start_type, SERVICE_ERROR(SERVICE_NO_CHANGE), None, None, None, None, None, None, None);
                if r.is_ok() && matches!(mode, ServiceMode::Automatic | ServiceMode::Delayed) {
                    let delayed = SERVICE_DELAYED_AUTO_START_INFO { fDelayedAutostart: BOOL::from(mode == ServiceMode::Delayed) };
                    let _ = ChangeServiceConfig2W(s, SERVICE_CONFIG_DELAYED_AUTO_START_INFO, Some((&raw const delayed).cast()));
                }
                let _ = CloseServiceHandle(s);
                r
            })();
            let _ = CloseServiceHandle(m);
            r
        }
    };
    match direct() {
        Ok(()) => true,
        Err(e) if e.code() == HRESULT::from_win32(ERROR_ACCESS_DENIED.0) => {
            let arg = match mode {
                ServiceMode::Automatic => "auto",
                ServiceMode::Delayed => "delayed-auto",
                ServiceMode::Manual => "demand",
                ServiceMode::Disabled => "disabled",
            };
            util::run("sc.exe", &format!("config \"{name}\" start= {arg}"), true)
        }
        Err(_) => false,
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
