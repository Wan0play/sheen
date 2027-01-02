//! Looking at folders, drives and the bin. Everything here may take its time and runs on threads of its own.
use sheen_apps::files::{Drive, Entry, Glance, Needed, Place, Spot, Users};
use sheen_apps::pack;
use sheen_apps::raw::{self, Binned};
use sheen_apps::tags;
use sheen_apps::text::{ext_of, join, name_of};
use sheen_apps::ui::g;
use sheen_core::i18n::tr;
use sheen_core::trf;
use sheen_platform::mft::MftIndex;
use sheen_platform::util::{self, take};
use sheen_platform::volume;
use std::collections::{HashMap, HashSet, VecDeque};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::UNIX_EPOCH;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Security::Cryptography::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::System::SystemServices::*;
use windows::Win32::UI::Shell::*;

/// What `GetDriveTypeW` answers. The bindings have no names for it.
const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
const DRIVE_REMOTE: u32 = 4;
const DRIVE_CDROM: u32 = 5;
const MAX_KNOWN: usize = 8192;

fn when(t: std::io::Result<std::time::SystemTime>) -> i64 {
    t.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| util::to_local(d.as_secs() as i64))
}
fn filetime_to_local(ft: FILETIME) -> i64 {
    let raw = ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64);
    if raw == 0 {
        return 0;
    }
    let unix = raw::unix(raw);
    if unix <= 0 {
        0
    } else {
        util::to_local(unix)
    }
}

#[derive(Default)]
struct KnownLru {
    map: HashMap<String, String>,
    order: VecDeque<String>,
}
impl KnownLru {
    fn get(&mut self, key: &str) -> Option<String> {
        let val = self.map.get(key)?.clone();
        if self.order.back().is_none_or(|b| b != key) {
            if let Some(pos) = self.order.iter().position(|k| k == key) {
                self.order.remove(pos);
                self.order.push_back(key.to_string());
            }
        }
        Some(val)
    }
    fn insert(&mut self, key: String, val: String) {
        if self.map.contains_key(&key) {
            if let Some(pos) = self.order.iter().position(|k| k == &key) {
                self.order.remove(pos);
            }
        } else {
            while self.map.len() >= MAX_KNOWN {
                if let Some(old) = self.order.pop_front() {
                    self.map.remove(&old);
                } else {
                    break;
                }
            }
        }
        self.order.push_back(key.clone());
        self.map.insert(key, val);
    }
}

/// What Windows calls files that end like this.
fn kind(ext: &str, dir: bool) -> String {
    static KNOWN: Mutex<Option<KnownLru>> = Mutex::new(None);
    let key = if dir { "\\".to_string() } else { ext.to_lowercase() };
    {
        let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
        let known = known.get_or_insert_default();
        if let Some(k) = known.get(&key) {
            return k;
        }
    }
    let mut i = SHFILEINFOW::default();
    let name = HSTRING::from(if dir { "folder".to_string() } else { format!("a.{ext}") });
    unsafe { SHGetFileInfoW(&name, if dir { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL }, Some(&mut i), size_of::<SHFILEINFOW>() as u32, SHGFI_TYPENAME | SHGFI_USEFILEATTRIBUTES) };
    let t = util::text(&i.szTypeName);
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    known.get_or_insert_default().insert(key, t.clone());
    t
}

fn entry(name: String, path: String, m: &std::fs::Metadata) -> Entry {
    let a = m.file_attributes();
    let dir = a & FILE_ATTRIBUTE_DIRECTORY.0 != 0;
    let kind = kind(&if dir { String::new() } else { ext_of(&name) }, dir);
    Entry {
        name,
        path,
        dir,
        size: if dir { 0 } else { m.file_size() },
        modified: when(m.modified()),
        created: when(m.created()),
        hidden: a & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM).0 != 0,
        kind,
        from: String::new(),
        online: !dir && raw::online(a),
    }
}

fn entry_from_find(name: String, path: String, d: &WIN32_FIND_DATAW) -> Entry {
    let a = d.dwFileAttributes;
    let mut dir = a & FILE_ATTRIBUTE_DIRECTORY.0 != 0;
    let mut size = if dir { 0 } else { ((d.nFileSizeHigh as u64) << 32) | (d.nFileSizeLow as u64) };
    let mut modified = filetime_to_local(d.ftLastWriteTime);
    let mut created = filetime_to_local(d.ftCreationTime);
    if a & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
        if let Ok(m) = std::fs::metadata(raw::long_path(&path)) {
            dir = m.is_dir();
            size = if dir { 0 } else { m.file_size() };
            modified = when(m.modified());
            created = when(m.created());
        }
    }
    let kind = kind(&if dir { String::new() } else { ext_of(&name) }, dir);
    Entry { name, path, dir, size, modified, created, hidden: a & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM).0 != 0, kind, from: String::new(), online: !dir && raw::online(a) }
}

struct FindGuard(HANDLE);
impl Drop for FindGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = FindClose(self.0);
            }
        }
    }
}

struct FileHandle(HANDLE);
impl Drop for FileHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

