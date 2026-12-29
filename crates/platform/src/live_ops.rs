//! Passive download watcher, AI agent activity feed, process rules, and extension runner.
use crate::util::Event;
use sheen_core::extensions::{parse_output, ExtItem, ExtensionManifest, DEFAULT_EXT_TIMEOUT_MS, MAX_EXT_OUTPUT_BYTES, MAX_EXT_TIMEOUT_MS};
use sheen_core::rules::ProcessRule;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::mem::{offset_of, size_of, size_of_val};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};
use windows::core::HSTRING;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadDirectoryChangesW, FILE_ACTION_ADDED, FILE_ACTION_MODIFIED, FILE_ACTION_REMOVED, FILE_ACTION_RENAMED_NEW_NAME, FILE_ACTION_RENAMED_OLD_NAME, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE, FILE_NOTIFY_INFORMATION, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Threading::{
    GetPriorityClass, GetProcessAffinityMask, OpenProcess, ProcessPowerThrottling, SetPriorityClass, SetProcessAffinityMask, SetProcessInformation, WaitForMultipleObjects,
    ABOVE_NORMAL_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW, HIGH_PRIORITY_CLASS, IDLE_PRIORITY_CLASS, INFINITE, NORMAL_PRIORITY_CLASS, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
    PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION, REALTIME_PRIORITY_CLASS,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

/// Snapshot of an active, completed, or removed browser download.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DownloadActivity {
    pub name: String,
    pub path: String,
    pub bytes: u64,
    pub bytes_per_sec: f64,
    pub finished: bool,
    /// Previous partial file path replaced by a rename or removal (e.g. `Unconfirmed 12345.crdownload`).
    pub replaced_path: Option<String>,
    /// True when a partial file was deleted/cancelled without producing a final file.
    pub removed: bool,
}

const PARTIAL_EXTS: [&str; 4] = [".crdownload", ".part", ".tmp", ".opdownload"];
const DOWNLOAD_EMIT_MIN_INTERVAL: Duration = Duration::from_millis(180);
const DOWNLOAD_STALE_AGE: Duration = Duration::from_secs(30 * 60);

fn strip_partial_ext(name: &str) -> Option<&str> {
    let lower = name.to_ascii_lowercase();
    for ext in PARTIAL_EXTS {
        if lower.ends_with(ext) && name.len() > ext.len() {
            return Some(&name[..name.len() - ext.len()]);
        }
    }
    None
}

fn is_partial_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    PARTIAL_EXTS.iter().any(|ext| lower.ends_with(ext))
}

/// Resolves the user's Downloads directory via `FOLDERID_Downloads`, falling back to `%USERPROFILE%\Downloads`.
pub fn downloads_dir() -> Option<PathBuf> {
    unsafe {
        if let Ok(raw) = SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None) {
            let path = crate::util::take(raw);
            if !path.is_empty() {
                let pb = PathBuf::from(path);
                if pb.is_dir() {
                    return Some(pb);
                }
            }
        }
    }
    std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("Downloads")).filter(|p| p.is_dir())
}

struct OwnedHandle(HANDLE);
unsafe impl Send for OwnedHandle {}
impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

struct PartialTrack {
    last_bytes: u64,
    last_at: Instant,
    last_emit: Option<Instant>,
    rate_bps: f64,
    /// Most recently emitted path for this partial download (if ever shown in the UI).
    emitted_path: Option<String>,
}

/// Passive zero-polling browser download monitor backed by overlapped `ReadDirectoryChangesW`.
///
/// Consumes zero CPU while idle and cancels pending I/O cleanly before joining on `Drop`.
pub struct DownloadWatcher {
    stop: Arc<Event>,
    thread: Option<JoinHandle<()>>,
}

impl DownloadWatcher {
    /// Starts watching the user's Downloads directory.
    pub fn start<F>(on_activity: F) -> std::result::Result<Self, String>
    where
        F: Fn(DownloadActivity) + Send + Sync + 'static,
    {
        let dir = downloads_dir().ok_or_else(|| "Downloads directory not found".to_string())?;
        Self::start_in(dir, on_activity)
    }

    /// Starts watching a specific directory for browser download activity.
    pub fn start_in<F>(dir: PathBuf, on_activity: F) -> std::result::Result<Self, String>
    where
        F: Fn(DownloadActivity) + Send + Sync + 'static,
    {
        if !dir.is_dir() {
            return Err(format!("not a directory: {}", dir.display()));
        }
        let dir_handle = unsafe {
            CreateFileW(
                &HSTRING::from(dir.as_os_str()),
                FILE_LIST_DIRECTORY.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
                None,
            )
        }
        .map_err(|e| format!("failed to open directory for watching: {e}"))?;
        let dir_handle = OwnedHandle(dir_handle);

        let stop = Arc::new(Event::new_manual(None).map_err(|e| format!("failed to create stop event: {e}"))?);
        let io_event = Event::new_manual(None).map_err(|e| format!("failed to create io event: {e}"))?;

        let stop_w = stop.clone();
        let thread = std::thread::Builder::new()
            .name("download-watch".into())
            .stack_size(256 * 1024)
            .spawn(move || watch_loop(dir, dir_handle, stop_w, io_event, on_activity))
            .map_err(|e| format!("failed to spawn download watcher thread: {e}"))?;

        Ok(Self { stop, thread: Some(thread) })
    }

