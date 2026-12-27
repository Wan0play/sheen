//! The task manager as a window.
use super::window::{self, App, Errand, Kind};
use super::{hand, procs, Link};
use sheen_apps::raw;
use sheen_apps::tasks::{Ask, Msg, Tasks};
use sheen_apps::ui::{Input, Out};
use sheen_apps::{Canvas, Palette, Picture};
use sheen_platform::{util, wins};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Duration;
use windows::core::{w, HSTRING};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const ID: &str = "Sheen.Tasks";
const KEPT: &str = "tasks.json";

struct TasksApp {
    t: Tasks,
    link: Link<Msg>,
    news: Receiver<Msg>,
    /// Wakes the one who measures before its second is over.
    now: Sender<()>,
    seen: Arc<AtomicBool>,
    gpu_index: Arc<AtomicUsize>,
}

/// Measures once a second, but not while nobody can see it.
fn measure(link: Link<Msg>, now: Receiver<()>, seen: Arc<AtomicBool>, gpu_index: Arc<AtomicUsize>) {
    util::thread("measure", move || {
        let mut s = procs::Sampler::default();
        loop {
            if seen.load(Relaxed) {
                s.gpu_index = gpu_index.load(Relaxed);
                link.send(Msg::Now(Box::new(s.read())));
            }
            match now.recv_timeout(Duration::from_millis(1000)) {
                Err(RecvTimeoutError::Disconnected) => return,
                Ok(()) => std::thread::sleep(Duration::from_millis(150)),
                Err(_) => {}
            }
        }
    });
}

impl TasksApp {
    fn answer(&mut self, a: Ask) -> Option<Errand> {
        let link = self.link.clone();
        let (ask, now) = (link.clone(), self.now.clone());
        // Something was done to processes: say what did not work, and measure again at once.
        let after = move |bad: usize, what: &str| {
            if bad > 0 {
                ask.send(Msg::Failed(format!("{what} needs administrator rights")));
            }
            let _ = now.send(());
        };
        match a {
            Ask::End(v) => util::thread("end", move || after(v.iter().filter(|p| procs::end(**p).is_err()).count(), "Ending this")),
            Ask::EndTree(p) => util::thread("end", move || after(procs::tree(p).into_iter().filter(|p| procs::end(*p).is_err()).count(), "Ending all of this")),
            Ask::Priority(v, to) => after(v.iter().filter(|p| procs::set_priority(**p, to).is_err()).count(), "Changing this"),
            Ask::Eco(v, on) => after(v.iter().filter(|p| procs::set_eco(**p, on).is_err()).count(), "Changing this"),
            Ask::GetAffinity(pid) => util::thread("affinity", move || match procs::get_affinity(pid) {
                Ok((proc_mask, sys_mask)) => link.send(Msg::Affinity { pid, proc_mask, sys_mask }),
                Err(_) => link.send(Msg::Failed("Reading affinity needs administrator rights".into())),
            }),
            Ask::SetAffinity(v, mask) => util::thread("affinity", move || after(v.iter().filter(|p| procs::set_affinity(**p, mask).is_err()).count(), "Changing affinity")),
            Ask::Dump(pid) => util::thread("dump", move || {
                let result = procs::dump(pid);
                link.send(Msg::Dumped { pid, result });
            }),
            Ask::Show(pid) => {
                if let Some(x) = wins::Lister::default().list().into_iter().find(|x| x.pid == pid) {
                    wins::activate(x.hwnd);
                }
            }
            Ask::Reveal(p) => super::show_in_files(&p),
            Ask::Properties(p) => return Some(Box::new(move |h| hand::properties(h, &[p]))),
            Ask::Web(q) => {
                let e = sheen_core::config::Config::load(&crate::app::file("config.toml")).search.engine;
                util::open(&e.url(&q));
            }
            Ask::Say(s) => {
                return Some(Box::new(move |h| {
                    sheen_platform::clipboard::write(h, &sheen_platform::clipboard::Clip::Text(s));
                }))
            }
            Ask::Picture(exe) => util::thread("icon", move || {
                let p = sheen_platform::apps::icon(&exe, 48).map(|p| Picture::new(p.w, p.h, p.bgra));
                link.send(Msg::Picture(exe, p));
            }),
            Ask::Starts => util::thread("starts", move || link.send(Msg::Starts(procs::starts()))),
            Ask::SetStart(s, on) => util::thread("starts", move || {
                if !procs::set_start(&s, on) {
                    link.send(Msg::Failed("This could not be changed".into()));
                }
                link.send(Msg::Starts(procs::starts()));
            }),
            Ask::Services => util::thread("services", move || link.send(Msg::Services(procs::services()))),
            Ask::SetService(n, on) => util::thread("services", move || {
                if !procs::set_service(&n, on) {
                    link.send(Msg::Failed("Windows did not allow this".into()));
                }
                // It takes a moment, longer if somebody has to say yes first.
                for _ in 0..3 {
                    std::thread::sleep(Duration::from_millis(900));
                    link.send(Msg::Services(procs::services()));
                }
            }),
            Ask::SetServiceMode(n, mode) => util::thread("services", move || {
                if !procs::set_service_mode(&n, mode) {
                    link.send(Msg::Failed("Changing service startup type needs administrator rights".into()));
                }
                link.send(Msg::Services(procs::services()));
            }),
            Ask::Gpu(idx) => {
                self.gpu_index.store(idx, Relaxed);
                let _ = self.now.send(());
            }
            Ask::Save(s) => {
                let _ = std::fs::write(crate::app::file(KEPT), s);
            }
            Ask::Run(line, admin) => util::thread("run", move || {
                let (exe, args) = raw::command(&line, |p| std::path::Path::new(p).exists());
                if !util::run(&exe, &args, admin) {
                    link.send(Msg::Failed(format!("Windows cannot find {exe}")));
                }
            }),
            Ask::Admin => {
                return Some(Box::new(|h| {
                    if let Ok(me) = std::env::current_exe() {
                        if util::run(&me.to_string_lossy(), "--tasks --again", true) {
                            unsafe {
                                let _ = PostMessageW(Some(util::hwnd(h)), WM_CLOSE, Default::default(), Default::default());
                            }
                        }
                    }
                }))
            }
        }
        None
    }
}