fn dir_file_id(dir: &str) -> Option<(u64, [u8; 16])> {
    let lp = raw::long_path(dir);
    unsafe {
        let h = CreateFileW(&HSTRING::from(&lp), 0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, None).ok()?;
        let _guard = FileHandle(h);
        let mut info = FILE_ID_INFO::default();
        GetFileInformationByHandleEx(h, FileIdInfo, &mut info as *mut _ as _, size_of::<FILE_ID_INFO>() as u32).ok()?;
        Some((info.VolumeSerialNumber, info.FileId.Identifier))
    }
}

fn find_pattern(dir: &str) -> String {
    let lp = raw::long_path(dir);
    if lp.ends_with('\\') {
        format!("{lp}*")
    } else {
        format!("{lp}\\*")
    }
}

fn why_win32(err: WIN32_ERROR) -> String {
    match err {
        ERROR_ACCESS_DENIED => tr("You need permission to open this folder").into(),
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => tr("It is not there any more").into(),
        _ => Error::from_hresult(HRESULT::from_win32(err.0)).message(),
    }
}

fn find_entries(dir: &str, mut on_item: impl FnMut(String, &WIN32_FIND_DATAW) -> bool) -> std::result::Result<(), String> {
    let pattern = find_pattern(dir);
    let mut data = WIN32_FIND_DATAW::default();
    let handle = unsafe { FindFirstFileExW(&HSTRING::from(&pattern), FindExInfoBasic, &mut data as *mut _ as _, FindExSearchNameMatch, None, FIND_FIRST_EX_LARGE_FETCH) };
    let handle = match handle {
        Ok(h) => h,
        Err(e) => {
            let code = WIN32_ERROR(e.code().0 as u32 & 0xFFFF);
            if code == ERROR_NO_MORE_FILES {
                return Ok(());
            }
            return Err(why_win32(code));
        }
    };
    let _guard = FindGuard(handle);
    loop {
        let name = util::text(&data.cFileName);
        if name != "." && name != ".." && !on_item(name, &data) {
            break;
        }
        if unsafe { FindNextFileW(handle, &mut data) }.is_err() {
            break;
        }
    }
    Ok(())
}

pub fn one(path: &str) -> Option<Entry> {
    let disp = raw::display_path(path);
    let lp = raw::long_path(path);
    Some(entry(name_of(&disp).into(), disp, &std::fs::metadata(&lp).ok()?))
}

