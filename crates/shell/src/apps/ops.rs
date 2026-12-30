//! Changing files. Copying, moving, deleting and renaming is done by the engine Windows itself uses for them, so its
//! progress window, its questions and its shield are the ones everybody knows.
use sheen_apps::files::{ConflictChoice, Msg, Op, OpId};
use sheen_apps::text::{ext_of, join, name_of, parent_of};
use sheen_apps::{pack, raw};
use sheen_core::i18n::tr;
use sheen_core::trf;
use sheen_platform::util::{hwnd, take};
use std::cell::RefCell;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::UI::Shell::*;

use super::Link;

/// What became of each thing: where it was, where it is now.
type Done = Rc<RefCell<Vec<(String, String)>>>;

static SHUTTING_DOWN: AtomicBool = AtomicBool::new(false);
static ACTIVE_CONTROLS: Mutex<Vec<Weak<OpControl>>> = Mutex::new(Vec::new());

/// Shared cancellation and interactive conflict-resolution channel for a background operation.
pub struct OpControl {
    cancelled: AtomicBool,
    reply: Mutex<Option<(ConflictChoice, bool)>>,
    wake: Condvar,
}

impl OpControl {
    pub fn new() -> Arc<Self> {
        let ctrl = Arc::new(Self { cancelled: AtomicBool::new(false), reply: Mutex::new(None), wake: Condvar::new() });
        let mut active = ACTIVE_CONTROLS.lock().unwrap_or_else(|e| e.into_inner());
        active.retain(|w| w.strong_count() > 0);
        active.push(Arc::downgrade(&ctrl));
        ctrl
    }
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        self.wake.notify_all();
    }
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire) || SHUTTING_DOWN.load(Ordering::Acquire)
    }
    pub fn resolve_conflict(&self, choice: ConflictChoice, apply_all: bool) {
        *self.reply.lock().unwrap_or_else(|e| e.into_inner()) = Some((choice, apply_all));
        self.wake.notify_all();
    }
    fn ask_conflict(&self, link: &Link<Msg>, id: OpId, path: String, is_dir: bool) -> (ConflictChoice, bool) {
        if self.is_cancelled() {
            return (ConflictChoice::Cancel, false);
        }
        *self.reply.lock().unwrap_or_else(|e| e.into_inner()) = None;
        link.send(Msg::Conflict { id, path, is_dir });
        let mut guard = self.reply.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if self.is_cancelled() {
                return (ConflictChoice::Cancel, false);
            }
            if let Some(res) = guard.take() {
                return res;
            }
            guard = self.wake.wait(guard).unwrap_or_else(|e| e.into_inner());
        }
    }
}

struct ConflictState {
    apply_all: Option<ConflictChoice>,
}
impl ConflictState {
    fn new() -> Self {
        Self { apply_all: None }
    }
    fn decide(&mut self, link: Option<&Link<Msg>>, ctrl: Option<&Arc<OpControl>>, id: OpId, path: String, is_dir: bool) -> ConflictChoice {
        if let Some(c) = self.apply_all {
            return c;
        }
        let (Some(link), Some(ctrl)) = (link, ctrl) else {
            return ConflictChoice::Skip;
        };
        let (choice, apply_all) = ctrl.ask_conflict(link, id, path, is_dir);
        if apply_all && choice != ConflictChoice::Cancel {
            self.apply_all = Some(choice);
        }
        choice
    }
}

#[implement(IFileOperationProgressSink)]
struct Sink {
    done: Done,
    current: Rc<RefCell<String>>,
    link: Option<Link<Msg>>,
    id: OpId,
    ctrl: Option<Arc<OpControl>>,
}

