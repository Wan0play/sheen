//! ZIP files, made and taken apart here: the one tool Windows brings along stumbles over names it has no letters for.
use std::fs::File;
use std::io::{BufReader, BufWriter};
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter};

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
    let done = (|| {
        let mut z = ZipWriter::new(BufWriter::with_capacity(1 << 20, file));
        for p in what {
            let name = p.file_name().ok_or("This cannot be compressed")?.to_string_lossy().into_owned();
            add(&mut z, p, &name, to)?;
        }
        z.finish().map_err(text)?.into_inner().map_err(text)?.sync_data().map_err(text)
    })();
    if done.is_err() {
        let _ = std::fs::remove_file(to);
    }
    done
}
fn add(z: &mut ZipWriter<BufWriter<File>>, p: &Path, name: &str, to: &Path) -> Result<(), String> {
    let mut o = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    if let Some(t) = when(p) {
        o = o.last_modified_time(t);
    }
    let m = std::fs::symlink_metadata(p).map_err(|e| format!("{name}: {e}"))?;
    if m.is_dir() {
        z.add_directory(name, o).map_err(text)?;
        let mut inside: Vec<_> = std::fs::read_dir(p).map_err(|e| format!("{name}: {e}"))?.flatten().map(|e| e.path()).collect();
        inside.sort();
        for i in inside.iter().filter(|i| *i != to) {
            let n = i.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            add(z, i, &format!("{name}/{n}"), to)?;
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
/// Take an archive apart into a folder. Names that would lead out of that folder are refused.
pub fn unpack(from: &Path, into: &Path) -> Result<(), String> {
    ZipArchive::new(BufReader::new(File::open(from).map_err(text)?)).map_err(text)?.extract(into).map_err(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn there_and_back() {
        let d = std::env::temp_dir().join(format!("smooth-pack-{}", std::process::id()));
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
        let d = std::env::temp_dir().join(format!("smooth-slip-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let mut z = ZipWriter::new(File::create(d.join("bad.zip")).unwrap());
        z.start_file("../../evil.txt", SimpleFileOptions::default().compression_method(CompressionMethod::Stored)).unwrap();
        std::io::Write::write_all(&mut z, b"x").unwrap();
        z.finish().unwrap();
        let _ = unpack(&d.join("bad.zip"), &d.join("a/b"));
        assert!(!d.join("evil.txt").exists() && !d.join("a/evil.txt").exists());
        fs::remove_dir_all(&d).unwrap();
    }
}