    /// Signals shutdown and joins the watcher thread.
    pub fn stop(&mut self) {
        let _ = self.stop.set();
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for DownloadWatcher {
    fn drop(&mut self) {
        self.stop();
    }
}

fn watch_loop<F>(dir: PathBuf, dir_handle: OwnedHandle, stop: Arc<Event>, io_event: Event, on_activity: F)
where
    F: Fn(DownloadActivity) + Send + Sync + 'static,
{
    const FILTER: windows::Win32::Storage::FileSystem::FILE_NOTIFY_CHANGE =
        windows::Win32::Storage::FileSystem::FILE_NOTIFY_CHANGE(FILE_NOTIFY_CHANGE_FILE_NAME.0 | FILE_NOTIFY_CHANGE_SIZE.0 | FILE_NOTIFY_CHANGE_LAST_WRITE.0);

    // 64 KB DWORD-aligned buffer (safe across local and SMB volumes).
    let mut buf = vec![0u32; 16 * 1024];
    let mut tracked: HashMap<String, PartialTrack> = HashMap::new();
    let mut pending_rename: Option<(String, PartialTrack)> = None;

    while !stop.wait(0) {
        let _ = io_event.reset();
        let mut overlapped = OVERLAPPED { hEvent: io_event.handle(), ..Default::default() };

        let issued = unsafe { ReadDirectoryChangesW(dir_handle.0, buf.as_mut_ptr() as _, (buf.len() * size_of::<u32>()) as u32, false, FILTER, None, Some(&mut overlapped), None) };
        if issued.is_err() {
            break;
        }

        let handles = [stop.handle(), io_event.handle()];
        let wait = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
        if wait == WAIT_OBJECT_0 {
            // Cancel the pending overlapped IRP and wait for the kernel to release `buf` and `overlapped`.
            let mut transferred = 0u32;
            unsafe {
                let _ = CancelIoEx(dir_handle.0, Some(&overlapped));
                let _ = GetOverlappedResult(dir_handle.0, &overlapped, &mut transferred, true);
            }
            break;
        }
        if wait.0 != WAIT_OBJECT_0.0 + 1 {
            let mut transferred = 0u32;
            unsafe {
                let _ = CancelIoEx(dir_handle.0, Some(&overlapped));
                let _ = GetOverlappedResult(dir_handle.0, &overlapped, &mut transferred, true);
            }
            break;
        }

        let mut transferred = 0u32;
        if unsafe { GetOverlappedResult(dir_handle.0, &overlapped, &mut transferred, false) }.is_err() {
            break;
        }
        if transferred == 0 {
            // Notify buffer overflow: sweep tracked partials against disk so none linger forever.
            pending_rename = None;
            sweep_missing_partials(&dir, &mut tracked, &on_activity);
            continue;
        }

        let raw_len = (transferred as usize).min(buf.len() * size_of::<u32>());
        let raw = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u8, raw_len) };
        let events = parse_notify_buffer(raw);
        handle_download_events(&dir, &events, &mut tracked, &mut pending_rename, &on_activity);
    }
}

fn sweep_missing_partials<F>(dir: &Path, tracked: &mut HashMap<String, PartialTrack>, on_activity: &F)
where
    F: Fn(DownloadActivity),
{
    let mut gone = Vec::new();
    for (key, st) in tracked.iter() {
        let p = st.emitted_path.as_deref().map(PathBuf::from).unwrap_or_else(|| dir.join(key));
        if !p.is_file() {
            gone.push(key.clone());
        }
    }
    for key in gone {
        if let Some(st) = tracked.remove(&key) {
            if let Some(old_path) = st.emitted_path {
                let fname = Path::new(&old_path).file_name().and_then(|n| n.to_str()).unwrap_or(&key);
                let display_name = strip_partial_ext(fname).unwrap_or(fname).to_string();
                on_activity(DownloadActivity { name: display_name, path: old_path.clone(), bytes: 0, bytes_per_sec: 0.0, finished: false, replaced_path: Some(old_path), removed: true });
            }
        }
    }
}

fn parse_notify_buffer(raw: &[u8]) -> Vec<(u32, String)> {
    const NEXT_OFF: usize = offset_of!(FILE_NOTIFY_INFORMATION, NextEntryOffset);
    const ACTION_OFF: usize = offset_of!(FILE_NOTIFY_INFORMATION, Action);
    const LEN_OFF: usize = offset_of!(FILE_NOTIFY_INFORMATION, FileNameLength);
    const NAME_OFF: usize = offset_of!(FILE_NOTIFY_INFORMATION, FileName);

    let mut out = Vec::new();
    let header_size = NAME_OFF;
    let mut offset = 0usize;

    while offset.saturating_add(header_size) <= raw.len() {
        let next = u32::from_le_bytes([raw[offset + NEXT_OFF], raw[offset + NEXT_OFF + 1], raw[offset + NEXT_OFF + 2], raw[offset + NEXT_OFF + 3]]) as usize;
        let action = u32::from_le_bytes([raw[offset + ACTION_OFF], raw[offset + ACTION_OFF + 1], raw[offset + ACTION_OFF + 2], raw[offset + ACTION_OFF + 3]]);
        let name_bytes = u32::from_le_bytes([raw[offset + LEN_OFF], raw[offset + LEN_OFF + 1], raw[offset + LEN_OFF + 2], raw[offset + LEN_OFF + 3]]) as usize;
        let name_start = offset + NAME_OFF;
        if let Some(name_end) = name_start.checked_add(name_bytes) {
            if name_end <= raw.len() && name_bytes.is_multiple_of(2) {
                let words: Vec<u16> = raw[name_start..name_end].as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
                let name = String::from_utf16_lossy(&words);
                if !name.is_empty() {
                    out.push((action, name));
                }
            }
        }
        if next == 0 {
            break;
        }
        let Some(next_off) = offset.checked_add(next) else {
            break;
        };
        if next_off <= offset || next_off >= raw.len() {
            break;
        }
        offset = next_off;
    }
    out
}

