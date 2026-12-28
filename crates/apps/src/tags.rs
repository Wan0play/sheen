//! Color tags store, smart collections engine, and pure-Rust Git folder inspector (zero `git.exe` subprocesses).
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

static SAVE_SEQ: AtomicU64 = AtomicU64::new(1);

/// Curated OKLCH-balanced preset tags: `(id, name, color_hex)`.
pub const DEFAULT_TAGS: [(&str, &str, &str); 8] = [
    ("red", "Urgent", "#E55353"),
    ("orange", "Work", "#E68A3E"),
    ("yellow", "Review", "#DFB33D"),
    ("green", "Done", "#4EB86F"),
    ("teal", "Assets", "#3BB2A8"),
    ("blue", "Reference", "#4F93E8"),
    ("purple", "Personal", "#9B6FE6"),
    ("gray", "Archive", "#8C95A1"),
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagDef {
    pub id: String,
    pub name: String,
    pub color_hex: String,
}

pub fn default_tag_defs() -> Vec<TagDef> {
    DEFAULT_TAGS.iter().map(|&(id, name, color_hex)| TagDef { id: id.into(), name: name.into(), color_hex: color_hex.into() }).collect()
}

/// Normalize a path into a canonical case-insensitive key for tag lookups.
pub fn norm_tag_path(path: &str) -> String {
    let clean = crate::raw::display_path(path);
    let trimmed = if clean.len() == 3 && clean.as_bytes()[1] == b':' && clean.as_bytes()[2] == b'\\' { clean.as_str() } else { clean.trim_end_matches(['\\', '/']) };
    trimmed.to_lowercase()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagStore {
    #[serde(default = "default_tag_defs")]
    pub defs: Vec<TagDef>,
    #[serde(default)]
    pub entries: BTreeMap<String, Vec<String>>,
}

impl Default for TagStore {
    fn default() -> Self {
        Self { defs: default_tag_defs(), entries: BTreeMap::new() }
    }
}

impl TagStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Toggle `tag_id` on `path`. Returns `true` if the tag is now set, `false` if removed.
    pub fn toggle(&mut self, path: &str, tag_id: &str) -> bool {
        let key = norm_tag_path(path);
        if key.is_empty() || tag_id.is_empty() {
            return false;
        }
        let list = self.entries.entry(key.clone()).or_default();
        if let Some(pos) = list.iter().position(|t| t == tag_id) {
            list.remove(pos);
            if list.is_empty() {
                self.entries.remove(&key);
            }
            false
        } else {
            list.push(tag_id.to_string());
            true
        }
    }

    pub fn tags_of(&self, path: &str) -> &[String] {
        let key = norm_tag_path(path);
        self.entries.get(&key).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn has_tag(&self, path: &str, tag_id: &str) -> bool {
        self.tags_of(path).iter().any(|t| t == tag_id)
    }

    pub fn paths_with_tag(&self, tag_id: &str) -> Vec<String> {
        self.entries.iter().filter(|(_, tags)| tags.iter().any(|t| t == tag_id)).map(|(path, _)| path.clone()).collect()
    }

    pub fn def(&self, tag_id: &str) -> Option<&TagDef> {
        self.defs.iter().find(|d| d.id == tag_id)
    }

    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self).map_err(|e| e.to_string())
    }

    pub fn from_json(json: &str) -> Result<Self, String> {
        let raw: Self = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let mut entries: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (p, tags) in raw.entries {
            let key = norm_tag_path(&p);
            if key.is_empty() {
                continue;
            }
            let clean_tags: Vec<String> = tags.into_iter().filter(|t| !t.is_empty()).collect();
            if clean_tags.is_empty() {
                continue;
            }
            let dst = entries.entry(key).or_default();
            for t in clean_tags {
                if !dst.contains(&t) {
                    dst.push(t);
                }
            }
        }
        let defs = if raw.defs.is_empty() { default_tag_defs() } else { raw.defs };
        Ok(Self { defs, entries })
    }

    pub fn load_file(path: &Path) -> Self {
        std::fs::read_to_string(path).ok().and_then(|s| Self::from_json(&s).ok()).unwrap_or_default()
    }

    pub fn save_file(&self, path: &Path) -> Result<(), String> {
        let json = self.to_json()?;
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
        }
        let seq = SAVE_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = PathBuf::from(format!("{}.tmp-{}-{seq}", path.to_string_lossy(), std::process::id()));
        if let Err(e) = std::fs::write(&tmp, json.as_bytes()) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e.to_string());
        }
        if let Err(e) = std::fs::rename(&tmp, path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e.to_string());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SmartQuery {
    LargeFiles(u64),
    ModifiedWithinSecs(i64),
    Archives,
    Images,
    Tagged(String),
}

