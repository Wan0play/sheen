//! Files and Task Manager with a made-up PC, for `--render`: `files`, `files-icons`, `files-look`, `files-film`, `files-online`, `files-pc`, `files-format`, `files-format-page`, `tasks`, `tasks-speed`, `tasks-slow`.
use super::disk;
use super::ink::Ink;
use sheen_apps::files::{Ask, Drive, Entry, Files, Msg, Place, Spot, Users};
use sheen_apps::films::Film;
use sheen_apps::tasks as t;
use sheen_apps::ui::{g, Input, Key};
use sheen_apps::{Canvas, Palette, Picture};
use sheen_compose::gfx::Gfx;
use sheen_platform::image::Pixels;
use std::rc::Rc;
use windows::core::Result;

const SIZE: (f32, f32) = (1180.0, 760.0);
const GB: u64 = 1 << 30;
const MB: u64 = 1 << 20;
/// Enough pictures for everything to have arrived where it is going.
const FRAMES: usize = 90;

/// Paints the next picture, of which this is the number.
type Paint<'a> = Box<dyn FnMut(&mut dyn Canvas, usize) + 'a>;

pub fn known(name: &str) -> bool {
    name == "files" || name == "tasks" || name.starts_with("files-") || name.starts_with("tasks-")
}

pub fn picture(gfx: &Rc<Gfx>, pal: &Palette, name: &str, now: i64, scale: f32) -> Result<Option<Pixels>> {
    let mut i = Input { now: 1.0, dt: 0.016, inside: true, focused: true, mouse: (1.0, 1.0), ..Default::default() };
    let mut paint: Paint = match name {
        "files" | "files-icons" | "files-look" | "files-film" | "files-online" => {
            let mut f = files(now);
            let name = name.to_string();
            Box::new(move |c, n| {
                answer(&mut f, now);
                match (name.as_str(), n) {
                    ("files-icons", 2..=4) => {
                        (i.mouse, i.ctrl, i.wheel) = ((600.0, 400.0), true, 1.0);
                    }
                    ("files-look", 2) => i.text = "notes".into(),
                    ("files-film", 2) => i.text = "boat".into(),
                    ("files-online", 2) => i.text = "interview".into(),
                    // Once a space no longer belongs to the name that was typed.
                    ("files-look" | "files-film" | "files-online", 45) => i.keys.push(Key::Space),
                    _ => (i.mouse, i.ctrl) = ((1.0, 1.0), false),
                }
                f.frame(c, &i, pal, SIZE, scale, now);
                i.settle();
                i.now += 0.03;
            })
        }
        "files-pc" | "files-format" | "files-format-page" => {
            let mut f = files(now);
            f.go(Place::Pc, 1.0);
            let (asks, page) = (name != "files-pc", name == "files-format-page");
            Box::new(move |c, n| {
                for a in f.asks() {
                    if let Ask::Users(p) = a {
                        f.hear(Msg::Users(p, Users { pages: page, programs: vec!["Steam".into(), "OBS Studio".into()] }), i.now);
                    }
                }
                match n {
                    // The menu of the second disk, and the third thing in it.
                    2 if asks => (i.mouse, i.release[1]) = ((720.0, 250.0), true),
                    5..=7 if asks => i.keys.push(Key::Down),
                    8 if asks => i.keys.push(Key::Enter),
                    9.. => i.mouse = (1.0, 1.0),
                    _ => {}
                }
                f.frame(c, &i, pal, SIZE, scale, now);
                i.settle();
                i.now += 0.03;
            })
        }
        "tasks" | "tasks-speed" | "tasks-slow" => {
            let mut w = t::Tasks::default();
            for k in 0..40 {
                w.hear(t::Msg::Now(Box::new(load(k))), k as f64 * 0.01);
            }
            w.page = match name {
                "tasks" => t::Page::Procs,
                "tasks-speed" => t::Page::Speed,
                _ => t::Page::Slow,
            };
            if name == "tasks-slow" {
                w.hear(t::Msg::Slow(Some((slow(now), now))), 0.5);
            }
            Box::new(move |c, _| {
                for a in w.asks() {
                    if let t::Ask::Picture(p) = a {
                        w.hear(t::Msg::Picture(p, None), i.now);
                    }
                }
                w.frame_scaled(c, &i, pal, SIZE, scale);
                i.settle();
                i.now += 0.03;
            })
        }
        _ => return Ok(None),
    };
    let mut ink = Ink::new(gfx)?;
    let (w, h) = ((SIZE.0 * scale) as u32, (SIZE.1 * scale) as u32);
    let mut last = Pixels { w, h, bgra: vec![] };
    for n in 0..FRAMES {
        last = ink.shoot(w, h, scale, n + 1 == FRAMES, |c| paint(c, n))?;
    }
    // The glass is not part of it, so it lies on what the window would lie on without any.
    let s = pal.solid;
    let under = [s.b, s.g, s.r].map(|v| (v * 255.0) as u32);
    for c in last.bgra.as_chunks_mut::<4>().0 {
        let a = 255 - c[3] as u32;
        for (v, u) in c[..3].iter_mut().zip(under) {
            *v = (*v as u32 + u * a / 255).min(255) as u8;
        }
        c[3] = 255;
    }
    Ok(Some(last))
}