fn path_of(i: &Ref<IShellItem>) -> String {
    i.as_ref().and_then(|i| unsafe { i.GetDisplayName(SIGDN_FILESYSPATH).ok() }).map(take).unwrap_or_default()
}
impl Sink {
    fn note(&self, hr: HRESULT, from: &Ref<IShellItem>, to: &Ref<IShellItem>) {
        if hr.is_ok() {
            self.done.borrow_mut().push((path_of(from), path_of(to)));
        }
    }
    fn check_cancel(&self) -> Result<()> {
        if self.ctrl.as_ref().is_some_and(|c| c.is_cancelled()) {
            Err(Error::from_hresult(HRESULT::from_win32(ERROR_CANCELLED.0)))
        } else {
            Ok(())
        }
    }
    fn set_current(&self, item: &Ref<IShellItem>, fallback: Option<&PCWSTR>) {
        let s = path_of(item);
        let name = if !s.is_empty() {
            name_of(&s).to_string()
        } else if let Some(p) = fallback {
            unsafe { p.to_string().unwrap_or_default() }
        } else {
            String::new()
        };
        *self.current.borrow_mut() = name;
    }
}
#[allow(non_snake_case)]
impl IFileOperationProgressSink_Impl for Sink_Impl {
    fn StartOperations(&self) -> Result<()> {
        self.check_cancel()
    }
    fn FinishOperations(&self, _: HRESULT) -> Result<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, i: Ref<IShellItem>, new_name: &PCWSTR) -> Result<()> {
        self.check_cancel()?;
        self.set_current(&i, Some(new_name));
        Ok(())
    }
    fn PostRenameItem(&self, _: u32, i: Ref<IShellItem>, _: &PCWSTR, hr: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        self.note(hr, &i, &new);
        Ok(())
    }
    fn PreMoveItem(&self, _: u32, i: Ref<IShellItem>, _: Ref<IShellItem>, new_name: &PCWSTR) -> Result<()> {
        self.check_cancel()?;
        self.set_current(&i, Some(new_name));
        Ok(())
    }
    fn PostMoveItem(&self, _: u32, i: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, hr: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        self.note(hr, &i, &new);
        Ok(())
    }
    fn PreCopyItem(&self, _: u32, i: Ref<IShellItem>, _: Ref<IShellItem>, new_name: &PCWSTR) -> Result<()> {
        self.check_cancel()?;
        self.set_current(&i, Some(new_name));
        Ok(())
    }
    fn PostCopyItem(&self, _: u32, i: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, hr: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        self.note(hr, &i, &new);
        Ok(())
    }
    fn PreDeleteItem(&self, _: u32, i: Ref<IShellItem>) -> Result<()> {
        self.check_cancel()?;
        self.set_current(&i, None);
        Ok(())
    }
    fn PostDeleteItem(&self, _: u32, i: Ref<IShellItem>, hr: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        self.note(hr, &i, &new);
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, new_name: &PCWSTR) -> Result<()> {
        self.check_cancel()?;
        self.set_current(&Ref::default(), Some(new_name));
        Ok(())
    }
    fn PostNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, hr: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        if hr.is_ok() {
            self.done.borrow_mut().push((String::new(), path_of(&new)));
        }
        Ok(())
    }
    fn UpdateProgress(&self, work: u32, total: u32) -> Result<()> {
        self.check_cancel()?;
        if let Some(link) = &self.link {
            link.send(Msg::Progress { id: self.id, done: work as u64, total: total as u64, current: self.current.borrow().clone() });
        }
        Ok(())
    }
    fn ResetTimer(&self) -> Result<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> Result<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> Result<()> {
        Ok(())
    }
}

