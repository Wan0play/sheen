//! Direct NTFS MFT/USN journal enumeration and instant file search index.
use crate::files::Hit;
use crate::util::Event;
use sheen_core::search::fold_str;
use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::thread::JoinHandle;
use windows::core::HSTRING;
use windows::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, ERROR_HANDLE_EOF, ERROR_IO_PENDING, GENERIC_READ, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{CreateFileW, GetVolumeInformationW, FILE_ATTRIBUTE_DIRECTORY, FILE_FLAG_OVERLAPPED, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows::Win32::System::Ioctl::{
    FSCTL_ENUM_USN_DATA, FSCTL_QUERY_USN_JOURNAL, FSCTL_READ_USN_JOURNAL, MFT_ENUM_DATA_V0, READ_USN_JOURNAL_DATA_V0, USN_JOURNAL_DATA_V0, USN_REASON_CLOSE, USN_REASON_FILE_CREATE,
    USN_REASON_FILE_DELETE, USN_REASON_RENAME_NEW_NAME, USN_REASON_RENAME_OLD_NAME,
};
use windows::Win32::System::Threading::{WaitForMultipleObjects, INFINITE};
use windows::Win32::System::IO::{CancelIoEx, DeviceIoControl, GetOverlappedResult, OVERLAPPED};

/// NTFS root directory MFT entry number (lower 48 bits of the 64-bit File Reference Number).
const NTFS_ROOT_ENTRY: u64 = 5;
const FRN_ENTRY_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;
const MAX_PATH_DEPTH: usize = 128;
const IO_BUF_WORDS: usize = 8192; // 64 KiB, 8-byte aligned

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MftError {
    ElevationRequired,
    Unsupported,
    Io(String),
}

impl fmt::Display for MftError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MftError::ElevationRequired => write!(f, "administrator privileges required for NTFS MFT indexing"),
            MftError::Unsupported => write!(f, "no supported NTFS fixed volumes found"),
            MftError::Io(msg) => write!(f, "NTFS MFT I/O error: {msg}"),
        }
    }
}

impl std::error::Error for MftError {}

#[derive(Clone, Debug)]
pub(crate) struct FrnNode {
    pub parent_frn: u64,
    pub name: String,
    pub folded: String,
    pub is_dir: bool,
}

#[derive(Default)]
struct IndexState {
    volumes: Vec<VolumeIndex>,
}

#[derive(Clone, Debug)]
struct VolumeIndex {
    letter: char,
    nodes: HashMap<u64, FrnNode>,
}

#[inline]
fn is_root_frn(frn: u64) -> bool {
    frn == 0 || (frn & FRN_ENTRY_MASK) == NTFS_ROOT_ENTRY
}

fn is_ntfs_metafile(parent_frn: u64, name: &str) -> bool {
    name == "." || name == ".." || (is_root_frn(parent_frn) && name.starts_with('$'))
}

impl VolumeIndex {
    fn new(letter: char) -> Self {
        Self { letter: letter.to_ascii_uppercase(), nodes: HashMap::new() }
    }

    /// Reconstructs the full Windows path (`X:\a\b\c`) for `frn`, guarding against parent cycles
    /// and disconnected orphan chains.
    fn reconstruct_path(&self, frn: u64) -> Option<String> {
        let leaf = self.nodes.get(&frn)?;
        let mut parts: Vec<&str> = Vec::with_capacity(8);
        let mut visited = [0u64; MAX_PATH_DEPTH];
        let mut visited_len = 0usize;

        parts.push(&leaf.name);
        visited[0] = frn;
        visited_len += 1;

        let mut cur_parent = leaf.parent_frn;
        while !is_root_frn(cur_parent) {
            if visited_len >= MAX_PATH_DEPTH || visited[..visited_len].contains(&cur_parent) {
                return None;
            }
            let parent = self.nodes.get(&cur_parent)?;
            parts.push(&parent.name);
            visited[visited_len] = cur_parent;
            visited_len += 1;
            cur_parent = parent.parent_frn;
        }

        let extra: usize = parts.iter().map(|p| p.len() + 1).sum();
        let mut out = String::with_capacity(2 + extra);
        out.push(self.letter);
        out.push(':');
        for part in parts.into_iter().rev() {
            out.push('\\');
            out.push_str(part);
        }
        Some(out)
    }