/// Deterministic temp directory for extracting individual files from `archive` (for Open / Quick Glance preview).
/// Incorporates archive path, mtime, and byte size so edited archives never serve stale previews.
pub fn zip_temp_dir(archive: &str) -> PathBuf {
    let clean = raw::display_path(archive);
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in clean.to_lowercase().as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    if let Ok(m) = std::fs::metadata(raw::long_path(&clean)) {
        let stamp = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        let len = m.file_size();
        for v in [stamp, len] {
            for b in v.to_le_bytes() {
                h ^= b as u64;
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
        }
    }
    std::env::temp_dir().join("SheenZip").join(format!("{h:016x}"))
}

fn archive_item_to_entry(archive: &str, item: pack::ZipItem, is_zip: bool) -> Entry {
    let kind = if item.dir {
        if is_zip {
            "ZIP folder".into()
        } else {
            tr("Archive folder").into()
        }
    } else {
        kind(&ext_of(&item.name), false)
    };
    Entry {
        path: pack::entry_path(archive, &item.inner),
        name: item.name,
        dir: item.dir,
        size: item.size,
        modified: if item.modified > 0 { util::to_local(item.modified) } else { 0 },
        created: 0,
        hidden: false,
        kind,
        from: String::new(),
        online: false,
    }
}

/// Extract a single file from either a `.zip` or foreign archive into a deterministic temp cache directory.
pub fn extract_archive_entry(archive: &str, inner: &str) -> std::result::Result<PathBuf, String> {
    let clean = raw::display_path(archive);
    let arch_path = Path::new(&clean);
    if pack::is_zip_ext(&clean) {
        pack::extract_one(arch_path, inner, &zip_temp_dir(&clean)).map_err(|e| {
            if pack::is_encrypted_zip(arch_path) || is_encrypted_msg(&e) {
                tr("Password-protected archive: encrypted entries cannot be opened yet.").into()
            } else {
                e
            }
        })
    } else {
        let norm = pack::norm_inner(inner);
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in norm.to_lowercase().as_bytes() {
            h ^= *b as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        let target_dir = zip_temp_dir(&clean).join(format!("{h:016x}"));
        let made = pack::extract_foreign_selected(arch_path, &[norm], &target_dir).map_err(|e| {
            if is_encrypted_msg(&e) {
                tr("Password-protected archive: encrypted entries cannot be opened yet.").into()
            } else {
                e
            }
        })?;
        made.into_iter().next().ok_or_else(|| tr("Item not found in archive").into())
    }
}

fn is_encrypted_msg(err: &str) -> bool {
    let low = err.to_ascii_lowercase();
    low.contains("password") || low.contains("encrypt") || low.contains("passphrase")
}

pub fn list(p: &Place) -> std::result::Result<Vec<Entry>, String> {
    match p {
        Place::Bin => Ok(bin().into_iter().map(|b| b.entry()).collect()),
        Place::Archive { archive, inner } => {
            let clean = raw::display_path(archive);
            let arch_path = Path::new(&clean);
            let is_zip = pack::is_zip_ext(&clean);
            let items = if is_zip {
                match pack::list_dir(arch_path, inner) {
                    Ok(v) => v,
                    Err(e) => {
                        if pack::is_encrypted_zip(arch_path) || is_encrypted_msg(&e) {
                            return Err(tr("Password-protected archive: encrypted entries cannot be opened yet.").into());
                        }
                        return Err(e);
                    }
                }
            } else {
                match pack::list_foreign_dir(arch_path, inner) {
                    Ok(v) => v,
                    Err(e) => {
                        if is_encrypted_msg(&e) {
                            return Err(tr("Password-protected archive: encrypted entries cannot be opened yet.").into());
                        }
                        return Err(e);
                    }
                }
            };
            Ok(items.into_iter().map(|it| archive_item_to_entry(&clean, it, is_zip)).collect())
        }
        Place::Folder(dir) => {
            let clean = raw::display_path(dir);
            // `\\computer` has no files of its own, only what it shares. The shell knows how to ask.
            let server = clean.strip_prefix("\\\\").is_some_and(|r| !r.trim_end_matches('\\').contains('\\'));
            if server {
                return shell_list(&clean)
                    .map(|v| v.into_iter().map(|(name, path, dir)| Entry { name, path, dir, kind: tr("Shared folder").into(), ..Default::default() }).collect())
                    .map_err(|e| e.message());
            }
            let mut out = Vec::new();
            find_entries(&clean, |name, data| {
                let path = join(&clean, &name);
                out.push(entry_from_find(name, path, data));
                true
            })?;
            Ok(out)
        }
        _ => Ok(vec![]),
    }
}

/// Evaluate a Smart Collection or Color Tag query off the UI thread.
pub fn list_smart(q: &tags::SmartQuery, scope_dir: Option<&str>, tagged_paths: &[String]) -> Vec<Entry> {
    if matches!(q, tags::SmartQuery::Tagged(_)) {
        return tagged_paths.iter().filter_map(|p| one(p)).collect();
    }
    let now_local = util::local_now();
    let empty_tags = tags::TagStore::default();
    let mut roots: Vec<String> = Vec::new();
    if let Some(d) = scope_dir.filter(|s| !s.is_empty()) {
        let clean = raw::display_path(d);
        if Path::new(&raw::long_path(&clean)).is_dir() {
            roots.push(clean);
        }
    }
    for sp in spots() {
        let clean = raw::display_path(&sp.path);
        if !roots.iter().any(|r| r.eq_ignore_ascii_case(&clean)) {
            roots.push(clean);
        }
    }
    let mut visited_dirs: HashSet<(u64, [u8; 16])> = HashSet::new();
    let mut seen_paths: HashSet<String> = HashSet::new();
    let mut queue: VecDeque<(String, u8)> = VecDeque::new();
    for r in roots {
        if let Some(fid) = dir_file_id(&r) {
            if visited_dirs.insert(fid) {
                queue.push_back((r, 0));
            }
        } else {
            queue.push_back((r, 0));
        }
    }
    let mut out = Vec::new();
    let mut scanned = 0usize;
    while let Some((dir, depth)) = queue.pop_front() {
        if scanned >= 8_000 || out.len() >= 500 {
            break;
        }
        let _ = find_entries(&dir, |name, data| {
            if scanned >= 8_000 || out.len() >= 500 {
                return false;
            }
            scanned += 1;
            let path = join(&dir, &name);
            let is_dir = data.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0;
            if is_dir {
                if depth < 3 {
                    let enter = if let Some(fid) = dir_file_id(&path) { visited_dirs.insert(fid) } else { data.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0 };
                    if enter {
                        queue.push_back((path, depth + 1));
                    }
                }
                return true;
            }
            let e = entry_from_find(name, path, data);
            if tags::matches_smart(&e, now_local, q, &empty_tags) && seen_paths.insert(e.path.to_lowercase()) {
                out.push(e);
            }
            true
        });
    }
    out
}
/// Name, address and whether it can be opened like a folder.
fn shell_list(path: &str) -> Result<Vec<(String, String, bool)>> {
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path), None)?;
        let list: IEnumShellItems = item.BindToHandler(None, &BHID_EnumItems)?;
        let mut out = vec![];
        loop {
            let (mut one, mut n) = ([None], 0);
            if list.Next(&mut one, Some(&mut n)).is_err() || n == 0 {
                break;
            }
            let Some(i) = one[0].take() else { break };
            let (Ok(name), Ok(path)) = (i.GetDisplayName(SIGDN_NORMALDISPLAY), i.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING)) else { continue };
            let is = i.GetAttributes(SFGAO_FOLDER).unwrap_or_default();
            out.push((take(name), take(path), is.contains(SFGAO_FOLDER)));
        }
        Ok(out)
    }
}

