//! `pictures <before> <after> <out>`: compares two folders of pictures made by `sheen --render`, for the check on GitHub.
//! Writes `summary.md` and, for each view that changed, one picture with before, after and the difference side by side.
use sheen_core::pictures::{compare, mark};
use sheen_platform::image::{load, save_png, Pixels};
use std::collections::BTreeSet;
use std::fmt::Write;
use std::path::{Path, PathBuf};

const GAP: u32 = 16;

fn names(dir: &Path) -> BTreeSet<String> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.ends_with(".png")).collect()
}
fn beside(all: &[&Pixels]) -> Pixels {
    let h = all.iter().map(|p| p.h).max().unwrap_or(1);
    let w = all.iter().map(|p| p.w).sum::<u32>() + GAP * (all.len() as u32 - 1);
    let mut bgra = [40, 40, 40, 255].repeat((w * h) as usize);
    let mut x = 0;
    for p in all {
        for y in 0..p.h {
            let (from, to) = ((y * p.w * 4) as usize, ((y * w + x) * 4) as usize);
            let n = (p.w * 4) as usize;
            bgra[to..to + n].copy_from_slice(&p.bgra[from..from + n]);
        }
        x += p.w + GAP;
    }
    Pixels { w, h, bgra }
}

fn main() {
    let dirs: Vec<PathBuf> = std::env::args().skip(1).map(PathBuf::from).collect();
    let [before, after, out] = dirs.as_slice() else {
        eprintln!("pictures <before> <after> <out>");
        std::process::exit(2);
    };
    // Windows reads pictures with parts that need this.
    let _com = sheen_platform::util::CoInitGuard::sta();
    let _ = std::fs::create_dir_all(out);
    let (old, new) = (names(before), names(after));
    if old.is_empty() || new.is_empty() {
        eprintln!("There is nothing to compare: {} pictures before, {} after", old.len(), new.len());
        std::process::exit(1);
    }
    let read = |d: &Path, n: &str| {
        load(&d.join(n).to_string_lossy(), 1 << 14).unwrap_or_else(|e| {
            eprintln!("{n} in {} can't be read: {e}", d.display());
            std::process::exit(1);
        })
    };
    let (mut rows, mut same, mut changed) = (String::new(), 0, vec![]);
    for n in &new {
        let view = n.trim_end_matches(".png");
        let b = read(after, n);
        let Some(a) = old.contains(n).then(|| read(before, n)) else {
            let _ = writeln!(rows, "| {view} | new |");
            let _ = save_png(&out.join(n), &b);
            continue;
        };
        match compare((a.w, a.h, &a.bgra), (b.w, b.h, &b.bgra)) {
            None => same += 1,
            Some(d) => {
                let what = if (a.w, a.h) != (b.w, b.h) {
                    format!("another size: {}×{} was {}×{}", b.w, b.h, a.w, a.h)
                } else {
                    format!("{:.2} % of it, around {}, {} to {}, {}", d.part * 100.0, d.at.0, d.at.1, d.at.2, d.at.3)
                };
                let _ = writeln!(rows, "| {view} | {what} |");
                let _ = if (a.w, a.h) == (b.w, b.h) {
                    let m = Pixels { w: b.w, h: b.h, bgra: mark(&a.bgra, &b.bgra) };
                    save_png(&out.join(n), &beside(&[&a, &b, &m]))
                } else {
                    save_png(&out.join(n), &beside(&[&a, &b]))
                };
                changed.push(view.to_string());
            }
        }
    }
    for n in old.difference(&new) {
        let _ = writeln!(rows, "| {} | gone |", n.trim_end_matches(".png"));
    }
    let mut s = format!("## Pictures\n\n{} views look the same, {} changed.\n", same, changed.len());
    if !rows.is_empty() {
        let _ = write!(s, "\nBefore, after and the difference are in the file `pictures` below. Is every one of these meant?\n\n| View | What is different |\n|---|---|\n{rows}");
    }
    let _ = std::fs::write(out.join("summary.md"), &s);
    println!("{s}");
    if !changed.is_empty() {
        println!("::warning title=Pictures changed::{}", changed.join(", "));
    }
}