fn is_image_ext(ext: &str) -> bool {
    matches!(ext, "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "ico" | "svg" | "heic" | "heif" | "avif" | "tif" | "tiff" | "jxl" | "psd" | "raw" | "dng" | "cr2" | "nef" | "arw")
}

/// Evaluate whether a directory `Entry` matches a `SmartQuery`.
pub fn matches_smart(e: &crate::files::Entry, now_local: i64, q: &SmartQuery, tags: &TagStore) -> bool {
    match q {
        SmartQuery::LargeFiles(min_bytes) => !e.dir && e.size >= *min_bytes,
        SmartQuery::ModifiedWithinSecs(window) => *window >= 0 && e.modified > 0 && now_local.saturating_sub(e.modified) <= *window && e.modified.saturating_sub(now_local) <= 300,
        SmartQuery::Archives => !e.dir && crate::pack::is_archive_ext(&e.name),
        SmartQuery::Images => !e.dir && is_image_ext(&crate::text::ext_of(&e.name)),
        SmartQuery::Tagged(tag_id) => tags.has_tag(&e.path, tag_id),
    }
}

// ---------------------------------------------------------------------------
// Pure-Rust Git Folder Inspector (reads `.git/HEAD` + `.git/index` v2/v3/v4)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitState {
    Clean,
    Modified,
    Untracked,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitFolderInfo {
    pub root: PathBuf,
    pub branch: String,
    pub dirty_count: usize,
    pub statuses: HashMap<String, GitState>,
}

#[derive(Clone, Copy, Debug)]
struct IndexStat {
    mtime_s: u32,
    file_size: u32,
    intent_to_add: bool,
}

struct ParsedIndex {
    exact: HashMap<String, IndexStat>,
    lower: HashMap<String, IndexStat>,
    tracked_dirs_lower: HashSet<String>,
}

fn find_git_root(dir: &Path) -> Option<(PathBuf, PathBuf)> {
    let mut cur = dir.to_path_buf();
    for _ in 0..64 {
        let dot_git = cur.join(".git");
        if dot_git.is_dir() {
            return Some((cur, dot_git));
        }
        if dot_git.is_file() {
            let mut buf = String::new();
            if let Ok(f) = File::open(&dot_git) {
                let _ = f.take(4096).read_to_string(&mut buf);
                if let Some(rest) = buf.trim().strip_prefix("gitdir:") {
                    let target = Path::new(rest.trim());
                    let resolved = if target.is_absolute() { target.to_path_buf() } else { cur.join(target) };
                    if resolved.is_dir() {
                        return Some((cur, resolved));
                    }
                }
            }
        }
        if !cur.pop() {
            break;
        }
    }
    None
}

fn read_head_branch(git_dir: &Path) -> String {
    let head_path = git_dir.join("HEAD");
    let mut s = String::new();
    let Ok(f) = File::open(head_path) else { return "HEAD".into() };
    if f.take(1024).read_to_string(&mut s).is_err() {
        return "HEAD".into();
    }
    let head = s.trim();
    if let Some(ref_str) = head.strip_prefix("ref:") {
        let r = ref_str.trim();
        return r.strip_prefix("refs/heads/").or_else(|| r.strip_prefix("refs/tags/")).unwrap_or(r).to_string();
    }
    if head.len() >= 7 && head.bytes().all(|b| b.is_ascii_hexdigit()) {
        return head[..7].to_string();
    }
    if head.is_empty() {
        "HEAD".into()
    } else {
        head.to_string()
    }
}

fn read_be_u16(b: &[u8], off: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(off..off + 2)?.try_into().ok()?))
}