    /// Returns true if `frn` is a strict descendant of `ancestor_frn`, guarded against cycles.
    fn is_descendant_of(&self, frn: u64, ancestor_frn: u64) -> bool {
        let Some(leaf) = self.nodes.get(&frn) else { return false };
        let mut visited = [0u64; MAX_PATH_DEPTH];
        visited[0] = frn;
        let mut visited_len = 1usize;

        let mut cur_parent = leaf.parent_frn;
        while !is_root_frn(cur_parent) {
            if cur_parent == ancestor_frn {
                return true;
            }
            if visited_len >= MAX_PATH_DEPTH || visited[..visited_len].contains(&cur_parent) {
                return false;
            }
            let Some(parent) = self.nodes.get(&cur_parent) else { return false };
            visited[visited_len] = cur_parent;
            visited_len += 1;
            cur_parent = parent.parent_frn;
        }
        false
    }

    /// Resolves a normalized folder path like `["users", "me", "docs"]` to its directory FRN.
    fn find_dir_frn(&self, folded_components: &[String]) -> Option<u64> {
        let last = folded_components.last()?;
        for (&frn, node) in &self.nodes {
            if !node.is_dir || node.folded != *last {
                continue;
            }
            if self.matches_components(frn, folded_components) {
                return Some(frn);
            }
        }
        None
    }

    fn matches_components(&self, frn: u64, folded_components: &[String]) -> bool {
        let mut cur = frn;
        let mut visited = [0u64; MAX_PATH_DEPTH];
        for (visited_len, expected) in folded_components.iter().rev().enumerate() {
            if visited_len >= MAX_PATH_DEPTH || visited[..visited_len].contains(&cur) {
                return false;
            }
            let Some(node) = self.nodes.get(&cur) else { return false };
            if node.folded != *expected {
                return false;
            }
            visited[visited_len] = cur;
            cur = node.parent_frn;
        }
        is_root_frn(cur)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct UsnRecord {
    frn: u64,
    parent_frn: u64,
    reason: u32,
    is_dir: bool,
    name: String,
}

fn read_u16_le(buf: &[u8], off: usize) -> Option<u16> {
    Some(u16::from_le_bytes(buf.get(off..off + 2)?.try_into().ok()?))
}
fn read_u32_le(buf: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_le_bytes(buf.get(off..off + 4)?.try_into().ok()?))
}
fn read_u64_le(buf: &[u8], off: usize) -> Option<u64> {
    Some(u64::from_le_bytes(buf.get(off..off + 8)?.try_into().ok()?))
}

/// Safely parses `USN_RECORD_V2` entries from a `FSCTL_ENUM_USN_DATA` or `FSCTL_READ_USN_JOURNAL`
/// payload starting after the leading 8-byte cursor (`next_frn` / `next_usn`).
fn parse_usn_records(buf: &[u8]) -> Vec<UsnRecord> {
    let mut out = Vec::new();
    let mut off = 8usize;
    while off + 8 <= buf.len() {
        let rec_len = read_u32_le(buf, off).unwrap_or(0) as usize;
        if rec_len < 8 || off.saturating_add(rec_len) > buf.len() {
            break;
        }
        let major = read_u16_le(buf, off + 4).unwrap_or(0);
        if major == 2 && rec_len >= 60 {
            if let (Some(frn), Some(parent_frn), Some(reason), Some(attrs), Some(name_len), Some(name_off)) =
                (read_u64_le(buf, off + 8), read_u64_le(buf, off + 16), read_u32_le(buf, off + 40), read_u32_le(buf, off + 52), read_u16_le(buf, off + 56), read_u16_le(buf, off + 58))
            {
                let name_start = off + name_off as usize;
                let name_end = name_start.saturating_add(name_len as usize);
                if name_off >= 60 && name_len % 2 == 0 && name_end <= off + rec_len {
                    let units: Vec<u16> = buf[name_start..name_end].as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
                    let name = String::from_utf16_lossy(&units);
                    let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY.0) != 0;
                    out.push(UsnRecord { frn, parent_frn, reason, is_dir, name });
                }
            }
        }
        off += rec_len;
    }
    out
}

fn score_folded_name(folded: &str, full_query: &str, words: &[&str]) -> Option<u8> {
    if !words.iter().all(|w| folded.contains(w)) {
        return None;
    }
    if folded == full_query {
        Some(3)
    } else if words.first().is_some_and(|w| folded.starts_with(w)) {
        Some(2)
    } else {
        Some(1)
    }
}

