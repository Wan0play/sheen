//! Files and Task Manager: windows of their own, each in a process of its own, so that neither can take the bar down and
//! the bar can be started again without closing them.
#[cfg(feature = "check")]
pub mod check;
pub mod demo;
pub(crate) mod disk;
pub mod files;
mod hand;
mod ink;
mod ops;
pub(crate) mod procs;
mod reel;
pub mod tasks;
mod window;
pub use window::{dirty as look_again, poked};

use sheen_platform::util;
use std::process::Command;
use std::sync::mpsc::{channel, Receiver, Sender};

/// How a worker reports to a window.
pub struct Link<M> {
    tx: Sender<M>,
    pub win: isize,
}
impl<M> Clone for Link<M> {
    fn clone(&self) -> Self {
        Link { tx: self.tx.clone(), win: self.win }
    }
}
impl<M> Link<M> {
    fn new(win: isize) -> (Self, Receiver<M>) {
        let (tx, rx) = channel();
        (Link { tx, win }, rx)
    }
    pub fn send(&self, m: M) {
        if self.tx.send(m).is_ok() {
            window::wake(self.win);
        }
    }
}

fn quote_arg(s: &str) -> String {
    if s.is_empty() || s.contains([' ', '\t', '"']) {
        format!("\"{}\"", s.replace('"', "\\\""))
    } else {
        s.to_string()
    }
}

fn start(args: &[&str]) {
    if let Ok(exe) = std::env::current_exe() {
        // The new window may come to the front. Keys that the hook kept to itself do not count as input for us.
        util::earn_foreground();
        sheen_platform::wins::let_forward();
        let _ = Command::new(exe).args(args).spawn();
    }
}
fn start_unelevated(args: &[&str]) {
    if sheen_platform::wins::self_elevated() {
        if let Ok(exe) = std::env::current_exe() {
            util::earn_foreground();
            sheen_platform::wins::let_forward();
            let line = args.iter().map(|a| quote_arg(a)).collect::<Vec<_>>().join(" ");
            if util::run_unelevated(&exe.to_string_lossy(), &line) {
                return;
            }
        }
    }
    start(args);
}
/// A window with a folder, or with `home`, `pc` or `bin`.
pub fn open_files(what: &str) {
    start_unelevated(&["--files", what]);
}
/// The folder something is in, with that selected.
pub fn show_in_files(path: &str) {
    start_unelevated(&["--files", "--select", path]);
}
/// Choose files for another program, which asks with this dialog of Windows. Comes back when that is over.
pub fn ask_files(dialog: isize) {
    if let Ok(exe) = std::env::current_exe() {
        util::earn_foreground();
        sheen_platform::wins::let_forward();
        let _ = Command::new(exe).args(["--files", "--ask", &dialog.to_string()]).status();
    }
}
pub fn open_tasks() {
    start(&["--tasks"]);
}
pub fn open_tasks_locks(path: &str) {
    start(&["--tasks", "--locks", path]);
}
/// The newest window of Files comes to the front. `false` if there is none.
pub fn bring_files() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    match unsafe { FindWindowW(windows::core::w!("SheenFiles"), None) } {
        Ok(h) if !h.is_invalid() => {
            util::earn_foreground();
            sheen_platform::wins::activate(h.0 as isize);
            true
        }
        _ => false,
    }
}

/// The number of its icon in this program, if it is one of the two.
pub fn icon(id: &str) -> Option<u16> {
    match id {
        files::ID => Some(2),
        tasks::ID => Some(3),
        _ => None,
    }
}
/// Start one of the two by its id. `false` if it is some other app.
pub fn launch(id: &str, admin: bool) -> bool {
    match id {
        tasks::ID if admin => {
            let exe = std::env::current_exe().unwrap_or_default();
            util::run(&exe.to_string_lossy(), "--tasks", true);
        }
        files::ID => open_files("home"),
        tasks::ID => open_tasks(),
        _ => return false,
    }
    true
}
/// Something is to be opened that one of the two can show, and may: `own` says which are switched on.
pub fn takes(what: &str, own: (bool, bool)) -> bool {
    if sheen_core::tasks::stand_in(what, false, own.1).is_some() {
        open_tasks();
    } else if own.0 && what == "shell:RecycleBinFolder" {
        open_files("bin");
    } else if own.0 && sheen_core::tasks::is_pc(what) {
        open_files("pc");
    } else if own.0 && std::path::Path::new(what).is_absolute() && (std::path::Path::new(what).is_dir() || sheen_apps::pack::split_any_archive_path(what).is_some()) {
        open_files(what);
    } else {
        return false;
    }
    true
}

/// Run as one of the two, if that is what the program was started for.
pub fn main(args: &[String]) -> Option<windows::core::Result<()>> {
    let arg = |i: usize| args.get(i).map_or("", |s| s.as_str());
    let _ = std::fs::create_dir_all(util::data_dir());
    // Whoever started us may have been in a folder of some disk, and being in it keeps that disk from being taken out or formatted.
    if matches!(arg(0), "--files" | "--tasks") {
        let _ = std::env::set_current_dir(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\".into()));
    }
    match arg(0) {
        "--files" if arg(1) == "--ask" => Some(ready(|| files::ask(arg(2).parse().unwrap_or(0)))),
        "--files" => {
            let (what, choose) = if arg(1) == "--select" {
                match sheen_apps::text::parent_of(arg(2)) {
                    Some(p) => (p, Some(arg(2).to_string())),
                    None => (arg(2).to_string(), None),
                }
            } else {
                (arg(1).to_string(), None)
            };
            Some(ready(|| files::run(&what, choose)))
        }
        "--tasks" => Some(ready(tasks::run)),
        _ => None,
    }
}
/// The thread needs a dispatcher queue for the compositor and OLE for dragging.
fn ready(f: impl FnOnce() -> windows::core::Result<()>) -> windows::core::Result<()> {
    use windows::Win32::System::Ole::*;
    use windows::Win32::System::WinRT::*;
    unsafe {
        OleInitialize(None)?;
        let _queue = CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA })?;
        let r = f();
        // Whatever still runs, runs for a window that is gone, except for files that are being copied: those threads
        // are counted.
        ops::finish();
        r
    }
}
