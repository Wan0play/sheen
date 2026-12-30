//! ZIP files, made and taken apart here: the one tool Windows brings along stumbles over names it has no letters for.
use sheen_core::i18n::tr;
use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter};

const MAX_ENTRIES: usize = 100_000;
const MAX_BYTES: u64 = 16 << 30;
static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Separator between an archive file path on disk and a normalized inner path (`C:\a.zip::dir/file.txt`).
/// `:` is forbidden in Windows filenames outside the drive prefix, so `::` never collides with real files.
pub const ARCHIVE_SEP: &str = "::";

/// One file or folder inside a `.zip` archive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZipItem {
    pub name: String,
    pub inner: String,
    pub dir: bool,
    pub size: u64,
    pub compressed: u64,
    /// UTC unix seconds (0 if unknown).
    pub modified: i64,
}

/// Normalize an inner archive path: forward slashes, no leading/trailing slashes, no empty segments.
pub fn norm_inner(s: &str) -> String {
    s.replace('\\', "/").split('/').filter(|seg| !seg.is_empty() && *seg != ".").collect::<Vec<_>>().join("/")
}

/// All browsable archive extensions (read/extract; `.zip` also supports atomic in-place edits).
pub const ARCHIVE_EXTS: &[&str] = &["zip", "7z", "rar", "tar", "gz", "tgz", "xz", "zst", "bz2", "iso"];

/// Whether a filename or path has the `.zip` extension (supports atomic write/edit).
pub fn is_zip_ext(name: &str) -> bool {
    crate::text::ext_of(crate::text::name_of(name)) == "zip"
}

/// Whether a filename or path has any browsable archive extension.
pub fn is_archive_ext(name: &str) -> bool {
    let ext = crate::text::ext_of(crate::text::name_of(name));
    ARCHIVE_EXTS.contains(&ext.as_str())
}

/// Whether an archive path supports atomic in-place modifications (currently `.zip` only).
pub fn is_writable_archive(path: &str) -> bool {
    is_zip_ext(path)
}

/// Encode an archive entry as a virtual path (`C:\dir\a.zip::sub/file.txt`).
pub fn entry_path(archive: &str, inner: &str) -> String {
    let clean_arch = crate::raw::display_path(archive);
    let inner = norm_inner(inner);
    if inner.is_empty() {
        clean_arch
    } else {
        format!("{clean_arch}{ARCHIVE_SEP}{inner}")
    }
}

/// Encode an archive directory drop/paste/search target (`C:\dir\a.zip::` for root, `C:\dir\a.zip::sub` for subfolder).
pub fn archive_target(archive: &str, inner: &str) -> String {
    let clean_arch = crate::raw::display_path(archive);
    format!("{clean_arch}{ARCHIVE_SEP}{}", norm_inner(inner))
}

/// Split an encoded virtual archive path or target (`C:\dir\a.zip::sub/file.txt` or `C:\dir\a.tar.gz::`) into `(archive, inner)`.
pub fn parse_entry_path(path: &str) -> Option<(&str, &str)> {
    let (arch, inner) = path.split_once(ARCHIVE_SEP)?;
    is_archive_ext(arch).then_some((arch, inner))
}

/// Parent directory inside an archive (`"a/b/c"` -> `Some("a/b")`, `"a"` -> `Some("")`, `""` -> `None`).
pub fn inner_parent(inner: &str) -> Option<String> {
    let n = norm_inner(inner);
    if n.is_empty() {
        return None;
    }
    match n.rfind('/') {
        Some(i) => Some(n[..i].to_string()),
        None => Some(String::new()),
    }
}

/// Join a parent inner directory and child name inside an archive.
pub fn inner_join(parent: &str, child: &str) -> String {
    let p = norm_inner(parent);
    let c = norm_inner(child);
    if p.is_empty() {
        c
    } else if c.is_empty() {
        p
    } else {
        format!("{p}/{c}")
    }
}

/// Resolve a user-supplied or Explorer path into `(archive_on_disk, normalized_inner_dir)` if it
/// points to an existing browsable archive file or a subfolder inside one (e.g. `C:\a\b.zip`,
/// `C:\a\b.zip\sub`, or `C:\a\b.tar.gz\src`).
pub fn split_archive_path(path: &str) -> Option<(String, String)> {
    let trimmed = path.trim().trim_matches('"');
    if let Some((arch, inner)) = parse_entry_path(trimmed) {
        let disp = crate::raw::display_path(arch);
        if Path::new(&win_path(Path::new(&disp))).is_file() {
            return Some((disp, norm_inner(inner)));
        }
        return None;
    }
    let disp = crate::raw::display_path(trimmed);
    let bytes = disp.as_bytes();
    for (idx, &b) in bytes.iter().enumerate() {
        if b == b'\\' && idx > 0 {
            let candidate = &disp[..idx];
            if is_archive_ext(candidate) && Path::new(&win_path(Path::new(candidate))).is_file() {
                return Some((candidate.to_string(), norm_inner(&disp[idx + 1..])));
            }
        }
    }
    if !disp.is_empty() && is_archive_ext(&disp) && Path::new(&win_path(Path::new(&disp))).is_file() {
        return Some((disp, String::new()));
    }
    None
}

/// Alias for `split_archive_path` supporting all browsable archive extensions.
pub fn split_any_archive_path(path: &str) -> Option<(String, String)> {
    split_archive_path(path)
}

fn dos_to_unix(dt: Option<DateTime>) -> i64 {
    let Some(dt) = dt else { return 0 };
    let y = dt.year() as i64;
    let m = dt.month() as i64;
    let d = dt.day() as i64;
    if !(1970..=2107).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return 0;
    }
    // Howard Hinnant's civil-to-days algorithm (inverse of `text::civil`).
    let y_adj = y - (m <= 2) as i64;
    let era = y_adj.div_euclid(400);
    let yoe = y_adj.rem_euclid(400);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    days * 86400 + dt.hour() as i64 * 3600 + dt.minute() as i64 * 60 + dt.second() as i64
}