fn handle_download_events<F>(dir: &Path, events: &[(u32, String)], tracked: &mut HashMap<String, PartialTrack>, pending_rename: &mut Option<(String, PartialTrack)>, on_activity: &F)
where
    F: Fn(DownloadActivity),
{
    let now = Instant::now();
    tracked.retain(|_, st| now.saturating_duration_since(st.last_at) <= DOWNLOAD_STALE_AGE);

    for (action, name) in events {
        let key = name.to_ascii_lowercase();
        let full_path = dir.join(name);
        let full_str = full_path.to_string_lossy().into_owned();

        if *action == FILE_ACTION_RENAMED_OLD_NAME.0 {
            if is_partial_name(name) {
                let prev = tracked.remove(&key).unwrap_or(PartialTrack { last_bytes: 0, last_at: now, last_emit: None, rate_bps: 0.0, emitted_path: None });
                let old_path = prev.emitted_path.clone().unwrap_or_else(|| full_str.clone());
                *pending_rename = Some((old_path, prev));
            } else {
                *pending_rename = None;
            }
            continue;
        }

        if *action == FILE_ACTION_RENAMED_NEW_NAME.0 {
            if let Some((old_path, mut prev)) = pending_rename.take() {
                if is_partial_name(name) {
                    // Renamed from one partial name to another (e.g. `Unconfirmed 12345.crdownload` -> `setup.exe.crdownload`).
                    let bytes = std::fs::metadata(&full_path).map(|m| m.len()).unwrap_or(prev.last_bytes);
                    prev.last_bytes = bytes;
                    prev.last_at = now;
                    if bytes > 0 {
                        prev.last_emit = Some(now);
                        prev.emitted_path = Some(full_str.clone());
                        let display_name = strip_partial_ext(name).unwrap_or(name).to_string();
                        on_activity(DownloadActivity {
                            name: display_name,
                            path: full_str.clone(),
                            bytes,
                            bytes_per_sec: prev.rate_bps,
                            finished: false,
                            replaced_path: Some(old_path),
                            removed: false,
                        });
                    } else if prev.emitted_path.take().is_some() {
                        on_activity(DownloadActivity {
                            name: strip_partial_ext(name).unwrap_or(name).to_string(),
                            path: old_path.clone(),
                            bytes: 0,
                            bytes_per_sec: 0.0,
                            finished: false,
                            replaced_path: Some(old_path),
                            removed: true,
                        });
                    }
                    tracked.insert(key.clone(), prev);
                    continue;
                } else {
                    let bytes = std::fs::metadata(&full_path).map(|m| m.len()).unwrap_or(prev.last_bytes);
                    on_activity(DownloadActivity { name: name.clone(), path: full_str, bytes, bytes_per_sec: prev.rate_bps, finished: true, replaced_path: Some(old_path), removed: false });
                    continue;
                }
            }
        } else {
            *pending_rename = None;
        }

        if *action == FILE_ACTION_REMOVED.0 {
            if let Some(prev) = tracked.remove(&key) {
                let old_path = prev.emitted_path.clone().unwrap_or_else(|| full_str.clone());
                // Firefox writes `.part` alongside the final file and deletes `.part` when complete.
                let mut completed = false;
                if let Some(final_name) = strip_partial_ext(name) {
                    let final_path = dir.join(final_name);
                    if let Ok(meta) = std::fs::metadata(&final_path) {
                        if meta.is_file() && meta.len() > 0 {
                            on_activity(DownloadActivity {
                                name: final_name.to_string(),
                                path: final_path.to_string_lossy().into_owned(),
                                bytes: meta.len(),
                                bytes_per_sec: prev.rate_bps,
                                finished: true,
                                replaced_path: Some(old_path.clone()),
                                removed: false,
                            });
                            completed = true;
                        }
                    }
                }
                if !completed && prev.emitted_path.is_some() {
                    let display_name = strip_partial_ext(name).unwrap_or(name).to_string();
                    on_activity(DownloadActivity { name: display_name, path: old_path.clone(), bytes: 0, bytes_per_sec: 0.0, finished: false, replaced_path: Some(old_path), removed: true });
                }
            }
            continue;
        }

        if matches!(*action, a if a == FILE_ACTION_ADDED.0 || a == FILE_ACTION_MODIFIED.0 || a == FILE_ACTION_RENAMED_NEW_NAME.0) && is_partial_name(name) {
            let Ok(meta) = std::fs::metadata(&full_path) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let bytes = meta.len();
            let entry = tracked.entry(key).or_insert(PartialTrack { last_bytes: bytes, last_at: now, last_emit: None, rate_bps: 0.0, emitted_path: None });
            let dt = now.saturating_duration_since(entry.last_at).as_secs_f64();
            if dt >= 0.05 && bytes >= entry.last_bytes {
                let inst_rate = (bytes - entry.last_bytes) as f64 / dt;
                entry.rate_bps = if entry.rate_bps <= 0.0 { inst_rate } else { entry.rate_bps * 0.65 + inst_rate * 0.35 };
                entry.last_bytes = bytes;
                entry.last_at = now;
            } else if bytes > entry.last_bytes {
                entry.last_bytes = bytes;
                entry.last_at = now;
            }

            // Skip emitting empty 0-byte transient partial/temp files until data is actually written.
            if bytes == 0 {
                continue;
            }

            let should_emit = entry.last_emit.is_none_or(|t| now.saturating_duration_since(t) >= DOWNLOAD_EMIT_MIN_INTERVAL);
            if should_emit {
                entry.last_emit = Some(now);
                entry.emitted_path = Some(full_str.clone());
                let display_name = strip_partial_ext(name).unwrap_or(name).to_string();
                on_activity(DownloadActivity { name: display_name, path: full_str, bytes, bytes_per_sec: entry.rate_bps, finished: false, replaced_path: None, removed: false });
            }
        }
    }
}