fn read_be_u32(b: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(off..off + 4)?.try_into().ok()?))
}

fn decode_v4_varint(b: &[u8], pos: &mut usize) -> Option<usize> {
    let first = *b.get(*pos)?;
    *pos += 1;
    let mut val = (first & 0x7F) as usize;
    let mut byte = first;
    while (byte & 0x80) != 0 {
        byte = *b.get(*pos)?;
        *pos += 1;
        val = val.checked_add(1)?.checked_shl(7)?.checked_add((byte & 0x7F) as usize)?;
    }
    Some(val)
}

fn parse_git_index(bytes: &[u8]) -> Option<ParsedIndex> {
    if bytes.len() < 12 || &bytes[0..4] != b"DIRC" {
        return None;
    }
    let version = read_be_u32(bytes, 4)?;
    if !(2..=4).contains(&version) {
        return None;
    }
    let entry_count = (read_be_u32(bytes, 8)? as usize).min(500_000);
    let mut exact = HashMap::with_capacity(entry_count.min(4096));
    let mut lower = HashMap::with_capacity(entry_count.min(4096));
    let mut tracked_dirs_lower = HashSet::new();

    let mut pos = 12usize;
    let mut prev_name = String::new();
    for _ in 0..entry_count {
        if pos + 62 > bytes.len() {
            break;
        }
        let entry_start = pos;
        let mtime_s = read_be_u32(bytes, pos + 8)?;
        let file_size = read_be_u32(bytes, pos + 36)?;
        let flags = read_be_u16(bytes, pos + 60)?;
        let extended = (flags & 0x4000) != 0;
        let name_len = (flags & 0x0FFF) as usize;

        let mut cur = pos + 62;
        let mut intent_to_add = false;
        if version >= 3 && extended {
            let ext_flags = read_be_u16(bytes, cur)?;
            intent_to_add = (ext_flags & 0x2000) != 0;
            cur += 2;
        }

        let name = if version == 4 {
            let strip = decode_v4_varint(bytes, &mut cur)?;
            let nul_rel = bytes.get(cur..)?.iter().position(|&c| c == 0)?;
            let suffix = String::from_utf8_lossy(&bytes[cur..cur + nul_rel]);
            let keep = prev_name.len().saturating_sub(strip);
            let mut full = String::with_capacity(keep + suffix.len());
            if prev_name.is_char_boundary(keep) {
                full.push_str(&prev_name[..keep]);
            }
            full.push_str(&suffix);
            pos = cur + nul_rel + 1;
            prev_name = full.clone();
            full
        } else {
            let after_name = if name_len < 0x0FFF {
                cur.checked_add(name_len)?
            } else {
                let nul_rel = bytes.get(cur..)?.iter().position(|&c| c == 0)?;
                cur + nul_rel
            };
            if after_name > bytes.len() {
                break;
            }
            let full = String::from_utf8_lossy(&bytes[cur..after_name]).into_owned();
            let raw_len = after_name - entry_start;
            let padded_len = (raw_len + 8) & !7;
            pos = entry_start + padded_len;
            full
        };

        let stat = IndexStat { mtime_s, file_size, intent_to_add };
        let low = name.to_lowercase();
        let mut slash_pos = low.as_str();
        while let Some(i) = slash_pos.rfind('/') {
            slash_pos = &slash_pos[..i];
            if !tracked_dirs_lower.insert(slash_pos.to_string()) {
                break;
            }
        }
        exact.insert(name, stat);
        lower.insert(low, stat);
    }

    Some(ParsedIndex { exact, lower, tracked_dirs_lower })
}