fn entry_rel_norm(name: &str) -> Option<String> {
    let p = Path::new(name);
    let mut parts = Vec::new();
    for comp in p.components() {
        match comp {
            std::path::Component::Normal(s) => {
                let s = s.to_string_lossy();
                if !s.is_empty() {
                    parts.push(s.into_owned());
                }
            }
            std::path::Component::CurDir => {}
            _ => return None,
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// List immediate files and subfolders inside `archive` at directory `inner` (`""` for archive root).
pub fn list_dir(archive: &Path, inner: &str) -> Result<Vec<ZipItem>, String> {
    let from_w = win_path(archive);
    let mut z = ZipArchive::new(BufReader::new(File::open(&from_w).map_err(text)?)).map_err(text)?;
    if z.len() > MAX_ENTRIES {
        return Err(tr("Archive has too many items").into());
    }
    let prefix = norm_inner(inner);
    let prefix_slash = if prefix.is_empty() { String::new() } else { format!("{prefix}/") };
    let mut dirs: BTreeMap<String, ZipItem> = BTreeMap::new();
    let mut files: BTreeMap<String, ZipItem> = BTreeMap::new();
    for i in 0..z.len() {
        let entry = z.by_index(i).map_err(text)?;
        if entry.is_symlink() {
            continue;
        }
        let Some(rel) = entry.enclosed_name().and_then(|p| entry_rel_norm(&p.to_string_lossy())) else {
            continue;
        };
        let rest = if prefix_slash.is_empty() {
            rel.as_str()
        } else if let Some(r) = rel.strip_prefix(&prefix_slash) {
            r
        } else {
            continue;
        };
        if rest.is_empty() {
            continue;
        }
        let modified = dos_to_unix(entry.last_modified());
        if let Some((dir_name, _)) = rest.split_once('/') {
            let key = dir_name.to_lowercase();
            let item = dirs.entry(key).or_insert_with(|| ZipItem { name: dir_name.to_string(), inner: inner_join(&prefix, dir_name), dir: true, size: 0, compressed: 0, modified: 0 });
            item.size = item.size.saturating_add(entry.size());
            item.compressed = item.compressed.saturating_add(entry.compressed_size());
            item.modified = item.modified.max(modified);
        } else if entry.is_dir() {
            let key = rest.to_lowercase();
            let item = dirs.entry(key).or_insert_with(|| ZipItem { name: rest.to_string(), inner: inner_join(&prefix, rest), dir: true, size: 0, compressed: 0, modified: 0 });
            item.modified = item.modified.max(modified);
        } else {
            let key = rest.to_lowercase();
            files.insert(key, ZipItem { name: rest.to_string(), inner: inner_join(&prefix, rest), dir: false, size: entry.size(), compressed: entry.compressed_size(), modified });
        }
    }
    let mut out = Vec::with_capacity(dirs.len() + files.len());
    out.extend(dirs.into_values());
    out.extend(files.into_values());
    Ok(out)
}

/// Search entries inside `archive` under `inner` whose filename matches all words in `query`.
pub fn search(archive: &Path, inner: &str, query: &str) -> Result<Vec<ZipItem>, String> {
    let words: Vec<String> = query.to_lowercase().split_whitespace().map(str::to_string).collect();
    if words.is_empty() {
        return list_dir(archive, inner);
    }
    let from_w = win_path(archive);
    let mut z = ZipArchive::new(BufReader::new(File::open(&from_w).map_err(text)?)).map_err(text)?;
    if z.len() > MAX_ENTRIES {
        return Err(tr("Archive has too many items").into());
    }
    let prefix = norm_inner(inner);
    let prefix_slash = if prefix.is_empty() { String::new() } else { format!("{prefix}/") };
    let mut seen_dirs: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for i in 0..z.len() {
        let entry = z.by_index(i).map_err(text)?;
        if entry.is_symlink() {
            continue;
        }
        let Some(rel) = entry.enclosed_name().and_then(|p| entry_rel_norm(&p.to_string_lossy())) else {
            continue;
        };
        if !prefix_slash.is_empty() && !rel.starts_with(&prefix_slash) {
            continue;
        }
        let modified = dos_to_unix(entry.last_modified());
        // Synthesize matching intermediate directories.
        let mut cur = String::new();
        let parts: Vec<&str> = rel.split('/').collect();
        for seg in &parts[..parts.len().saturating_sub(1)] {
            cur = if cur.is_empty() { (*seg).to_string() } else { format!("{cur}/{seg}") };
            if (!prefix_slash.is_empty() && !cur.starts_with(&prefix_slash)) || cur == prefix {
                continue;
            }
            if crate::raw::matches(seg, &words) && seen_dirs.insert(cur.to_lowercase()) {
                out.push(ZipItem { name: (*seg).to_string(), inner: cur.clone(), dir: true, size: 0, compressed: 0, modified });
            }
        }
        let leaf = parts.last().copied().unwrap_or("");
        if leaf.is_empty() || rel == prefix {
            continue;
        }
        if crate::raw::matches(leaf, &words) {
            if entry.is_dir() {
                if seen_dirs.insert(rel.to_lowercase()) {
                    out.push(ZipItem { name: leaf.to_string(), inner: rel, dir: true, size: 0, compressed: 0, modified });
                }
            } else {
                out.push(ZipItem { name: leaf.to_string(), inner: rel, dir: false, size: entry.size(), compressed: entry.compressed_size(), modified });
            }
        }
    }
    Ok(out)
}

/// Read up to `max_bytes` of a single entry directly from `archive` into memory (for Quick Glance).
pub fn read_preview(archive: &Path, inner: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    let target = norm_inner(inner);
    let from_w = win_path(archive);
    let mut z = ZipArchive::new(BufReader::new(File::open(&from_w).map_err(text)?)).map_err(text)?;
    let idx = find_entry_index(&mut z, &target)?.ok_or_else(|| tr("Item not found in archive").to_string())?;
    let entry = z.by_index(idx).map_err(text)?;
    if entry.is_dir() || entry.is_symlink() {
        return Err(tr("Cannot preview this entry").into());
    }
    let mut buf = Vec::new();
    entry.take(max_bytes as u64).read_to_end(&mut buf).map_err(text)?;
    Ok(buf)
}

fn find_entry_index(z: &mut ZipArchive<BufReader<File>>, target: &str) -> Result<Option<usize>, String> {
    let mut fallback = None;
    for i in 0..z.len() {
        let entry = z.by_index(i).map_err(text)?;
        let Some(rel) = entry.enclosed_name().and_then(|p| entry_rel_norm(&p.to_string_lossy())) else {
            continue;
        };
        if rel == target {
            return Ok(Some(i));
        }
        if fallback.is_none() && rel.eq_ignore_ascii_case(target) {
            fallback = Some(i);
        }
    }
    Ok(fallback)
}

/// Extract a single file entry from `archive` into `into_dir` (used to open or preview a file).
pub fn extract_one(archive: &Path, inner: &str, into_dir: &Path) -> Result<PathBuf, String> {
    let target = norm_inner(inner);
    let from_w = win_path(archive);
    let mut z = ZipArchive::new(BufReader::new(File::open(&from_w).map_err(text)?)).map_err(text)?;
    let idx = find_entry_index(&mut z, &target)?.ok_or_else(|| tr("Item not found in archive").to_string())?;
    let mut entry = z.by_index(idx).map_err(text)?;
    let Some(rel) = entry.enclosed_name() else {
        return Err(tr("Archive contains an unsafe path").into());
    };
    if entry.is_dir() || entry.is_symlink() {
        return Err(tr("Cannot open this entry").into());
    }
    if entry.size() > MAX_BYTES {
        return Err(tr("Archive is too large").into());
    }
    let into_w = win_path(into_dir);
    std::fs::create_dir_all(&into_w).map_err(text)?;
    let root = std::fs::canonicalize(&into_w).map_err(text)?;
    let out_path = into_dir.join(&rel);
    let out_w = win_path(&out_path);
    if let Some(parent) = out_path.parent() {
        let parent_w = win_path(parent);
        std::fs::create_dir_all(&parent_w).map_err(text)?;
        let canon = std::fs::canonicalize(&parent_w).map_err(text)?;
        if !canon.starts_with(&root) {
            return Err(tr("Archive contains an unsafe path").into());
        }
    }
    let mut out = BufWriter::new(File::create(&out_w).map_err(text)?);
    let copied = std::io::copy(&mut (&mut entry).take(MAX_BYTES + 1), &mut out).map_err(text)?;
    if copied > MAX_BYTES {
        let _ = std::fs::remove_file(&out_w);
        return Err(tr("Archive is too large").into());
    }
    Ok(out_path)
}

/// Extract specific `selected` inner files/folders from `archive` into `into`, preserving relative
/// structure beneath each selected item's parent directory.
pub fn extract_selected_with(archive: &Path, selected: &[String], into: &Path, mut progress: impl FnMut(u64, u64, &str), cancel: impl Fn() -> bool) -> Result<Vec<PathBuf>, String> {
    let targets: Vec<String> = selected.iter().map(|s| norm_inner(s)).filter(|s| !s.is_empty()).collect();
    if targets.is_empty() {
        return Ok(vec![]);
    }
    let from_w = win_path(archive);
    let into_w = win_path(into);
    let mut z = ZipArchive::new(BufReader::new(File::open(&from_w).map_err(text)?)).map_err(text)?;
    if z.len() > MAX_ENTRIES {
        return Err(tr("Archive has too many items").into());
    }
    std::fs::create_dir_all(&into_w).map_err(text)?;
    let root = std::fs::canonicalize(&into_w).map_err(text)?;
    let mut matched: Vec<(usize, PathBuf, String)> = Vec::new();
    for i in 0..z.len() {
        let entry = z.by_index(i).map_err(text)?;
        if entry.is_symlink() {
            return Err(tr("Archive contains an unsafe link").into());
        }
        let Some(rel_path) = entry.enclosed_name() else {
            return Err(tr("Archive contains an unsafe path").into());
        };
        let Some(rel) = entry_rel_norm(&rel_path.to_string_lossy()) else { continue };
        for t in &targets {
            let strip = inner_parent(t).unwrap_or_default();
            let hit = rel == *t || rel.starts_with(&format!("{t}/"));
            if hit {
                let sub = if strip.is_empty() { rel.as_str() } else { rel.strip_prefix(&format!("{strip}/")).unwrap_or(rel.as_str()) };
                let top = sub.split('/').next().unwrap_or(sub).to_string();
                matched.push((i, PathBuf::from(sub), top));
                break;
            }
        }
    }
    let total_items = matched.len() as u64;
    let mut total_bytes = 0u64;
    let mut made_top: Vec<PathBuf> = Vec::new();
    let mut seen_top: HashSet<String> = HashSet::new();
    for (idx, (entry_idx, rel, top)) in matched.into_iter().enumerate() {
        if cancel() {
            return Err("Cancelled".into());
        }
        let mut entry = z.by_index(entry_idx).map_err(text)?;
        let rel_str = rel.to_string_lossy().into_owned();
        progress(idx as u64, total_items, &rel_str);
        let out_path = into.join(&rel);
        let out_w = win_path(&out_path);
        if entry.is_dir() {
            std::fs::create_dir_all(&out_w).map_err(text)?;
            let canon = std::fs::canonicalize(&out_w).map_err(text)?;
            if !canon.starts_with(&root) {
                return Err(tr("Archive contains an unsafe path").into());
            }
        } else {
            let left = MAX_BYTES.saturating_sub(total_bytes);
            if entry.size() > left {
                return Err(tr("Archive is too large").into());
            }
            if let Some(parent) = out_path.parent() {
                let parent_w = win_path(parent);
                std::fs::create_dir_all(&parent_w).map_err(text)?;
                let canon = std::fs::canonicalize(&parent_w).map_err(text)?;
                if !canon.starts_with(&root) {
                    return Err(tr("Archive contains an unsafe path").into());
                }
            }
            let mut out = BufWriter::new(File::create(&out_w).map_err(text)?);
            let copied = std::io::copy(&mut (&mut entry).take(left + 1), &mut out).map_err(text)?;
            if copied > left {
                return Err(tr("Archive is too large").into());
            }
            total_bytes += copied;
        }
        if seen_top.insert(top.to_lowercase()) {
            made_top.push(into.join(top));
        }
    }
    progress(total_items, total_items, "");
    Ok(made_top)
}

fn rewrite_archive(archive: &Path, build: impl FnOnce(&mut ZipArchive<BufReader<File>>, &mut ZipWriter<BufWriter<File>>) -> Result<(), String>) -> Result<(), String> {
    let arch_w = win_path(archive);
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = PathBuf::from(format!("{}.sheen-tmp-{}-{seq}", archive.to_string_lossy(), std::process::id()));
    let tmp_w = win_path(&tmp);
    let res = (|| {
        let mut src = ZipArchive::new(BufReader::new(File::open(&arch_w).map_err(text)?)).map_err(text)?;
        if src.len() > MAX_ENTRIES {
            return Err(tr("Archive has too many items").into());
        }
        let out_file = File::create_new(&tmp_w).map_err(text)?;
        let mut dst = ZipWriter::new(BufWriter::with_capacity(1 << 20, out_file));
        build(&mut src, &mut dst)?;
        dst.finish().map_err(text)?.into_inner().map_err(text)?.sync_data().map_err(text)?;
        drop(src);
        std::fs::rename(&tmp_w, &arch_w).map_err(text)
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp_w);
    }
    res
}

/// Atomically add files and folders from disk into `inner_dir` inside an existing `.zip` archive,
/// preserving untouched entries with zero recompression via `raw_copy_file`.
pub fn add_entries_with(archive: &Path, inner_dir: &str, sources: &[PathBuf], mut progress: impl FnMut(u64, u64, &str), cancel: impl Fn() -> bool) -> Result<Vec<String>, String> {
    if sources.is_empty() {
        return Ok(vec![]);
    }
    let prefix = norm_inner(inner_dir);
    let arch_w = win_path(archive);
    let arch_canon = std::fs::canonicalize(&arch_w).ok();
    let mut replace_prefixes: Vec<String> = Vec::new();
    let mut added_top: Vec<String> = Vec::new();
    for p in sources {
        if same_path(p, &arch_w, arch_canon.as_deref()) {
            continue;
        }
        let name = p.file_name().ok_or(tr("This cannot be compressed"))?.to_string_lossy().into_owned();
        let dest = inner_join(&prefix, &name);
        replace_prefixes.push(dest.to_lowercase());
        added_top.push(dest);
    }
    if added_top.is_empty() {
        return Ok(vec![]);
    }
    let total = sources.len() as u64;
    rewrite_archive(archive, |src, dst| {
        for i in 0..src.len() {
            if cancel() {
                return Err("Cancelled".into());
            }
            let entry = src.by_index_raw(i).map_err(text)?;
            let skip = entry.enclosed_name().and_then(|p| entry_rel_norm(&p.to_string_lossy())).is_some_and(|rel| {
                let rl = rel.to_lowercase();
                replace_prefixes.iter().any(|t| rl == *t || rl.starts_with(&format!("{t}/")))
            });
            if !skip {
                dst.raw_copy_file(entry).map_err(text)?;
            }
        }
        for (idx, p) in sources.iter().enumerate() {
            if cancel() {
                return Err("Cancelled".into());
            }
            if same_path(p, &arch_w, arch_canon.as_deref()) {
                continue;
            }
            let name = p.file_name().ok_or(tr("This cannot be compressed"))?.to_string_lossy().into_owned();
            progress(idx as u64, total, &name);
            let dest = inner_join(&prefix, &name);
            add(dst, p, &dest, &arch_w, arch_canon.as_deref(), &cancel)?;
            progress(idx as u64 + 1, total, &name);
        }
        Ok(())
    })?;
    Ok(added_top)
}

/// Atomically remove files and folder subtrees (`targets`) from an existing `.zip` archive.
pub fn delete_entries_with(archive: &Path, targets: &[String], mut progress: impl FnMut(u64, u64, &str), cancel: impl Fn() -> bool) -> Result<(), String> {
    let del: Vec<String> = targets.iter().map(|s| norm_inner(s).to_lowercase()).filter(|s| !s.is_empty()).collect();
    if del.is_empty() {
        return Ok(());
    }
    rewrite_archive(archive, |src, dst| {
        let total = src.len() as u64;
        for i in 0..src.len() {
            if cancel() {
                return Err("Cancelled".into());
            }
            let entry = src.by_index_raw(i).map_err(text)?;
            let rel_opt = entry.enclosed_name().and_then(|p| entry_rel_norm(&p.to_string_lossy()));
            let remove = rel_opt.as_ref().is_some_and(|rel| {
                let rl = rel.to_lowercase();
                del.iter().any(|t| rl == *t || rl.starts_with(&format!("{t}/")))
            });
            if !remove {
                dst.raw_copy_file(entry).map_err(text)?;
            } else if let Some(rel) = rel_opt {
                progress(i as u64, total, &rel);
            }
        }
        progress(total, total, "");
        Ok(())
    })
}

/// Atomically rename a file or folder subtree inside an existing `.zip` archive.
pub fn rename_entry_with(archive: &Path, old_inner: &str, new_name: &str) -> Result<String, String> {
    let old = norm_inner(old_inner);
    if old.is_empty() {
        return Err(tr("Nothing to rename").into());
    }
    if let Some(e) = crate::text::bad_name(new_name) {
        return Err(e.into());
    }
    let parent = inner_parent(&old).unwrap_or_default();
    let new_inner = inner_join(&parent, new_name.trim());
    if new_inner.eq_ignore_ascii_case(&old) && new_inner == old {
        return Ok(new_inner);
    }
    let old_low = old.to_lowercase();
    let old_slash_low = format!("{old_low}/");
    let new_low = new_inner.to_lowercase();
    let new_slash_low = format!("{new_low}/");
    rewrite_archive(archive, |src, dst| {
        // Check for target collision with any unrelated entry first.
        for i in 0..src.len() {
            let entry = src.by_index(i).map_err(text)?;
            let Some(rel) = entry.enclosed_name().and_then(|p| entry_rel_norm(&p.to_string_lossy())) else { continue };
            let rl = rel.to_lowercase();
            let is_self = rl == old_low || rl.starts_with(&old_slash_low);
            if !is_self && (rl == new_low || rl.starts_with(&new_slash_low)) {
                return Err(tr("An item with that name already exists").into());
            }
        }
        for i in 0..src.len() {
            let entry = src.by_index_raw(i).map_err(text)?;
            let is_dir = entry.is_dir();
            let rel_opt = entry.enclosed_name().and_then(|p| entry_rel_norm(&p.to_string_lossy()));
            if let Some(rel) = rel_opt {
                let rl = rel.to_lowercase();
                if rl == old_low {
                    let renamed = if is_dir { format!("{new_inner}/") } else { new_inner.clone() };
                    dst.raw_copy_file_rename(entry, renamed).map_err(text)?;
                    continue;
                }
                if rl.starts_with(&old_slash_low) {
                    let old_segs = old.split('/').count();
                    let suffix_segs: Vec<&str> = rel.split('/').skip(old_segs).collect();
                    let renamed = if suffix_segs.is_empty() {
                        if is_dir {
                            format!("{new_inner}/")
                        } else {
                            new_inner.clone()
                        }
                    } else if is_dir {
                        format!("{new_inner}/{}/", suffix_segs.join("/"))
                    } else {
                        format!("{new_inner}/{}", suffix_segs.join("/"))
                    };
                    dst.raw_copy_file_rename(entry, renamed).map_err(text)?;
                    continue;
                }
            }
            dst.raw_copy_file(entry).map_err(text)?;
        }
        Ok(())
    })?;
    Ok(new_inner)
}

/// Atomically create a new empty directory inside `inner_dir` of an existing `.zip` archive.
pub fn create_dir_entry(archive: &Path, inner_dir: &str, base_name: &str) -> Result<String, String> {
    let existing = list_dir(archive, inner_dir)?;
    let name = crate::raw::free_name(base_name, true, |cand| existing.iter().any(|e| e.name.eq_ignore_ascii_case(cand)));
    let new_inner = inner_join(inner_dir, &name);
    rewrite_archive(archive, |src, dst| {
        for i in 0..src.len() {
            let entry = src.by_index_raw(i).map_err(text)?;
            dst.raw_copy_file(entry).map_err(text)?;
        }
        let o = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        dst.add_directory(format!("{new_inner}/"), o).map_err(text)?;
        Ok(())
    })?;
    Ok(new_inner)
}

/// Nothing to be gained from pressing these once more.
const DENSE: &[&str] = &[
    "zip", "7z", "rar", "gz", "xz", "zst", "jpg", "jpeg", "png", "webp", "heic", "avif", "gif", "mp4", "mov", "mkv", "webm", "avi", "m4v", "mxf", "mp3", "m4a", "aac", "ogg", "flac", "opus", "docx",
    "xlsx", "pptx",
];

fn win_path(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if s.len() >= 240 && !s.starts_with(r"\\?\") {
        let lp = crate::raw::long_path(&s);
        if lp != s {
            return PathBuf::from(lp);
        }
    }
    p.to_path_buf()
}
fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn when(p: &Path) -> Option<DateTime> {
    let t = std::fs::metadata(win_path(p)).ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
    let (y, m, d, h, n) = crate::text::civil(t.as_secs() as i64);
    DateTime::from_date_and_time(u16::try_from(y).ok()?, m as u8, d as u8, h as u8, n as u8, 0).ok()
}

/// Put files and whole folders into a new archive. What is left of it when something goes wrong is removed.
pub fn pack(what: &[PathBuf], to: &Path) -> Result<(), String> {
    pack_with(what, to, |_, _, _| {}, || false)
}

/// Put files and whole folders into a new archive with progress and cancellation support.
pub fn pack_with(what: &[PathBuf], to: &Path, mut progress: impl FnMut(u64, u64, &str), cancel: impl Fn() -> bool) -> Result<(), String> {
    let to_w = win_path(to);
    // Only what was made here may be removed below.
    let file = File::create_new(&to_w).map_err(text)?;
    let to_canon = std::fs::canonicalize(&to_w).ok();
    let total = what.len() as u64;
    let mut done = 0u64;
    let res = (|| {
        let mut z = ZipWriter::new(BufWriter::with_capacity(1 << 20, file));
        for p in what {
            if cancel() {
                return Err("Cancelled".into());
            }
            let name = p.file_name().ok_or(tr("This cannot be compressed"))?.to_string_lossy().into_owned();
            progress(done, total, &name);
            add(&mut z, p, &name, &to_w, to_canon.as_deref(), &cancel)?;
            done += 1;
            progress(done, total, &name);
        }
        z.finish().map_err(text)?.into_inner().map_err(text)?.sync_data().map_err(text)
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&to_w);
    }
    res
}
fn same_path(a: &Path, b: &Path, b_canon: Option<&Path>) -> bool {
    if let Some(bc) = b_canon {
        if let Ok(ac) = std::fs::canonicalize(win_path(a)) {
            return ac == bc;
        }
    }
    crate::raw::display_path(&a.to_string_lossy()).eq_ignore_ascii_case(&crate::raw::display_path(&b.to_string_lossy()))
}
fn add(z: &mut ZipWriter<BufWriter<File>>, p: &Path, name: &str, to: &Path, to_canon: Option<&Path>, cancel: &dyn Fn() -> bool) -> Result<(), String> {
    if cancel() {
        return Err("Cancelled".into());
    }
    if same_path(p, to, to_canon) {
        return Ok(());
    }
    let pw = win_path(p);
    let mut o = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    if let Some(t) = when(&pw) {
        o = o.last_modified_time(t);
    }
    let m = std::fs::symlink_metadata(&pw).map_err(|e| format!("{name}: {e}"))?;
    if m.is_dir() {
        z.add_directory(name, o).map_err(text)?;
        let mut inside: Vec<_> = std::fs::read_dir(&pw).map_err(|e| format!("{name}: {e}"))?.flatten().map(|e| e.path()).collect();
        inside.sort();
        for i in inside.iter().filter(|i| !same_path(i, to, to_canon)) {
            let n = i.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            add(z, i, &format!("{name}/{n}"), to, to_canon, cancel)?;
        }
    } else if m.is_file() {
        let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if DENSE.contains(&ext.as_str()) {
            o = o.compression_method(CompressionMethod::Stored);
        }
        z.start_file(name, o.large_file(m.len() > 3 << 30)).map_err(text)?;
        let mut f = BufReader::with_capacity(1 << 20, File::open(&pw).map_err(|e| format!("{name}: {e}"))?);
        std::io::copy(&mut f, z).map_err(|e| format!("{name}: {e}"))?;
    }
    Ok(())
}
/// Take an archive apart into a folder. Names that would lead out of that folder, or archives that are too large, are refused.
pub fn unpack(from: &Path, into: &Path) -> Result<(), String> {
    unpack_limited(from, into, MAX_ENTRIES, MAX_BYTES, &mut |_, _, _| {}, &|| false)
}
/// Take an archive apart into a folder with progress and cancellation support.
pub fn unpack_with(from: &Path, into: &Path, mut progress: impl FnMut(u64, u64, &str), cancel: impl Fn() -> bool) -> Result<(), String> {
    unpack_limited(from, into, MAX_ENTRIES, MAX_BYTES, &mut progress, &cancel)
}
fn unpack_limited(from: &Path, into: &Path, max_entries: usize, max_bytes: u64, progress: &mut dyn FnMut(u64, u64, &str), cancel: &dyn Fn() -> bool) -> Result<(), String> {
    let from_w = win_path(from);
    let into_w = win_path(into);
    let mut archive = ZipArchive::new(BufReader::new(File::open(&from_w).map_err(text)?)).map_err(text)?;
    if archive.len() > max_entries {
        return Err(tr("Archive has too many items").into());
    }
    std::fs::create_dir_all(&into_w).map_err(text)?;
    let root = std::fs::canonicalize(&into_w).map_err(text)?;
    let mut total: u64 = 0;
    let count = archive.len() as u64;
    for i in 0..archive.len() {
        if cancel() {
            return Err("Cancelled".into());
        }
        let mut entry = archive.by_index(i).map_err(text)?;
        let Some(rel) = entry.enclosed_name() else {
            return Err(tr("Archive contains an unsafe path").into());
        };
        if entry.is_symlink() {
            return Err(tr("Archive contains an unsafe link").into());
        }
        let rel_str = rel.to_string_lossy().into_owned();
        progress(i as u64, count, &rel_str);
        let out_path = win_path(&into.join(&rel));
        if entry.is_dir() {
            std::fs::create_dir_all(&out_path).map_err(text)?;
            let canon = std::fs::canonicalize(&out_path).map_err(text)?;
            if !canon.starts_with(&root) {
                return Err(tr("Archive contains an unsafe path").into());
            }
        } else {
            let left = max_bytes.saturating_sub(total);
            if entry.size() > left {
                return Err(tr("Archive is too large").into());
            }
            if let Some(parent) = out_path.parent() {
                let parent_w = win_path(parent);
                std::fs::create_dir_all(&parent_w).map_err(text)?;
                let canon = std::fs::canonicalize(&parent_w).map_err(text)?;
                if !canon.starts_with(&root) {
                    return Err(tr("Archive contains an unsafe path").into());
                }
            }
            let mut out = BufWriter::new(File::create(&out_path).map_err(text)?);
            let copied = std::io::copy(&mut (&mut entry).take(left + 1), &mut out).map_err(text)?;
            if copied > left {
                return Err(tr("Archive is too large").into());
            }
            total += copied;
        }
    }
    progress(count, count, "");
    Ok(())
}

// ---------------------------------------------------------------------------
// Universal foreign archive browsing (Windows 11 System32\tar.exe / bsdtar)
// & encrypted ZIP detection
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
struct TarEntry {
    raw_name: String,
    dir: bool,
    symlink: bool,
    size: u64,
    modified: i64,
}

fn tar_program() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(root) = std::env::var_os("SystemRoot") {
            let p = PathBuf::from(root).join("System32").join("tar.exe");
            if p.is_file() {
                return p;
            }
        }
        PathBuf::from(r"C:\Windows\System32\tar.exe")
    }
    #[cfg(not(windows))]
    {
        PathBuf::from("tar")
    }
}

fn tar_command() -> Command {
    let mut cmd = Command::new(tar_program());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Strictly normalize an archive member path, rejecting `..`, absolute roots, drive prefixes,
/// alternate data streams (`:`), and NUL bytes.
fn safe_tar_entry_norm(name: &str) -> Option<String> {
    if name.is_empty() || name.contains('\0') {
        return None;
    }
    let normalized = name.replace('\\', "/");
    if normalized.starts_with('/') {
        return None;
    }
    let bytes = normalized.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return None;
    }
    let mut parts = Vec::new();
    for seg in normalized.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." || seg.contains(':') {
            return None;
        }
        parts.push(seg);
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn civil_to_unix(y: i64, m: i64, d: i64, hh: i64, mm: i64, ss: i64) -> i64 {
    if !(1970..=2107).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return 0;
    }
    let y_adj = y - (m <= 2) as i64;
    let era = y_adj.div_euclid(400);
    let yoe = y_adj.rem_euclid(400);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    days * 86400 + hh.clamp(0, 23) * 3600 + mm.clamp(0, 59) * 60 + ss.clamp(0, 59)
}