fn parse_root_scope(root: &str) -> Option<(char, Vec<String>)> {
    let norm = root.trim().replace('/', "\\");
    let norm = norm.strip_prefix(r"\\?\").unwrap_or(&norm);
    let mut chars = norm.chars();
    let drive = chars.next()?;
    if !drive.is_ascii_alphabetic() || chars.next() != Some(':') {
        return None;
    }
    let rest = chars.as_str().trim_matches('\\');
    let components: Vec<String> = if rest.is_empty() { Vec::new() } else { rest.split('\\').filter(|s| !s.is_empty()).map(fold_str).collect() };
    Some((drive.to_ascii_uppercase(), components))
}

impl IndexState {
    fn search(&self, query: &str, limit: usize) -> Vec<Hit> {
        if limit == 0 {
            return Vec::new();
        }
        let folded_query = fold_str(query.trim());
        let words: Vec<&str> = folded_query.split_whitespace().collect();
        if words.is_empty() {
            return Vec::new();
        }

        // Pre-rank matching nodes without allocating paths, then materialize only the best candidates.
        let cap = limit.saturating_mul(8).clamp(limit, 512);
        let mut cands: Vec<(u8, usize, usize, u64)> = Vec::new();
        for (vi, vol) in self.volumes.iter().enumerate() {
            for (&frn, node) in &vol.nodes {
                if let Some(rank) = score_folded_name(&node.folded, &folded_query, &words) {
                    cands.push((rank, node.folded.len(), vi, frn));
                }
            }
        }
        cands.sort_unstable_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)).then(a.3.cmp(&b.3)));
        cands.truncate(cap);

        let mut hits: Vec<(u8, Hit)> = Vec::with_capacity(limit);
        for (rank, _, vi, frn) in cands {
            let vol = &self.volumes[vi];
            let Some(node) = vol.nodes.get(&frn) else { continue };
            let Some(path) = vol.reconstruct_path(frn) else { continue };
            hits.push((rank, Hit { name: node.name.clone(), path, folder: node.is_dir }));
        }
        hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.path.len().cmp(&b.1.path.len())).then(a.1.path.cmp(&b.1.path)));
        hits.truncate(limit);
        hits.into_iter().map(|(_, h)| h).collect()
    }

    fn search_in(&self, root: &str, query: &str, limit: usize) -> Vec<Hit> {
        if limit == 0 {
            return Vec::new();
        }
        let Some((drive, components)) = parse_root_scope(root) else {
            return Vec::new();
        };
        let folded_query = fold_str(query.trim());
        let words: Vec<&str> = folded_query.split_whitespace().collect();
        if words.is_empty() {
            return Vec::new();
        }
        let Some(vol) = self.volumes.iter().find(|v| v.letter == drive) else {
            return Vec::new();
        };
        let root_frn = if components.is_empty() {
            None
        } else {
            match vol.find_dir_frn(&components) {
                Some(frn) => Some(frn),
                None => return Vec::new(),
            }
        };

        let mut hits: Vec<(u8, Hit)> = Vec::new();
        for (&frn, node) in &vol.nodes {
            let Some(rank) = score_folded_name(&node.folded, &folded_query, &words) else {
                continue;
            };
            if let Some(target_frn) = root_frn {
                if !vol.is_descendant_of(frn, target_frn) {
                    continue;
                }
            }
            let Some(path) = vol.reconstruct_path(frn) else { continue };
            hits.push((rank, Hit { name: node.name.clone(), path, folder: node.is_dir }));
        }
        hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.path.len().cmp(&b.1.path.len())).then(a.1.path.cmp(&b.1.path)));
        hits.truncate(limit);
        hits.into_iter().map(|(_, h)| h).collect()
    }
}

struct VolumeHandle(HANDLE);
unsafe impl Send for VolumeHandle {}
impl Drop for VolumeHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

fn fixed_ntfs_drives() -> Vec<char> {
    crate::stats::fixed()
        .into_iter()
        .filter(|&letter| unsafe {
            let root = HSTRING::from(format!("{letter}:\\"));
            let mut fs_name = [0u16; 32];
            GetVolumeInformationW(&root, None, None, None, None, Some(&mut fs_name)).is_ok() && crate::util::text(&fs_name).eq_ignore_ascii_case("NTFS")
        })
        .collect()
}

fn open_volume(letter: char) -> Result<VolumeHandle, windows::core::Error> {
    let path = HSTRING::from(format!(r"\\.\{letter}:"));
    let h = unsafe { CreateFileW(&path, GENERIC_READ.0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, None)? };
    Ok(VolumeHandle(h))
}