/// Passive status entry for an AI coding agent session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentActivity {
    pub tool: String,
    pub title: String,
    pub state: String,
    pub needs_attention: bool,
}

const MAX_AGENT_HOOK_FILES: usize = 64;
const MAX_AGENT_HOOK_BYTES: u64 = 64 * 1024;
const AGENT_HOOK_MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);
const AGENT_PASSIVE_ACTIVE_WINDOW: Duration = Duration::from_secs(120);
const MAX_PASSIVE_DIR_SCAN: usize = 64;

fn state_needs_attention(state: &str) -> bool {
    matches!(state.trim().to_ascii_lowercase().as_str(), "needs_approval" | "needs_attention" | "waiting" | "question" | "approval" | "failed" | "error")
}

fn recent_mtime(path: &Path, max_age: Duration) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    let Ok(modified) = meta.modified() else {
        return false;
    };
    let Ok(age) = SystemTime::now().duration_since(modified) else {
        return true; // Clock skew slightly in future -> treat as fresh.
    };
    age <= max_age
}

fn dir_has_recent_activity(dir: &Path, max_age: Duration, depth: usize) -> Option<String> {
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten().take(MAX_PASSIVE_DIR_SCAN) {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_file() {
            if let Ok(modified) = meta.modified() {
                let is_fresh = match SystemTime::now().duration_since(modified) {
                    Ok(age) => age <= max_age,
                    Err(_) => true,
                };
                if is_fresh {
                    return path.file_stem().and_then(|s| s.to_str()).map(|s| s.to_string());
                }
            }
        } else if meta.is_dir() && depth > 0 {
            if let Some(hit) = dir_has_recent_activity(&path, max_age, depth - 1) {
                return Some(hit);
            }
        }
    }
    None
}

enum JsonVal {
    Str(String),
    Bool(bool),
    Obj(HashMap<String, JsonVal>),
    Other,
}

impl JsonVal {
    fn as_str(&self) -> Option<&str> {
        match self {
            JsonVal::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }
    fn as_bool(&self) -> Option<bool> {
        match self {
            JsonVal::Bool(b) => Some(*b),
            _ => None,
        }
    }
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn parse_object(input: &'a str) -> Option<HashMap<String, JsonVal>> {
        let stripped = input.strip_prefix('\u{feff}').unwrap_or(input);
        let mut p = Self { bytes: stripped.as_bytes(), pos: 0 };
        let val = p.parse_value(0)?;
        p.skip_ws();
        if p.pos != p.bytes.len() {
            return None;
        }
        match val {
            JsonVal::Obj(map) => Some(map),
            _ => None,
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && matches!(self.bytes[self.pos], b' ' | b'\t' | b'\r' | b'\n') {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn parse_value(&mut self, depth: usize) -> Option<JsonVal> {
        if depth > 32 {
            return None;
        }
        self.skip_ws();
        match self.peek()? {
            b'{' => self.parse_obj(depth + 1),
            b'[' => {
                self.parse_arr(depth + 1)?;
                Some(JsonVal::Other)
            }
            b'"' => Some(JsonVal::Str(self.parse_str()?)),
            b't' => self.consume_lit(b"true").then_some(JsonVal::Bool(true)),
            b'f' => self.consume_lit(b"false").then_some(JsonVal::Bool(false)),
            b'n' => self.consume_lit(b"null").then_some(JsonVal::Other),
            b'-' | b'0'..=b'9' => {
                self.skip_number()?;
                Some(JsonVal::Other)
            }
            _ => None,
        }
    }

    fn consume_lit(&mut self, lit: &[u8]) -> bool {
        if self.bytes.get(self.pos..self.pos + lit.len()) == Some(lit) {
            self.pos += lit.len();
            true
        } else {
            false
        }
    }

    fn parse_obj(&mut self, depth: usize) -> Option<JsonVal> {
        self.pos += 1; // '{'
        let mut map = HashMap::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Some(JsonVal::Obj(map));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return None;
            }
            let key = self.parse_str()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return None;
            }
            self.pos += 1;
            let val = self.parse_value(depth)?;
            map.insert(key, val);
            self.skip_ws();
            match self.peek()? {
                b',' => self.pos += 1,
                b'}' => {
                    self.pos += 1;
                    return Some(JsonVal::Obj(map));
                }
                _ => return None,
            }
        }
    }

    fn parse_arr(&mut self, depth: usize) -> Option<()> {
        self.pos += 1; // '['
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Some(());
        }
        loop {
            let _ = self.parse_value(depth)?;
            self.skip_ws();
            match self.peek()? {
                b',' => self.pos += 1,
                b']' => {
                    self.pos += 1;
                    return Some(());
                }
                _ => return None,
            }
        }
    }