fn parse_month(s: &str) -> Option<i64> {
    let low = s.trim_end_matches('.').to_ascii_lowercase();
    match low.as_str() {
        "jan" | "sty" => Some(1),
        "feb" | "lut" => Some(2),
        "mar" => Some(3),
        "apr" | "kwi" => Some(4),
        "may" | "maj" => Some(5),
        "jun" | "cze" => Some(6),
        "jul" | "lip" => Some(7),
        "aug" | "sie" => Some(8),
        "sep" | "wrz" => Some(9),
        "oct" | "paź" | "paz" => Some(10),
        "nov" | "lis" => Some(11),
        "dec" | "gru" => Some(12),
        _ => None,
    }
}

fn parse_hms(tok: &str) -> Option<(i64, i64, i64)> {
    let mut it = tok.split(':');
    let hh: i64 = it.next()?.parse().ok()?;
    let mm: i64 = it.next()?.parse().ok()?;
    let ss: i64 = match it.next() {
        Some(s) => s.parse().ok()?,
        None => 0,
    };
    if it.next().is_some() || !(0..=23).contains(&hh) || !(0..=59).contains(&mm) || !(0..=59).contains(&ss) {
        return None;
    }
    Some((hh, mm, ss))
}

fn parse_iso_date(tok: &str) -> Option<(i64, i64, i64)> {
    let b = tok.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let y: i64 = tok[0..4].parse().ok()?;
    let m: i64 = tok[5..7].parse().ok()?;
    let d: i64 = tok[8..10].parse().ok()?;
    ((1970..=2107).contains(&y) && (1..=12).contains(&m) && (1..=31).contains(&d)).then_some((y, m, d))
}

