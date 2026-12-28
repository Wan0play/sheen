//! Looking at folders, drives and the bin. Everything here may take its time and runs on threads of its own.
use sheen_apps::files::{Drive, Entry, Glance, Place, Spot};
use sheen_apps::pack;
use sheen_apps::raw::{self, Binned};
use sheen_apps::text::{ext_of, join, name_of};
use sheen_apps::ui::g;
use sheen_platform::util::{self, take};
use std::collections::{HashMap, HashSet, VecDeque};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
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
    Entry { name, path, dir, size, modified, created, hidden: a & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM).0 != 0, kind, from: String::new() }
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
        ERROR_ACCESS_DENIED => "You need permission to open this folder".into(),
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => "It is not there any more".into(),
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

fn zip_item_to_entry(archive: &str, item: pack::ZipItem) -> Entry {
    let kind = if item.dir { "ZIP folder".into() } else { kind(&ext_of(&item.name), false) };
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
    }
}

pub fn list(p: &Place) -> std::result::Result<Vec<Entry>, String> {
    match p {
        Place::Bin => Ok(bin().into_iter().map(|b| b.entry()).collect()),
        Place::Archive { archive, inner } => {
            let clean = raw::display_path(archive);
            let items = pack::list_dir(Path::new(&clean), inner)?;
            Ok(items.into_iter().map(|it| zip_item_to_entry(&clean, it)).collect())
        }
        Place::Folder(dir) => {
            let clean = raw::display_path(dir);
            // `\\computer` has no files of its own, only what it shares. The shell knows how to ask.
            let server = clean.strip_prefix("\\\\").is_some_and(|r| !r.trim_end_matches('\\').contains('\\'));
            if server {
                return shell_list(&clean)
                    .map(|v| v.into_iter().map(|(name, path, dir)| Entry { name, path, dir, kind: "Shared folder".into(), ..Default::default() }).collect())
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
        s("Desktop", &FOLDERID_Desktop, g::DESKTOP),
        s("Downloads", &FOLDERID_Downloads, g::DOWNLOAD),
        s("Documents", &FOLDERID_Documents, g::FILE),
        s("Pictures", &FOLDERID_Pictures, g::PICTURES),
        s("Music", &FOLDERID_Music, g::MUSIC),
        s("Videos", &FOLDERID_Videos, g::VIDEO),
    ]
    .into_iter()
    .flatten()
    .collect();
    if let Some(p) = std::env::var("OneDrive").ok().filter(|p| Path::new(p).is_dir()) {
        v.push(Spot { name: "OneDrive".into(), path: p, glyph: '\u{E753}' });
    }
    v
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
                DRIVE_REMOTE => "Network drive",
                DRIVE_CDROM => "Disc drive",
                _ => "Local Disk",
            };
            Drive { name: format!("{} ({l}:)", if label.is_empty() { plain } else { &label }), path, free, total, removable: t == DRIVE_REMOVABLE, foreign: false }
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

/// Everything below a folder that has these words in its name. `go` says whether anybody still wants to know.
pub fn search(root: &str, query: &str, go: impl Fn() -> bool, mut found: impl FnMut(Vec<Entry>)) {
    if let Some((archive, inner)) = pack::parse_entry_path(root) {
        if !go() {
            return;
        }
        let clean = raw::display_path(archive);
        if let Ok(items) = pack::search(Path::new(&clean), inner, query) {
            if go() && !items.is_empty() {
                let entries: Vec<Entry> = items.into_iter().map(|it| zip_item_to_entry(&clean, it)).collect();
                found(entries);
            }
        }
        return;
    }
    let words: Vec<String> = query.to_lowercase().split_whitespace().map(str::to_string).collect();
    let mut seen = HashSet::new();
    let mut visited_dirs: HashSet<(u64, [u8; 16])> = HashSet::new();
    let mut roots = vec![raw::display_path(root)];
    if root.is_empty() {
        // Everywhere: first what Windows has an index of, then the user's own folder.
        let v: Vec<Entry> = sheen_platform::files::search(query, 200).unwrap_or_default().into_iter().chain(sheen_platform::files::elsewhere(query, 200)).filter_map(|h| one(&h.path)).collect();
        seen.extend(v.iter().map(|e| e.path.to_lowercase()));
        found(v);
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

/// The beginning of a file as text, if it is text.
pub fn glance(path: &str) -> Glance {
    use std::io::Read;
    let b = if let Some((archive, inner)) = pack::parse_entry_path(path) {
        pack::read_preview(Path::new(archive), inner, 48 << 10).ok()?
    } else {
        let mut b = vec![];
        std::fs::File::open(raw::long_path(path)).ok()?.take(48 << 10).read_to_end(&mut b).ok()?;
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

/// A picture of a file, or the sign of all files of a kind.
pub fn picture(of: &str, px: u32) -> Option<sheen_platform::image::Pixels> {
    use sheen_platform::image;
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
                let extracted = pack::extract_one(Path::new(archive), inner, &zip_temp_dir(archive)).ok()?;
                sheen_platform::apps::preview(&extracted.to_string_lossy(), px as i32)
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
    let disk_path =
        if let Some((archive, inner)) = pack::parse_entry_path(path) { pack::extract_one(Path::new(archive), inner, &zip_temp_dir(archive))?.to_string_lossy().into_owned() } else { path.to_string() };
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
