//! Not part of the program: a separate build (`--features check`) that tries the parts that need Windows, in a folder of
//! its own next to the program, and writes down what it found.
use super::ink::Ink;
use super::{disk, files, hand, ops, procs, tasks};
use sheen_apps::files::{Msg, Op, Pic, Place};
use sheen_apps::tasks as t;
use sheen_apps::ui::{Input, Key};
use sheen_apps::{Canvas, Color, Palette, Picture};
use sheen_compose::gfx::Gfx;
use sheen_platform::image::Pixels;
use sheen_platform::util;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

struct Report(String, PathBuf);
impl Report {
    fn say(&mut self, what: &str, ok: bool, more: impl std::fmt::Display) {
        let _ = writeln!(self.0, "{} {what}: {more}", if ok { "ok  " } else { "FAIL" });
        // After each line, so that a crash leaves all that came before it.
        let _ = std::fs::write(self.1.join("report.txt"), &self.0);
    }
}
fn done(m: Msg) -> (Vec<String>, Option<Op>, Option<String>) {
    match m {
        Msg::Done { made, undo, error, .. } => (made, undo, error),
        _ => (vec![], None, Some("no answer".into())),
    }
}
fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

pub fn run() {
    let root = util::data_dir().join("check");
    let _ = std::fs::create_dir_all(&root);
    let mut r = Report(String::new(), root.clone());
    std::panic::set_hook(Box::new({
        let root = root.clone();
        move |p| {
            let _ = std::fs::write(root.join("panic.txt"), format!("{p}\n{}", std::backtrace::Backtrace::force_capture()));
        }
    }));
    let _ = super::ready(|| {
        engine(&mut r, &root);
        looking(&mut r, &root);
        measuring(&mut r);
        census(&mut r);
        drawing(&mut r, &root)?;
        windows_too(&mut r, &root);
        film_too(&mut r, &root);
        Ok(())
    });
    r.say("the end was reached", true, "");
}

/// Copying, moving, naming, throwing away and taking it all back.
fn engine(r: &mut Report, root: &Path) {
    let dir = root.join("files");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(dir.join("a"));
    let _ = std::fs::create_dir_all(dir.join("b"));
    let _ = std::fs::write(dir.join("a").join("one ż.txt"), "first");
    let _ = std::fs::write(dir.join("a").join("two.txt"), "second");
    let s = |p: PathBuf| p.to_string_lossy().into_owned();
    let (a, b) = (dir.join("a"), dir.join("b"));
    let one = s(a.join("one ż.txt"));
    let mut step = |what: &str, op: Op, want: &dyn Fn(&[String]) -> bool| {
        let (made, undo, error) = done(ops::run_with(0, sheen_apps::files::OpId(0), op, None, None));
        let ok = error.is_none() && want(&made);
        r.say(what, ok, format!("made {made:?}, error {error:?}, a {:?}, b {:?}", names(&a), names(&b)));
        undo
    };
    let u = step("copy", Op::Copy { from: vec![one.clone()], into: s(b.clone()) }, &|m| m.len() == 1 && b.join("one ż.txt").exists() && a.join("one ż.txt").exists());
    if let Some(u) = u {
        step("undo copy", u, &|_| !b.join("one ż.txt").exists());
    }
    step("copy next to itself", Op::Copy { from: vec![one.clone()], into: s(a.clone()) }, &|m| m.len() == 1 && names(&a).len() == 3);
    let u = step("move", Op::Move { from: vec![one.clone()], into: s(b.clone()) }, &|m| m.len() == 1 && b.join("one ż.txt").exists() && !a.join("one ż.txt").exists());
    if let Some(u) = u {
        step("undo move", u, &|_| a.join("one ż.txt").exists() && !b.join("one ż.txt").exists());
    }
    let u = step("rename", Op::Rename { path: s(a.join("two.txt")), name: "three.txt".into() }, &|m| m.len() == 1 && a.join("three.txt").exists());
    if let Some(u) = u {
        step("undo rename", u, &|_| a.join("two.txt").exists() && !a.join("three.txt").exists());
    }
    step("new folder", Op::NewFolder { into: s(b.clone()) }, &|m| m.len() == 1 && b.join("New folder").is_dir());
    step("another new folder", Op::NewFolder { into: s(b.clone()) }, &|_| b.join("New folder (2)").is_dir());
    step("new file", Op::NewFile { into: s(b.clone()), name: "note.txt".into() }, &|_| b.join("note.txt").is_file());
    let u = step("delete to the bin", Op::Delete { paths: vec![one.clone()], forever: false }, &|_| !Path::new(&one).exists());
    match u {
        Some(u) => {
            step("undo delete", u, &|_| std::fs::read_to_string(&one).is_ok_and(|t| t == "first"));
        }
        None => r.say("undo delete", false, "nothing to undo with"),
    }
    let mut step = |what: &str, op: Op, want: &dyn Fn(&[String]) -> bool| {
        let (made, _, error) = done(ops::run_with(0, sheen_apps::files::OpId(0), op, None, None));
        r.say(what, error.is_none() && want(&made), format!("made {made:?}, error {error:?}, b {:?}", names(&b)));
        made
    };
    let made = step("zip", Op::Zip { paths: vec![one.clone(), s(a.join("two.txt"))], into: s(a.clone()) }, &|m| m.len() == 1 && Path::new(&m[0]).metadata().is_ok_and(|m| m.len() > 60));
    if let Some(z) = made.first() {
        step("unzip", Op::Unzip { path: z.clone(), into: s(b.clone()) }, &|m| m.len() == 1 && names(Path::new(&m[0])) == ["one ż.txt", "two.txt"]);
    }
    // The clipboard of the user is left alone: only making the object and reading it back is tried.
    let ok = hand::round_trip(std::slice::from_ref(&one));
    r.say("files as an object for other programs", ok == [one], format!("{ok:?}"));
}