fn parse_year(tok: &str) -> Option<i64> {
    if tok.len() != 4 || !tok.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let y: i64 = tok.parse().ok()?;
    (1970..=2107).contains(&y).then_some(y)
}

fn is_mode_token(tok: &str) -> bool {
    let b = tok.as_bytes();
    if b.len() < 9 || b.len() > 12 {
        return false;
    }
    matches!(b[0], b'-' | b'd' | b'l' | b'h' | b'b' | b'c' | b'p' | b's' | b'?') && b[1..9].iter().all(|c| matches!(c, b'r' | b'w' | b'x' | b'-' | b's' | b'S' | b't' | b'T' | b'+' | b'@' | b'.'))
}

fn infer_year_for_md(month: i64, day: i64, hh: i64, mm: i64) -> i64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let (cur_year, _, _, _, _) = crate::text::civil(now);
    let cand = civil_to_unix(cur_year, month, day, hh, mm, 0);
    if now > 0 && cand > now + 86_400 * 2 {
        civil_to_unix(cur_year - 1, month, day, hh, mm, 0)
    } else {
        cand
    }
}

fn strip_tar_link_target(raw: &str, mode_first: u8) -> &str {
    match mode_first {
        b'l' => raw.split_once(" -> ").map_or(raw, |(name, _)| name),
        b'h' => raw.split_once(" link to ").map_or(raw, |(name, _)| name),
        _ => raw,
    }
}

