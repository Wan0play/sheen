//! ZIP files, made and taken apart here: the one tool Windows brings along stumbles over names it has no letters for.
use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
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

/// Whether a filename or path has the `.zip` extension.
pub fn is_zip_ext(name: &str) -> bool {
    crate::text::ext_of(crate::text::name_of(name)) == "zip"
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

/// Split an encoded virtual archive path or target (`C:\dir\a.zip::sub/file.txt` or `C:\dir\a.zip::`) into `(archive, inner)`.
pub fn parse_entry_path(path: &str) -> Option<(&str, &str)> {
    let (arch, inner) = path.split_once(ARCHIVE_SEP)?;
    is_zip_ext(arch).then_some((arch, inner))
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
/// points to an existing `.zip` file or a subfolder inside one (e.g. `C:\a\b.zip` or `C:\a\b.zip\sub`).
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
    let lower = disp.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut start = 0usize;
    while let Some(rel) = lower[start..].find(".zip") {
        let end = start + rel + 4;
        let boundary = end == bytes.len() || matches!(bytes[end], b'\\' | b'/');
        if boundary {
            let candidate = &disp[..end];
            if Path::new(&win_path(Path::new(candidate))).is_file() {
                let rest = if end < disp.len() { &disp[end + 1..] } else { "" };
                return Some((candidate.to_string(), norm_inner(rest)));
            }
        }
        start = end;
    }
    None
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
        return Err("Archive has too many items".into());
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
        return Err("Archive has too many items".into());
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
    let idx = find_entry_index(&mut z, &target)?.ok_or_else(|| "Item not found in archive".to_string())?;
    let entry = z.by_index(idx).map_err(text)?;
    if entry.is_dir() || entry.is_symlink() {
        return Err("Cannot preview this entry".into());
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
    let idx = find_entry_index(&mut z, &target)?.ok_or_else(|| "Item not found in archive".to_string())?;
    let mut entry = z.by_index(idx).map_err(text)?;
    let Some(rel) = entry.enclosed_name() else {
        return Err("Archive contains an unsafe path".into());
    };
    if entry.is_dir() || entry.is_symlink() {
        return Err("Cannot open this entry".into());
    }
    if entry.size() > MAX_BYTES {
        return Err("Archive is too large".into());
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
            return Err("Archive contains an unsafe path".into());
        }
    }
    let mut out = BufWriter::new(File::create(&out_w).map_err(text)?);
    let copied = std::io::copy(&mut (&mut entry).take(MAX_BYTES + 1), &mut out).map_err(text)?;
    if copied > MAX_BYTES {
        let _ = std::fs::remove_file(&out_w);
        return Err("Archive is too large".into());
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
        return Err("Archive has too many items".into());
    }
    std::fs::create_dir_all(&into_w).map_err(text)?;
    let root = std::fs::canonicalize(&into_w).map_err(text)?;
    let mut matched: Vec<(usize, PathBuf, String)> = Vec::new();
    for i in 0..z.len() {
        let entry = z.by_index(i).map_err(text)?;
        if entry.is_symlink() {
            return Err("Archive contains an unsafe link".into());
        }
        let Some(rel_path) = entry.enclosed_name() else {
            return Err("Archive contains an unsafe path".into());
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
                return Err("Archive contains an unsafe path".into());
            }
        } else {
            let left = MAX_BYTES.saturating_sub(total_bytes);
            if entry.size() > left {
                return Err("Archive is too large".into());
            }
            if let Some(parent) = out_path.parent() {
                let parent_w = win_path(parent);
                std::fs::create_dir_all(&parent_w).map_err(text)?;
                let canon = std::fs::canonicalize(&parent_w).map_err(text)?;
                if !canon.starts_with(&root) {
                    return Err("Archive contains an unsafe path".into());
                }
            }
            let mut out = BufWriter::new(File::create(&out_w).map_err(text)?);
            let copied = std::io::copy(&mut (&mut entry).take(left + 1), &mut out).map_err(text)?;
            if copied > left {
                return Err("Archive is too large".into());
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
            return Err("Archive has too many items".into());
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
        let name = p.file_name().ok_or("This cannot be compressed")?.to_string_lossy().into_owned();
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
            let name = p.file_name().ok_or("This cannot be compressed")?.to_string_lossy().into_owned();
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
        return Err("Nothing to rename".into());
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
                return Err("An item with that name already exists".into());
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
                    let suffix = &rel[old.len()..];
                    let renamed = if is_dir { format!("{new_inner}{suffix}/") } else { format!("{new_inner}{suffix}") };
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
            let name = p.file_name().ok_or("This cannot be compressed")?.to_string_lossy().into_owned();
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
        return Err("Archive has too many items".into());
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
            return Err("Archive contains an unsafe path".into());
        };
        if entry.is_symlink() {
            return Err("Archive contains an unsafe link".into());
        }
        let rel_str = rel.to_string_lossy().into_owned();
        progress(i as u64, count, &rel_str);
        let out_path = win_path(&into.join(&rel));
        if entry.is_dir() {
            std::fs::create_dir_all(&out_path).map_err(text)?;
            let canon = std::fs::canonicalize(&out_path).map_err(text)?;
            if !canon.starts_with(&root) {
                return Err("Archive contains an unsafe path".into());
            }
        } else {
            let left = max_bytes.saturating_sub(total);
            if entry.size() > left {
                return Err("Archive is too large".into());
            }
            if let Some(parent) = out_path.parent() {
                let parent_w = win_path(parent);
                std::fs::create_dir_all(&parent_w).map_err(text)?;
                let canon = std::fs::canonicalize(&parent_w).map_err(text)?;
                if !canon.starts_with(&root) {
                    return Err("Archive contains an unsafe path".into());
                }
            }
            let mut out = BufWriter::new(File::create(&out_path).map_err(text)?);
            let copied = std::io::copy(&mut (&mut entry).take(left + 1), &mut out).map_err(text)?;
            if copied > left {
                return Err("Archive is too large".into());
            }
            total += copied;
        }
    }
    progress(count, count, "");
    Ok(())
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
}