/// Executes an overlapped `DeviceIoControl`, cancelling cleanly if `stop_event` fires.
fn ioctl_overlapped(handle: HANDLE, code: u32, in_buf: Option<&[u8]>, out_buf: &mut [u8], io_event: &Event, stop_event: &Event) -> Result<u32, windows::core::Error> {
    let _ = io_event.reset();
    let mut ov = Box::new(OVERLAPPED { hEvent: io_event.handle(), ..Default::default() });
    let (in_ptr, in_len) = match in_buf {
        Some(b) => (Some(b.as_ptr() as *const _), b.len() as u32),
        None => (None, 0),
    };
    let out_ptr = if out_buf.is_empty() { None } else { Some(out_buf.as_mut_ptr() as *mut _) };
    let res = unsafe { DeviceIoControl(handle, code, in_ptr, in_len, out_ptr, out_buf.len() as u32, None, Some(ov.as_mut())) };
    let mut bytes = 0u32;
    match res {
        Ok(()) => {
            unsafe { GetOverlappedResult(handle, ov.as_ref(), &mut bytes, false)? };
            Ok(bytes)
        }
        Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
            let handles = [stop_event.handle(), io_event.handle()];
            let wait = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
            if wait.0 != WAIT_OBJECT_0.0 + 1 {
                unsafe {
                    let _ = CancelIoEx(handle, Some(ov.as_ref()));
                    let _ = GetOverlappedResult(handle, ov.as_ref(), &mut bytes, true);
                }
                return Err(windows::core::Error::from(ERROR_HANDLE_EOF));
            }
            unsafe { GetOverlappedResult(handle, ov.as_ref(), &mut bytes, false)? };
            Ok(bytes)
        }
        Err(e) => Err(e),
    }
}

fn as_bytes<T>(val: &T) -> &[u8] {
    unsafe { std::slice::from_raw_parts((val as *const T) as *const u8, size_of::<T>()) }
}

fn as_bytes_mut<T>(val: &mut T) -> &mut [u8] {
    unsafe { std::slice::from_raw_parts_mut((val as *mut T) as *mut u8, size_of::<T>()) }
}

fn u64_buf_bytes_mut(buf: &mut [u64]) -> &mut [u8] {
    unsafe { std::slice::from_raw_parts_mut(buf.as_mut_ptr() as *mut u8, std::mem::size_of_val(buf)) }
}

fn u64_buf_bytes(buf: &[u64]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u8, std::mem::size_of_val(buf)) }
}

fn query_journal(handle: HANDLE, io_event: &Event, stop_event: &Event) -> Option<USN_JOURNAL_DATA_V0> {
    let mut data = USN_JOURNAL_DATA_V0::default();
    let bytes = ioctl_overlapped(handle, FSCTL_QUERY_USN_JOURNAL, None, as_bytes_mut(&mut data), io_event, stop_event).ok()?;
    (bytes as usize >= size_of::<USN_JOURNAL_DATA_V0>()).then_some(data)
}

fn enumerate_volume(letter: char, handle: HANDLE, high_usn: i64, io_event: &Event, stop_event: &Event, stop: &AtomicBool) -> VolumeIndex {
    let mut vol = VolumeIndex::new(letter);
    let mut med = MFT_ENUM_DATA_V0 { StartFileReferenceNumber: 0, LowUsn: 0, HighUsn: high_usn };
    let mut buf = vec![0u64; IO_BUF_WORDS];

    while !stop.load(Ordering::Acquire) {
        let bytes = match ioctl_overlapped(handle, FSCTL_ENUM_USN_DATA, Some(as_bytes(&med)), u64_buf_bytes_mut(&mut buf), io_event, stop_event) {
            Ok(n) if n > 8 => n as usize,
            Ok(_) => break,
            Err(e) if e.code() == ERROR_HANDLE_EOF.to_hresult() => break,
            Err(_) => break,
        };
        let raw = &u64_buf_bytes(&buf)[..bytes];
        let next_frn = u64::from_le_bytes(raw[..8].try_into().unwrap_or([0; 8]));
        for rec in parse_usn_records(raw) {
            if is_root_frn(rec.frn) || is_ntfs_metafile(rec.parent_frn, &rec.name) {
                continue;
            }
            let folded = fold_str(&rec.name);
            vol.nodes.insert(rec.frn, FrnNode { parent_frn: rec.parent_frn, name: rec.name, folded, is_dir: rec.is_dir });
        }
        if next_frn <= med.StartFileReferenceNumber {
            break;
        }
        med.StartFileReferenceNumber = next_frn;
    }
    vol
}

struct LiveVolume {
    vol_idx: usize,
    handle: VolumeHandle,
    io_event: Event,
    overlapped: Box<OVERLAPPED>,
    read_req: Box<READ_USN_JOURNAL_DATA_V0>,
    buf: Box<[u64; IO_BUF_WORDS]>,
    pending: bool,
    active: bool,
}