fn item(path: &str) -> Result<IShellItem> {
    let clean = raw::display_path(path);
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(&clean), None) }
}
/// Let the engine do something. What it did is the answer; a stop by the user is none that needs a word.
fn engine(
    owner: isize,
    flags: FILEOPERATION_FLAGS,
    id: OpId,
    link: Option<&Link<Msg>>,
    ctrl: Option<&Arc<OpControl>>,
    tell: impl FnOnce(&IFileOperation) -> Result<()>,
) -> Result<Vec<(String, String)>> {
    unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        op.SetOwnerWindow(hwnd(owner))?;
        op.SetOperationFlags(flags | FOFX_SHOWELEVATIONPROMPT | FOF_NOCONFIRMMKDIR)?;
        let done: Done = Rc::default();
        let sink: IFileOperationProgressSink = Sink { done: done.clone(), current: Rc::default(), link: link.cloned(), id, ctrl: ctrl.cloned() }.into();
        let cookie = op.Advise(&sink)?;
        tell(&op)?;
        let r = op.PerformOperations();
        let stopped = op.GetAnyOperationsAborted().is_ok_and(|b| b.as_bool()) || ctrl.is_some_and(|c| c.is_cancelled());
        let _ = op.Unadvise(cookie);
        // The engine has shown its own message for everything it could not do.
        if let Err(e) = r {
            let cancelled = [HRESULT::from_win32(ERROR_CANCELLED.0), HRESULT(0x80270000u32 as i32)].contains(&e.code());
            if !stopped && !cancelled && done.borrow().is_empty() {
                return Err(e);
            }
        }
        Ok(done.take())
    }
}
/// Only what was asked for, not every file inside a folder that was.
fn asked(done: Vec<(String, String)>, from: &[String]) -> Vec<(String, String)> {
    let norm = |s: &str| {
        let s = s.replace('/', "\\").to_lowercase();
        let s = s.strip_prefix(r"\\?\unc\").map(|r| format!(r"\\{r}")).or_else(|| s.strip_prefix(r"\\?\").map(str::to_string)).unwrap_or(s);
        s.trim_end_matches('\\').to_string()
    };
    let from: Vec<String> = from.iter().map(|f| norm(f)).collect();
    done.into_iter().filter(|(a, b)| !b.is_empty() && from.iter().any(|f| *f == norm(a))).collect()
}
fn changed(path: &str) {
    if let Some(dir) = parent_of(path) {
        unsafe { SHChangeNotify(SHCNE_UPDATEDIR, SHCNF_PATHW, Some(HSTRING::from(raw::display_path(&dir)).as_ptr() as _), None) }
    }
}
fn copy_dir_long(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let dst = to.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_long(&entry.path(), &dst)?;
        } else {
            std::fs::copy(entry.path(), dst)?;
        }
    }
    Ok(())
}
/// Move one thing to exactly there (optionally replacing an existing destination).
fn back(owner: isize, from: &str, to: &str, replace: bool) -> Result<()> {
    let lp_from = raw::long_path(from);
    let lp_to = raw::long_path(to);
    if !replace && Path::new(&lp_to).exists() {
        return Err(Error::from_hresult(HRESULT::from_win32(ERROR_ALREADY_EXISTS.0)));
    }
    if let Some(dir) = parent_of(&lp_to) {
        let _ = std::fs::create_dir_all(raw::long_path(&dir));
    }
    let is_dir = Path::new(&lp_from).is_dir();
    if replace && Path::new(&lp_to).exists() {
        if Path::new(&lp_to).is_dir() {
            let _ = std::fs::remove_dir_all(&lp_to);
        } else if is_dir {
            let _ = std::fs::remove_file(&lp_to);
        }
    }
    // Cross-volume directory move via IFileOperation (or Win32 long-path fallback if Shell rejects >260 chars).
    if is_dir && !raw::same_disk(from, to) {
        let dir = parent_of(to).ok_or_else(|| Error::from_hresult(HRESULT::from_win32(ERROR_PATH_NOT_FOUND.0)))?;
        let shell_ok = engine(owner, FOF_NOCONFIRMATION | FOF_NOERRORUI, OpId(0), None, None, |op| unsafe { op.MoveItem(&item(from)?, &item(&dir)?, &HSTRING::from(name_of(to)), None) })
            .is_ok_and(|d| !d.is_empty());
        if !shell_ok {
            if let Err(e) = copy_dir_long(Path::new(&lp_from), Path::new(&lp_to)).and_then(|_| std::fs::remove_dir_all(&lp_from)) {
                return Err(Error::from_hresult(HRESULT::from_win32(e.raw_os_error().unwrap_or(ERROR_ACCESS_DENIED.0 as i32) as u32)));
            }
        }
    } else {
        let flags = if replace { MOVEFILE_COPY_ALLOWED | MOVEFILE_REPLACE_EXISTING } else { MOVEFILE_COPY_ALLOWED };
        let moved = unsafe { MoveFileExW(&HSTRING::from(&lp_from), &HSTRING::from(&lp_to), flags) };
        if let Err(e) = moved {
            if e.code() == HRESULT::from_win32(ERROR_NOT_SAME_DEVICE.0) {
                let dir = parent_of(to).ok_or(e)?;
                let done = engine(owner, FOF_NOCONFIRMATION | FOF_NOERRORUI, OpId(0), None, None, |op| unsafe { op.MoveItem(&item(from)?, &item(&dir)?, &HSTRING::from(name_of(to)), None) })?;
                if done.is_empty() {
                    return Err(Error::from_hresult(HRESULT::from_win32(ERROR_CANCELLED.0)));
                }
            } else {
                return Err(e);
            }
        }
    }
    // Out of the bin: the note next to it is of no use any more.
    if let (Some(dir), Some(rest)) = (parent_of(&lp_from), name_of(&lp_from).strip_prefix("$R")) {
        if dir.to_lowercase().contains("\\$recycle.bin\\") {
            let _ = std::fs::remove_file(raw::long_path(&join(&dir, &format!("$I{rest}"))));
        }
    }
    changed(from);
    changed(to);
    Ok(())
}
/// Everything that is packed but no ZIP file: 7z, rar, tar and its relatives. Windows brings a tool that reads them. It
/// gets the open file and works where it belongs, so no name goes through its command line.
fn untar(from: &str, into: &str) -> std::result::Result<(), String> {
    let exe = Path::new(&std::env::var_os("SystemRoot").unwrap_or("C:\\Windows".into())).join("System32\\tar.exe");
    let file = std::fs::File::open(raw::long_path(from)).map_err(|e| e.to_string())?;
    let out = std::process::Command::new(exe).current_dir(raw::long_path(into)).args(["-x", "-f", "-"]).stdin(file).creation_flags(CREATE_NO_WINDOW.0).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&out.stderr);
    Err(said.lines().next().unwrap_or(tr("This did not work")).trim_start_matches("tar.exe: ").to_string())
}