    fn parse_str(&mut self) -> Option<String> {
        if self.peek() != Some(b'"') {
            return None;
        }
        self.pos += 1;
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            match b {
                b'"' => {
                    self.pos += 1;
                    return Some(out);
                }
                b'\\' => {
                    self.pos += 1;
                    let esc = *self.bytes.get(self.pos)?;
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let code = self.parse_hex4()?;
                            if (0xD800..=0xDBFF).contains(&code) {
                                if self.bytes.get(self.pos..self.pos + 2) != Some(b"\\u") {
                                    return None;
                                }
                                self.pos += 2;
                                let low = self.parse_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&low) {
                                    return None;
                                }
                                let cp = 0x10000 + (((code as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                                out.push(char::from_u32(cp)?);
                            } else {
                                out.push(char::from_u32(code as u32)?);
                            }
                        }
                        _ => return None,
                    }
                }
                0x00..=0x1F => return None,
                _ => {
                    let rest = std::str::from_utf8(&self.bytes[self.pos..]).ok()?;
                    let ch = rest.chars().next()?;
                    out.push(ch);
                    self.pos += ch.len_utf8();
                }
            }
        }
        None
    }

    fn parse_hex4(&mut self) -> Option<u16> {
        let slice = self.bytes.get(self.pos..self.pos + 4)?;
        let s = std::str::from_utf8(slice).ok()?;
        let val = u16::from_str_radix(s, 16).ok()?;
        self.pos += 4;
        Some(val)
    }

    fn skip_number(&mut self) -> Option<()> {
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek()? {
            b'0' => self.pos += 1,
            b'1'..=b'9' => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return None,
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return None;
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return None;
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        Some(())
    }
}

/// Non-blocking, read-only probe of AI coding agent activity.
///
/// Checks optional status hook JSON files in `%LOCALAPPDATA%\Sheen\agent-status\*.json`
/// (or `data_dir()/agent-status`) and passive mtimes under `~/.claude/` and `~/.codex/`
/// without holding locks or spawning subprocesses.
pub fn probe_ai_agents() -> Vec<AgentActivity> {
    let status_dir = crate::util::data_dir().join("agent-status");
    let home_dir = std::env::var_os("USERPROFILE").map(PathBuf::from);
    probe_ai_agents_in(Some(&status_dir), home_dir.as_deref())
}

/// Testable implementation of [`probe_ai_agents`] targeting explicit directories.
pub fn probe_ai_agents_in(status_dir: Option<&Path>, home_dir: Option<&Path>) -> Vec<AgentActivity> {
    let mut out = Vec::new();
    let mut seen_tools = HashSet::new();

    if let Some(dir) = status_dir {
        if let Ok(entries) = std::fs::read_dir(dir) {
            let mut files: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file() && p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("json")))
                .take(MAX_AGENT_HOOK_FILES)
                .collect();
            files.sort();

            for path in files {
                let Ok(meta) = std::fs::metadata(&path) else {
                    continue;
                };
                if meta.len() > MAX_AGENT_HOOK_BYTES || !recent_mtime(&path, AGENT_HOOK_MAX_AGE) {
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(&path) else {
                    continue;
                };
                let Some(obj) = JsonParser::parse_object(&text) else {
                    continue;
                };

                let fallback_tool = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Agent").to_string();
                let tool = obj.get("tool").and_then(JsonVal::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).unwrap_or(fallback_tool);
                let title = obj.get("title").or_else(|| obj.get("session")).or_else(|| obj.get("task")).and_then(JsonVal::as_str).unwrap_or("").trim().to_string();
                let state = obj.get("state").or_else(|| obj.get("status")).and_then(JsonVal::as_str).map(str::trim).filter(|s| !s.is_empty()).unwrap_or("active").to_string();
                let needs_attention = obj.get("needs_attention").or_else(|| obj.get("needs_approval")).and_then(JsonVal::as_bool).unwrap_or_else(|| state_needs_attention(&state));

                seen_tools.insert(tool.to_ascii_lowercase());
                out.push(AgentActivity { tool, title, state, needs_attention });
            }
        }
    }

    if let Some(home) = home_dir {
        if !seen_tools.contains("claude code") && !seen_tools.contains("claude") {
            let claude_dir = home.join(".claude");
            if claude_dir.is_dir() {
                let active_title = recent_mtime(&claude_dir.join("history.jsonl"), AGENT_PASSIVE_ACTIVE_WINDOW)
                    .then(|| "Session".to_string())
                    .or_else(|| dir_has_recent_activity(&claude_dir.join("projects"), AGENT_PASSIVE_ACTIVE_WINDOW, 1));
                if let Some(title) = active_title {
                    out.push(AgentActivity { tool: "Claude Code".into(), title, state: "active".into(), needs_attention: false });
                }
            }
        }

        if !seen_tools.contains("codex") {
            let codex_dir = home.join(".codex");
            if codex_dir.is_dir() {
                let active_title = recent_mtime(&codex_dir.join("history.jsonl"), AGENT_PASSIVE_ACTIVE_WINDOW)
                    .then(|| "Session".to_string())
                    .or_else(|| dir_has_recent_activity(&codex_dir.join("sessions"), AGENT_PASSIVE_ACTIVE_WINDOW, 2));
                if let Some(title) = active_title {
                    out.push(AgentActivity { tool: "Codex".into(), title, state: "active".into(), needs_attention: false });
                }
            }
        }
    }

    out.sort_by(|a, b| b.needs_attention.cmp(&a.needs_attention).then_with(|| a.tool.to_lowercase().cmp(&b.tool.to_lowercase())).then_with(|| a.title.cmp(&b.title)));
    out
}