impl LiveVolume {
    fn start_read(&mut self) -> Result<Option<u32>, windows::core::Error> {
        let _ = self.io_event.reset();
        *self.overlapped = OVERLAPPED { hEvent: self.io_event.handle(), ..Default::default() };
        let in_ptr = self.read_req.as_ref() as *const READ_USN_JOURNAL_DATA_V0 as *const _;
        let out_ptr = self.buf.as_mut_ptr() as *mut _;
        let out_len = std::mem::size_of_val(self.buf.as_ref()) as u32;
        let res =
            unsafe { DeviceIoControl(self.handle.0, FSCTL_READ_USN_JOURNAL, Some(in_ptr), size_of::<READ_USN_JOURNAL_DATA_V0>() as u32, Some(out_ptr), out_len, None, Some(self.overlapped.as_mut())) };
        match res {
            Ok(()) => {
                let mut bytes = 0u32;
                unsafe { GetOverlappedResult(self.handle.0, self.overlapped.as_ref(), &mut bytes, false)? };
                self.pending = false;
                Ok(Some(bytes))
            }
            Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
                self.pending = true;
                Ok(None)
            }
            Err(e) => {
                self.pending = false;
                Err(e)
            }
        }
    }

    fn cancel_and_drain(&mut self) {
        if self.pending {
            let mut bytes = 0u32;
            unsafe {
                let _ = CancelIoEx(self.handle.0, Some(self.overlapped.as_ref()));
                let _ = GetOverlappedResult(self.handle.0, self.overlapped.as_ref(), &mut bytes, true);
            }
            self.pending = false;
        }
    }
}

impl Drop for LiveVolume {
    fn drop(&mut self) {
        self.cancel_and_drain();
    }
}

fn apply_usn_bytes(vol: &mut LiveVolume, bytes: usize, state: &RwLock<IndexState>, entry_count: &AtomicUsize) {
    if bytes < 8 {
        return;
    }
    let raw = &u64_buf_bytes(vol.buf.as_ref())[..bytes];
    let next_usn = i64::from_le_bytes(raw[..8].try_into().unwrap_or([0; 8]));
    if next_usn > vol.read_req.StartUsn {
        vol.read_req.StartUsn = next_usn;
    }
    let records = parse_usn_records(raw);
    if records.is_empty() {
        return;
    }
    let mut updates: Vec<(u64, Option<FrnNode>)> = Vec::new();
    for rec in records {
        if is_root_frn(rec.frn) {
            continue;
        }
        if (rec.reason & USN_REASON_FILE_DELETE) != 0 {
            updates.push((rec.frn, None));
        } else if (rec.reason & (USN_REASON_FILE_CREATE | USN_REASON_RENAME_NEW_NAME)) != 0 && !is_ntfs_metafile(rec.parent_frn, &rec.name) {
            let folded = fold_str(&rec.name);
            updates.push((rec.frn, Some(FrnNode { parent_frn: rec.parent_frn, name: rec.name, folded, is_dir: rec.is_dir })));
        }
    }
    if updates.is_empty() {
        return;
    }
    let mut guard = state.write().unwrap_or_else(|e| e.into_inner());
    if let Some(target) = guard.volumes.get_mut(vol.vol_idx) {
        for (frn, op) in updates {
            match op {
                Some(node) => {
                    target.nodes.insert(frn, node);
                }
                None => {
                    target.nodes.remove(&frn);
                }
            }
        }
    }
    let total: usize = guard.volumes.iter().map(|v| v.nodes.len()).sum();
    entry_count.store(total, Ordering::Relaxed);
}