// The bin. Each disk has a folder for each user, and in it two files for each thing: `$R…` is the thing, `$I…` says what
// it was.

pub struct Thrown {
    /// The thing itself.
    pub path: String,
    pub is: Binned,
}
impl Thrown {
    fn entry(self) -> Entry {
        let name = name_of(&self.is.was).to_string();
        let m = std::fs::metadata(raw::long_path(&self.path)).ok();
        let dir = m.as_ref().is_some_and(|m| m.is_dir());
        let from = sheen_apps::text::parent_of(&self.is.was).unwrap_or_default();
        Entry {
            kind: kind(&if dir { String::new() } else { ext_of(&name) }, dir),
            created: m.as_ref().map_or(0, |m| when(m.created())),
            name,
            path: self.path,
            dir,
            size: self.is.size,
            modified: util::to_local(self.is.deleted),
            hidden: false,
            from,
            online: false,
        }
    }
}
/// Who is signed in, the way the bins are named.
fn sid() -> Option<String> {
    use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows::Win32::Security::*;
    use windows::Win32::System::Threading::*;
    unsafe {
        let mut t = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t).ok()?;
        let (mut b, mut n) = ([0u64; 32], 0);
        let ok = GetTokenInformation(t, TokenUser, Some(b.as_mut_ptr() as _), size_of_val(&b) as u32, &mut n);
        let _ = CloseHandle(t);
        ok.ok()?;
        let user = &*(b.as_ptr() as *const TOKEN_USER);
        let mut s = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut s).ok()?;
        let out = s.to_string().ok();
        let _ = LocalFree(Some(HLOCAL(s.0 as _)));
        out
    }
}
fn letters() -> Vec<(char, u32)> {
    let mask = unsafe { GetLogicalDrives() };
    (0..26u32).filter(|i| mask & (1 << i) != 0).map(|i| (b'A' + i as u8) as char).map(|l| (l, unsafe { GetDriveTypeW(&HSTRING::from(format!("{l}:\\"))) })).collect()
}
pub fn bin() -> Vec<Thrown> {
    let Some(sid) = sid() else { return vec![] };
    let mut out = vec![];
    for (l, t) in letters() {
        if !matches!(t, DRIVE_FIXED | DRIVE_REMOVABLE) {
            continue;
        }
        let dir = format!("{l}:\\$Recycle.Bin\\{sid}");
        let _ = find_entries(&dir, |n, _| {
            if let Some(rest) = n.strip_prefix("$I") {
                let path = format!("{dir}\\$R{rest}");
                let info_path = raw::long_path(&format!("{dir}\\{n}"));
                let item_path = raw::long_path(&path);
                if let (true, Some(is)) = (Path::new(&item_path).exists(), std::fs::read(&info_path).ok().and_then(|b| raw::binned(&b))) {
                    out.push(Thrown { path, is });
                }
            }
            true
        });
    }
    out
}

// The side of the window.