/// Do it with live progress, conflict prompts, and cancellation support. Runs on a thread of its own.
pub fn run_with(owner: isize, id: OpId, op: Op, link: Option<Link<Msg>>, ctrl: Option<Arc<OpControl>>) -> Msg {
    let bad = |e: String| Msg::Done { id, made: vec![], undo: None, error: Some(e) };
    let fine = |made: Vec<String>, undo: Option<Op>| Msg::Done { id, made, undo, error: None };
    let cancelled = || fine(vec![], None);
    let made_one = |r: Result<Vec<(String, String)>>| match r {
        Ok(v) => {
            let made: Vec<String> = v.into_iter().map(|p| p.1).filter(|p| !p.is_empty()).collect();
            let undo = (!made.is_empty()).then(|| Op::Delete { paths: made.clone(), forever: false });
            fine(made, undo)
        }
        Err(e) => bad(e.message()),
    };
    let there = |dir: &str| {
        let dir = dir.to_string();
        move |n: &str| Path::new(&raw::long_path(&join(&dir, n))).exists()
    };
    let mut conflicts = ConflictState::new();
    match op {
        Op::Copy { from, into } => {
            let twin = from.iter().any(|f| parent_of(f).is_some_and(|p| p.trim_end_matches('\\').eq_ignore_ascii_case(into.trim_end_matches('\\'))));
            let mut plan: Vec<(String, Option<String>)> = Vec::new();
            let mut extra_flags = if twin { FOF_RENAMEONCOLLISION } else { Default::default() };
            for f in &from {
                if ctrl.as_ref().is_some_and(|c| c.is_cancelled()) {
                    return cancelled();
                }
                let dest = join(&into, name_of(f));
                if !twin && link.is_some() && Path::new(&raw::long_path(&dest)).exists() {
                    let is_dir = Path::new(&raw::long_path(f)).is_dir();
                    match conflicts.decide(link.as_ref(), ctrl.as_ref(), id, dest.clone(), is_dir) {
                        ConflictChoice::Skip => continue,
                        ConflictChoice::Cancel => return cancelled(),
                        ConflictChoice::Replace => {
                            extra_flags |= FOF_NOCONFIRMATION;
                            plan.push((f.clone(), None));
                        }
                        ConflictChoice::KeepBoth => {
                            let free = raw::free_name(&dest, is_dir, |p| Path::new(&raw::long_path(p)).exists());
                            plan.push((f.clone(), Some(name_of(&free).to_string())));
                        }
                    }
                } else {
                    plan.push((f.clone(), None));
                }
            }
            if plan.is_empty() {
                return cancelled();
            }
            let r = engine(owner, extra_flags, id, link.as_ref(), ctrl.as_ref(), |op| {
                let to = item(&into)?;
                for (f, new_name) in &plan {
                    let nw = new_name.as_ref().map(HSTRING::from);
                    let np = nw.as_ref().map_or(PCWSTR::null(), |h| PCWSTR(h.as_ptr()));
                    unsafe { op.CopyItem(&item(f)?, &to, np, None)? };
                }
                Ok(())
            });
            made_one(r.map(|v| asked(v, &from)))
        }
        Op::Move { from, into } => {
            let mut plan: Vec<(String, Option<String>)> = Vec::new();
            let mut extra_flags = FILEOPERATION_FLAGS::default();
            for f in &from {
                if ctrl.as_ref().is_some_and(|c| c.is_cancelled()) {
                    return cancelled();
                }
                let dest = join(&into, name_of(f));
                if link.is_some() && Path::new(&raw::long_path(&dest)).exists() {
                    let is_dir = Path::new(&raw::long_path(f)).is_dir();
                    match conflicts.decide(link.as_ref(), ctrl.as_ref(), id, dest.clone(), is_dir) {
                        ConflictChoice::Skip => continue,
                        ConflictChoice::Cancel => return cancelled(),
                        ConflictChoice::Replace => {
                            extra_flags |= FOF_NOCONFIRMATION;
                            plan.push((f.clone(), None));
                        }
                        ConflictChoice::KeepBoth => {
                            let free = raw::free_name(&dest, is_dir, |p| Path::new(&raw::long_path(p)).exists());
                            plan.push((f.clone(), Some(name_of(&free).to_string())));
                        }
                    }
                } else {
                    plan.push((f.clone(), None));
                }
            }
            if plan.is_empty() {
                return cancelled();
            }
            let r = engine(owner, extra_flags, id, link.as_ref(), ctrl.as_ref(), |op| {
                let to = item(&into)?;
                for (f, new_name) in &plan {
                    let nw = new_name.as_ref().map(HSTRING::from);
                    let np = nw.as_ref().map_or(PCWSTR::null(), |h| PCWSTR(h.as_ptr()));
                    unsafe { op.MoveItem(&item(f)?, &to, np, None)? };
                }
                Ok(())
            });
            match r {
                Ok(v) => {
                    let v = asked(v, &from);
                    let pairs: Vec<_> = v.iter().map(|(a, b)| (b.clone(), a.clone())).collect();
                    fine(v.into_iter().map(|p| p.1).collect(), (!pairs.is_empty()).then_some(Op::Back { pairs }))
                }
                Err(e) => bad(e.message()),
            }
        }
        Op::Rename { path, mut name } => {
            let mut flags = FILEOPERATION_FLAGS::default();
            if let Some(dir) = parent_of(&path) {
                let dest = join(&dir, &name);
                if link.is_some() && !dest.eq_ignore_ascii_case(&path) && Path::new(&raw::long_path(&dest)).exists() {
                    let is_dir = Path::new(&raw::long_path(&path)).is_dir();
                    match conflicts.decide(link.as_ref(), ctrl.as_ref(), id, dest.clone(), is_dir) {
                        ConflictChoice::Skip | ConflictChoice::Cancel => return cancelled(),
                        ConflictChoice::Replace => flags |= FOF_NOCONFIRMATION,
                        ConflictChoice::KeepBoth => {
                            let free = raw::free_name(&dest, is_dir, |p| Path::new(&raw::long_path(p)).exists());
                            name = name_of(&free).to_string();
                        }
                    }
                }
            }
            match engine(owner, flags, id, link.as_ref(), ctrl.as_ref(), |op| unsafe { op.RenameItem(&item(&path)?, &HSTRING::from(&name), None) }) {
                Ok(v) => {
                    let new = v.into_iter().map(|p| p.1).find(|p| !p.is_empty());
                    let undo = new.clone().map(|n| Op::Back { pairs: vec![(n, path)] });
                    fine(new.into_iter().collect(), undo)
                }
                Err(e) => bad(e.message()),
            }
        }
        Op::RenameBatch { pairs } => {
            let mut plan: Vec<(String, String)> = Vec::with_capacity(pairs.len());
            let mut flags = FILEOPERATION_FLAGS::default();
            for (path, mut name) in pairs {
                if ctrl.as_ref().is_some_and(|c| c.is_cancelled()) {
                    return cancelled();
                }
                if name.is_empty() || name_of(&path) == name {
                    continue;
                }
                if let Some(dir) = parent_of(&path) {
                    let dest = join(&dir, &name);
                    if link.is_some() && !dest.eq_ignore_ascii_case(&path) && Path::new(&raw::long_path(&dest)).exists() {
                        let is_dir = Path::new(&raw::long_path(&path)).is_dir();
                        match conflicts.decide(link.as_ref(), ctrl.as_ref(), id, dest.clone(), is_dir) {
                            ConflictChoice::Skip => continue,
                            ConflictChoice::Cancel => return cancelled(),
                            ConflictChoice::Replace => flags |= FOF_NOCONFIRMATION,
                            ConflictChoice::KeepBoth => {
                                let free = raw::free_name(&dest, is_dir, |p| Path::new(&raw::long_path(p)).exists());
                                name = name_of(&free).to_string();
                            }
                        }
                    }
                }
                plan.push((path, name));
            }
            if plan.is_empty() {
                return cancelled();
            }
            let src_paths: Vec<String> = plan.iter().map(|(p, _)| p.clone()).collect();
            match engine(owner, flags, id, link.as_ref(), ctrl.as_ref(), |op| {
                for (path, name) in &plan {
                    unsafe { op.RenameItem(&item(path)?, &HSTRING::from(name), None)? };
                }
                Ok(())
            }) {
                Ok(v) => {
                    let v = asked(v, &src_paths);
                    let undo_pairs: Vec<(String, String)> = v.iter().map(|(old, new)| (new.clone(), name_of(old).to_string())).collect();
                    let made: Vec<String> = v.into_iter().map(|(_, new)| new).collect();
                    fine(made, (!undo_pairs.is_empty()).then_some(Op::RenameBatch { pairs: undo_pairs }))
                }
                Err(e) => bad(e.message()),
            }
        }
        Op::Delete { paths, forever } => {
            if paths.iter().all(|p| p.to_lowercase().contains("\\$recycle.bin\\")) {
                return empty_some(owner, id, paths);
            }
            // Into the bin without a question, but with a warning about whatever is too big for it. For good only
            // after Windows has asked.
            let flags = if forever { Default::default() } else { FOF_ALLOWUNDO | FOFX_RECYCLEONDELETE | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING };
            let r = engine(owner, flags, id, link.as_ref(), ctrl.as_ref(), |op| paths.iter().try_for_each(|p| unsafe { op.DeleteItem(&item(p)?, None) }));
            let done = match r {
                Ok(d) => d,
                Err(e) => return bad(e.message()),
            };
            if forever {
                return fine(vec![], None);
            }
            // Capture recycled `$R...` paths directly from `IFileOperationProgressSink::PostDeleteItem` (no `$Recycle.Bin` scan).
            let pairs: Vec<(String, String)> = asked(done, &paths).into_iter().map(|(orig, recycled)| (recycled, orig)).collect();
            fine(vec![], (!pairs.is_empty()).then_some(Op::Back { pairs }))
        }
        Op::NewFolder { into } => {
            let name = raw::free_name("New folder", true, there(&into));
            made_one(engine(owner, Default::default(), id, link.as_ref(), ctrl.as_ref(), |op| unsafe { op.NewItem(&item(&into)?, FILE_ATTRIBUTE_DIRECTORY.0, &HSTRING::from(&name), None, None) }))
        }
        Op::NewFile { into, name } => {
            let name = raw::free_name(&name, false, there(&into));
            made_one(engine(owner, Default::default(), id, link.as_ref(), ctrl.as_ref(), |op| unsafe { op.NewItem(&item(&into)?, FILE_ATTRIBUTE_NORMAL.0, &HSTRING::from(&name), None, None) }))
        }
        Op::Zip { paths, into } => {
            let Some(first) = paths.first() else { return fine(vec![], None) };
            let base = if paths.len() == 1 { name_of(first) } else { name_of(&into) }.trim_end_matches([':', '\\']);
            let stem = if paths.len() == 1 && !Path::new(&raw::long_path(first)).is_dir() { base.rfind('.').filter(|i| *i > 0).map_or(base, |i| &base[..i]) } else { base };
            let name = raw::free_name(&format!("{}.zip", if stem.is_empty() { "Files" } else { stem }), false, there(&into));
            let made = join(&into, &name);
            let input_paths: Vec<_> = paths.iter().map(Into::into).collect();
            let res = pack::pack_with(
                &input_paths,
                Path::new(&made),
                |done, total, cur| {
                    if let Some(l) = &link {
                        l.send(Msg::Progress { id, done, total, current: cur.to_string() });
                    }
                },
                || ctrl.as_ref().is_some_and(|c| c.is_cancelled()),
            );
            match res {
                Ok(()) => fine(vec![made.clone()], Some(Op::Delete { paths: vec![made], forever: false })),
                Err(e) if e == "Cancelled" => cancelled(),
                Err(e) => bad(e),
            }
        }
        Op::Unzip { path, into } => {
            let base = name_of(&path);
            let stem = base.rfind('.').filter(|i| *i > 0).map_or(base, |i| &base[..i]).trim_end_matches(".tar");
            let dir = join(&into, &raw::free_name(stem, true, there(&into)));
            let lp_dir = raw::long_path(&dir);
            if let Err(e) = std::fs::create_dir(&lp_dir) {
                return bad(e.to_string());
            }
            let is_zip = ext_of(&path) == "zip";
            let done = if is_zip {
                pack::unpack_with(
                    Path::new(&path),
                    Path::new(&dir),
                    |done, total, cur| {
                        if let Some(l) = &link {
                            l.send(Msg::Progress { id, done, total, current: cur.to_string() });
                        }
                    },
                    || ctrl.as_ref().is_some_and(|c| c.is_cancelled()),
                )
            } else {
                untar(&path, &dir)
            };
            match done {
                Ok(()) => fine(vec![dir.clone()], Some(Op::Delete { paths: vec![dir], forever: false })),
                Err(e) => {
                    let _ = std::fs::remove_dir_all(&lp_dir);
                    if e == "Cancelled" {
                        cancelled()
                    } else if is_zip && pack::is_encrypted_zip(Path::new(&path)) {
                        bad(tr("Password-protected archive: encrypted entries cannot be extracted yet.").into())
                    } else {
                        bad(e)
                    }
                }
            }
        }
        Op::ZipExtract { archive, entries, into } => {
            let is_zip = pack::is_zip_ext(&archive);
            if entries.is_empty() {
                let base = name_of(&archive);
                let stem = base.rfind('.').filter(|i| *i > 0).map_or(base, |i| &base[..i]).trim_end_matches(".tar");
                let dir = join(&into, &raw::free_name(stem, true, there(&into)));
                let lp_dir = raw::long_path(&dir);
                if let Err(e) = std::fs::create_dir_all(&lp_dir) {
                    return bad(e.to_string());
                }
                let res = if is_zip {
                    pack::unpack_with(
                        Path::new(&archive),
                        Path::new(&dir),
                        |done, total, cur| {
                            if let Some(l) = &link {
                                l.send(Msg::Progress { id, done, total, current: cur.to_string() });
                            }
                        },
                        || ctrl.as_ref().is_some_and(|c| c.is_cancelled()),
                    )
                } else {
                    untar(&archive, &dir)
                };
                match res {
                    Ok(()) => {
                        changed(&dir);
                        fine(vec![dir.clone()], Some(Op::Delete { paths: vec![dir], forever: false }))
                    }
                    Err(e) => {
                        let _ = std::fs::remove_dir_all(&lp_dir);
                        if e == "Cancelled" {
                            cancelled()
                        } else if is_zip && pack::is_encrypted_zip(Path::new(&archive)) {
                            bad(tr("Password-protected archive: encrypted entries cannot be extracted yet.").into())
                        } else {
                            bad(e)
                        }
                    }
                }
            } else {
                let res = if is_zip {
                    pack::extract_selected_with(
                        Path::new(&archive),
                        &entries,
                        Path::new(&into),
                        |done, total, cur| {
                            if let Some(l) = &link {
                                l.send(Msg::Progress { id, done, total, current: cur.to_string() });
                            }
                        },
                        || ctrl.as_ref().is_some_and(|c| c.is_cancelled()),
                    )
                } else {
                    pack::extract_foreign_selected(Path::new(&archive), &entries, Path::new(&into))
                };
                match res {
                    Ok(paths) => {
                        let made: Vec<String> = paths.into_iter().map(|p| raw::display_path(&p.to_string_lossy())).collect();
                        if let Some(first) = made.first() {
                            changed(first);
                        }
                        let undo = (!made.is_empty()).then(|| Op::Delete { paths: made.clone(), forever: false });
                        fine(made, undo)
                    }
                    Err(e) if e == "Cancelled" => cancelled(),
                    Err(_) if is_zip && pack::is_encrypted_zip(Path::new(&archive)) => bad(tr("Password-protected archive: encrypted entries cannot be extracted yet.").into()),
                    Err(e) => bad(e),
                }
            }
        }
        Op::ZipAdd { archive, inner, paths } => {
            if !pack::is_writable_archive(&archive) {
                return bad(tr("This archive format is read-only").into());
            }
            let input_paths: Vec<std::path::PathBuf> = paths.iter().map(Into::into).collect();
            let res = pack::add_entries_with(
                Path::new(&archive),
                &inner,
                &input_paths,
                |done, total, cur| {
                    if let Some(l) = &link {
                        l.send(Msg::Progress { id, done, total, current: cur.to_string() });
                    }
                },
                || ctrl.as_ref().is_some_and(|c| c.is_cancelled()),
            );
            match res {
                Ok(added) => {
                    changed(&archive);
                    let made: Vec<String> = added.iter().map(|rel| pack::entry_path(&archive, rel)).collect();
                    fine(made, None)
                }
                Err(e) if e == "Cancelled" => cancelled(),
                Err(e) => bad(e),
            }
        }
        Op::ZipDelete { archive, entries } => {
            if !pack::is_writable_archive(&archive) {
                return bad(tr("This archive format is read-only").into());
            }
            let res = pack::delete_entries_with(
                Path::new(&archive),
                &entries,
                |done, total, cur| {
                    if let Some(l) = &link {
                        l.send(Msg::Progress { id, done, total, current: cur.to_string() });
                    }
                },
                || ctrl.as_ref().is_some_and(|c| c.is_cancelled()),
            );
            match res {
                Ok(()) => {
                    changed(&archive);
                    fine(vec![], None)
                }
                Err(e) if e == "Cancelled" => cancelled(),
                Err(e) => bad(e),
            }
        }
        Op::ZipRename { archive, entry, name } => {
            if !pack::is_writable_archive(&archive) {
                return bad(tr("This archive format is read-only").into());
            }
            let norm_old = pack::norm_inner(&entry);
            let old_leaf = norm_old.rsplit('/').next().unwrap_or("").to_string();
            match pack::rename_entry_with(Path::new(&archive), &entry, &name) {
                Ok(new_inner) => {
                    changed(&archive);
                    let made = vec![pack::entry_path(&archive, &new_inner)];
                    let undo = (!old_leaf.is_empty() && new_inner != norm_old).then_some(Op::ZipRename { archive, entry: new_inner, name: old_leaf });
                    fine(made, undo)
                }
                Err(e) => bad(e),
            }
        }
        Op::ZipNewFolder { archive, inner } => {
            if !pack::is_writable_archive(&archive) {
                return bad(tr("This archive format is read-only").into());
            }
            match pack::create_dir_entry(Path::new(&archive), &inner, "New folder") {
                Ok(created) => {
                    changed(&archive);
                    let made = vec![pack::entry_path(&archive, &created)];
                    let undo = Some(Op::ZipDelete { archive, entries: vec![created] });
                    fine(made, undo)
                }
                Err(e) => bad(e),
            }
        }
        Op::Back { pairs } => {
            let total = pairs.len() as u64;
            let mut made = vec![];
            let mut redo_pairs = vec![];
            let mut from_bin = false;
            let mut error = None;
            for (idx, (from, to)) in pairs.into_iter().enumerate() {
                if ctrl.as_ref().is_some_and(|c| c.is_cancelled()) {
                    break;
                }
                if let Some(l) = &link {
                    l.send(Msg::Progress { id, done: idx as u64, total, current: name_of(&to).to_string() });
                }
                let lp_from = raw::long_path(&from);
                let lp_to = raw::long_path(&to);
                let is_dir = Path::new(&lp_from).is_dir();
                let mut target = to.clone();
                let mut replace = false;
                if Path::new(&lp_to).exists() {
                    match conflicts.decide(link.as_ref(), ctrl.as_ref(), id, to.clone(), is_dir) {
                        ConflictChoice::Skip => continue,
                        ConflictChoice::Cancel => break,
                        ConflictChoice::Replace => replace = true,
                        ConflictChoice::KeepBoth => {
                            target = raw::free_name(&to, is_dir, |p| Path::new(&raw::long_path(p)).exists());
                        }
                    }
                }
                match back(owner, &from, &target, replace) {
                    Ok(()) => {
                        if from.to_lowercase().contains("\\$recycle.bin\\") {
                            from_bin = true;
                        } else {
                            redo_pairs.push((target.clone(), from));
                        }
                        made.push(target);
                    }
                    Err(e) if e.code() == HRESULT::from_win32(ERROR_ALREADY_EXISTS.0) || e.code() == HRESULT::from_win32(ERROR_FILE_EXISTS.0) => {
                        error = Some(trf!("There already is something called {}", name_of(&target)));
                        break;
                    }
                    Err(e) => {
                        error = Some(e.message());
                        break;
                    }
                }
            }
            if let Some(l) = &link {
                l.send(Msg::Progress { id, done: total, total, current: String::new() });
            }
            // Those who are in the bin at that moment see nothing arrive there.
            let made: Vec<String> = made.into_iter().filter(|m| Path::new(&raw::long_path(m)).exists()).collect();
            let undo = if from_bin && !made.is_empty() {
                Some(Op::Delete { paths: made.clone(), forever: false })
            } else if !redo_pairs.is_empty() {
                Some(Op::Back { pairs: redo_pairs })
            } else {
                None
            };
            Msg::Done { id, made, undo, error }
        }
    }
}