fn load_gitignore_patterns(root: &Path, dir: &Path) -> Vec<(bool, bool, String)> {
    // Returns Vec<(negated, dir_only, pattern_lower)>
    let mut out = Vec::new();
    let mut read_file = |p: PathBuf| {
        if let Ok(f) = File::open(p) {
            let mut buf = String::new();
            let _ = f.take(64 * 1024).read_to_string(&mut buf);
            for line in buf.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                let (neg, rest) = match line.strip_prefix('!') {
                    Some(r) => (true, r),
                    None => (false, line),
                };
                let dir_only = rest.ends_with('/');
                let pat = rest.trim_start_matches('/').trim_end_matches('/').to_lowercase();
                if !pat.is_empty() {
                    out.push((neg, dir_only, pat));
                }
            }
        }
    };
    read_file(root.join(".gitignore"));
    if dir != root {
        read_file(dir.join(".gitignore"));
    }
    out
}

fn is_ignored(patterns: &[(bool, bool, String)], name: &str, rel: &str, is_dir: bool) -> bool {
    let name_low = name.to_lowercase();
    let rel_low = rel.to_lowercase();
    let mut ignored = false;
    for (neg, dir_only, pat) in patterns {
        if *dir_only && !is_dir {
            continue;
        }
        let target = if pat.contains('/') { &rel_low } else { &name_low };
        let matched = if pat.contains(['*', '?']) { crate::raw::matches(target, std::slice::from_ref(pat)) } else { target == pat };
        if matched {
            ignored = !neg;
        }
    }
    ignored
}