fn known(id: &GUID) -> Option<String> {
    unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok().map(take).filter(|p| !p.is_empty()) }
}
pub fn spots() -> Vec<Spot> {
    let s = |n: &str, id: &GUID, glyph: char| known(id).map(|path| Spot { name: n.into(), path, glyph });
    let mut v: Vec<Spot> = [
        s(tr("Desktop"), &FOLDERID_Desktop, g::DESKTOP),
        s(tr("Downloads"), &FOLDERID_Downloads, g::DOWNLOAD),
        s(tr("Documents"), &FOLDERID_Documents, g::FILE),
        s(tr("Pictures"), &FOLDERID_Pictures, g::PICTURES),
        s(tr("Music"), &FOLDERID_Music, g::MUSIC),
        s(tr("Videos"), &FOLDERID_Videos, g::VIDEO),
    ]
    .into_iter()
    .flatten()
    .collect();
    if let Some(p) = std::env::var("OneDrive").ok().filter(|p| Path::new(p).is_dir()) {
        v.push(Spot { name: "OneDrive".into(), path: p, glyph: '\u{E753}' });
    }
    v
}
/// Why a disk has to stay as it is, as far as that can be known at once.
fn needed(letter: char) -> Option<Needed> {
    let on = |p: &Path| p.to_string_lossy().trim_start_matches(r"\\?\").chars().next().is_some_and(|c| c.eq_ignore_ascii_case(&letter));
    let var = |k: &str| std::env::var_os(k).is_some_and(|p| on(Path::new(&p)));
    if var("SystemRoot") || var("ProgramFiles") || var("ProgramData") {
        Some(Needed::Windows)
    } else if var("USERPROFILE") {
        Some(Needed::User)
    } else if on(&util::data_dir()) || std::env::current_exe().is_ok_and(|p| on(&p)) {
        Some(Needed::Us)
    } else {
        None
    }
}
/// Who would keep Windows from formatting this disk.
pub fn users(path: &str) -> Users {
    let Some(letter) = path.chars().next() else { return Users::default() };
    Users { pages: volume::has_page_file(letter), programs: volume::users(letter) }
}
/// Let Windows format a disk, in its own window, which asks for the details and once more before it erases anything. `known` is the
/// disk that was on screen: another one may have its letter by now.
pub fn format(win: isize, path: &str, known: &str) -> std::result::Result<(), String> {
    let letter = path.chars().next().filter(char::is_ascii_alphabetic).ok_or_else(String::new)?.to_ascii_uppercase();
    if volume::id(letter).as_deref() != Some(known) {
        return Err(tr("This is no longer the same drive, so nothing was formatted").into());
    }
    if needed(letter).is_some() || streams(path) {
        return Err(tr("This drive is in use and cannot be formatted").into());
    }
    super::window::tell_disk(letter, true);
    crate::win::call(crate::win::Call::Leave);
    // Handles are closed on other threads.
    std::thread::sleep(std::time::Duration::from_millis(300));
    super::hand::format_drive(win, letter);
    super::window::tell_disk(letter, false);
    crate::win::call(crate::win::Call::Back);
    Ok(())
}
pub fn drives() -> Vec<Drive> {
    let mut out: Vec<Drive> = letters()
        .into_iter()
        .map(|(l, t)| unsafe {
            let path = format!("{l}:\\");
            let root = HSTRING::from(&path);
            let (mut free, mut total, mut b) = (0, 0, [0u16; 64]);
            let _ = GetDiskFreeSpaceExW(&root, Some(&mut free), Some(&mut total), None);
            let _ = GetVolumeInformationW(&root, Some(&mut b), None, None, None, None);
            let label = util::text(&b);
            let plain = match t {
                DRIVE_REMOVABLE => "USB drive",
                DRIVE_REMOTE => tr("Network drive"),
                DRIVE_CDROM => tr("Disc drive"),
                _ => tr("Local Disk"),
            };
            let disk = matches!(t, DRIVE_FIXED | DRIVE_REMOVABLE) && !streams(&path);
            let volume = if disk { volume::id(l).unwrap_or_default() } else { String::new() };
            let (blank, device, needed) = if volume.is_empty() { (false, String::new(), None) } else { (total == 0 && volume::blank(l), volume::device(l), needed(l)) };
            Drive { name: format!("{} ({l}:)", if label.is_empty() { plain } else { &label }), path, free, total, removable: t == DRIVE_REMOVABLE, foreign: false, blank, volume, device, needed }
        })
        .collect();
    // Linux, where it is installed. Naming it does not start it.
    const LXSS: &str = r"Software\Microsoft\Windows\CurrentVersion\Lxss";
    for k in util::reg_keys(HKEY_CURRENT_USER, LXSS) {
        if let Some(n) = util::reg_text(HKEY_CURRENT_USER, &format!("{LXSS}\\{k}"), "DistributionName").filter(|n| !n.is_empty() && !n.starts_with("docker-desktop")) {
            out.push(Drive { path: format!("\\\\wsl.localhost\\{n}\\"), name: format!("{n} (Linux)"), ..Default::default() });
        }
    }
    // Telephones and cameras, which are no disks.
    for (name, path, dir) in shell_list("::{20D04FE0-3AEA-1069-A2D8-08002B30309D}").unwrap_or_default() {
        if dir && path.contains("\\\\?\\") {
            out.push(Drive { name, path, foreign: true, ..Default::default() });
        }
    }
    out
}
pub fn recent() -> Vec<Entry> {
    sheen_platform::apps::recent(14).into_iter().filter_map(|(_, p)| one(&p)).collect()
}

enum Index {
    NotYet,
    No,
    Yes(Arc<MftIndex>),
    /// It keeps every disk open, so there is none while one is formatted.
    Away,
}
static INDEX: Mutex<Index> = Mutex::new(Index::NotYet);
fn mft_index() -> Option<Arc<MftIndex>> {
    let mut i = INDEX.lock().unwrap_or_else(|e| e.into_inner());
    if let Index::NotYet = *i {
        *i = MftIndex::try_start().map_or(Index::No, |m| Index::Yes(Arc::new(m)));
    }
    match &*i {
        Index::Yes(m) => Some(m.clone()),
        _ => None,
    }
}
pub fn keep_index(keep: bool) {
    let mut i = INDEX.lock().unwrap_or_else(|e| e.into_inner());
    match (&*i, keep) {
        (Index::No, _) | (Index::NotYet | Index::Yes(_), true) => {}
        (_, true) => *i = Index::NotYet,
        (_, false) => *i = Index::Away,
    }
}

fn search_foreign(archive: &Path, inner: &str, query: &str, go: &dyn Fn() -> bool) -> Vec<pack::ZipItem> {
    let words: Vec<String> = query.to_lowercase().split_whitespace().map(str::to_string).collect();
    let mut queue: VecDeque<String> = VecDeque::from([pack::norm_inner(inner)]);
    let mut out = Vec::new();
    let mut dirs_visited = 0usize;
    while let Some(cur) = queue.pop_front() {
        if !go() || dirs_visited >= 64 || out.len() >= 2_000 {
            break;
        }
        dirs_visited += 1;
        let Ok(items) = pack::list_foreign_dir(archive, &cur) else { continue };
        for it in items {
            if !go() {
                break;
            }
            if it.dir {
                queue.push_back(it.inner.clone());
            }
            if words.is_empty() || raw::matches(&it.name, &words) {
                out.push(it);
            }
        }
    }
    out
}

/// Everything below a folder that has these words in its name. `go` says whether anybody still wants to know.
pub fn search(root: &str, query: &str, go: impl Fn() -> bool, mut found: impl FnMut(Vec<Entry>)) {
    if let Some((archive, inner)) = pack::parse_entry_path(root) {
        if !go() {
            return;
        }
        let clean = raw::display_path(archive);
        let is_zip = pack::is_zip_ext(&clean);
        let items = if is_zip { pack::search(Path::new(&clean), inner, query).unwrap_or_default() } else { search_foreign(Path::new(&clean), inner, query, &go) };
        if go() && !items.is_empty() {
            let entries: Vec<Entry> = items.into_iter().map(|it| archive_item_to_entry(&clean, it, is_zip)).collect();
            found(entries);
        }
        return;
    }
    let words: Vec<String> = query.to_lowercase().split_whitespace().map(str::to_string).collect();
    let mut seen = HashSet::new();
    let mut visited_dirs: HashSet<(u64, [u8; 16])> = HashSet::new();
    let clean_root = raw::display_path(root);
    // Optional instant NTFS MFT acceleration (when elevated and index is ready).
    if let Some(mft) = mft_index().filter(|m| m.is_ready()) {
        let hits = if clean_root.is_empty() { mft.search(query, 400) } else { mft.search_in(&clean_root, query, 400) };
        let entries: Vec<Entry> = hits.into_iter().filter_map(|h| one(&h.path)).collect();
        if !entries.is_empty() && go() {
            seen.extend(entries.iter().map(|e| e.path.to_lowercase()));
            found(entries);
        }
    }
    let mut roots = vec![clean_root];
    if root.is_empty() {
        // Everywhere: first what Windows has an index of, then the user's own folder.
        let v: Vec<Entry> = sheen_platform::files::search(query, 200)
            .unwrap_or_default()
            .into_iter()
            .chain(sheen_platform::files::elsewhere(query, 200))
            .filter_map(|h| one(&h.path))
            .filter(|e| seen.insert(e.path.to_lowercase()))
            .collect();
        if !v.is_empty() && go() {
            found(v);
        }
        roots = std::env::var("USERPROFILE").into_iter().collect();
    }
    let mut left: VecDeque<String> = VecDeque::new();
    for r in roots {
        if let Some(fid) = dir_file_id(&r) {
            if visited_dirs.insert(fid) {
                left.push_back(r);
            }
        } else if !r.is_empty() {
            left.push_back(r);
        }
    }
    let (mut batch, mut told) = (vec![], std::time::Instant::now());
    let mut n = 0;
    // The nearest folders first.
    while let Some(dir) = left.pop_front() {
        if !go() || n > 20_000 {
            break;
        }
        let _ = find_entries(&dir, |name, data| {
            if !go() || n > 20_000 {
                return false;
            }
            let path = join(&dir, &name);
            let is_dir = data.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0;
            if is_dir {
                // Track visited (volume_serial, file_id) to terminate safely on symlink/junction cycles.
                let enter = if let Some(fid) = dir_file_id(&path) { visited_dirs.insert(fid) } else { data.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0 };
                if enter {
                    left.push_back(path.clone());
                }
            }
            if raw::matches(&name, &words) && (seen.is_empty() || !seen.contains(&path.to_lowercase())) {
                n += 1;
                batch.push(entry_from_find(name, path, data));
                if n > 20_000 {
                    return false;
                }
            }
            true
        });
        if !batch.is_empty() && told.elapsed().as_millis() > 120 {
            found(std::mem::take(&mut batch));
            told = std::time::Instant::now();
        }
    }
    if go() && !batch.is_empty() {
        found(batch);
    }
}

fn read_text_capped(path: &str, limit: usize) -> Glance {
    use std::io::Read;
    let b = if let Some((archive, inner)) = pack::parse_entry_path(path) {
        if pack::is_zip_ext(archive) {
            pack::read_preview(Path::new(archive), inner, limit).ok()?
        } else {
            let extracted = extract_archive_entry(archive, inner).ok()?;
            let mut b = vec![];
            std::fs::File::open(raw::long_path(&extracted.to_string_lossy())).ok()?.take(limit as u64).read_to_end(&mut b).ok()?;
            b
        }
    } else {
        let mut b = vec![];
        std::fs::File::open(raw::long_path(path)).ok()?.take(limit as u64).read_to_end(&mut b).ok()?;
        b
    };
    let wide = |b: &[u8], f: fn([u8; 2]) -> u16| String::from_utf16_lossy(&b.as_chunks::<2>().0.iter().map(|c| f(*c)).collect::<Vec<_>>());
    let s = match b.as_slice() {
        [0xFF, 0xFE, r @ ..] => wide(r, u16::from_le_bytes),
        [0xFE, 0xFF, r @ ..] => wide(r, u16::from_be_bytes),
        b if b.contains(&0) => return None,
        b => String::from_utf8_lossy(b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(b)).into_owned(),
    };
    Some(s.replace('\t', "    "))
}

/// The beginning of a file as text, if it is text.
pub fn glance(path: &str) -> Glance {
    read_text_capped(path, 48 << 10)
}

/// Read up to 256 KB of a file as UTF-8/UTF-16 text for 2-file visual diff.
pub fn read_text_for_diff(path: &str) -> Glance {
    read_text_capped(path, 256 << 10)
}

/// Tells when something in a folder changes, until it is dropped.
pub struct Watch(HANDLE);
unsafe impl Send for Watch {}
impl Watch {
    pub fn new(dir: &str, tell: impl Fn() + Send + 'static) -> Option<Watch> {
        use windows::Win32::System::Threading::*;
        unsafe {
            let stop = CreateEventW(None, true, false, None).ok()?;
            let what = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_ATTRIBUTES;
            let mut own = HANDLE::default();
            // The thread has a handle of its own, so it does not matter who is done first.
            DuplicateHandle(GetCurrentProcess(), stop, GetCurrentProcess(), &mut own, 0, false, DUPLICATE_SAME_ACCESS).ok()?;
            let (dir, own) = (raw::long_path(dir), own.0 as usize);
            util::thread("watch", move || {
                let own = HANDLE(own as _);
                let mut pause = 120;
                if let Ok(h) = FindFirstChangeNotificationW(&HSTRING::from(dir), false, what) {
                    while WaitForMultipleObjects(&[own, h], false, INFINITE).0 == WAIT_OBJECT_0.0 + 1 {
                        // Things rarely change alone. A file that grows all the time is looked at less and less often.
                        if WaitForSingleObject(own, pause) == WAIT_OBJECT_0 {
                            break;
                        }
                        tell();
                        if FindNextChangeNotification(h).is_err() {
                            break;
                        }
                        let quiet = WaitForSingleObject(h, 400) != WAIT_OBJECT_0;
                        pause = if quiet { 120 } else { (pause * 2).min(1500) };
                    }
                    let _ = FindCloseChangeNotification(h);
                }
                let _ = CloseHandle(own);
            });
            Some(Watch(stop))
        }
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::System::Threading::SetEvent(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

/// Reading a file that is stored online makes Windows bring it here.
pub fn fetch(path: &str) -> std::result::Result<(), String> {
    use std::io::Read;
    let mut f = std::fs::File::open(raw::long_path(path)).map_err(|e| e.to_string())?;
    let mut b = vec![0u8; 1 << 20];
    loop {
        match f.read(&mut b) {
            Ok(0) => return Ok(()),
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(trf!("It could not be downloaded: {}", e)),
        }
    }
}
/// Google Drive can show itself as a disk of its own. Its files are online too, but nothing in their attributes says so.
pub fn streams(path: &str) -> bool {
    let Some(root) = raw::display_path(path).get(..3).filter(|r| r.ends_with(":\\")).map(HSTRING::from) else { return false };
    let mut b = [0u16; 64];
    unsafe { GetVolumeInformationW(&root, Some(&mut b), None, None, None, None) }.is_ok() && util::text(&b).starts_with("Google Drive")
}

/// A picture of a file, the sign of all files of a kind (`*.txt`), or of the app that opens them (`app:txt`).
pub fn picture(of: &str, px: u32) -> Option<sheen_platform::image::Pixels> {
    use sheen_platform::image;
    if let Some(ext) = of.strip_prefix("app:") {
        return sheen_platform::apps::opener_icon(ext, px as i32);
    }
    match of.strip_prefix("*.") {
        Some(ext) => unsafe {
            let mut i = SHFILEINFOW::default();
            let name = HSTRING::from(format!("a.{ext}"));
            if SHGetFileInfoW(&name, FILE_ATTRIBUTE_NORMAL, Some(&mut i), size_of::<SHFILEINFOW>() as u32, SHGFI_SYSICONINDEX | SHGFI_USEFILEATTRIBUTES) == 0 {
                return None;
            }
            let size = if px <= 32 {
                SHIL_LARGE
            } else if px <= 48 {
                SHIL_EXTRALARGE
            } else {
                SHIL_JUMBO
            };
            let list: windows::Win32::UI::Controls::IImageList = SHGetImageList(size as i32).ok()?;
            let icon = list.GetIcon(i.iIcon, windows::Win32::UI::Controls::ILD_TRANSPARENT.0).ok()?;
            let p = image::from_hicon(icon);
            let _ = windows::Win32::UI::WindowsAndMessaging::DestroyIcon(icon);
            p.map(image::trim)
        },
        None => {
            if let Some((archive, inner)) = pack::parse_entry_path(of) {
                let extracted = extract_archive_entry(archive, inner).ok()?;
                sheen_platform::apps::preview(&extracted.to_string_lossy(), px as i32)
            } else if std::fs::symlink_metadata(raw::long_path(of)).is_ok_and(|m| raw::online(m.file_attributes())) {
                // Making one would fetch the whole file.
                sheen_platform::apps::preview_at_hand(of, px as i32).or_else(|| picture(&format!("*.{}", ext_of(sheen_apps::text::name_of(of))), px.min(256)))
            } else {
                sheen_platform::apps::preview(of, px as i32)
            }
        }
    }
}

struct BcryptAlg(BCRYPT_ALG_HANDLE);
impl Drop for BcryptAlg {
    fn drop(&mut self) {
        unsafe {
            let _ = BCryptCloseAlgorithmProvider(self.0, 0);
        }
    }
}
struct BcryptHash(BCRYPT_HASH_HANDLE);
impl Drop for BcryptHash {
    fn drop(&mut self) {
        unsafe {
            let _ = BCryptDestroyHash(self.0);
        }
    }
}

fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0xf) as usize] as char);
    }
    out
}