fn worker_main(volumes: Vec<(char, VolumeHandle)>, state: Arc<RwLock<IndexState>>, ready: Arc<AtomicBool>, entry_count: Arc<AtomicUsize>, stop: Arc<AtomicBool>, stop_event: Arc<Event>) {
    let Ok(scan_event) = Event::new_manual(None) else { return };
    let mut live: Vec<LiveVolume> = Vec::new();

    for (letter, handle) in volumes {
        if stop.load(Ordering::Acquire) {
            return;
        }
        let journal = query_journal(handle.0, &scan_event, &stop_event);
        let high_usn = journal.map_or(i64::MAX, |j| j.NextUsn);
        let vol = enumerate_volume(letter, handle.0, high_usn, &scan_event, &stop_event, &stop);
        if stop.load(Ordering::Acquire) {
            return;
        }
        let vol_idx = {
            let mut guard = state.write().unwrap_or_else(|e| e.into_inner());
            guard.volumes.push(vol);
            let total: usize = guard.volumes.iter().map(|v| v.nodes.len()).sum();
            entry_count.store(total, Ordering::Relaxed);
            guard.volumes.len() - 1
        };
        if let Some(j) = journal {
            if let Ok(io_event) = Event::new_manual(None) {
                let req = READ_USN_JOURNAL_DATA_V0 {
                    StartUsn: j.NextUsn,
                    ReasonMask: USN_REASON_FILE_CREATE | USN_REASON_FILE_DELETE | USN_REASON_RENAME_NEW_NAME | USN_REASON_RENAME_OLD_NAME | USN_REASON_CLOSE,
                    ReturnOnlyOnClose: 0,
                    Timeout: 0,
                    BytesToWaitFor: 1,
                    UsnJournalID: j.UsnJournalID,
                };
                live.push(LiveVolume {
                    vol_idx,
                    handle,
                    io_event,
                    overlapped: Box::new(OVERLAPPED::default()),
                    read_req: Box::new(req),
                    buf: Box::new([0u64; IO_BUF_WORDS]),
                    pending: false,
                    active: true,
                });
            }
        }
    }

    if stop.load(Ordering::Acquire) {
        return;
    }
    ready.store(true, Ordering::Release);

    // Tail USN journals via overlapped I/O with zero idle polling until `stop_event` fires.
    while !stop.load(Ordering::Acquire) {
        let mut wait_handles: Vec<HANDLE> = Vec::with_capacity(live.len() + 1);
        let mut handle_to_live: Vec<usize> = Vec::with_capacity(live.len());
        wait_handles.push(stop_event.handle());

        for (i, vol) in live.iter_mut().enumerate() {
            if !vol.active {
                continue;
            }
            while vol.active && !vol.pending {
                if stop.load(Ordering::Acquire) {
                    break;
                }
                match vol.start_read() {
                    Ok(Some(bytes)) => apply_usn_bytes(vol, bytes as usize, &state, &entry_count),
                    Ok(None) => break,
                    Err(_) => vol.active = false,
                }
            }
            if vol.active && vol.pending {
                wait_handles.push(vol.io_event.handle());
                handle_to_live.push(i);
            }
        }
        if handle_to_live.is_empty() || stop.load(Ordering::Acquire) {
            break;
        }
        let r = unsafe { WaitForMultipleObjects(&wait_handles, false, INFINITE) };
        if r == WAIT_OBJECT_0 {
            break;
        }
        let idx = r.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
        if idx == 0 || idx > handle_to_live.len() {
            break;
        }
        let vol = &mut live[handle_to_live[idx - 1]];
        vol.pending = false;
        let mut bytes = 0u32;
        match unsafe { GetOverlappedResult(vol.handle.0, vol.overlapped.as_ref(), &mut bytes, false) } {
            Ok(()) => apply_usn_bytes(vol, bytes as usize, &state, &entry_count),
            Err(_) => vol.active = false,
        }
    }

    for vol in &mut live {
        vol.cancel_and_drain();
    }
}

/// Thread-safe, live-updated NTFS MFT/USN search index across all fixed NTFS volumes.
pub struct MftIndex {
    state: Arc<RwLock<IndexState>>,
    ready: Arc<AtomicBool>,
    entry_count: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    stop_event: Arc<Event>,
    thread: Option<JoinHandle<()>>,
}