fn looking(r: &mut Report, root: &Path) {
    let at = Instant::now();
    let sys = disk::list(&Place::Folder("C:\\Windows\\System32".into())).unwrap_or_default();
    r.say("a large folder", sys.len() > 500, format!("{} things in {} ms", sys.len(), at.elapsed().as_millis()));
    let v = disk::list(&Place::Folder(root.join("files").join("a").to_string_lossy().into_owned())).unwrap_or_default();
    r.say(
        "a small folder",
        v.len() >= 2 && v.iter().all(|e| !e.kind.is_empty() && e.modified > 1_700_000_000),
        format!("{:?}", v.iter().map(|e| (&e.name, &e.kind, e.size, e.modified)).collect::<Vec<_>>()),
    );
    r.say("a folder that is not there", disk::list(&Place::Folder("C:\\no such folder".into())).is_err(), "");
    let (s, d) = (disk::spots(), disk::drives());
    r.say("places", s.len() >= 5, s.len());
    r.say("drives", !d.is_empty(), format!("{:?}", d.iter().map(|d| (d.path.chars().take(3).collect::<String>(), d.total >> 30, d.foreign)).collect::<Vec<_>>()));
    let at = Instant::now();
    r.say("the bin", true, format!("{} things in {} ms", disk::bin().len(), at.elapsed().as_millis()));
    r.say("recent files", true, disk::recent().len());
    let mut found = vec![];
    disk::search(&root.to_string_lossy(), "two txt", || true, |v| found.extend(v));
    r.say("search", found.iter().any(|e| e.name == "two.txt"), found.len());
    for (of, px) in [("*.txt", 32), ("*.mp4", 256), ("C:\\Windows\\explorer.exe", 64), ("C:\\Windows\\Web\\Wallpaper\\Windows\\img0.jpg", 256)] {
        let at = Instant::now();
        let p = disk::picture(of, px);
        let solid = p.as_ref().map_or(0, |p| p.bgra.as_chunks::<4>().0.iter().filter(|c| c[3] > 200).count());
        r.say("picture", solid > 40, format!("{of} {:?}, {solid} solid, {} ms", p.map(|p| (p.w, p.h)), at.elapsed().as_millis()));
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let dir = root.join("files").join("b");
    let w = disk::Watch::new(&dir.to_string_lossy(), move || {
        let _ = tx.send(());
    });
    std::thread::sleep(Duration::from_millis(200));
    let _ = std::fs::write(dir.join("new.txt"), "x");
    r.say("a change is noticed", rx.recv_timeout(Duration::from_secs(2)).is_ok(), "");
    drop(w);
    r.say("a look at a text", disk::glance(&dir.join("new.txt").to_string_lossy()).is_some_and(|t| t == "x"), "");
}

fn measuring(r: &mut Report) {
    let mut s = procs::Sampler::default();
    let at = Instant::now();
    s.read();
    let first = at.elapsed();
    std::thread::sleep(Duration::from_millis(1000));
    let at = Instant::now();
    let n = s.read();
    let me = n.procs.iter().find(|p| p.pid == std::process::id());
    r.say(
        "processes",
        n.procs.len() > 40 && me.is_some_and(|p| p.memory > 1 << 20 && p.exe.to_lowercase().ends_with(".exe")),
        format!(
            "{} of them, {} with a file, {} with windows; first {} ms, then {} ms",
            n.procs.len(),
            n.procs.iter().filter(|p| !p.exe.is_empty()).count(),
            n.procs.iter().filter(|p| !p.windows.is_empty()).count(),
            first.as_millis(),
            at.elapsed().as_millis()
        ),
    );
    let sum: f32 = n.procs.iter().map(|p| p.cpu).sum();
    r.say(
        "processor",
        !n.cores.is_empty() && (sum - n.cpu).abs() < 0.25,
        format!("{} at {:.2} GHz, {} cores, {:.0}% in all, {:.0}% as the sum of processes", n.cpu_name, n.clock, n.cores.len(), n.cpu * 100.0, sum * 100.0),
    );
    r.say("memory", n.memory > 1 << 30 && n.memory < n.memory_total && n.committed <= n.commit_limit, format!("{} of {} MB, {} cached", n.memory >> 20, n.memory_total >> 20, n.cached >> 20));
    r.say("disks", !n.disks.is_empty(), format!("{:?}", n.disks.iter().map(|d| (d.name.chars().take(2).collect::<String>(), d.busy, d.read as u64, d.write as u64)).collect::<Vec<_>>()));
    r.say("networks", !n.nets.is_empty(), format!("{:?}", n.nets.iter().map(|d| (&d.name, d.down as u64, d.up as u64, d.speed)).collect::<Vec<_>>()));
    r.say("graphics", !n.gpu_name.is_empty(), format!("{} {:?} {} of {} MB, {:?} °C", n.gpu_name, n.gpu, n.gpu_memory >> 20, n.gpu_total >> 20, n.gpu_heat));
    let st = procs::starts();
    r.say("what starts with Windows", true, format!("{} things, {} on, {} from the store", st.len(), st.iter().filter(|s| s.on).count(), st.iter().filter(|s| s.key.starts_with("app|")).count()));
    let sv = procs::services();
    r.say(
        "services",
        sv.len() > 50 && sv.iter().filter(|s| s.running).count() > 20 && sv.iter().any(|s| s.mode == sheen_core::i18n::tr("Automatic")),
        format!("{} of them, {} running", sv.len(), sv.iter().filter(|s| s.running).count()),
    );
}

/// Both windows, drawn by Direct2D into pictures.
fn drawing(r: &mut Report, root: &Path) -> windows::core::Result<()> {
    let gfx = Gfx::fast()?;
    let mut ink = Ink::new(&gfx)?;
    let accent = std::fs::read_to_string(crate::app::file("accent.txt")).ok().and_then(|s| Color::parse(&s)).unwrap_or(sheen_core::color::rgb(0x7aa2f7));
    let pal = Palette::new(true, accent, 0.2).lit(1.0);
    let size = (1180.0, 760.0);
    let mut i = Input { now: 1.0, dt: 0.016, inside: true, focused: true, mouse: (600.0, 300.0), ..Default::default() };
    let mut shoot = |r: &mut Report, name: &str, f: &mut dyn FnMut(&mut dyn Canvas)| {
        let at = Instant::now();
        let n = 40;
        let mut last = Ok(Pixels { w: 0, h: 0, bgra: vec![] });
        for k in 0..n {
            last = ink.shoot(1180, 760, 1.0, k == n - 1, |c| f(c));
        }
        let ms = at.elapsed().as_secs_f64() * 1000.0 / n as f64;
        match last {
            Ok(mut p) => {
                // On the grey the glass has over a dark wallpaper.
                for c in p.bgra.as_chunks_mut::<4>().0 {
                    let a = 255 - c[3] as u32;
                    for (v, under) in c[..3].iter_mut().zip([30u32, 26, 25]) {
                        *v = (*v as u32 + under * a / 255).min(255) as u8;
                    }
                    c[3] = 255;
                }
                let saved = sheen_platform::image::save_png(&root.join(name), &p).is_ok();
                r.say("drawing", saved, format!("{name}, {ms:.1} ms a frame"));
            }
            Err(e) => r.say("drawing", false, format!("{name}: {e}")),
        }
    };
    let mut f = sheen_apps::files::Files::new("", Place::Folder("C:\\Windows".into()), None);
    f.hear(Msg::Sides { spots: disk::spots(), drives: disk::drives().into_iter().filter(|d| !d.foreign).collect(), recent: vec![], user: String::new() }, 1.0);
    let now = util::local_now();
    let answer = |f: &mut sheen_apps::files::Files| {
        for a in f.asks() {
            match a {
                sheen_apps::files::Ask::List { tab, gen, place } => f.hear(Msg::Listed { tab, gen, result: disk::list(&place) }, 1.0),
                sheen_apps::files::Ask::Picture(Pic { of, px }) => {
                    let p = disk::picture(&of, px).map(|p| Picture::new(p.w, p.h, p.bgra));
                    f.hear(Msg::Picture(Pic { of, px }, p), 1.0);
                }
                _ => {}
            }
        }
    };
    let both = |f: &mut sheen_apps::files::Files, i: &mut Input, c: &mut dyn Canvas| {
        answer(f);
        f.frame(c, i, &pal, size, 1.0, now);
        i.settle();
        i.now += 0.016;
    };
    shoot(r, "files.png", &mut |c| both(&mut f, &mut i, c));
    (i.ctrl, i.wheel) = (true, 1.0);
    shoot(r, "tiles.png", &mut |c| both(&mut f, &mut i, c));
    (i.ctrl, i.wheel) = (false, 0.0);
    i.keys.push(Key::Menu);
    shoot(r, "menu.png", &mut |c| both(&mut f, &mut i, c));
    let mut s = procs::Sampler::default();
    let mut w = t::Tasks::default();
    s.read();
    for k in 0..8 {
        std::thread::sleep(Duration::from_millis(250));
        let mut n = s.read();
        // What the user has open is nobody's business here.
        n.procs.iter_mut().flat_map(|p| p.windows.iter_mut()).for_each(|t| *t = "a window".into());
        w.hear(t::Msg::Now(Box::new(n)), 1.0 + k as f64);
    }
    let mut i = Input { now: 9.0, dt: 0.016, inside: true, focused: true, mouse: (500.0, 260.0), ..Default::default() };
    for (page, name) in [(t::Page::Procs, "processes.png"), (t::Page::Speed, "performance.png")] {
        w.page = page;
        shoot(r, name, &mut |c| {
            for a in w.asks() {
                if let t::Ask::Picture(p) = a {
                    let icon = sheen_platform::apps::icon(&p, 48).map(|p| Picture::new(p.w, p.h, p.bgra));
                    w.hear(t::Msg::Picture(p, icon), i.now);
                }
            }
            w.frame(c, &i, &pal, size);
            i.settle();
            i.now += 0.005;
        });
    }
    Ok(())
}

/// The real windows, for a few seconds each. Only their own part of the screen is looked at, and only while they are in
/// front.
fn windows_too(r: &mut Report, root: &Path) {
    use std::sync::{Arc, Mutex};
    use windows::Win32::UI::WindowsAndMessaging::*;
    type Open = fn() -> windows::core::Result<()>;
    let list: [(&str, windows::core::PCWSTR, Open); 2] =
        [("window-files.png", windows::core::w!("SheenFiles"), || files::run("C:\\Windows", None)), ("window-tasks.png", windows::core::w!("SheenTasks"), tasks::run)];
    for (name, class, open) in list {
        let seen: Arc<Mutex<String>> = Arc::default();
        let (told, at) = (seen.clone(), root.join(name));
        let class = class.0 as usize;
        super::window::FRAMES.lock().unwrap().clear();
        std::thread::spawn(move || {
            let find = || unsafe { FindWindowW(windows::core::PCWSTR(class as *const u16), None) }.ok();
            let began = Instant::now();
            while find().is_none() && began.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(5));
            }
            let Some(h) = find() else { return };
            let there = began.elapsed();
            std::thread::sleep(Duration::from_millis(2600));
            let front = unsafe { GetForegroundWindow() } == h;
            let p = front.then(|| shot(util::id(h))).flatten();
            let size = p.as_ref().map(|p| (p.w, p.h));
            let saved = p.is_some_and(|p| sheen_platform::image::save_png(&at, &p).is_ok());
            let hand = if name.contains("files") { format!("{}{}{}", hear(h), handle(h, &at), glide(h)) } else { hear(h) };
            *told.lock().unwrap() = format!("{hand}there after {} ms, in front {front}, {size:?}, saved {saved}", there.as_millis());
            unsafe {
                let _ = PostMessageW(Some(h), WM_CLOSE, Default::default(), Default::default());
            }
        });
        let done = open();
        std::thread::sleep(Duration::from_millis(200));
        let f = super::window::FRAMES.lock().unwrap().clone();
        let avg = f.iter().sum::<f32>() / f.len().max(1) as f32;
        let most = f.iter().skip(3).fold(0.0f32, |a, b| a.max(*b));
        r.say(name, done.is_ok() && !f.is_empty(), format!("{}; {} frames, {avg:.2} ms each to draw, at most {most:.1}; {:?}", seen.lock().unwrap(), f.len(), done.err()));
    }
}
/// What a screen reader gets to know, and what it can do.
fn hear(h: windows::Win32::Foundation::HWND) -> String {
    use windows::core::Interface;
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Accessibility::*;
    let _com = util::CoInitGuard::mta();
    let look = || -> windows::core::Result<String> {
        unsafe {
            let all: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
            let window = all.ElementFromHandle(h)?;
            let any = all.CreateTrueCondition()?;
            // The first question only wakes it up.
            let _ = window.FindAll(TreeScope_Descendants, &any)?.Length()?;
            std::thread::sleep(Duration::from_millis(300));
            let list = || -> windows::core::Result<Vec<IUIAutomationElement>> {
                let v = window.FindAll(TreeScope_Descendants, &any)?;
                (0..v.Length()?).map(|i| v.GetElement(i)).collect()
            };
            let of = |v: &[IUIAutomationElement], kind: UIA_CONTROLTYPE_ID| v.iter().filter(|e| e.CurrentControlType().is_ok_and(|k| k == kind)).cloned().collect::<Vec<_>>();
            let began = Instant::now();
            let v = list()?;
            let took = began.elapsed().as_millis();
            let rows = of(&v, UIA_ListItemControlTypeId);
            let mut out = format!(
                "heard {} things in {took} ms: {} rows, {} buttons, {} tabs, {} fields, {} without a name; ",
                v.len(),
                rows.len(),
                of(&v, UIA_ButtonControlTypeId).len(),
                of(&v, UIA_TabItemControlTypeId).len(),
                of(&v, UIA_EditControlTypeId).len(),
                v.iter().filter(|e| e.CurrentName().is_ok_and(|n| n.is_empty())).count()
            );
            for e in v.iter().filter(|e| e.CurrentName().is_ok_and(|n| n.is_empty())) {
                out += &format!("nameless {:?} at {:?}; ", e.CurrentControlType(), e.CurrentBoundingRectangle());
            }
            if let Some(row) = rows.get(2) {
                let name = row.CurrentName()?.to_string();
                let r = row.CurrentBoundingRectangle()?;
                let mut w = windows::Win32::Foundation::RECT::default();
                windows::Win32::UI::WindowsAndMessaging::GetWindowRect(h, &mut w)?;
                let inside = r.left >= w.left && r.right <= w.right && r.top > w.top && r.bottom <= w.bottom && r.bottom > r.top;
                row.GetCurrentPattern(UIA_SelectionItemPatternId)?.cast::<IUIAutomationSelectionItemPattern>()?.Select()?;
                std::thread::sleep(Duration::from_millis(300));
                let v = list()?;
                let now = of(&v, UIA_ListItemControlTypeId).into_iter().find(|e| e.CurrentName().is_ok_and(|n| n == name.as_str()));
                let on = now.as_ref().and_then(|e| e.GetCurrentPattern(UIA_SelectionItemPatternId).ok()?.cast::<IUIAutomationSelectionItemPattern>().ok()?.CurrentIsSelected().ok());
                let focus = now.as_ref().map(|e| e.CurrentHasKeyboardFocus());
                out += &format!("row {name:?} at {r:?}, inside {inside}, chosen {on:?}, focus {focus:?}; ");
            }
            Ok(out)
        }
    };
    look().unwrap_or_else(|e| format!("NOT heard: {e}; "))
}
/// Snap the window with and without being carried, and follow it on its way. And whether somebody else's window could be hidden
/// while a picture of it travels.
fn glide(h: windows::Win32::Foundation::HWND) -> String {
    use sheen_core::layout::SnapZone;
    use sheen_platform::wins::snap_window;
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Dwm::*;
    use windows::Win32::UI::WindowsAndMessaging::*;
    let wait = |ms: u64| std::thread::sleep(Duration::from_millis(ms));
    let place = |h| {
        let mut r = RECT::default();
        let _ = unsafe { GetWindowRect(h, &mut r) };
        (r.left, r.top, r.right, r.bottom)
    };
    let win = util::id(h);
    snap_window(win, SnapZone::HalfRight, false);
    wait(400);
    let right = place(h);
    snap_window(win, SnapZone::HalfLeft, false);
    wait(400);
    let left = place(h);
    let (before, began) = (super::window::FRAMES.lock().unwrap().len(), Instant::now());
    snap_window(win, SnapZone::HalfRight, true);
    let mut way = vec![];
    while began.elapsed() < Duration::from_millis(500) {
        let p = place(h);
        if way.last().is_none_or(|w: &(u128, i32)| w.1 != p.0) {
            way.push((began.elapsed().as_millis(), p.0));
        }
        wait(2);
    }
    let there = place(h);
    let painted = super::window::FRAMES.lock().unwrap().len() - before;
    let onward = way.windows(2).all(|w| w[1].1 >= w[0].1);
    let mut out = format!("glided from {left:?} to {there:?}, meant {right:?}, {} steps {way:?}, onward {onward}, painted {painted} times; ", way.len());
    if let Ok(mut other) = std::process::Command::new("notepad.exe").spawn() {
        wait(2500);
        if let Ok(o) = unsafe { FindWindowW(windows::core::w!("Notepad"), None) } {
            let on = windows::core::BOOL(1);
            let r = unsafe { DwmSetWindowAttribute(o, DWMWA_CLOAK, &on as *const _ as _, 4) };
            out += &format!("hiding the window of another program: {r:?}; ");
        }
        let _ = other.kill();
    }
    out
}
/// What a look at everything costs, for remembering what was full.
fn census(r: &mut Report) {
    let mut c = sheen_platform::stats::Census::default();
    let began = Instant::now();
    c.look(0);
    let first = began.elapsed();
    let busy = std::thread::spawn(|| {
        let t = Instant::now();
        let mut x = 0u64;
        while t.elapsed() < Duration::from_secs(2) {
            x = x.wrapping_mul(31).wrapping_add(7);
        }
        x
    });
    let _ = busy.join();
    let began = Instant::now();
    let l = c.look(30);
    let then = began.elapsed();
    let mut v = l.programs.clone();
    v.sort_by(|a, b| b.1.total_cmp(&a.1));
    v.truncate(3);
    let us = v.iter().any(|p| p.0.to_lowercase().starts_with("sheen"));
    r.say("a look at everything", us && l.cpu > 0.0, format!("{first:?}, then {then:?}; processor {:.2}, memory {:.2}, disks {:?}, {v:?}", l.cpu, l.memory, l.disks));
}
/// A film from outside (`SHEEN_FILM`), opened and played the way somebody would.
fn film_too(r: &mut Report, root: &Path) {
    use windows::Win32::Foundation::*;
    use windows::Win32::UI::WindowsAndMessaging::*;
    static SAID: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
    let Some(dir) = std::env::var_os("SHEEN_FILM") else { return };
    let root = root.to_path_buf();
    let hand = std::thread::spawn(move || unsafe {
        let wait = |ms| std::thread::sleep(Duration::from_millis(ms));
        let mut h = None;
        for _ in 0..500 {
            h = FindWindowW(windows::core::w!("SheenFiles"), None).ok();
            if h.is_some() {
                break;
            }
            wait(10);
        }
        let Some(h) = h else { return *SAID.lock().unwrap() = "no window".into() };
        let key = |v: usize| {
            let _ = PostMessageW(Some(h), WM_KEYDOWN, WPARAM(v), LPARAM(0));
            wait(80);
        };
        wait(2500);
        key(0x28);
        key(0x20);
        wait(1500);
        let frames = || super::window::FRAMES.lock().unwrap().len();
        let (one, was) = (shot(util::id(h)), frames());
        wait(1200);
        let (two, ran) = (shot(util::id(h)), frames() - was);
        key(b'K' as usize);
        wait(400);
        let (three, was) = (shot(util::id(h)), frames());
        wait(600);
        let (four, rest) = (shot(util::id(h)), frames() - was);
        let middle = |p: &Option<Pixels>| p.as_ref().map(|p| p.bgra[((p.h / 2 * p.w + p.w / 2) * 4) as usize..][..3].to_vec());
        let all = [&one, &two, &three, &four].map(middle);
        for (n, p) in [&one, &two].into_iter().enumerate() {
            if let Some(p) = p {
                let _ = sheen_platform::image::save_png(&root.join(format!("film-{n}.png")), p);
            }
        }
        *SAID.lock().unwrap() = format!(
            "{} its middle while playing {:?} > {:?}, stopped {:?} > {:?}, its time drawn {ran} times, stopped {rest}",
            if all[0] != all[1] && all[2] == all[3] && ran > 5 && rest < 3 { "ok" } else { "CHECK" },
            all[0],
            all[1],
            all[2],
            all[3]
        );
        let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
    });
    let done = files::run(&dir.to_string_lossy(), None);
    let whole = hand.join().is_ok();
    let said = SAID.lock().unwrap().clone();
    r.say("a film plays", done.is_ok() && said.starts_with("ok"), format!("{said} {done:?} {whole}"));
}
/// Do to the window what a hand would, by sending it what Windows would send. The real pointer stays where it is.
fn handle(h: windows::Win32::Foundation::HWND, at: &Path) -> String {
    use windows::Win32::Foundation::*;
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::WindowsAndMessaging::*;
    let wait = |ms: u64| std::thread::sleep(Duration::from_millis(ms));
    let frames = || super::window::FRAMES.lock().unwrap().len();
    let mut out = String::new();
    unsafe {
        let k = GetDpiForWindow(h).max(96) as f32 / 96.0;
        let post = |m: u32, w: usize, x: f32, y: f32| {
            let _ = PostMessageW(Some(h), m, WPARAM(w), LPARAM(((y * k) as i32 as isize) << 16 | (x * k) as i32 as isize));
        };
        let client = || {
            let mut r = RECT::default();
            let _ = GetClientRect(h, &mut r);
            (r.right as f32 / k, r.bottom as f32 / k)
        };
        let hit = |x: f32, y: f32| {
            let mut p = POINT { x: (x * k) as i32, y: (y * k) as i32 };
            let _ = ClientToScreen(h, &mut p);
            SendMessageW(h, WM_NCHITTEST, None, Some(LPARAM((p.y as isize) << 16 | (p.x & 0xffff) as isize))).0
        };
        let (w, hh) = client();
        let found = [hit(w * 0.6, 20.0), hit(w - 66.0, 24.0), hit(60.0, 24.0), hit(w * 0.6, 300.0), hit(w * 0.6, 2.0), hit(3.0, 2.0)];
        let want = [HTCAPTION, HTMAXBUTTON, HTCLIENT, HTCLIENT, HTTOP, HTTOPLEFT].map(|v| v as isize);
        let _ = write!(out, "taken hold of {} {found:?}; ", if found == want { "rightly" } else { "WRONGLY" });
        let title = || {
            util::text(&{
                let mut b = [0u16; 200];
                GetWindowTextW(h, &mut b);
                b
            })
        };
        let before = title();
        for v in [0x28usize, 0x28, 0x28, 0x0D] {
            let _ = PostMessageW(Some(h), WM_KEYDOWN, WPARAM(v), LPARAM(0));
            wait(60);
        }
        wait(300);
        let inside = title();
        let _ = PostMessageW(Some(h), WM_KEYDOWN, WPARAM(0x08), LPARAM(0));
        wait(300);
        let _ = write!(out, "keys: {before} > {inside} > {}; ", title());
        // Twice on the second row, then back with the button on the side of the mouse.
        for m in [WM_LBUTTONDOWN, WM_LBUTTONUP, WM_LBUTTONDBLCLK, WM_LBUTTONUP] {
            post(m, if m == WM_LBUTTONUP { 0 } else { 1 }, 420.0, 233.0);
            wait(40);
        }
        wait(300);
        let inside = title();
        post(WM_XBUTTONUP, 1 << 16, 420.0, 233.0);
        wait(300);
        let _ = write!(out, "mouse: > {inside} > {}; ", title());
        let was = frames();
        wait(1000);
        let _ = write!(out, "{} frames in a second of rest; ", frames() - was);
        let mut r = RECT::default();
        let _ = GetWindowRect(h, &mut r);
        let at0 = Instant::now();
        for n in 0..40 {
            let _ = SetWindowPos(h, None, 0, 0, r.right - r.left - n * 9, r.bottom - r.top - n * 5, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
        let _ = SetWindowPos(h, None, 0, 0, r.right - r.left, r.bottom - r.top, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
        let _ = write!(out, "a step of resizing takes {:.1} ms, back at {:?} of {:?}; ", at0.elapsed().as_secs_f32() * 1000.0 / 41.0, client(), (w, hh));
        let _ = ShowWindow(h, SW_MAXIMIZE);
        wait(500);
        let (mut a, mut b) = (POINT::default(), MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() });
        let _ = ClientToScreen(h, &mut a);
        let _ = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut b);
        let _ =
            write!(out, "maximised at {:?} {:?}, the screen has room at {:?}; ", (a.x, a.y), client(), (b.rcWork.left, b.rcWork.top, b.rcWork.right - b.rcWork.left, b.rcWork.bottom - b.rcWork.top));
        let _ = ShowWindow(h, SW_RESTORE);
        wait(400);
        let _ = ShowWindow(h, SW_MINIMIZE);
        wait(300);
        let was = frames();
        wait(500);
        let _ = write!(out, "{} frames while minimised; ", frames() - was);
        let _ = ShowWindow(h, SW_RESTORE);
        let _ = SetForegroundWindow(h);
        wait(500);
        post(WM_RBUTTONDOWN, 2, 420.0, 233.0);
        wait(40);
        post(WM_RBUTTONUP, 0, 420.0, 233.0);
        wait(500);
        let front = GetForegroundWindow() == h;
        let saved = front.then(|| shot(util::id(h))).flatten().is_some_and(|p| sheen_platform::image::save_png(&at.with_file_name("window-menu.png"), &p).is_ok());
        let _ = write!(out, "menu seen {saved}; ");
        let _ = PostMessageW(Some(h), WM_KEYDOWN, WPARAM(0x1B), LPARAM(0));
        wait(200);
    }
    out
}
fn shot(h: isize) -> Option<Pixels> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Dwm::*;
    use windows::Win32::Graphics::Gdi::*;
    unsafe {
        let mut q = RECT::default();
        DwmGetWindowAttribute(util::hwnd(h), DWMWA_EXTENDED_FRAME_BOUNDS, &mut q as *mut _ as _, size_of::<RECT>() as u32).ok()?;
        let (w, hh) = (q.right - q.left, q.bottom - q.top);
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let b = CreateCompatibleBitmap(screen, w, hh);
        let was = SelectObject(dc, b.into());
        let ok = BitBlt(dc, 0, 0, w, hh, Some(screen), q.left, q.top, SRCCOPY).is_ok();
        SelectObject(dc, was);
        let mut p = sheen_platform::image::from_hbitmap(b).filter(|_| ok);
        let _ = DeleteObject(b.into());
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
        if let Some(p) = &mut p {
            p.bgra.as_chunks_mut::<4>().0.iter_mut().for_each(|c| c[3] = 255);
        }
        p
    }
}