/// Compute SHA-256 and SHA-512 checksums in a single streaming pass using Windows BCrypt.
pub fn checksums(path: &str) -> std::result::Result<(String, String), String> {
    use std::io::Read;
    let disk_path = if let Some((archive, inner)) = pack::parse_entry_path(path) { extract_archive_entry(archive, inner)?.to_string_lossy().into_owned() } else { path.to_string() };
    let mut file = std::fs::File::open(raw::long_path(&disk_path)).map_err(|e| e.to_string())?;
    unsafe {
        let mut a256 = BCRYPT_ALG_HANDLE::default();
        let mut a512 = BCRYPT_ALG_HANDLE::default();
        BCryptOpenAlgorithmProvider(&mut a256, BCRYPT_SHA256_ALGORITHM, None, Default::default()).ok().map_err(|e| e.message())?;
        let a256 = BcryptAlg(a256);
        BCryptOpenAlgorithmProvider(&mut a512, BCRYPT_SHA512_ALGORITHM, None, Default::default()).ok().map_err(|e| e.message())?;
        let a512 = BcryptAlg(a512);

        let mut h256 = BCRYPT_HASH_HANDLE::default();
        let mut h512 = BCRYPT_HASH_HANDLE::default();
        BCryptCreateHash(a256.0, &mut h256, None, None, 0).ok().map_err(|e| e.message())?;
        let h256 = BcryptHash(h256);
        BCryptCreateHash(a512.0, &mut h512, None, None, 0).ok().map_err(|e| e.message())?;
        let h512 = BcryptHash(h512);

        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let n = file.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            BCryptHashData(h256.0, &buf[..n], 0).ok().map_err(|e| e.message())?;
            BCryptHashData(h512.0, &buf[..n], 0).ok().map_err(|e| e.message())?;
        }
        let mut d256 = [0u8; 32];
        let mut d512 = [0u8; 64];
        BCryptFinishHash(h256.0, &mut d256, 0).ok().map_err(|e| e.message())?;
        BCryptFinishHash(h512.0, &mut d512, 0).ok().map_err(|e| e.message())?;
        Ok((hex_lower(&d256), hex_lower(&d512)))
    }
}