fn slow(now: i64) -> Vec<sheen_core::slow::Slow> {
    use sheen_core::slow::{Full, Slow, Who};
    let one = |what, ago: i64, secs: i64, most, who: &[(&str, f64)]| {
        let who = who.iter().map(|w| Who { exe: w.0.into(), part: w.1 }).collect();
        Slow { what, from: now - ago, to: now - ago + secs, most, who }
    };
    vec![
        one(Full::Disk('C'), 170_000, 60, 1.0, &[("backup.exe", 9.1e9), ("search.exe", 4e8)]),
        one(Full::Cpu, 93_000, 1_620, 1.0, &[("editor.exe", 0.81), ("browser.exe", 0.07), ("backup.exe", 0.04)]),
        one(Full::Memory, 15_000, 240, 0.96, &[("editor.exe", 1.9e10), ("browser.exe", 6.2e9), ("music.exe", 4e8)]),
        one(Full::Cpu, 2_400, 210, 0.97, &[("editor.exe", 0.74), ("browser.exe", 0.11)]),
    ]
}
fn files(now: i64) -> Files {
    let mut f = Files::new("{\"pane\":true}", Place::Folder("E:\\Videos\\Harbour film".into()), None);
    let spot = |name: &str, glyph| Spot { name: name.into(), path: format!("C:\\Users\\Ada\\{name}"), glyph };
    let drive = |name: &str, path: &str, free, total| Drive { name: name.into(), path: path.into(), free: free * GB, total: total * GB, ..Default::default() };
    f.hear(
        Msg::Sides {
            spots: vec![spot("Desktop", g::DESKTOP), spot("Documents", g::FILE), spot("Downloads", g::DOWN), spot("Pictures", g::PICTURES)],
            drives: vec![drive("Local Disk (C:)", "C:\\", 296, 953), Drive { volume: "e".into(), device: "Samsung SSD 870 EVO".into(), ..drive("Media (E:)", "E:\\", 120, 1862) }],
            recent: vec![],
            user: "Ada".into(),
        },
        1.0,
    );
    answer(&mut f, now);
    f
}
fn answer(f: &mut Files, now: i64) {
    for a in f.asks() {
        match a {
            Ask::List { tab, gen, place } => {
                let dir = place.path().unwrap_or("E:").to_string();
                let v = LIST.iter().enumerate().map(|(n, (name, size, online))| entry(&dir, name, *size, *online, now - n as i64 * 40_000)).collect();
                f.hear(Msg::Listed { tab, gen, result: Ok(v) }, 1.0);
            }
            Ask::Picture(p) => {
                if p.of.ends_with(".mp4") || p.of.ends_with(".png") {
                    let h = p.px * 9 / 16;
                    f.hear(Msg::Picture(p.clone(), Some(Picture::new(p.px, h, dawn(p.px, h)))), 1.0);
                    continue;
                }
                // Nothing here is a real file, but Windows has a sign for each kind.
                let kind = if p.of.starts_with("*.") || p.of.starts_with("app:") { p.of.clone() } else { format!("*.{}", sheen_apps::text::ext_of(&p.of)) };
                let made = disk::picture(&kind, p.px).map(|p| Picture::new(p.w, p.h, p.bgra));
                f.hear(Msg::Picture(p, made), 1.0);
            }
            Ask::Glance(p) => f.hear(Msg::Glance(p, Some("The harbour office opens at eight.\nBring the blue folder and both sets of keys.\n".into())), 1.0),
            Ask::Film(p) => {
                let film = if p.ends_with("mp4") { Film { secs: 192.4, w: 3840, h: 2160, fps: 23.976 } } else { Film { secs: 64.0, ..Film::default() } };
                f.hear(Msg::Film(p, Some(film)), 1.0);
            }
            _ => {}
        }
    }
}
/// A sun over water.
fn dawn(w: u32, h: u32) -> Vec<u8> {
    let mut v = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (x, y) = (x as f32 / w as f32 - 0.62, y as f32 / h as f32);
            let sun = (1.0 - (x * 1.78).hypot(y - 0.55) * 3.2).clamp(0.0, 1.0);
            let sea = if y > 0.62 { 0.55 } else { 1.0 };
            let c = [120.0 - 40.0 * y + 60.0 * sun, 90.0 + 60.0 * y + 90.0 * sun, 110.0 + 110.0 * y + 60.0 * sun];
            v.extend(c.map(|c| (c * sea).clamp(0.0, 255.0) as u8));
            v.push(255);
        }
    }
    v
}
/// Names, sizes (0 for a folder), and whether they are stored online.
const LIST: &[(&str, u64, bool)] = &[
    ("Footage", 0, false),
    ("Renders", 0, false),
    ("Sound", 0, false),
    ("boat at dawn.mp4", 1840 * MB, false),
    ("cover.png", 6 * MB, false),
    ("harbour film.drp", 48 * MB, false),
    ("interview.mov", 9200 * MB, true),
    ("letter.docx", 88 << 10, false),
    ("notes.txt", 2 << 10, false),
    ("plan.pdf", 3 * MB, true),
    ("project.zip", 420 * MB, false),
    ("sheet.xlsx", 61 << 10, false),
    ("slides.pptx", 14 * MB, false),
    ("tide.wav", 210 * MB, false),
    ("tool.exe", 12 * MB, false),
    ("waves.mp3", 9 * MB, false),
];
fn entry(dir: &str, name: &str, size: u64, online: bool, at: i64) -> Entry {
    let kind = if size == 0 { "Folder".into() } else { format!("{} file", sheen_apps::text::ext_of(name).to_uppercase()) };
    Entry { name: name.into(), path: format!("{dir}\\{name}"), dir: size == 0, size, modified: at, created: at, kind, online, ..Default::default() }
}

