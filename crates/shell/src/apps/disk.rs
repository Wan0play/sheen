//! Looking at folders, drives and the bin. Everything here may take its time and runs on threads of its own.
use sheen_apps::files::{Drive, Entry, Glance, Place, Spot};
use sheen_apps::raw::{self, Binned};
use sheen_apps::text::{ext_of, join, name_of};
use sheen_apps::ui::g;
use sheen_platform::util::{self, take};
use std::collections::HashMap;
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use std::sync::Mutex;
use std::time::UNIX_EPOCH;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::System::SystemServices::*;
use windows::Win32::UI::Shell::*;

/// What `GetDriveTypeW` answers. The bindings have no names for it.
const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
const DRIVE_REMOTE: u32 = 4;
const DRIVE_CDROM: u32 = 5;

fn when(t: std::io::Result<std::time::SystemTime>) -> i64 {
    t.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| util::to_local(d.as_secs() as i64))
}
/// What Windows calls files that end like this.
fn kind(ext: &str, dir: bool) -> String {
    static KNOWN: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
    let key = if dir { "\\".to_string() } else { ext.to_string() };
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    let known = known.get_or_insert_default();
    if let Some(k) = known.get(&key) {
        return k.clone();
    }
    let mut i = SHFILEINFOW::default();
    let name = HSTRING::from(if dir { "folder".to_string() } else { format!("a.{ext}") });
    unsafe { SHGetFileInfoW(&name, if dir { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL }, Some(&mut i), size_of::<SHFILEINFOW>() as u32, SHGFI_TYPENAME | SHGFI_USEFILEATTRIBUTES) };
    let t = util::text(&i.szTypeName);
    known.insert(key, t.clone());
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
pub fn one(path: &str) -> Option<Entry> {
    Some(entry(name_of(path).into(), path.into(), &std::fs::metadata(path).ok()?))
}
fn why(e: &std::io::Error) -> String {
    use std::io::ErrorKind::*;
    match e.kind() {
        PermissionDenied => "You need permission to open this folder".into(),
        NotFound => "It is not there any more".into(),
        _ => e.to_string(),
    }
}

pub fn list(p: &Place) -> std::result::Result<Vec<Entry>, String> {
    match p {
        Place::Bin => Ok(bin().into_iter().map(|b| b.entry()).collect()),
        Place::Folder(dir) => {
            // `\\computer` has no files of its own, only what it shares. The shell knows how to ask.
            let server = dir.strip_prefix("\\\\").is_some_and(|r| !r.trim_end_matches('\\').contains('\\'));
            if server {
                return shell_list(dir)
                    .map(|v| v.into_iter().map(|(name, path, dir)| Entry { name, path, dir, kind: "Shared folder".into(), ..Default::default() }).collect())
                    .map_err(|e| e.message());
            }
            let read = std::fs::read_dir(dir).map_err(|e| why(&e))?;
            Ok(read
                .flatten()
                .filter_map(|f| {
                    let name = f.file_name().to_string_lossy().into_owned();
                    let path = join(dir, &name);
                    // Fall back to symlink metadata so dangling links remain visible and deletable.
                    let m = f.metadata().or_else(|_| std::fs::symlink_metadata(&path)).ok()?;
                    Some(entry(name, path, &m))
                })
                .collect())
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
        let m = std::fs::metadata(&self.path).ok();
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
        for f in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let n = f.file_name().to_string_lossy().into_owned();
            let Some(rest) = n.strip_prefix("$I") else { continue };
            let path = format!("{dir}\\$R{rest}");
            // Some notes outlive the thing itself.
            if let (true, Some(is)) = (Path::new(&path).exists(), std::fs::read(f.path()).ok().and_then(|b| raw::binned(&b))) {
                out.push(Thrown { path, is });
            }
        }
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
    let words: Vec<String> = query.to_lowercase().split_whitespace().map(str::to_string).collect();
    let mut seen = std::collections::HashSet::new();
    let mut roots = vec![root.to_string()];
    if root.is_empty() {
        // Everywhere: first what Windows has an index of, then the user's own folder.
        let v: Vec<Entry> = sheen_platform::files::search(query, 200).unwrap_or_default().into_iter().chain(sheen_platform::files::elsewhere(query, 200)).filter_map(|h| one(&h.path)).collect();
        seen.extend(v.iter().map(|e| e.path.to_lowercase()));
        found(v);
        roots = std::env::var("USERPROFILE").into_iter().collect();
    }
    let mut left: std::collections::VecDeque<String> = roots.into();
    let (mut batch, mut told) = (vec![], std::time::Instant::now());
    let mut n = 0;
    // The nearest folders first.
    while let Some(dir) = left.pop_front() {
        if !go() {
            return;
        }
        if n > 20_000 {
            break;
        }
        for f in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = f.file_name().to_string_lossy().into_owned();
            let path = join(&dir, &name);
            let Ok(m) = std::fs::symlink_metadata(&path) else { continue };
            // A folder that is only a link would lead around in circles.
            if m.is_dir() && !m.file_type().is_symlink() && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0 {
                left.push_back(path.clone());
            }
            if raw::matches(&name, &words) && (seen.is_empty() || !seen.contains(&path.to_lowercase())) {
                n += 1;
                batch.push(entry(name, path, &m));
                if n > 20_000 {
                    break;
                }
            }
        }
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
    let mut b = vec![];
    std::fs::File::open(path).ok()?.take(48 << 10).read_to_end(&mut b).ok()?;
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
            let (dir, own) = (dir.to_string(), own.0 as usize);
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
        None => sheen_platform::apps::preview(of, px as i32),
    }
}