/// Parse one verbose line emitted by `tar -tvf -` (supports both Windows `bsdtar` and GNU `tar`).
fn parse_tar_verbose_line(line: &str) -> Option<TarEntry> {
    let line = line.trim_end_matches(['\r', '\n']);
    if line.is_empty() {
        return None;
    }
    // Collect up to 12 whitespace-delimited tokens with byte spans so filenames with spaces stay intact.
    let mut toks: Vec<(&str, usize, usize)> = Vec::with_capacity(12);
    let bytes = line.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() && toks.len() < 12 {
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\t') {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let start = i;
        while i < bytes.len() && !matches!(bytes[i], b' ' | b'\t') {
            i += 1;
        }
        toks.push((&line[start..i], start, i));
    }
    if toks.len() < 6 || !is_mode_token(toks[0].0) {
        return None;
    }
    let mode_first = toks[0].0.as_bytes()[0];
    let dir_flag = mode_first == b'd';
    let symlink = matches!(mode_first, b'l' | b'h' | b'b' | b'c' | b'p');

    // Case 1: GNU tar format (`mode owner/group size YYYY-MM-DD HH:MM[:SS] name...`)
    for idx in 3..toks.len().saturating_sub(1) {
        if let (Some((y, m, d)), Some((hh, mm, ss))) = (parse_iso_date(toks[idx].0), parse_hms(toks[idx + 1].0)) {
            let size = toks[idx - 1].0.parse::<u64>().unwrap_or(0);
            let after = toks[idx + 1].2;
            let raw = line.get(after..)?.strip_prefix(' ').or_else(|| line.get(after..).map(str::trim_start))?;
            let raw = strip_tar_link_target(raw, mode_first);
            if raw.is_empty() {
                return None;
            }
            let dir = dir_flag || (!symlink && raw.ends_with('/'));
            return Some(TarEntry { raw_name: raw.to_string(), dir, symlink, size, modified: civil_to_unix(y, m, d, hh, mm, ss) });
        }
    }

    // Case 2: BSD / Windows bsdtar format (`mode links owner group size Mon DD HH:MM|YYYY name...` or `DD Mon ...`)
    for idx in 3..toks.len().saturating_sub(2) {
        let size_ok = toks[idx - 1].0.parse::<u64>().ok();
        let Some(size) = size_ok else { continue };
        let t_a = toks[idx].0;
        let t_b = toks[idx + 1].0;
        let t_c = toks[idx + 2].0;

        let time_or_year = parse_hms(t_c).map(Ok).or_else(|| parse_year(t_c).map(Err));
        let Some(ty) = time_or_year else { continue };

        let md = if let (Some(m), Ok(d)) = (parse_month(t_a), t_b.parse::<i64>()) {
            (1..=31).contains(&d).then_some((m, d))
        } else if let (Ok(d), Some(m)) = (t_a.parse::<i64>(), parse_month(t_b)) {
            (1..=31).contains(&d).then_some((m, d))
        } else if let Ok(d) = t_b.parse::<i64>() {
            // Fallback for unknown localized month token when day + time/year match cleanly.
            (t_a.len() <= 5 && (1..=31).contains(&d)).then_some((0, d))
        } else {
            None
        };
        let Some((m, d)) = md else { continue };

        let after = toks[idx + 2].2;
        let raw = line.get(after..)?.strip_prefix(' ').or_else(|| line.get(after..).map(str::trim_start))?;
        let raw = strip_tar_link_target(raw, mode_first);
        if raw.is_empty() {
            return None;
        }
        let modified = if m == 0 {
            0
        } else {
            match ty {
                Ok((hh, mm, _)) => infer_year_for_md(m, d, hh, mm),
                Err(year) => civil_to_unix(year, m, d, 0, 0, 0),
            }
        };
        let dir = dir_flag || (!symlink && raw.ends_with('/'));
        return Some(TarEntry { raw_name: raw.to_string(), dir, symlink, size, modified });
    }
    None
}

fn run_tar_lines(archive: &Path, args: &[&str]) -> Result<(bool, Vec<String>, String), String> {
    const MAX_STDOUT_BYTES: usize = 32 << 20;
    let arch_w = win_path(archive);
    let file = File::open(&arch_w).map_err(text)?;
    let mut child = tar_command().args(args).stdin(Stdio::from(file)).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(text)?;

    // Drain stderr concurrently (keeping up to 16 KB) so tar.exe can never deadlock on Windows' 4 KB pipe buffer.
    let stderr_pipe = child.stderr.take();
    let stderr_thread = std::thread::spawn(move || {
        let mut err_buf = Vec::new();
        if let Some(mut err) = stderr_pipe {
            let _ = (&mut err).take(16 * 1024).read_to_end(&mut err_buf);
            let _ = std::io::copy(&mut err, &mut std::io::sink());
        }
        String::from_utf8_lossy(&err_buf).trim().to_string()
    });

    let mut lines = Vec::new();
    let mut bytes_read = 0usize;
    let mut overflow = false;
    if let Some(stdout) = child.stdout.take() {
        // Cap underlying reader so even a single newline-less line cannot allocate unbounded memory.
        let mut reader = BufReader::new(stdout.take((MAX_STDOUT_BYTES + 1) as u64));
        let mut buf = Vec::new();
        loop {
            buf.clear();
            let n = match std::io::BufRead::read_until(&mut reader, b'\n', &mut buf) {
                Ok(n) => n,
                Err(e) => {
                    drop(reader);
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = stderr_thread.join();
                    return Err(text(e));
                }
            };
            if n == 0 {
                break;
            }
            bytes_read = bytes_read.saturating_add(n);
            if bytes_read > MAX_STDOUT_BYTES || lines.len() >= MAX_ENTRIES {
                overflow = true;
                break;
            }
            let s = String::from_utf8_lossy(&buf);
            let trimmed = s.trim_end_matches(['\r', '\n']);
            if !trimmed.is_empty() {
                lines.push(trimmed.to_string());
            }
        }
    }
    if overflow {
        let _ = child.kill();
        let _ = child.wait();
        let _ = stderr_thread.join();
        return Err(tr("Archive has too many items").into());
    }
    let status = child.wait().map_err(text)?;
    let stderr = stderr_thread.join().unwrap_or_default();
    Ok((status.success(), lines, stderr))
}

fn list_tar_entries(archive: &Path) -> Result<(Vec<TarEntry>, bool), String> {
    let (ok, lines, _) = run_tar_lines(archive, &["-tvf", "-"])?;
    if ok {
        let mut parsed = Vec::with_capacity(lines.len());
        for line in &lines {
            if let Some(entry) = parse_tar_verbose_line(line) {
                parsed.push(entry);
            }
        }
        if !parsed.is_empty() || lines.is_empty() {
            return Ok((parsed, true));
        }
    }

    // Fallback to plain `tar -tf -` if verbose formatting was unrecognized.
    let (ok, lines, stderr) = run_tar_lines(archive, &["-tf", "-"])?;
    if !ok {
        return Err(if stderr.is_empty() { tr("Failed to read archive").into() } else { stderr });
    }
    Ok((lines.into_iter().map(|raw_name| TarEntry { dir: raw_name.ends_with('/'), raw_name, symlink: false, size: 0, modified: 0 }).collect(), false))
}

fn items_from_tar_entries(entries: &[TarEntry], inner: &str) -> Vec<ZipItem> {
    let prefix = norm_inner(inner);
    let prefix_slash = if prefix.is_empty() { String::new() } else { format!("{prefix}/") };
    let mut dirs: BTreeMap<String, ZipItem> = BTreeMap::new();
    let mut files: BTreeMap<String, ZipItem> = BTreeMap::new();
    for entry in entries {
        if entry.symlink {
            continue;
        }
        let Some(rel) = safe_tar_entry_norm(&entry.raw_name) else {
            continue;
        };
        let rest = if prefix_slash.is_empty() {
            rel.as_str()
        } else if let Some(r) = rel.strip_prefix(&prefix_slash) {
            r
        } else {
            continue;
        };
        if rest.is_empty() {
            continue;
        }
        if let Some((dir_name, _)) = rest.split_once('/') {
            let key = dir_name.to_lowercase();
            let item = dirs.entry(key).or_insert_with(|| ZipItem { name: dir_name.to_string(), inner: inner_join(&prefix, dir_name), dir: true, size: 0, compressed: 0, modified: 0 });
            item.size = item.size.saturating_add(entry.size);
            item.modified = item.modified.max(entry.modified);
        } else if entry.dir {
            let key = rest.to_lowercase();
            let item = dirs.entry(key).or_insert_with(|| ZipItem { name: rest.to_string(), inner: inner_join(&prefix, rest), dir: true, size: 0, compressed: 0, modified: 0 });
            item.modified = item.modified.max(entry.modified);
        } else {
            let key = rest.to_lowercase();
            files.insert(key, ZipItem { name: rest.to_string(), inner: inner_join(&prefix, rest), dir: false, size: entry.size, compressed: 0, modified: entry.modified });
        }
    }
    let mut out = Vec::with_capacity(dirs.len() + files.len());
    out.extend(dirs.into_values());
    out.extend(files.into_values());
    out
}

/// List immediate files and subfolders inside a foreign archive (`.7z`, `.rar`, `.tar`, `.gz`, `.xz`, `.zst`, `.bz2`, `.iso`)
/// at directory `inner` (`""` for archive root) via Windows 11's built-in `System32\tar.exe`.
pub fn list_foreign_dir(archive: &Path, inner: &str) -> Result<Vec<ZipItem>, String> {
    let (entries, _) = list_tar_entries(archive)?;
    Ok(items_from_tar_entries(&entries, inner))
}

struct TempDirGuard(PathBuf);
impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct TempFileGuard(PathBuf);
impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn raw_falls_under_target(raw: &str, target: &str) -> bool {
    let norm = raw.replace('\\', "/");
    let mut trimmed = norm.as_str();
    while let Some(rest) = trimmed.strip_prefix("./") {
        trimmed = rest;
    }
    let trimmed = trimmed.trim_end_matches('/');
    trimmed == target || trimmed.starts_with(&format!("{target}/"))
}