/// Some things in the bin, for good.
fn empty_some(owner: isize, id: OpId, paths: Vec<String>) -> Msg {
    use windows::Win32::UI::WindowsAndMessaging::*;
    let what = if paths.len() == 1 { tr("Delete this item permanently?").to_string() } else { trf!("Delete these {} items permanently?", paths.len()) };
    let sure =
        unsafe { MessageBoxW(Some(hwnd(owner)), &HSTRING::from(format!("{what}\n{}", tr("This cannot be undone."))), &HSTRING::from(tr("Recycle Bin")), MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) }
            == IDYES;
    let mut error = None;
    for p in paths.iter().filter(|_| sure) {
        let lp = raw::long_path(p);
        let gone = if Path::new(&lp).is_dir() { std::fs::remove_dir_all(&lp) } else { std::fs::remove_file(&lp) };
        match gone {
            Ok(()) => {
                if let (Some(dir), Some(rest)) = (parent_of(&lp), name_of(&lp).strip_prefix("$R")) {
                    let _ = std::fs::remove_file(raw::long_path(&join(&dir, &format!("$I{rest}"))));
                }
            }
            Err(e) => error = Some(e.to_string()),
        }
    }
    unsafe { SHChangeNotify(SHCNE_UPDATEIMAGE, SHCNF_DWORD, None, None) };
    Msg::Done { id, made: vec![], undo: None, error }
}