impl MftIndex {
    /// Starts direct NTFS MFT enumeration and live USN journal monitoring on a background thread.
    ///
    /// Immediately returns `Err(MftError::ElevationRequired)` when unelevated or volume open is
    /// denied, and never blocks the caller during scanning.
    pub fn try_start() -> Result<Self, MftError> {
        if !crate::wins::self_elevated() {
            return Err(MftError::ElevationRequired);
        }
        let drives = fixed_ntfs_drives();
        if drives.is_empty() {
            return Err(MftError::Unsupported);
        }
        let mut opened = Vec::with_capacity(drives.len());
        let mut access_denied = false;
        let mut last_err = String::new();
        for letter in drives {
            match open_volume(letter) {
                Ok(h) => opened.push((letter, h)),
                Err(e) => {
                    if e.code() == ERROR_ACCESS_DENIED.to_hresult() {
                        access_denied = true;
                    } else {
                        last_err = e.to_string();
                    }
                }
            }
        }
        if opened.is_empty() {
            return if access_denied { Err(MftError::ElevationRequired) } else { Err(MftError::Io(last_err)) };
        }

        let stop_event = Arc::new(Event::new_manual(None).map_err(|e| MftError::Io(e.to_string()))?);
        let state = Arc::new(RwLock::new(IndexState::default()));
        let ready = Arc::new(AtomicBool::new(false));
        let entry_count = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));

        let t_state = state.clone();
        let t_ready = ready.clone();
        let t_count = entry_count.clone();
        let t_stop = stop.clone();
        let t_event = stop_event.clone();
        let thread = std::thread::Builder::new()
            .name("sheen-mft".into())
            .stack_size(512 * 1024)
            .spawn(move || worker_main(opened, t_state, t_ready, t_count, t_stop, t_event))
            .map_err(|e| MftError::Io(e.to_string()))?;

        Ok(Self { state, ready, entry_count, stop, stop_event, thread: Some(thread) })
    }

    pub fn is_ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }

    pub fn entry_count(&self) -> usize {
        self.entry_count.load(Ordering::Relaxed)
    }

    /// Multi-word case-folded substring search across all indexed NTFS drives.
    pub fn search(&self, query: &str, limit: usize) -> Vec<Hit> {
        let guard = self.state.read().unwrap_or_else(|e| e.into_inner());
        guard.search(query, limit)
    }

    /// Multi-word case-folded substring search scoped strictly under folder `root`.
    pub fn search_in(&self, root: &str, query: &str, limit: usize) -> Vec<Hit> {
        let guard = self.state.read().unwrap_or_else(|e| e.into_inner());
        guard.search_in(root, query, limit)
    }
}

impl Drop for MftIndex {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = self.stop_event.set();
        if let Some(h) = self.thread.take() {
            let _ = h.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Ioctl::USN_RECORD_V2;

    fn node(parent_frn: u64, name: &str, is_dir: bool) -> FrnNode {
        FrnNode { parent_frn, name: name.into(), folded: fold_str(name), is_dir }
    }

    fn sample_state() -> IndexState {
        let root_c = 0x0005_0000_0000_0005u64;
        let mut vol_c = VolumeIndex::new('C');
        vol_c.nodes.insert(10, node(root_c, "Users", true));
        vol_c.nodes.insert(20, node(10, "Alex", true));
        vol_c.nodes.insert(30, node(20, "Projects", true));
        vol_c.nodes.insert(31, node(20, "Projects2", true));
        vol_c.nodes.insert(40, node(30, "Sheen", true));
        vol_c.nodes.insert(50, node(40, "README_Sheen.md", false));
        vol_c.nodes.insert(51, node(40, "Zażółć_Report.pdf", false));
        vol_c.nodes.insert(52, node(31, "README_Other.md", false));

        // Disconnected orphan and cycles must never panic or loop infinitely.
        vol_c.nodes.insert(900, node(999, "orphan.txt", false));
        vol_c.nodes.insert(901, node(901, "self_loop", true));
        vol_c.nodes.insert(902, node(903, "cycle_a", true));
        vol_c.nodes.insert(903, node(902, "cycle_b", true));
        vol_c.nodes.insert(904, node(902, "inside_cycle.txt", false));

        let mut vol_d = VolumeIndex::new('D');
        vol_d.nodes.insert(100, node(NTFS_ROOT_ENTRY, "Media", true));
        vol_d.nodes.insert(101, node(100, "sheen_demo.mp4", false));

        IndexState { volumes: vec![vol_c, vol_d] }
    }

    #[test]
    fn mft_index_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<MftIndex>();
    }

    #[test]
    fn frn_path_reconstruction_and_cycle_safety() {
        let state = sample_state();
        let vol_c = &state.volumes[0];

        assert_eq!(vol_c.reconstruct_path(10).as_deref(), Some(r"C:\Users"));
        assert_eq!(vol_c.reconstruct_path(50).as_deref(), Some(r"C:\Users\Alex\Projects\Sheen\README_Sheen.md"));
        assert_eq!(vol_c.reconstruct_path(51).as_deref(), Some(r"C:\Users\Alex\Projects\Sheen\Zażółć_Report.pdf"));

        // Orphans, self-cycles, 2-cycles, and children of cycles return None safely.
        assert_eq!(vol_c.reconstruct_path(900), None);
        assert_eq!(vol_c.reconstruct_path(901), None);
        assert_eq!(vol_c.reconstruct_path(902), None);
        assert_eq!(vol_c.reconstruct_path(904), None);

        // Deep chain exceeding MAX_PATH_DEPTH returns None safely.
        let mut deep = VolumeIndex::new('E');
        let mut prev = NTFS_ROOT_ENTRY;
        for i in 10u64..160u64 {
            deep.nodes.insert(i, node(prev, "d", true));
            prev = i;
        }
        assert_eq!(deep.reconstruct_path(159), None);
        assert!(deep.reconstruct_path(20).is_some());
    }

