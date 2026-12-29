//! Squarified treemap storage layout and 3-stage duplicate file finder.
use sheen_shapes::{rect, Rect};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FileBucket {
    Video,
    Archives,
    Code,
    Images,
    Audio,
    Apps,
    Other,
}

/// Classify a file extension (with or without leading `.`, case-insensitive) into a storage color bucket.
pub fn bucket_of(ext: &str) -> FileBucket {
    match ext.trim().trim_start_matches('.').to_ascii_lowercase().as_str() {
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "wmv" | "m4v" | "flv" | "m2ts" | "mpg" | "mpeg" | "3gp" | "mxf" => FileBucket::Video,
        "zip" | "7z" | "rar" | "tar" | "gz" | "tgz" | "xz" | "zst" | "bz2" | "iso" | "cab" | "wim" | "dmg" | "lz4" | "lzma" => FileBucket::Archives,
        "rs" | "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "py" | "pyw" | "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "cs" | "java" | "kt" | "kts" | "go" | "rb" | "php" | "swift" | "zig" | "lua"
        | "sh" | "bash" | "zsh" | "ps1" | "psm1" | "bat" | "cmd" | "sql" | "html" | "htm" | "css" | "scss" | "less" | "xml" | "json" | "jsonc" | "toml" | "yaml" | "yml" | "md" | "mdx" | "ini"
        | "cfg" | "conf" | "vue" | "svelte" | "wgsl" | "hlsl" | "glsl" => FileBucket::Code,
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "ico" | "svg" | "heic" | "heif" | "avif" | "tif" | "tiff" | "jxl" | "psd" | "ai" | "eps" | "raw" | "dng" | "cr2" | "nef" | "arw" | "tga"
        | "dds" | "exr" | "hdr" => FileBucket::Images,
        "mp3" | "flac" | "wav" | "ogg" | "opus" | "aac" | "m4a" | "wma" | "aiff" | "aif" | "alac" | "mid" | "midi" | "ape" | "wv" => FileBucket::Audio,
        "exe" | "msi" | "msix" | "appx" | "dll" | "sys" | "ocx" | "com" | "scr" | "lnk" | "apk" | "deb" | "rpm" | "appimage" | "wasm" | "jar" | "pdb" | "lib" | "so" | "dylib" => FileBucket::Apps,
        _ => FileBucket::Other,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpaceItem {
    pub name: String,
    pub path: String,
    pub size: u64,
    pub dir: bool,
    pub bucket: FileBucket,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TreemapTile {
    pub item_idx: usize,
    pub rect: Rect,
}

fn worst_aspect(row: &[f64], extra: Option<f64>, side: f64) -> f64 {
    if (row.is_empty() && extra.is_none()) || side <= 0.0 {
        return f64::INFINITY;
    }
    let mut sum = 0.0f64;
    let mut r_max = 0.0f64;
    let mut r_min = f64::INFINITY;
    for &v in row.iter().chain(extra.iter()) {
        sum += v;
        r_max = r_max.max(v);
        r_min = r_min.min(v);
    }
    if sum <= 0.0 || r_min <= 0.0 {
        return f64::INFINITY;
    }
    let s2 = side * side;
    let sum2 = sum * sum;
    ((s2 * r_max) / sum2).max(sum2 / (s2 * r_min))
}

/// Bruls-Huizing-van Wijk squarified treemap layout.
/// Produces aspect-ratio-optimal tiles inside `bounds` for all positive-size items.
pub fn squarify(items: &[SpaceItem], bounds: Rect) -> Vec<TreemapTile> {
    if items.is_empty() || !bounds.x.is_finite() || !bounds.y.is_finite() || !bounds.w.is_finite() || !bounds.h.is_finite() || bounds.w <= 0.0 || bounds.h <= 0.0 {
        return Vec::new();
    }

    let mut order: Vec<(usize, f64)> = items.iter().enumerate().filter(|(_, it)| it.size > 0).map(|(i, it)| (i, it.size as f64)).collect();
    if order.is_empty() {
        return Vec::new();
    }
    order.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let total_size: f64 = order.iter().map(|(_, s)| *s).sum();
    if total_size <= 0.0 || !total_size.is_finite() {
        return Vec::new();
    }
    let bx0 = bounds.x as f64;
    let by0 = bounds.y as f64;
    let bx1 = bx0 + bounds.w as f64;
    let by1 = by0 + bounds.h as f64;
    let area_scale = (bounds.w as f64 * bounds.h as f64) / total_size;
    let areas: Vec<f64> = order.iter().map(|(_, s)| s * area_scale).collect();

    let (mut rx, mut ry, mut rw, mut rh) = (bx0, by0, bounds.w as f64, bounds.h as f64);
    let mut out = Vec::with_capacity(order.len());
    let mut cursor = 0usize;
    let mut row_areas: Vec<f64> = Vec::new();
    let mut row_idxs: Vec<usize> = Vec::new();

    while cursor < order.len() {
        let short_side = rw.min(rh);
        if short_side <= 0.0 {
            break;
        }
        row_areas.clear();
        row_idxs.clear();
        row_areas.push(areas[cursor]);
        row_idxs.push(order[cursor].0);
        cursor += 1;

        let mut cur_worst = worst_aspect(&row_areas, None, short_side);
        while cursor < order.len() {
            let cand = areas[cursor];
            let next_worst = worst_aspect(&row_areas, Some(cand), short_side);
            if next_worst <= cur_worst {
                row_areas.push(cand);
                row_idxs.push(order[cursor].0);
                cur_worst = next_worst;
                cursor += 1;
            } else {
                break;
            }
        }

        let row_sum: f64 = row_areas.iter().sum();
        let is_last = cursor >= order.len();

        if rw >= rh {
            // Vertical column strip along the left edge of the remaining rect.
            let strip_w = if is_last { rw } else { (row_sum / rh).clamp(0.0, rw) };
            let x0 = rx.clamp(bx0, bx1);
            let x1 = (rx + strip_w).clamp(x0, bx1);
            let mut cy = ry;
            let n = row_idxs.len();
            for (k, (&item_idx, &a)) in row_idxs.iter().zip(&row_areas).enumerate() {
                let h = if k + 1 == n {
                    (ry + rh - cy).max(0.0)
                } else if row_sum > 0.0 {
                    (rh * (a / row_sum)).clamp(0.0, (ry + rh - cy).max(0.0))
                } else {
                    0.0
                };
                let y0 = cy.clamp(by0, by1);
                let y1 = (cy + h).clamp(y0, by1);
                out.push(TreemapTile { item_idx, rect: clamp_tile(x0, y0, x1, y1, bounds) });
                cy += h;
            }
            rx += strip_w;
            rw = (bx1 - rx).max(0.0);
        } else {
            // Horizontal row strip along the top edge of the remaining rect.
            let strip_h = if is_last { rh } else { (row_sum / rw).clamp(0.0, rh) };
            let y0 = ry.clamp(by0, by1);
            let y1 = (ry + strip_h).clamp(y0, by1);
            let mut cx = rx;
            let n = row_idxs.len();
            for (k, (&item_idx, &a)) in row_idxs.iter().zip(&row_areas).enumerate() {
                let w = if k + 1 == n {
                    (rx + rw - cx).max(0.0)
                } else if row_sum > 0.0 {
                    (rw * (a / row_sum)).clamp(0.0, (rx + rw - cx).max(0.0))
                } else {
                    0.0
                };
                let x0 = cx.clamp(bx0, bx1);
                let x1 = (cx + w).clamp(x0, bx1);
                out.push(TreemapTile { item_idx, rect: clamp_tile(x0, y0, x1, y1, bounds) });
                cx += w;
            }
            ry += strip_h;
            rh = (by1 - ry).max(0.0);
        }
    }
    out
}

fn clamp_tile(x0: f64, y0: f64, x1: f64, y1: f64, bounds: Rect) -> Rect {
    let x = (x0 as f32).clamp(bounds.x, bounds.right());
    let y = (y0 as f32).clamp(bounds.y, bounds.bottom());
    let r = (x1 as f32).clamp(x, bounds.right());
    let b = (y1 as f32).clamp(y, bounds.bottom());
    rect(x, y, (r - x).max(0.0), (b - y).max(0.0))
}

// ---------------------------------------------------------------------------
// 3-Stage Duplicate File Finder (Size -> 4KB head+tail FNV-1a -> Full SHA-256)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DupGroup {
    pub size: u64,
    pub hash: String,
    pub paths: Vec<String>,
}

const FNV_OFFSET: u64 = 0xcbf29ce484222325;
const FNV_PRIME: u64 = 0x00000100000001b3;

fn fnv1a_update(mut hash: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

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

fn head_tail_fingerprint(path: &Path, size: u64) -> Option<u64> {
    let mut f = File::open(win_path(path)).ok()?;
    let mut buf = [0u8; 4096];
    let mut h = fnv1a_update(FNV_OFFSET, &size.to_le_bytes());

    let head_len = size.min(4096) as usize;
    f.read_exact(&mut buf[..head_len]).ok()?;
    h = fnv1a_update(h, &buf[..head_len]);

    if size > 4096 {
        let tail_start = size.saturating_sub(4096);
        let tail_len = (size - tail_start) as usize;
        f.seek(SeekFrom::Start(tail_start)).ok()?;
        f.read_exact(&mut buf[..tail_len]).ok()?;
        h = fnv1a_update(h, &buf[..tail_len]);
    }
    Some(h)
}

/// Pure-Rust FIPS 180-4 streaming SHA-256 (keeps `sheen-apps` 100% OS-independent and testable anywhere).
struct Sha256 {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_bytes: u64,
}

impl Sha256 {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];

    fn new() -> Self {
        Self { state: [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19], buf: [0; 64], buf_len: 0, total_bytes: 0 }
    }

    fn compress(state: &mut [u32; 8], block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for (dst, chunk) in w[..16].iter_mut().zip(block.as_chunks::<4>().0) {
            *dst = u32::from_be_bytes(*chunk);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
        for (&k, &wi) in Self::K.iter().zip(&w) {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = h.wrapping_add(s1).wrapping_add(ch).wrapping_add(k).wrapping_add(wi);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_bytes = self.total_bytes.wrapping_add(data.len() as u64);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                Self::compress(&mut self.state, &block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            Self::compress(&mut self.state, &block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn finalize_hex(mut self) -> String {
        let bit_len = (self.total_bytes as u128).wrapping_mul(8) as u64;
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            self.buf[self.buf_len..64].fill(0);
            let block = self.buf;
            Self::compress(&mut self.state, &block);
            self.buf_len = 0;
        }
        self.buf[self.buf_len..56].fill(0);
        self.buf[56..64].copy_from_slice(&bit_len.to_be_bytes());
        let block = self.buf;
        Self::compress(&mut self.state, &block);

        let mut hex = String::with_capacity(64);
        for word in self.state {
            use std::fmt::Write;
            let _ = write!(&mut hex, "{word:08x}");
        }
        hex
    }
}

fn sha256_file(path: &Path, cancel: &dyn Fn() -> bool) -> Result<Option<String>, String> {
    let Ok(mut f) = File::open(win_path(path)) else { return Ok(None) };
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65_536];
    loop {
        if cancel() {
            return Err("Cancelled".into());
        }
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => hasher.update(&buf[..n]),
            Err(_) => return Ok(None),
        }
    }
    Ok(Some(hasher.finalize_hex()))
}

/// 3-stage duplicate file finder under `root`:
/// 1. Group regular non-empty files (`size >= 1`) by exact byte length (never following symlinks).
/// 2. Narrow same-size candidates via a 4 KB head + 4 KB tail FNV-1a fingerprint.
/// 3. Confirm exact duplicates with streaming SHA-256.
///
/// Whatever `skip` says yes to is left out before anything of it is read.
pub fn find_duplicates_with(root: &Path, mut progress: impl FnMut(u64, u64, &str), cancel: impl Fn() -> bool, skip: impl Fn(&std::fs::Metadata) -> bool) -> Result<Vec<DupGroup>, String> {
    let root_w = win_path(root);
    if !root_w.is_dir() {
        return Err(format!("Folder not found: {}", root.display()));
    }

    // Stage 1: iterative walk + group by byte size >= 1.
    let mut by_size: HashMap<u64, Vec<PathBuf>> = HashMap::new();
    let mut stack = vec![root_w];
    let mut scanned = 0u64;
    while let Some(dir) = stack.pop() {
        if cancel() {
            return Err("Cancelled".into());
        }
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            if cancel() {
                return Err("Cancelled".into());
            }
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            let path = entry.path();
            if ft.is_dir() {
                stack.push(path);
            } else if ft.is_file() {
                let Ok(meta) = entry.metadata() else { continue };
                let size = meta.len();
                scanned += 1;
                if scanned == 1 || scanned.is_multiple_of(64) {
                    let s = path.to_string_lossy();
                    progress(scanned, 0, &s);
                }
                if size >= 1 && !skip(&meta) {
                    by_size.entry(size).or_default().push(path);
                }
            }
        }
    }

    let size_buckets: Vec<(u64, Vec<PathBuf>)> = by_size.into_iter().filter(|(_, v)| v.len() >= 2).collect();
    let stage2_total: u64 = size_buckets.iter().map(|(_, v)| v.len() as u64).sum();
    if stage2_total == 0 {
        progress(scanned, scanned, "");
        return Ok(Vec::new());
    }

    // Stage 2: 4 KB head + 4 KB tail FNV-1a fast fingerprint.
    let mut by_fp: HashMap<(u64, u64), Vec<PathBuf>> = HashMap::new();
    let mut done_s2 = 0u64;
    for (size, paths) in size_buckets {
        for p in paths {
            if cancel() {
                return Err("Cancelled".into());
            }
            done_s2 += 1;
            let s = p.to_string_lossy();
            progress(done_s2, stage2_total, &s);
            if let Some(fp) = head_tail_fingerprint(&p, size) {
                by_fp.entry((size, fp)).or_default().push(p);
            }
        }
    }

    let fp_buckets: Vec<(u64, Vec<PathBuf>)> = by_fp.into_iter().filter(|(_, v)| v.len() >= 2).map(|((sz, _), v)| (sz, v)).collect();
    let stage3_total: u64 = fp_buckets.iter().map(|(_, v)| v.len() as u64).sum();
    if stage3_total == 0 {
        progress(stage2_total, stage2_total, "");
        return Ok(Vec::new());
    }

    // Stage 3: full streaming SHA-256 verification.
    let mut by_sha: HashMap<(u64, String), Vec<String>> = HashMap::new();
    let mut done_s3 = 0u64;
    for (size, paths) in fp_buckets {
        for p in paths {
            if cancel() {
                return Err("Cancelled".into());
            }
            done_s3 += 1;
            let disp = crate::raw::display_path(&p.to_string_lossy());
            progress(done_s3, stage3_total, &disp);
            if let Some(hex) = sha256_file(&p, &cancel)? {
                by_sha.entry((size, hex)).or_default().push(disp);
            }
        }
    }

    let mut groups: Vec<DupGroup> = by_sha
        .into_iter()
        .filter(|(_, paths)| paths.len() >= 2)
        .map(|((size, hash), mut paths)| {
            paths.sort();
            DupGroup { size, hash, paths }
        })
        .collect();

    groups.sort_by(|a, b| {
        let waste_a = a.size.saturating_mul(a.paths.len().saturating_sub(1) as u64);
        let waste_b = b.size.saturating_mul(b.paths.len().saturating_sub(1) as u64);
        waste_b.cmp(&waste_a).then_with(|| b.size.cmp(&a.size)).then_with(|| a.hash.cmp(&b.hash))
    });
    progress(stage3_total, stage3_total, "");
    Ok(groups)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn make_item(i: usize, size: u64) -> SpaceItem {
        SpaceItem { name: format!("item_{i}"), path: format!("C:\\item_{i}"), size, dir: false, bucket: FileBucket::Other }
    }

    #[test]
    fn bucket_classification_covers_categories() {
        assert_eq!(bucket_of("mp4"), FileBucket::Video);
        assert_eq!(bucket_of(".MKV"), FileBucket::Video);
        assert_eq!(bucket_of("tar"), FileBucket::Archives);
        assert_eq!(bucket_of("zst"), FileBucket::Archives);
        assert_eq!(bucket_of("rs"), FileBucket::Code);
        assert_eq!(bucket_of("ts"), FileBucket::Code);
        assert_eq!(bucket_of("png"), FileBucket::Images);
        assert_eq!(bucket_of("flac"), FileBucket::Audio);
        assert_eq!(bucket_of("exe"), FileBucket::Apps);
        assert_eq!(bucket_of("unknown_xyz"), FileBucket::Other);
    }

    #[test]
    fn squarify_handles_edge_cases_and_preserves_bounds_area_and_non_overlap() {
        let bounds = rect(10.0, 20.0, 600.0, 400.0);
        assert!(squarify(&[], bounds).is_empty());
        assert!(squarify(&[make_item(0, 0), make_item(1, 0)], bounds).is_empty());
        assert!(squarify(&[make_item(0, 100)], rect(0.0, 0.0, 0.0, 100.0)).is_empty());
        assert!(squarify(&[make_item(0, 100)], rect(f32::NAN, 0.0, 100.0, 100.0)).is_empty());

        // Single item fills entire bounds.
        let single = squarify(&[make_item(0, 500)], bounds);
        assert_eq!(single.len(), 1);
        assert_eq!(single[0].item_idx, 0);
        assert_eq!(single[0].rect, bounds);

        // 150 items with mixed sizes + zero-size entries.
        let mut items: Vec<SpaceItem> = (0..150).map(|i| make_item(i, if i % 25 == 0 { 0 } else { ((150 - i) as u64).pow(2) * 100 })).collect();
        items.push(make_item(150, 50_000_000));
        let tiles = squarify(&items, bounds);
        let expected_positive = items.iter().filter(|it| it.size > 0).count();
        assert_eq!(tiles.len(), expected_positive);

        let mut total_tile_area = 0.0f64;
        for tile in &tiles {
            let r = tile.rect;
            assert!(r.x.is_finite() && r.y.is_finite() && r.w.is_finite() && r.h.is_finite());
            assert!(r.w >= 0.0 && r.h >= 0.0);
            assert!(r.x >= bounds.x - 1e-3 && r.y >= bounds.y - 1e-3);
            assert!(r.right() <= bounds.right() + 1e-3 && r.bottom() <= bounds.bottom() + 1e-3);
            total_tile_area += r.w as f64 * r.h as f64;
        }
        let bounds_area = bounds.w as f64 * bounds.h as f64;
        assert!((total_tile_area - bounds_area).abs() / bounds_area < 1e-3, "area mismatch: got {total_tile_area} vs {bounds_area}");

        // Check pairwise non-overlap on classic 7-item Bruls-Huizing-van Wijk example [6, 6, 4, 3, 2, 2, 1].
        let classic: Vec<SpaceItem> = [6, 6, 4, 3, 2, 2, 1].into_iter().enumerate().map(|(i, s)| make_item(i, s)).collect();
        let ctiles = squarify(&classic, rect(0.0, 0.0, 600.0, 400.0));
        assert_eq!(ctiles.len(), 7);
        for i in 0..ctiles.len() {
            for j in (i + 1)..ctiles.len() {
                let a = ctiles[i].rect;
                let b = ctiles[j].rect;
                let overlap_x = (a.right().min(b.right()) - a.x.max(b.x)).max(0.0);
                let overlap_y = (a.bottom().min(b.bottom()) - a.y.max(b.y)).max(0.0);
                assert!(overlap_x * overlap_y < 1e-2, "tiles {i} and {j} overlap: {a:?} vs {b:?}");
            }
        }
    }

    #[test]
    fn sha256_matches_nist_vectors() {
        let hash_bytes = |b: &[u8]| {
            let mut h = Sha256::new();
            h.update(b);
            h.finalize_hex()
        };
        assert_eq!(hash_bytes(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(hash_bytes(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(hash_bytes(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"), "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1");
    }

    #[test]
    fn duplicate_finder_distinguishes_middle_differences_and_supports_cancel() {
        let d = std::env::temp_dir().join(format!("sheen-dup-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("sub")).unwrap();

        // Empty files must be ignored.
        fs::write(d.join("empty1.txt"), b"").unwrap();
        fs::write(d.join("empty2.txt"), b"").unwrap();

        // Exact small duplicates.
        fs::write(d.join("dup_a.txt"), b"identical payload").unwrap();
        fs::write(d.join("sub/dup_b.txt"), b"identical payload").unwrap();

        // Same size (16 KB) and IDENTICAL 4KB head + 4KB tail, but different middle bytes!
        // Stage 2 fingerprint collides on purpose; Stage 3 SHA-256 MUST reject false positive.
        let mut big1 = vec![0x55u8; 16_384];
        let mut big2 = vec![0x55u8; 16_384];
        big2[8_192] = 0xAA;
        let big1_copy = big1.clone();
        fs::write(d.join("same_head_tail_1.bin"), &big1).unwrap();
        fs::write(d.join("same_head_tail_2.bin"), &big2).unwrap();
        fs::write(d.join("sub/same_head_tail_copy.bin"), &big1_copy).unwrap();
        // Ensure unique file doesn't match.
        big1[0] = 0x01;
        fs::write(d.join("unique.bin"), &big1).unwrap();

        let mut progress_calls = 0usize;
        let groups = find_duplicates_with(&d, |_, _, _| progress_calls += 1, || false, |_| false).unwrap();
        let small = find_duplicates_with(&d, |_, _, _| {}, || false, |m| m.len() > 1000).unwrap();
        assert_eq!(small.iter().map(|g| g.size).collect::<Vec<_>>(), [17], "what is left out is left out");
        assert!(progress_calls > 0);
        assert_eq!(groups.len(), 2, "expected 2 true dup groups, got {groups:?}");

        // Sorted descending by wasted space: 16 KB pair first, then 17-byte pair.
        assert_eq!(groups[0].size, 16_384);
        assert_eq!(groups[0].paths.len(), 2);
        assert!(groups[0].paths.iter().all(|p| !p.ends_with("same_head_tail_2.bin")));
        assert_eq!(groups[1].size, 17);
        assert_eq!(groups[1].paths.len(), 2);

        // Cancellation returns Err("Cancelled").
        let cancelled = AtomicBool::new(true);
        let res = find_duplicates_with(&d, |_, _, _| {}, || cancelled.load(Ordering::Relaxed), |_| false);
        assert_eq!(res, Err("Cancelled".into()));

        fs::remove_dir_all(&d).unwrap();
    }
}
