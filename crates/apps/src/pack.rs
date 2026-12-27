//! ZIP files, made and taken apart here: the one tool Windows brings along stumbles over names it has no letters for.
use std::fs::File;
use std::io::{BufReader, BufWriter, Read};
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter};

const MAX_ENTRIES: usize = 100_000;
const MAX_BYTES: u64 = 16 << 30;

/// Nothing to be gained from pressing these once more.
const DENSE: &[&str] = &[
    "zip", "7z", "rar", "gz", "xz", "zst", "jpg", "jpeg", "png", "webp", "heic", "avif", "gif", "mp4", "mov", "mkv", "webm", "avi", "m4v", "mxf", "mp3", "m4a", "aac", "ogg", "flac", "opus", "docx",
    "xlsx", "pptx",
];

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn when(p: &Path) -> Option<DateTime> {
    let t = std::fs::metadata(p).ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
    let (y, m, d, h, n) = crate::text::civil(t.as_secs() as i64);
    DateTime::from_date_and_time(u16::try_from(y).ok()?, m as u8, d as u8, h as u8, n as u8, 0).ok()
}

/// Put files and whole folders into a new archive. What is left of it when something goes wrong is removed.
pub fn pack(what: &[PathBuf], to: &Path) -> Result<(), String> {
    // Only what was made here may be removed below.
    let file = File::create_new(to).map_err(text)?;
    let to_canon = std::fs::canonicalize(to).ok();
    let done = (|| {
        let mut z = ZipWriter::new(BufWriter::with_capacity(1 << 20, file));
        for p in what {
            let name = p.file_name().ok_or("This cannot be compressed")?.to_string_lossy().into_owned();
            add(&mut z, p, &name, to, to_canon.as_deref())?;
        }
        z.finish().map_err(text)?.into_inner().map_err(text)?.sync_data().map_err(text)
    })();
    if done.is_err() {
        let _ = std::fs::remove_file(to);
    }
    done
}
fn same_path(a: &Path, b: &Path, b_canon: Option<&Path>) -> bool {
    if let Some(bc) = b_canon {
        if let Ok(ac) = std::fs::canonicalize(a) {
            return ac == bc;
        }
    }
    a.to_string_lossy().replace('/', "\\").eq_ignore_ascii_case(&b.to_string_lossy().replace('/', "\\"))
}
fn add(z: &mut ZipWriter<BufWriter<File>>, p: &Path, name: &str, to: &Path, to_canon: Option<&Path>) -> Result<(), String> {
    if same_path(p, to, to_canon) {
        return Ok(());
    }
    let mut o = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    if let Some(t) = when(p) {
        o = o.last_modified_time(t);
    }
    let m = std::fs::symlink_metadata(p).map_err(|e| format!("{name}: {e}"))?;
    if m.is_dir() {
        z.add_directory(name, o).map_err(text)?;
        let mut inside: Vec<_> = std::fs::read_dir(p).map_err(|e| format!("{name}: {e}"))?.flatten().map(|e| e.path()).collect();
        inside.sort();
        for i in inside.iter().filter(|i| !same_path(i, to, to_canon)) {
            let n = i.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            add(z, i, &format!("{name}/{n}"), to, to_canon)?;
        }
    } else if m.is_file() {
        let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if DENSE.contains(&ext.as_str()) {
            o = o.compression_method(CompressionMethod::Stored);
        }
        z.start_file(name, o.large_file(m.len() > 3 << 30)).map_err(text)?;
        let mut f = BufReader::with_capacity(1 << 20, File::open(p).map_err(|e| format!("{name}: {e}"))?);
        std::io::copy(&mut f, z).map_err(|e| format!("{name}: {e}"))?;
    }
    Ok(())
}
/// Take an archive apart into a folder. Names that would lead out of that folder, or archives that are too large, are refused.
pub fn unpack(from: &Path, into: &Path) -> Result<(), String> {
    unpack_limited(from, into, MAX_ENTRIES, MAX_BYTES)
}
fn unpack_limited(from: &Path, into: &Path, max_entries: usize, max_bytes: u64) -> Result<(), String> {
    let mut archive = ZipArchive::new(BufReader::new(File::open(from).map_err(text)?)).map_err(text)?;
    if archive.len() > max_entries {
        return Err("Archive has too many items".into());
    }
    std::fs::create_dir_all(into).map_err(text)?;
    let root = std::fs::canonicalize(into).map_err(text)?;
    let mut total: u64 = 0;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(text)?;
        let Some(rel) = entry.enclosed_name() else {
            return Err("Archive contains an unsafe path".into());
        };
        if entry.is_symlink() {
            return Err("Archive contains an unsafe link".into());
        }
        let out_path = into.join(&rel);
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
                std::fs::create_dir_all(parent).map_err(text)?;
                let canon = std::fs::canonicalize(parent).map_err(text)?;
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
        assert!(unpack_limited(&bomb, &d.join("boom"), 100, 1024).is_err());
        assert!(unpack_limited(&bomb, &d.join("many"), 0, 1 << 20).is_err());
        fs::remove_dir_all(&d).unwrap();
    }
}