impl App for TasksApp {
    fn title(&self) -> String {
        "Task Manager".into()
    }
    fn frame(&mut self, c: &mut dyn Canvas, i: &Input, p: &Palette, size: (f32, f32), _: f32) -> Out {
        self.t.frame(c, i, p, size)
    }
    fn hear(&mut self, now: f64) -> bool {
        let mut any = false;
        while let Ok(m) = self.news.try_recv() {
            self.t.hear(m, now);
            any = true;
        }
        any
    }
    fn errands(&mut self, _: isize, _: f64) -> Vec<Errand> {
        self.t.asks().into_iter().filter_map(|a| self.answer(a)).collect()
    }
    fn shown(&mut self, on: bool) {
        self.seen.store(on, Relaxed);
    }
}

pub fn run() -> windows::core::Result<()> {
    const CLASS: windows::core::PCWSTR = w!("SheenTasks");
    // One is enough. The one that was just started as administrator takes the place of the other.
    if !std::env::args().any(|a| a == "--again") {
        if let Ok(h) = unsafe { FindWindowW(CLASS, &HSTRING::from("Task Manager")) } {
            wins::activate(util::id(h));
            return Ok(());
        }
    }
    let kind = Kind { class: CLASS, app_id: ID, icon: 3, name: "Task Manager", size: (1120.0, 740.0), least: (560.0, 380.0), over: None };
    window::run(kind, |win| {
        let (link, news) = Link::new(win);
        let (now, bell) = channel();
        let seen = Arc::new(AtomicBool::new(true));
        let gpu_index = Arc::new(AtomicUsize::new(0));
        let kept = std::fs::read_to_string(crate::app::file(KEPT)).unwrap_or_default();
        measure(link.clone(), bell, seen.clone(), gpu_index.clone());
        Box::new(TasksApp { t: Tasks::new(&kept), link, news, now, seen, gpu_index })
    })
}