/// Applies priority, EcoQoS (`ProcessPowerThrottling`), and CPU affinity from `rule` to `pid`.
///
/// Gracefully returns `false` on protected, elevated, exited, or invalid PIDs without erroring.
pub fn apply_process_rule(pid: u32, rule: &ProcessRule) -> bool {
    if pid <= 4 {
        return false;
    }
    let handle = match unsafe { OpenProcess(PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
        Ok(h) => OwnedHandle(h),
        Err(_) => return false,
    };

    let mut ok = true;

    if let Some(eco) = rule.eco {
        if rule.priority.is_none() {
            unsafe {
                if eco {
                    if SetPriorityClass(handle.0, IDLE_PRIORITY_CLASS).is_err() {
                        ok = false;
                    }
                } else if GetPriorityClass(handle.0) == IDLE_PRIORITY_CLASS.0 && SetPriorityClass(handle.0, NORMAL_PRIORITY_CLASS).is_err() {
                    ok = false;
                }
            }
        }
        let state = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            StateMask: if eco { PROCESS_POWER_THROTTLING_EXECUTION_SPEED } else { 0 },
        };
        if unsafe { SetProcessInformation(handle.0, ProcessPowerThrottling, &state as *const _ as _, size_of_val(&state) as u32) }.is_err() {
            ok = false;
        }
    }

    if let Some(prio) = rule.priority {
        let class = match prio {
            0 => Some(IDLE_PRIORITY_CLASS),
            1 => Some(BELOW_NORMAL_PRIORITY_CLASS),
            2 => Some(NORMAL_PRIORITY_CLASS),
            3 => Some(ABOVE_NORMAL_PRIORITY_CLASS),
            4 => Some(HIGH_PRIORITY_CLASS),
            5 => Some(REALTIME_PRIORITY_CLASS),
            _ => None,
        };
        match class {
            Some(c) => {
                if unsafe { SetPriorityClass(handle.0, c) }.is_err() {
                    ok = false;
                }
            }
            None => ok = false,
        }
    }

    if let Some(mask) = rule.affinity {
        let (mut proc_mask, mut sys_mask) = (0usize, 0usize);
        if unsafe { GetProcessAffinityMask(handle.0, &mut proc_mask, &mut sys_mask) }.is_ok() {
            let effective = mask & sys_mask;
            if effective == 0 || unsafe { SetProcessAffinityMask(handle.0, effective) }.is_err() {
                ok = false;
            }
        } else {
            ok = false;
        }
    }

    ok
}