fn verify_stage_has_no_symlinks(stage: &Path) -> Result<(), String> {
    let mut stack = vec![stage.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(win_path(&dir)) else { continue };
        for entry in rd.flatten() {
            let p = entry.path();
            let meta = std::fs::symlink_metadata(win_path(&p)).map_err(text)?;
            if meta.file_type().is_symlink() {
                return Err(tr("Archive contains an unsafe link").into());
            }
            if meta.is_dir() {
                stack.push(p);
            }
        }
    }
    Ok(())
}

/// Extract selected inner files/folders from a foreign archive into `into` via `System32\tar.exe`
/// (stdin file handle + `--null -T` list of explicit regular files only, zero filename/flag injection,
/// strict pre-flight & post-extract path and symlink verification).
pub fn extract_foreign_selected(archive: &Path, entries: &[String], into: &Path) -> Result<Vec<PathBuf>, String> {
    let targets: Vec<String> = entries.iter().map(|s| norm_inner(s)).filter(|s| !s.is_empty()).collect();
    if targets.is_empty() {
        return Ok(vec![]);
    }
    let (manifest, verbose_ok) = list_tar_entries(archive)?;
    let mut matched: Vec<(String, String, String, String, bool)> = Vec::new();
    let mut archive_has_unsafe = false;
    let mut total_bytes = 0u64;

    for entry in &manifest {
        let rel_opt = safe_tar_entry_norm(&entry.raw_name);
        let is_unsafe_path = rel_opt.is_none();
        if entry.symlink || is_unsafe_path {
            archive_has_unsafe = true;
            for t in &targets {
                let under_target = match &rel_opt {
                    Some(rel) => rel == t || rel.starts_with(&format!("{t}/")),
                    None => raw_falls_under_target(&entry.raw_name, t),
                };
                if under_target {
                    return Err(if entry.symlink { tr("Archive contains an unsafe link") } else { tr("Archive contains an unsafe path") }.into());
                }
            }
            continue;
        }
        let Some(rel) = rel_opt else { continue };
        for t in &targets {
            let hit = rel == *t || rel.starts_with(&format!("{t}/"));
            if hit {
                total_bytes = total_bytes.saturating_add(entry.size);
                if total_bytes > MAX_BYTES {
                    return Err(tr("Archive is too large").into());
                }
                let strip = inner_parent(t).unwrap_or_default();
                let sub = if strip.is_empty() { rel.clone() } else { rel.strip_prefix(&format!("{strip}/")).unwrap_or(&rel).to_string() };
                let top = sub.split('/').next().unwrap_or(&sub).to_string();
                matched.push((entry.raw_name.clone(), rel, sub, top, entry.dir));
                break;
            }
        }
    }
    if matched.is_empty() {
        return Err(tr("Item not found in archive").into());
    }

    // `bsdtar -T` treats `*`, `?`, `[` as glob wildcards; refuse extraction if any selected file
    // contains glob characters in an archive that has unsafe entries or lacked verbose mode metadata.
    let file_entries: Vec<&(String, String, String, String, bool)> = matched.iter().filter(|m| !m.4).collect();
    let has_glob_file = file_entries.iter().any(|(raw, _, _, _, _)| raw.contains(['*', '?', '[']));
    if has_glob_file && (archive_has_unsafe || !verbose_ok) {
        return Err(tr("Archive contains an unsafe path").into());
    }

    let into_w = win_path(into);
    std::fs::create_dir_all(&into_w).map_err(text)?;
    let root = std::fs::canonicalize(&into_w).map_err(text)?;

    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let stage = into.join(format!(".sheen-tar-stage-{}-{seq}", std::process::id()));
    let stage_w = win_path(&stage);
    std::fs::create_dir_all(&stage_w).map_err(text)?;
    let _stage_guard = TempDirGuard(stage_w.clone());

    // Pass ONLY explicit non-directory regular file entries to `--null -T` so `bsdtar` never
    // recursively extracts directory patterns; matched directories are created directly in Rust.
    if !file_entries.is_empty() {
        let list_path = into.join(format!(".sheen-tar-list-{}-{seq}.bin", std::process::id()));
        let list_w = win_path(&list_path);
        let mut list_bytes = Vec::new();
        for (raw_name, _, _, _, _) in &file_entries {
            if raw_name.contains('\0') {
                return Err(tr("Archive contains an unsafe path").into());
            }
            list_bytes.extend_from_slice(raw_name.as_bytes());
            list_bytes.push(0);
        }
        std::fs::write(&list_w, &list_bytes).map_err(text)?;
        let _list_guard = TempFileGuard(list_w.clone());

        let arch_w = win_path(archive);
        let file = File::open(&arch_w).map_err(text)?;
        let out =
            tar_command().args(["-xf", "-", "-C"]).arg(&stage).args(["--null", "-T"]).arg(&list_path).stdin(Stdio::from(file)).stdout(Stdio::piped()).stderr(Stdio::piped()).output().map_err(text)?;
        if !out.status.success() {
            let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(if msg.is_empty() { tr("Failed to extract archive").into() } else { msg });
        }
        verify_stage_has_no_symlinks(&stage)?;
    }

    let stage_canon = std::fs::canonicalize(&stage_w).map_err(text)?;
    let mut made_top: Vec<PathBuf> = Vec::new();
    let mut seen_top: HashSet<String> = HashSet::new();
    let mut copied_bytes = 0u64;

    for (_, rel, sub, top, is_dir) in &matched {
        let dst_path = into.join(sub);
        let dst_w = win_path(&dst_path);
        if *is_dir {
            std::fs::create_dir_all(&dst_w).map_err(text)?;
            let canon = std::fs::canonicalize(&dst_w).map_err(text)?;
            if !canon.starts_with(&root) {
                return Err(tr("Archive contains an unsafe path").into());
            }
        } else {
            let src_path = stage.join(rel);
            let src_w = win_path(&src_path);
            let Ok(meta) = std::fs::symlink_metadata(&src_w) else { continue };
            if meta.file_type().is_symlink() {
                return Err(tr("Archive contains an unsafe link").into());
            }
            let src_canon = std::fs::canonicalize(&src_w).map_err(text)?;
            if !src_canon.starts_with(&stage_canon) {
                return Err(tr("Archive contains an unsafe path").into());
            }
            if meta.is_dir() {
                std::fs::create_dir_all(&dst_w).map_err(text)?;
                let canon = std::fs::canonicalize(&dst_w).map_err(text)?;
                if !canon.starts_with(&root) {
                    return Err(tr("Archive contains an unsafe path").into());
                }
            } else {
                copied_bytes = copied_bytes.saturating_add(meta.len());
                if copied_bytes > MAX_BYTES {
                    return Err(tr("Archive is too large").into());
                }
                if let Some(parent) = dst_path.parent() {
                    let parent_w = win_path(parent);
                    std::fs::create_dir_all(&parent_w).map_err(text)?;
                    let canon = std::fs::canonicalize(&parent_w).map_err(text)?;
                    if !canon.starts_with(&root) {
                        return Err(tr("Archive contains an unsafe path").into());
                    }
                }
                if let Ok(dst_meta) = std::fs::symlink_metadata(&dst_w) {
                    if dst_meta.file_type().is_symlink() {
                        return Err(tr("Destination path is an unsafe link").into());
                    }
                    if dst_meta.is_file() {
                        let _ = std::fs::remove_file(&dst_w);
                    }
                }
                std::fs::rename(&src_w, &dst_w).map_err(text)?;
            }
        }
        if seen_top.insert(top.to_lowercase()) {
            made_top.push(into.join(top));
        }
    }
    Ok(made_top)
}