    #[test]
    fn multi_word_case_and_diacritic_folded_search_and_scoped_search_in() {
        let state = sample_state();

        let hits = state.search("sheen readme", 10);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].path, r"C:\Users\Alex\Projects\Sheen\README_Sheen.md");
        assert!(!hits[0].folder);

        // Diacritic folding across Polish names
        let pl = state.search("zazolc pdf", 10);
        assert_eq!(pl.len(), 1);
        assert_eq!(pl[0].name, "Zażółć_Report.pdf");

        // Cross-drive hits
        let all_sheen = state.search("sheen", 10);
        assert_eq!(all_sheen.len(), 3);
        assert!(all_sheen.iter().any(|h| h.path == r"D:\Media\sheen_demo.mp4"));

        // Cycles never surface as hits
        assert!(state.search("cycle", 10).is_empty());
        assert!(state.search("orphan", 10).is_empty());

        // Scoped search_in strictly isolates `Projects` from `Projects2`
        let scoped = state.search_in(r"C:\Users\Alex\Projects", "readme", 10);
        assert_eq!(scoped.len(), 1);
        assert_eq!(scoped[0].path, r"C:\Users\Alex\Projects\Sheen\README_Sheen.md");

        // Forward slashes, lowercase drive, and trailing slash work cleanly
        let scoped_slash = state.search_in("c:/users/alex/projects/", "zazolc", 10);
        assert_eq!(scoped_slash.len(), 1);
        assert_eq!(scoped_slash[0].name, "Zażółć_Report.pdf");

        // Drive root scoping
        let drive_d = state.search_in(r"D:\", "sheen", 10);
        assert_eq!(drive_d.len(), 1);
        assert_eq!(drive_d[0].path, r"D:\Media\sheen_demo.mp4");

        // Non-existent folder returns empty
        assert!(state.search_in(r"C:\DoesNotExist", "readme", 10).is_empty());
    }

    #[test]
    fn usn_v2_record_parser_matches_win32_layout() {
        assert_eq!(std::mem::offset_of!(USN_RECORD_V2, FileReferenceNumber), 8);
        assert_eq!(std::mem::offset_of!(USN_RECORD_V2, ParentFileReferenceNumber), 16);
        assert_eq!(std::mem::offset_of!(USN_RECORD_V2, Reason), 40);
        assert_eq!(std::mem::offset_of!(USN_RECORD_V2, FileAttributes), 52);
        assert_eq!(std::mem::offset_of!(USN_RECORD_V2, FileNameLength), 56);
        assert_eq!(std::mem::offset_of!(USN_RECORD_V2, FileNameOffset), 58);

        let name_u16: Vec<u16> = "notes.txt".encode_utf16().collect();
        let name_bytes = name_u16.len() * 2;
        let rec_len = (60 + name_bytes + 7) & !7;
        let mut buf = vec![0u8; 8 + rec_len];
        buf[..8].copy_from_slice(&42u64.to_le_bytes());
        buf[8..12].copy_from_slice(&(rec_len as u32).to_le_bytes());
        buf[12..14].copy_from_slice(&2u16.to_le_bytes()); // MajorVersion = 2
        buf[16..24].copy_from_slice(&777u64.to_le_bytes()); // FRN
        buf[24..32].copy_from_slice(&5u64.to_le_bytes()); // Parent FRN
        buf[48..52].copy_from_slice(&USN_REASON_FILE_CREATE.to_le_bytes());
        buf[60..64].copy_from_slice(&0u32.to_le_bytes()); // file (not dir)
        buf[64..66].copy_from_slice(&(name_bytes as u16).to_le_bytes());
        buf[66..68].copy_from_slice(&60u16.to_le_bytes());
        for (i, u) in name_u16.iter().enumerate() {
            buf[68 + i * 2..70 + i * 2].copy_from_slice(&u.to_le_bytes());
        }

        let parsed = parse_usn_records(&buf);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0], UsnRecord { frn: 777, parent_frn: 5, reason: USN_REASON_FILE_CREATE, is_dir: false, name: "notes.txt".into() });
    }

    #[test]
    fn try_start_handles_elevation_gracefully_without_panicking() {
        match MftIndex::try_start() {
            Ok(idx) => {
                // If running elevated, dropping immediately must cancel and join cleanly.
                let _ = idx.is_ready();
                let _ = idx.entry_count();
                drop(idx);
            }
            Err(MftError::ElevationRequired | MftError::Unsupported | MftError::Io(_)) => {}
        }
    }
}