fn dir_tree_bytes(dir: &str) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![dir.to_string()];
    while let Some(cur) = stack.pop() {
        let pattern = raw::long_path(&join(&cur, "*"));
        let mut data = WIN32_FIND_DATAW::default();
        let h = unsafe { FindFirstFileExW(&HSTRING::from(&pattern), FindExInfoBasic, (&raw mut data).cast(), FindExSearchNameMatch, None, FIND_FIRST_EX_LARGE_FETCH) };
        let Ok(h) = h else { continue };
        loop {
            let name = util::text(&data.cFileName);
            if name != "." && name != ".." {
                let attrs = data.dwFileAttributes;
                if attrs & FILE_ATTRIBUTE_DIRECTORY.0 != 0 {
                    if attrs & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0 {
                        stack.push(join(&cur, &name));
                    }
                } else {
                    total = total.saturating_add(((data.nFileSizeHigh as u64) << 32) | (data.nFileSizeLow as u64));
                }
            }
            if unsafe { FindNextFileW(h, &mut data) }.is_err() {
                break;
            }
        }
        unsafe {
            let _ = FindClose(h);
        }
    }
    total
}

/// Recursive byte subtotal per immediate child folder in `path` via `FindFirstFileExW`.
pub fn folder_sizes(path: &str) -> Vec<(String, u64)> {
    let pattern = raw::long_path(&join(path, "*"));
    let mut data = WIN32_FIND_DATAW::default();
    let Ok(h) = (unsafe { FindFirstFileExW(&HSTRING::from(&pattern), FindExInfoBasic, (&raw mut data).cast(), FindExSearchNameMatch, None, FIND_FIRST_EX_LARGE_FETCH) }) else {
        return vec![];
    };
    let mut out = vec![];
    loop {
        let name = util::text(&data.cFileName);
        if name != "." && name != ".." {
            let attrs = data.dwFileAttributes;
            if attrs & FILE_ATTRIBUTE_DIRECTORY.0 != 0 {
                let sz = if attrs & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0 { dir_tree_bytes(&join(path, &name)) } else { 0 };
                out.push((name, sz));
            }
        }
        if unsafe { FindNextFileW(h, &mut data) }.is_err() {
            break;
        }
    }
    unsafe {
        let _ = FindClose(h);
    }
    out
}