static BUSY_STATE: Mutex<usize> = Mutex::new(0);
static BUSY_DONE: Condvar = Condvar::new();

/// Graceful, bounded shutdown: wakes pending conflict prompts/ops and avoids blocking indefinitely.
pub fn finish() {
    SHUTTING_DOWN.store(true, Ordering::Release);
    {
        let mut active = ACTIVE_CONTROLS.lock().unwrap_or_else(|e| e.into_inner());
        for w in active.drain(..) {
            if let Some(c) = w.upgrade() {
                c.cancel();
            }
        }
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut count = BUSY_STATE.lock().unwrap_or_else(|e| e.into_inner());
    while *count > 0 {
        let rem = deadline.saturating_duration_since(Instant::now());
        if rem.is_zero() {
            break;
        }
        let (next, res) = BUSY_DONE.wait_timeout(count, rem).unwrap_or_else(|e| e.into_inner());
        count = next;
        if res.timed_out() && *count > 0 {
            break;
        }
    }
}
/// Counted from before its thread starts until it is done.
pub struct Busy;
impl Busy {
    pub fn new() -> Busy {
        *BUSY_STATE.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        Busy
    }
}
impl Drop for Busy {
    fn drop(&mut self) {
        let mut count = BUSY_STATE.lock().unwrap_or_else(|e| e.into_inner());
        *count = count.saturating_sub(1);
        if *count == 0 {
            BUSY_DONE.notify_all();
        }
    }
}