/// Detect whether a `.zip` archive has any encrypted entry (ZIP general-purpose bit 0 set).
/// Inspects the ZIP Central Directory (including ZIP64) without decoding compressed payloads.
pub fn is_encrypted_zip(archive: &Path) -> bool {
    let Ok(mut f) = File::open(win_path(archive)) else { return false };
    let Ok(file_len) = f.metadata().map(|m| m.len()) else { return false };
    if file_len < 22 {
        return false;
    }

    // Locate End of Central Directory (EOCD) in the last 65,557 bytes.
    let tail_len = file_len.min(65_557) as usize;
    let tail_start = file_len - tail_len as u64;
    let mut tail = vec![0u8; tail_len];
    if f.seek(SeekFrom::Start(tail_start)).is_err() || f.read_exact(&mut tail).is_err() {
        return false;
    }
    let mut eocd_rel = None;
    for i in (0..=tail_len.saturating_sub(22)).rev() {
        if &tail[i..i + 4] == b"PK\x05\x06" {
            let comment_len = u16::from_le_bytes([tail[i + 20], tail[i + 21]]) as usize;
            if i + 22 + comment_len == tail_len {
                eocd_rel = Some(i);
                break;
            }
        }
    }
    let Some(eocd_i) = eocd_rel else {
        // Fallback: check minimal local file header at byte 0.
        let mut lfh = [0u8; 8];
        if f.seek(SeekFrom::Start(0)).is_ok() && f.read_exact(&mut lfh).is_ok() && &lfh[0..4] == b"PK\x03\x04" {
            let flags = u16::from_le_bytes([lfh[6], lfh[7]]);
            return (flags & 0x0001) != 0;
        }
        return false;
    };

    let mut cd_size = u32::from_le_bytes([tail[eocd_i + 12], tail[eocd_i + 13], tail[eocd_i + 14], tail[eocd_i + 15]]) as u64;
    let mut cd_offset = u32::from_le_bytes([tail[eocd_i + 16], tail[eocd_i + 17], tail[eocd_i + 18], tail[eocd_i + 19]]) as u64;

    // Handle ZIP64 EOCD Locator + ZIP64 EOCD Record when 32-bit fields saturate.
    if (cd_offset == 0xFFFF_FFFF || cd_size == 0xFFFF_FFFF) && eocd_i >= 20 && &tail[eocd_i - 20..eocd_i - 16] == b"PK\x06\x07" {
        let z64_off = u64::from_le_bytes(tail[eocd_i - 12..eocd_i - 4].try_into().unwrap_or([0; 8]));
        let mut z64 = [0u8; 56];
        if z64_off <= file_len.saturating_sub(56) && f.seek(SeekFrom::Start(z64_off)).is_ok() && f.read_exact(&mut z64).is_ok() && &z64[0..4] == b"PK\x06\x06" {
            cd_size = u64::from_le_bytes(z64[40..48].try_into().unwrap_or([0; 8]));
            cd_offset = u64::from_le_bytes(z64[48..56].try_into().unwrap_or([0; 8]));
        }
    }

    if cd_offset >= file_len || cd_size > file_len - cd_offset {
        return false;
    }
    if f.seek(SeekFrom::Start(cd_offset)).is_err() {
        return false;
    }
    let mut reader = BufReader::new(f);
    let mut read_so_far = 0u64;
    let mut seen = 0usize;
    let mut hdr = [0u8; 46];
    while read_so_far + 46 <= cd_size && seen < MAX_ENTRIES {
        if reader.read_exact(&mut hdr).is_err() || &hdr[0..4] != b"PK\x01\x02" {
            break;
        }
        let flags = u16::from_le_bytes([hdr[8], hdr[9]]);
        if (flags & 0x0001) != 0 {
            return true;
        }
        let name_len = u16::from_le_bytes([hdr[28], hdr[29]]) as u64;
        let extra_len = u16::from_le_bytes([hdr[30], hdr[31]]) as u64;
        let comment_len = u16::from_le_bytes([hdr[32], hdr[33]]) as u64;
        let skip = name_len + extra_len + comment_len;
        let step = 46 + skip;
        if read_so_far + step > cd_size {
            break;
        }
        if skip > 0 && reader.seek(SeekFrom::Current(skip as i64)).is_err() {
            break;
        }
        read_so_far += step;
        seen += 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn there_and_back() {
        let d = std::env::temp_dir().join(format!("sheen-pack-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("in/sub ż/empty")).unwrap();
        fs::write(d.join("in/one 日本.txt"), "first ".repeat(5000)).unwrap();
        fs::write(d.join("in/sub ż/p.jpg"), [7u8; 900]).unwrap();
        fs::write(d.join("lone.txt"), "").unwrap();
        let z = d.join("in/out.zip");
        pack(&[d.join("in"), d.join("lone.txt")], &z).unwrap();
        assert!(fs::metadata(&z).unwrap().len() < 3000);
        assert!(pack(&[d.join("in")], &z).is_err(), "never over something that is there");
        unpack(
            &fs::read(&z)
                .map(|b| {
                    fs::write(d.join("copy.zip"), b).unwrap();
                    d.join("copy.zip")
                })
                .unwrap(),
            &d.join("back"),
        )
        .unwrap();
        assert_eq!(fs::read_to_string(d.join("back/in/one 日本.txt")).unwrap(), "first ".repeat(5000));
        assert_eq!(fs::read(d.join("back/in/sub ż/p.jpg")).unwrap().len(), 900);
        assert!(d.join("back/in/sub ż/empty").is_dir() && d.join("back/lone.txt").is_file());
        assert!(!d.join("back/in/out.zip").exists(), "an archive does not hold itself");
        assert!(pack(&[d.join("gone")], &d.join("x.zip")).is_err() && !d.join("x.zip").exists());
        assert!(unpack(&d.join("lone.txt"), &d.join("no")).is_err());
        fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn names_that_lead_out_are_refused() {
        let d = std::env::temp_dir().join(format!("sheen-slip-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let mut z = ZipWriter::new(File::create(d.join("bad.zip")).unwrap());
        z.start_file("../../evil.txt", SimpleFileOptions::default().compression_method(CompressionMethod::Stored)).unwrap();
        std::io::Write::write_all(&mut z, b"x").unwrap();
        z.finish().unwrap();
        let _ = unpack(&d.join("bad.zip"), &d.join("a/b"));
        assert!(!d.join("evil.txt").exists() && !d.join("a/evil.txt").exists());
        fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn self_exclusion_ignores_path_casing_and_bombs_are_refused() {
        let d = std::env::temp_dir().join(format!("sheen-pack-safe-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("in")).unwrap();
        fs::write(d.join("in/ok.txt"), b"hello").unwrap();
        let z_upper = d.join("in/OUT.ZIP");
        pack(&[d.join("in")], &z_upper).unwrap();
        unpack(&z_upper, &d.join("out")).unwrap();
        assert!(d.join("out/in/ok.txt").is_file());
        assert!(!d.join("out/in/out.zip").exists() && !d.join("out/in/OUT.ZIP").exists());

        // Oversized uncompressed payload rejected even if compressed small.
        let bomb = d.join("bomb.zip");
        {
            let mut z = ZipWriter::new(File::create(&bomb).unwrap());
            z.start_file("big.txt", SimpleFileOptions::default().compression_method(CompressionMethod::Deflated)).unwrap();
            std::io::Write::write_all(&mut z, &vec![b'A'; 4096]).unwrap();
            z.finish().unwrap();
        }
        assert!(unpack_limited(&bomb, &d.join("boom"), 100, 1024, &mut |_, _, _| {}, &|| false).is_err());
        assert!(unpack_limited(&bomb, &d.join("many"), 0, 1 << 20, &mut |_, _, _| {}, &|| false).is_err());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn browse_search_preview_selective_extract_and_atomic_edit() {
        let d = std::env::temp_dir().join(format!("sheen-pack-mgr-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("src/nested")).unwrap();
        fs::write(d.join("src/readme.txt"), "hello built-in zip manager").unwrap();
        fs::write(d.join("src/nested/code.rs"), "fn main() {}\n").unwrap();
        let z = d.join("demo.zip");
        pack(&[d.join("src")], &z).unwrap();

        // Path resolution (both root and inner folder via Explorer path or `::`).
        let z_str = z.to_string_lossy().into_owned();
        assert_eq!(split_archive_path(&z_str), Some((z_str.clone(), String::new())));
        assert_eq!(split_archive_path(&format!("{z_str}\\src\\nested")), Some((z_str.clone(), "src/nested".into())));
        assert_eq!(split_archive_path(&entry_path(&z_str, "src/nested")), Some((z_str.clone(), "src/nested".into())));

        // Listing root and nested directory.
        let root_items = list_dir(&z, "").unwrap();
        assert_eq!(root_items.len(), 1);
        assert!(root_items[0].dir && root_items[0].name == "src");
        let src_items = list_dir(&z, "src").unwrap();
        assert_eq!(src_items.len(), 2);
        assert!(src_items.iter().any(|i| i.dir && i.name == "nested"));
        assert!(src_items.iter().any(|i| !i.dir && i.name == "readme.txt" && i.size == 26));

        // Search inside archive.
        let hits = search(&z, "", "code").unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].inner, "src/nested/code.rs");

        // In-memory preview & single-file extract.
        let bytes = read_preview(&z, "src/readme.txt", 1024).unwrap();
        assert_eq!(String::from_utf8(bytes).unwrap(), "hello built-in zip manager");
        let opened = extract_one(&z, "src/nested/code.rs", &d.join("tmp_open")).unwrap();
        assert_eq!(fs::read_to_string(opened).unwrap(), "fn main() {}\n");

        // Add file, create folder, rename subtree, delete file, selective extract.
        fs::write(d.join("extra.txt"), "added later").unwrap();
        let added = add_entries_with(&z, "src", &[d.join("extra.txt")], |_, _, _| {}, || false).unwrap();
        assert_eq!(added, vec!["src/extra.txt"]);
        let new_dir = create_dir_entry(&z, "src", "New folder").unwrap();
        assert_eq!(new_dir, "src/New folder");
        let renamed_dir = rename_entry_with(&z, "src/nested", "renamed_dir").unwrap();
        assert_eq!(renamed_dir, "src/renamed_dir");
        assert!(list_dir(&z, "src/renamed_dir").unwrap().iter().any(|i| i.name == "code.rs"));

        delete_entries_with(&z, &["src/extra.txt".into()], |_, _, _| {}, || false).unwrap();
        assert!(!list_dir(&z, "src").unwrap().iter().any(|i| i.name == "extra.txt"));

        let extracted = extract_selected_with(&z, &["src/renamed_dir".into()], &d.join("partial"), |_, _, _| {}, || false).unwrap();
        assert_eq!(extracted.len(), 1);
        assert_eq!(fs::read_to_string(d.join("partial/renamed_dir/code.rs")).unwrap(), "fn main() {}\n");

        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn archive_extensions_and_writability() {
        for ext in ["zip", "7z", "rar", "tar", "gz", "tgz", "xz", "zst", "bz2", "iso"] {
            let name = format!("C:\\tmp\\bundle.{ext}");
            assert!(is_archive_ext(&name), "expected archive ext for {name}");
            assert_eq!(is_writable_archive(&name), ext == "zip");
            assert_eq!(parse_entry_path(&format!("{name}::dir/file.txt")), Some((name.as_str(), "dir/file.txt")));
        }
        assert!(is_archive_ext("archive.TAR.GZ"));
        assert!(!is_writable_archive("archive.tar.gz"));
        assert!(!is_archive_ext("readme.txt"));
        assert_eq!(parse_entry_path("C:\\tmp\\readme.txt::a"), None);
    }

    #[test]
    fn tar_verbose_line_parser_handles_bsd_gnu_spaces_and_unsafe_links() {
        let bsd_dir = parse_tar_verbose_line("drwxrwxrwx  0 0      0           0 Dec 28 14:26 sub/").unwrap();
        assert!(bsd_dir.dir && !bsd_dir.symlink && bsd_dir.raw_name == "sub/");

        let bsd_file = parse_tar_verbose_line("-rw-rw-rw-  0 0      0        1024 Jan  5  2024 sub/hello world.txt").unwrap();
        assert!(!bsd_file.dir && !bsd_file.symlink && bsd_file.size == 1024 && bsd_file.raw_name == "sub/hello world.txt");
        assert_eq!(bsd_file.modified, civil_to_unix(2024, 1, 5, 0, 0, 0));

        let gnu_file = parse_tar_verbose_line("-rw-r--r-- alice/staff   4096 2025-07-04 09:30 dir/my report.pdf").unwrap();
        assert!(!gnu_file.dir && !gnu_file.symlink && gnu_file.size == 4096 && gnu_file.raw_name == "dir/my report.pdf");
        assert_eq!(gnu_file.modified, civil_to_unix(2025, 7, 4, 9, 30, 0));

        let link = parse_tar_verbose_line("lrwxrwxrwx  0 0      0           0 Dec 28 14:26 evil -> /etc/passwd").unwrap();
        assert!(link.symlink && link.raw_name == "evil");

        let hard = parse_tar_verbose_line("hrw-r--r--  0 0      0           0 Dec 28 14:26 nested/hard link to ../../outside").unwrap();
        assert!(hard.symlink && hard.raw_name == "nested/hard");

        // Safe path normalization rejects traversal, absolute roots, and drive prefixes.
        assert_eq!(safe_tar_entry_norm("./sub/ok.txt"), Some("sub/ok.txt".into()));
        assert_eq!(safe_tar_entry_norm("../evil.txt"), None);
        assert_eq!(safe_tar_entry_norm("sub/../../evil.txt"), None);
        assert_eq!(safe_tar_entry_norm("/etc/passwd"), None);
        assert_eq!(safe_tar_entry_norm("C:\\Windows\\win.ini"), None);

        // Directory grouping skips symlinks and unsafe entries.
        let grouped = items_from_tar_entries(&[bsd_dir, bsd_file, link, TarEntry { raw_name: "../escape.txt".into(), dir: false, symlink: false, size: 9, modified: 0 }], "");
        assert_eq!(grouped.len(), 1);
        assert!(grouped[0].dir && grouped[0].name == "sub" && grouped[0].size == 1024);
    }

    #[test]
    fn foreign_tar_listing_split_and_selective_extract() {
        let d = std::env::temp_dir().join(format!("sheen-tar-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("src/nested")).unwrap();
        fs::write(d.join("src/hello world.txt"), "foreign archive payload").unwrap();
        fs::write(d.join("src/nested/data.json"), "{\"ok\":true}").unwrap();

        let tar_path = d.join("sample.tar");
        let status = tar_command().args(["-cf"]).arg(&tar_path).arg("-C").arg(d.join("src")).args(["hello world.txt", "nested"]).status();
        let Ok(st) = status else {
            let _ = fs::remove_dir_all(&d);
            return;
        };
        assert!(st.success(), "tar -cf failed");

        let tar_str = tar_path.to_string_lossy().into_owned();
        assert_eq!(split_archive_path(&tar_str), Some((tar_str.clone(), String::new())));
        assert_eq!(split_any_archive_path(&format!("{tar_str}\\nested")), Some((tar_str.clone(), "nested".into())));

        let root_items = list_foreign_dir(&tar_path, "").unwrap();
        assert!(root_items.iter().any(|i| i.dir && i.name == "nested"));
        assert!(root_items.iter().any(|i| !i.dir && i.name == "hello world.txt" && i.size == 23));

        let nested_items = list_foreign_dir(&tar_path, "nested").unwrap();
        assert_eq!(nested_items.len(), 1);
        assert_eq!(nested_items[0].name, "data.json");

        let extracted = extract_foreign_selected(&tar_path, &["nested".into(), "hello world.txt".into()], &d.join("out")).unwrap();
        assert_eq!(extracted.len(), 2);
        assert_eq!(fs::read_to_string(d.join("out/hello world.txt")).unwrap(), "foreign archive payload");
        assert_eq!(fs::read_to_string(d.join("out/nested/data.json")).unwrap(), "{\"ok\":true}");

        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn encrypted_zip_detection_flags_bit_zero() {
        let d = std::env::temp_dir().join(format!("sheen-enc-zip-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let plain = d.join("plain.zip");
        {
            let mut z = ZipWriter::new(File::create(&plain).unwrap());
            z.start_file("secret.txt", SimpleFileOptions::default().compression_method(CompressionMethod::Stored)).unwrap();
            std::io::Write::write_all(&mut z, b"plaintext").unwrap();
            z.finish().unwrap();
        }
        assert!(!is_encrypted_zip(&plain));

        // Flip general-purpose bit 0 in Central Directory header (PK\x01\x02 + 8).
        let mut bytes = fs::read(&plain).unwrap();
        let cd_pos = bytes.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
        bytes[cd_pos + 8] |= 0x01;
        let enc = d.join("encrypted.zip");
        fs::write(&enc, &bytes).unwrap();
        assert!(is_encrypted_zip(&enc));

        // Non-ZIP files return false cleanly.
        let txt = d.join("notes.txt");
        fs::write(&txt, b"not a zip file").unwrap();
        assert!(!is_encrypted_zip(&txt));
        assert!(!is_encrypted_zip(&d.join("missing.zip")));

        fs::remove_dir_all(&d).unwrap();
    }

    fn push_ustar_entry(buf: &mut Vec<u8>, name: &str, typeflag: u8, linkname: &str, data: &[u8]) {
        let mut hdr = [0u8; 512];
        let nb = name.as_bytes();
        hdr[..nb.len()].copy_from_slice(nb);
        hdr[100..108].copy_from_slice(b"0000755\0");
        hdr[108..116].copy_from_slice(b"0000000\0");
        hdr[116..124].copy_from_slice(b"0000000\0");
        let sz = format!("{:011o}\0", data.len());
        hdr[124..136].copy_from_slice(sz.as_bytes());
        hdr[136..148].copy_from_slice(b"14700000000\0");
        hdr[148..156].fill(b' ');
        hdr[156] = typeflag;
        let lb = linkname.as_bytes();
        hdr[157..157 + lb.len()].copy_from_slice(lb);
        hdr[257..263].copy_from_slice(b"ustar\0");
        hdr[263..265].copy_from_slice(b"00");
        let csum: u32 = hdr.iter().map(|&b| b as u32).sum();
        let cs = format!("{csum:06o}\0 ");
        hdr[148..156].copy_from_slice(cs.as_bytes());
        buf.extend_from_slice(&hdr);
        if !data.is_empty() {
            buf.extend_from_slice(data);
            let pad = (512 - (data.len() % 512)) % 512;
            buf.resize(buf.len() + pad, 0);
        }
    }

    #[test]
    fn foreign_tar_rejects_dir_containing_escaping_symlink() {
        let d = std::env::temp_dir().join(format!("sheen-tar-symlink-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();

        let mut tar_bytes = Vec::new();
        push_ustar_entry(&mut tar_bytes, "nested/", b'5', "", b"");
        push_ustar_entry(&mut tar_bytes, "nested/ok.txt", b'0', "", b"safe content");
        push_ustar_entry(&mut tar_bytes, "nested/evil", b'2', "../../outside", b"");
        tar_bytes.resize(tar_bytes.len() + 1024, 0);
        let tar_path = d.join("with_symlink.tar");
        fs::write(&tar_path, &tar_bytes).unwrap();

        // Listing skips the symlink cleanly.
        let items = list_foreign_dir(&tar_path, "nested").unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].name, "ok.txt");

        // Extracting the whole `nested` directory MUST reject because `nested/evil -> ../../outside` is under `nested`.
        let out_dir = d.join("out_bad");
        let err = extract_foreign_selected(&tar_path, &["nested".into()], &out_dir).unwrap_err();
        assert!(err.contains("unsafe link"), "expected unsafe link error, got: {err}");
        assert!(!out_dir.join("nested/evil").exists());

        // Extracting ONLY the safe sibling file `nested/ok.txt` succeeds without touching the symlink.
        let out_ok = d.join("out_ok");
        let made = extract_foreign_selected(&tar_path, &["nested/ok.txt".into()], &out_ok).unwrap();
        assert_eq!(made, vec![out_ok.join("ok.txt")]);
        assert_eq!(fs::read_to_string(out_ok.join("ok.txt")).unwrap(), "safe content");
        assert!(!out_ok.join("evil").exists());

        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn rename_entry_with_handles_unicode_case_expansion_without_panicking() {
        let d = std::env::temp_dir().join(format!("sheen-zip-unicode-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let z = d.join("u.zip");
        {
            let mut zw = ZipWriter::new(File::create(&z).unwrap());
            let o = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            // U+212A KELVIN SIGN ('K') is 3 bytes in UTF-8, while lowercase 'k' is 1 byte.
            zw.add_directory("\u{212A}/", o).unwrap();
            zw.start_file("\u{212A}/child.txt", o).unwrap();
            std::io::Write::write_all(&mut zw, b"hi").unwrap();
            zw.finish().unwrap();
        }
        let renamed = rename_entry_with(&z, "k", "renamed").unwrap();
        assert_eq!(renamed, "renamed");
        let items = list_dir(&z, "renamed").unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].name, "child.txt");
        fs::remove_dir_all(&d).unwrap();
    }
}