/// Inspect a folder inside a Git repository without spawning `git.exe`.
/// Walks parents for `.git` (dir or worktree file), reads `.git/HEAD`, and parses `.git/index` v2/v3/v4
/// to compare immediate entries in `dir` against cached mtime/size.
pub fn inspect_git_dir(dir: &Path) -> Option<GitFolderInfo> {
    let (root, git_dir) = find_git_root(dir)?;
    let branch = read_head_branch(&git_dir);

    let index_path = git_dir.join("index");
    let parsed = File::open(&index_path).ok().and_then(|f| {
        let len = f.metadata().ok()?.len();
        if len > 64 * 1024 * 1024 {
            return None;
        }
        let mut buf = Vec::with_capacity(len as usize);
        f.take(64 * 1024 * 1024).read_to_end(&mut buf).ok()?;
        parse_git_index(&buf)
    });

    let rel_dir = dir
        .strip_prefix(&root)
        .ok()
        .map(|p| {
            p.components()
                .filter_map(|c| match c {
                    std::path::Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("/")
        })
        .unwrap_or_default();

    let ignore_patterns = load_gitignore_patterns(&root, dir);
    let mut statuses = HashMap::new();
    let mut dirty_count = 0usize;

    if let Ok(rd) = std::fs::read_dir(dir) {
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == ".git" {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            let rel = if rel_dir.is_empty() { name.clone() } else { format!("{rel_dir}/{name}") };
            let rel_low = rel.to_lowercase();

            if meta.is_dir() {
                if let Some(idx) = &parsed {
                    if idx.tracked_dirs_lower.contains(&rel_low) {
                        statuses.insert(name, GitState::Clean);
                    } else if !is_ignored(&ignore_patterns, &name, &rel, true) {
                        statuses.insert(name, GitState::Untracked);
                        dirty_count += 1;
                    }
                }
            } else if meta.is_file() {
                let state = match parsed.as_ref().and_then(|idx| idx.exact.get(&rel).or_else(|| idx.lower.get(&rel_low))) {
                    Some(stat) => {
                        let fs_size = meta.len() as u32;
                        let fs_mtime = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as u32);
                        if stat.intent_to_add || fs_size != stat.file_size || (stat.mtime_s != 0 && fs_mtime != stat.mtime_s) {
                            GitState::Modified
                        } else {
                            GitState::Clean
                        }
                    }
                    None => {
                        if is_ignored(&ignore_patterns, &name, &rel, false) {
                            continue;
                        }
                        GitState::Untracked
                    }
                };
                if state != GitState::Clean {
                    dirty_count += 1;
                }
                statuses.insert(name, state);
            }
        }
    }

    Some(GitFolderInfo { root, branch, dirty_count, statuses })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::Entry;
    use std::fs;

    fn build_git_index_v2(entries: &[(&str, u32, u32)]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"DIRC");
        out.extend_from_slice(&2u32.to_be_bytes());
        out.extend_from_slice(&(entries.len() as u32).to_be_bytes());
        for &(name, mtime_s, file_size) in entries {
            let start = out.len();
            out.extend_from_slice(&mtime_s.to_be_bytes()); // ctime_s
            out.extend_from_slice(&0u32.to_be_bytes()); // ctime_ns
            out.extend_from_slice(&mtime_s.to_be_bytes()); // mtime_s
            out.extend_from_slice(&0u32.to_be_bytes()); // mtime_ns
            out.extend_from_slice(&0u32.to_be_bytes()); // dev
            out.extend_from_slice(&0u32.to_be_bytes()); // ino
            out.extend_from_slice(&0o100644u32.to_be_bytes()); // mode
            out.extend_from_slice(&0u32.to_be_bytes()); // uid
            out.extend_from_slice(&0u32.to_be_bytes()); // gid
            out.extend_from_slice(&file_size.to_be_bytes()); // file_size
            out.extend_from_slice(&[0xABu8; 20]); // sha1
            let name_len = (name.len().min(0x0FFF)) as u16;
            out.extend_from_slice(&name_len.to_be_bytes());
            out.extend_from_slice(name.as_bytes());
            let raw_len = out.len() - start;
            let padded_len = (raw_len + 8) & !7;
            out.resize(start + padded_len, 0);
        }
        out
    }

    #[test]
    fn tag_store_toggle_case_insensitive_and_json_roundtrip() {
        let mut store = TagStore::new();
        assert_eq!(store.defs.len(), 8);
        assert_eq!(store.def("red").unwrap().name, "Urgent");

        assert!(store.toggle(r"C:\Users\Me\Doc.pdf", "red"));
        assert!(store.toggle(r"c:/users/me/doc.pdf", "blue"));
        assert_eq!(store.tags_of(r"\\?\C:\USERS\ME\DOC.PDF"), &["red", "blue"]);
        assert_eq!(store.paths_with_tag("blue"), vec![r"c:\users\me\doc.pdf"]);

        let json = store.to_json().unwrap();
        let reloaded = TagStore::from_json(&json).unwrap();
        assert_eq!(reloaded, store);

        assert!(!store.toggle(r"C:\Users\Me\Doc.pdf", "red"));
        assert!(!store.toggle(r"C:\Users\Me\Doc.pdf", "blue"));
        assert!(store.tags_of(r"C:\Users\Me\Doc.pdf").is_empty());
        assert!(store.entries.is_empty());
    }

    #[test]
    fn smart_queries_match_expected_entries() {
        let mut tags = TagStore::new();
        tags.toggle(r"C:\work\archive.tar.gz", "green");
        let now = 1_800_000_000i64;

        let big_archive = Entry { name: "archive.tar.gz".into(), path: r"C:\work\archive.tar.gz".into(), dir: false, size: 150 << 20, modified: now - 600, ..Default::default() };
        let photo = Entry { name: "shot.PNG".into(), path: r"C:\work\shot.PNG".into(), dir: false, size: 4 << 20, modified: now - 90_000, ..Default::default() };
        let folder = Entry { name: "photos".into(), path: r"C:\work\photos".into(), dir: true, size: 500 << 20, modified: now - 10, ..Default::default() };

        assert!(matches_smart(&big_archive, now, &SmartQuery::LargeFiles(100 << 20), &tags));
        assert!(!matches_smart(&folder, now, &SmartQuery::LargeFiles(100 << 20), &tags));
        assert!(matches_smart(&big_archive, now, &SmartQuery::ModifiedWithinSecs(3600), &tags));
        assert!(!matches_smart(&photo, now, &SmartQuery::ModifiedWithinSecs(3600), &tags));
        assert!(matches_smart(&big_archive, now, &SmartQuery::Archives, &tags));
        assert!(!matches_smart(&photo, now, &SmartQuery::Archives, &tags));
        assert!(matches_smart(&photo, now, &SmartQuery::Images, &tags));
        assert!(matches_smart(&big_archive, now, &SmartQuery::Tagged("green".into()), &tags));
        assert!(!matches_smart(&photo, now, &SmartQuery::Tagged("green".into()), &tags));
    }

    #[test]
    fn pure_rust_git_inspector_reads_head_and_index_v2() {
        let d = std::env::temp_dir().join(format!("sheen-git-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join(".git")).unwrap();
        fs::create_dir_all(d.join("src")).unwrap();
        fs::write(d.join(".git/HEAD"), "ref: refs/heads/feat/sheen-2\n").unwrap();
        fs::write(d.join(".gitignore"), "*.log\n").unwrap();

        let clean_path = d.join("src/clean.rs");
        let mod_path = d.join("src/mod.rs");
        let untracked_path = d.join("src/new.rs");
        let ignored_path = d.join("src/debug.log");

        fs::write(&clean_path, "fn ok() {}\n").unwrap();
        fs::write(&mod_path, "fn changed_content() {}\n").unwrap();
        fs::write(&untracked_path, "// brand new\n").unwrap();
        fs::write(&ignored_path, "ignored log\n").unwrap();

        let clean_meta = fs::metadata(&clean_path).unwrap();
        let clean_mtime = clean_meta.modified().unwrap().duration_since(UNIX_EPOCH).unwrap().as_secs() as u32;
        let clean_size = clean_meta.len() as u32;

        // Index records exact mtime/size for clean.rs, stale size for mod.rs, nothing for new.rs.
        let index_bytes = build_git_index_v2(&[("src/clean.rs", clean_mtime, clean_size), ("src/mod.rs", clean_mtime, 4)]);
        fs::write(d.join(".git/index"), &index_bytes).unwrap();

        let info = inspect_git_dir(&d.join("src")).unwrap();
        assert_eq!(info.root, d);
        assert_eq!(info.branch, "feat/sheen-2");
        assert_eq!(info.statuses.get("clean.rs"), Some(&GitState::Clean));
        assert_eq!(info.statuses.get("mod.rs"), Some(&GitState::Modified));
        assert_eq!(info.statuses.get("new.rs"), Some(&GitState::Untracked));
        assert_eq!(info.statuses.get("debug.log"), None, "gitignored files should not show as untracked");
        assert_eq!(info.dirty_count, 2);

        // Detached HEAD returns 7-char short SHA.
        fs::write(d.join(".git/HEAD"), "0123456789abcdef0123456789abcdef01234567\n").unwrap();
        let detached = inspect_git_dir(&d).unwrap();
        assert_eq!(detached.branch, "0123456");
        assert_eq!(detached.statuses.get("src"), Some(&GitState::Clean));

        // Worktree `.git` file pointing at external gitdir works too.
        let wt = d.join("wt");
        fs::create_dir_all(&wt).unwrap();
        fs::write(wt.join(".git"), format!("gitdir: {}\n", d.join(".git").display())).unwrap();
        let wt_info = inspect_git_dir(&wt).unwrap();
        assert_eq!(wt_info.root, wt);
        assert_eq!(wt_info.branch, "0123456");

        fs::remove_dir_all(&d).unwrap();
    }
}