/// Runs a declarative `.toml` extension subprocess safely off any shell interpolation.
///
/// - Spawns with `CREATE_NO_WINDOW`.
/// - Passes `arg` via the `SHEEN_QUERY` environment variable (no shell interpolation).
/// - Enforces a hard `timeout_ms` kill and a strict 256 KB stdout cap without deadlocking.
pub fn run_extension(ext: &ExtensionManifest, arg: &str) -> std::result::Result<Vec<ExtItem>, String> {
    if !ext.enabled {
        return Err(format!("extension '{}' is disabled", ext.id));
    }
    let command = ext.command.trim();
    if command.is_empty() {
        return Err(format!("extension '{}' has an empty command", ext.id));
    }

    let timeout_ms = if ext.timeout_ms == 0 { DEFAULT_EXT_TIMEOUT_MS } else { ext.timeout_ms.min(MAX_EXT_TIMEOUT_MS) } as u32;

    let mut child = Command::new(command)
        .args(&ext.args)
        .env("SHEEN_QUERY", arg)
        .env("SHEEN_EXT_ID", &ext.id)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()
        .map_err(|e| format!("failed to spawn extension '{}': {e}", ext.id))?;

    let mut stdout = child.stdout.take().ok_or_else(|| "extension stdout pipe unavailable".to_string())?;
    let overflow_evt = Arc::new(Event::new_manual(None).map_err(|e| format!("failed to create event: {e}"))?);
    let overflowed = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::sync_channel::<std::result::Result<Vec<u8>, String>>(1);

    let overflow_evt_r = overflow_evt.clone();
    let overflowed_r = overflowed.clone();
    std::thread::Builder::new()
        .name("ext-stdout".into())
        .stack_size(128 * 1024)
        .spawn(move || {
            let mut out = Vec::new();
            let mut chunk = [0u8; 8192];
            loop {
                match stdout.read(&mut chunk) {
                    Ok(0) => {
                        let _ = tx.send(Ok(out));
                        return;
                    }
                    Ok(n) => {
                        if out.len().saturating_add(n) > MAX_EXT_OUTPUT_BYTES {
                            overflowed_r.store(true, Ordering::Release);
                            let _ = overflow_evt_r.set();
                            drop(stdout);
                            let _ = tx.send(Err(format!("extension output exceeds {MAX_EXT_OUTPUT_BYTES} byte limit")));
                            return;
                        }
                        out.extend_from_slice(&chunk[..n]);
                    }
                    Err(e) => {
                        let _ = tx.send(Err(format!("failed reading extension stdout: {e}")));
                        return;
                    }
                }
            }
        })
        .map_err(|e| {
            let _ = child.kill();
            let _ = child.wait();
            format!("failed to spawn extension reader thread: {e}")
        })?;

    let proc_handle = HANDLE(child.as_raw_handle() as _);
    let wait_handles = [proc_handle, overflow_evt.handle()];
    let wait_res = unsafe { WaitForMultipleObjects(&wait_handles, false, timeout_ms) };

    if wait_res == WAIT_TIMEOUT {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("extension '{}' timed out after {timeout_ms} ms", ext.id));
    }
    if wait_res.0 == WAIT_OBJECT_0.0 + 1 || overflowed.load(Ordering::Acquire) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("extension '{}' output exceeded {MAX_EXT_OUTPUT_BYTES} bytes", ext.id));
    }
    if wait_res != WAIT_OBJECT_0 {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("failed waiting on extension '{}'", ext.id));
    }

    let status = child.wait().map_err(|e| format!("failed reaping extension '{}': {e}", ext.id))?;
    let bytes = match rx.recv_timeout(Duration::from_millis(1500)) {
        Ok(Ok(b)) => b,
        Ok(Err(e)) => return Err(e),
        Err(_) => return Err(format!("extension '{}' stdout pipe did not close cleanly", ext.id)),
    };

    if !status.success() {
        return Err(format!("extension '{}' exited with status {status}", ext.id));
    }
    let text = String::from_utf8(bytes).map_err(|_| format!("extension '{}' emitted non-UTF-8 stdout", ext.id))?;
    parse_output(&text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sheen_core::extensions::ExtAction;
    use std::sync::atomic::AtomicU64;
    use std::sync::Mutex;

    fn temp_dir(tag: &str) -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("sheen-liveops-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn probe_ai_agents_is_safe_and_reads_hooks_and_passive_dirs() {
        // Calling public probe must never panic regardless of machine state.
        let _ = probe_ai_agents();

        let root = temp_dir("agents");
        let status = root.join("agent-status");
        let home = root.join("home");
        std::fs::create_dir_all(&status).unwrap();
        std::fs::create_dir_all(home.join(".claude")).unwrap();
        std::fs::create_dir_all(home.join(".codex").join("sessions")).unwrap();

        // Valid hook needing attention (with UTF-8 BOM as PowerShell writes) + malformed JSON (ignored safely).
        std::fs::write(status.join("antigravity.json"), "\u{feff}{\"tool\":\"Antigravity\",\"title\":\"Refactor core\",\"state\":\"needs_approval\"}").unwrap();
        std::fs::write(status.join("corrupt.json"), "{not valid json").unwrap();
        // Passive mtime files for Claude Code and Codex.
        std::fs::write(home.join(".claude").join("history.jsonl"), "{}\n").unwrap();
        std::fs::write(home.join(".codex").join("sessions").join("run1.jsonl"), "{}\n").unwrap();

        let found = probe_ai_agents_in(Some(&status), Some(&home));
        assert_eq!(found.len(), 3);
        assert_eq!(found[0].tool, "Antigravity");
        assert!(found[0].needs_attention);
        assert!(found.iter().any(|a| a.tool == "Claude Code" && !a.needs_attention));
        assert!(found.iter().any(|a| a.tool == "Codex" && !a.needs_attention));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn apply_process_rule_rejects_invalid_and_protected_pids_safely() {
        let rule = ProcessRule { exe: "test.exe".into(), priority: Some(2), eco: None, affinity: None, auto_balance: false };
        assert!(!apply_process_rule(0, &rule));
        assert!(!apply_process_rule(4, &rule));
        assert!(!apply_process_rule(u32::MAX - 3, &rule));
    }

    #[test]
    fn run_extension_passes_env_var_parses_output_and_enforces_timeout() {
        // Verify SHEEN_QUERY is passed safely via env var without command injection.
        // Use a tiny .cmd script with delayed expansion (/V:ON) rather than powershell.exe so CI
        // runners never flake on cold .NET CLR startup under parallel test load.
        let echo_dir = temp_dir("echo");
        let echo_cmd = echo_dir.join("echo_env.cmd");
        std::fs::write(&echo_cmd, "@echo off\r\necho {\"items\":[{\"title\":\"!SHEEN_QUERY!\",\"subtitle\":\"ok\",\"badge\":\"env\",\"action_type\":\"copy\",\"target\":\"!SHEEN_QUERY!\"}]}\r\n")
            .unwrap();
        let ext = ExtensionManifest {
            id: "echo-env".into(),
            name: "Echo".into(),
            prefix: ">e".into(),
            command: "cmd.exe".into(),
            args: vec!["/D".into(), "/V:ON".into(), "/C".into(), echo_cmd.to_string_lossy().into_owned()],
            timeout_ms: 8000,
            widget_interval_secs: 0,
            enabled: true,
        };
        let payload = "hello & calc.exe | $(whoami)";
        let items = run_extension(&ext, payload).unwrap();
        let _ = std::fs::remove_dir_all(&echo_dir);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, payload);
        assert_eq!(items[0].action, ExtAction::Copy(payload.into()));

        // Verify strict timeout hard-kill.
        let slow = ExtensionManifest {
            id: "slow".into(),
            name: "Slow".into(),
            prefix: ">s".into(),
            command: "ping.exe".into(),
            args: vec!["-n".into(), "20".into(), "127.0.0.1".into()],
            timeout_ms: 300,
            widget_interval_secs: 0,
            enabled: true,
        };
        let t0 = Instant::now();
        let err = run_extension(&slow, "").unwrap_err();
        assert!(err.contains("timed out"), "unexpected error: {err}");
        assert!(t0.elapsed() < Duration::from_secs(4), "timeout took too long: {:?}", t0.elapsed());

        // Verify strict 256 KB stdout cap.
        let dir = temp_dir("noisy");
        let big = dir.join("big.txt");
        std::fs::write(&big, vec![b'x'; 300_000]).unwrap();
        let noisy = ExtensionManifest {
            id: "noisy".into(),
            name: "Noisy".into(),
            prefix: ">n".into(),
            command: "cmd.exe".into(),
            args: vec!["/D".into(), "/C".into(), "type".into(), big.to_string_lossy().into_owned()],
            timeout_ms: 8000,
            widget_interval_secs: 0,
            enabled: true,
        };
        let cap_err = run_extension(&noisy, "").unwrap_err();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(cap_err.contains("exceed"), "unexpected cap error: {cap_err}");
    }

    #[test]
    fn download_watcher_detects_partial_growth_finish_and_drops_cleanly() {
        let dir = temp_dir("dl");
        let seen = Arc::new(Mutex::new(Vec::<DownloadActivity>::new()));
        let seen_cb = seen.clone();

        let watcher = DownloadWatcher::start_in(dir.clone(), move |act| {
            seen_cb.lock().unwrap_or_else(|e| e.into_inner()).push(act);
        })
        .unwrap();

        // Give watcher thread a brief moment to post its first ReadDirectoryChangesW.
        std::thread::sleep(Duration::from_millis(80));

        let partial = dir.join("installer.zip.crdownload");
        let final_file = dir.join("installer.zip");
        std::fs::write(&partial, vec![0u8; 4096]).unwrap();
        std::thread::sleep(Duration::from_millis(80));
        std::fs::rename(&partial, &final_file).unwrap();

        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if seen.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|a| a.finished && a.name == "installer.zip") {
                break;
            }
            std::thread::sleep(Duration::from_millis(40));
        }

        drop(watcher);

        let events = seen.lock().unwrap_or_else(|e| e.into_inner());
        assert!(events.iter().any(|a| !a.finished && a.name == "installer.zip"), "expected in-progress event, got: {events:?}");
        assert!(events.iter().any(|a| a.finished && a.name == "installer.zip" && a.bytes == 4096), "expected finished event, got: {events:?}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unconfirmed_rename_and_cancelled_partial_never_orphan() {
        let dir = temp_dir("dl-unconfirmed");
        let partial = dir.join("Unconfirmed 48291.crdownload");
        let final_file = dir.join("release.zip");
        let cancelled = dir.join("aborted.bin.crdownload");

        let mut tracked: HashMap<String, PartialTrack> = HashMap::new();
        let mut pending: Option<(String, PartialTrack)> = None;
        let out = std::cell::RefCell::new(Vec::<DownloadActivity>::new());
        let emit = |a: DownloadActivity| out.borrow_mut().push(a);

        // 1. Brand-new 0-byte Unconfirmed partial must NOT emit a noisy 0 B event.
        std::fs::write(&partial, []).unwrap();
        handle_download_events(&dir, &[(FILE_ACTION_ADDED.0, "Unconfirmed 48291.crdownload".into())], &mut tracked, &mut pending, &emit);
        assert!(out.borrow().is_empty(), "0-byte transient partial should not emit: {:?}", out.borrow());

        // 2. Once bytes are written, progress emits cleanly.
        std::fs::write(&partial, vec![1u8; 8192]).unwrap();
        handle_download_events(&dir, &[(FILE_ACTION_MODIFIED.0, "Unconfirmed 48291.crdownload".into())], &mut tracked, &mut pending, &emit);
        assert_eq!(out.borrow().len(), 1);
        assert!(!out.borrow()[0].finished && out.borrow()[0].bytes == 8192);

        // 3. Cross-buffer rename: OLD_NAME arrives in batch 1, NEW_NAME arrives in batch 2.
        std::fs::rename(&partial, &final_file).unwrap();
        handle_download_events(&dir, &[(FILE_ACTION_RENAMED_OLD_NAME.0, "Unconfirmed 48291.crdownload".into())], &mut tracked, &mut pending, &emit);
        assert!(pending.is_some());
        handle_download_events(&dir, &[(FILE_ACTION_RENAMED_NEW_NAME.0, "release.zip".into())], &mut tracked, &mut pending, &emit);
        assert!(pending.is_none());
        {
            let events = out.borrow();
            let done = events.last().expect("finished event");
            assert!(done.finished && done.name == "release.zip" && done.bytes == 8192);
            assert_eq!(done.replaced_path.as_deref(), Some(partial.to_string_lossy().as_ref()));
        }

        // 4. Cancelled partial deletion emits `removed: true` so the pill clears immediately.
        std::fs::write(&cancelled, vec![2u8; 4096]).unwrap();
        handle_download_events(&dir, &[(FILE_ACTION_ADDED.0, "aborted.bin.crdownload".into())], &mut tracked, &mut pending, &emit);
        let _ = std::fs::remove_file(&cancelled);
        handle_download_events(&dir, &[(FILE_ACTION_REMOVED.0, "aborted.bin.crdownload".into())], &mut tracked, &mut pending, &emit);
        {
            let events = out.borrow();
            let rem = events.last().expect("removed event");
            assert!(rem.removed && !rem.finished);
            assert_eq!(rem.replaced_path.as_deref(), Some(cancelled.to_string_lossy().as_ref()));
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