fn load(k: usize) -> t::Now {
    let p = |pid, name: &str, window: &str, cpu: f32, mb: u64| t::Proc {
        pid,
        exe: format!("C:\\Program Files\\{name}\\{name}.exe"),
        name: name.into(),
        windows: if window.is_empty() { vec![] } else { vec![window.into()] },
        cpu,
        memory: mb * MB,
        disk: cpu as f64 * 2e6,
        gpu: cpu * 0.5,
        ..Default::default()
    };
    let swing = |f: f32, by: f32| by * (k as f32 * f).sin();
    t::Now {
        procs: vec![
            p(100, "Editor", "Harbour film", 0.21, 6200),
            p(110, "Browser", "Tide table", 0.04, 900),
            p(111, "Browser", "", 0.02, 420),
            p(112, "Browser", "", 0.01, 260),
            p(120, "Notes", "Packing list", 0.0, 88),
            p(130, "Music", "", 0.01, 190),
            p(140, "Backup", "", 0.08, 74),
            p(150, "Search", "", 0.0, 130),
        ],
        cpu: 0.41 + swing(0.35, 0.2),
        cores: (0..16).map(|c| 0.3 + 0.25 * ((c * 3 + k) as f32 * 0.4).sin()).collect(),
        cpu_name: "AMD Ryzen 7 5800X 8-Core Processor".into(),
        clock: 4.2,
        memory: 27 * GB,
        memory_total: 32 * GB,
        committed: 31 * GB,
        commit_limit: 48 * GB,
        cached: 4 * GB,
        gpu: vec![("3D".into(), 0.62 + swing(0.7, 0.18)), ("Copy".into(), 0.12)],
        gpu_name: "NVIDIA GeForce RTX 3070".into(),
        gpu_memory: 3 * GB,
        gpu_total: 8 * GB,
        gpu_heat: Some(58),
        threads: 2100,
        handles: 91_000,
        uptime: 190_000,
        ..Default::default()
    }
}
