//! Changing files. Copying, moving, deleting and renaming is done by the engine Windows itself uses for them, so its
//! progress window, its questions and its shield are the ones everybody knows.
use super::disk;
use sheen_apps::files::{Msg, Op};
use sheen_apps::text::{ext_of, join, name_of, parent_of};
use sheen_apps::{pack, raw};
use sheen_platform::util::{hwnd, take};
use std::cell::RefCell;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::rc::Rc;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::UI::Shell::*;

/// What became of each thing: where it was, where it is now.
type Done = Rc<RefCell<Vec<(String, String)>>>;

#[implement(IFileOperationProgressSink)]
struct Sink(Done);

fn path_of(i: &Ref<IShellItem>) -> String {
    i.as_ref().and_then(|i| unsafe { i.GetDisplayName(SIGDN_FILESYSPATH).ok() }).map(take).unwrap_or_default()
}
impl Sink {
    fn note(&self, hr: HRESULT, from: &Ref<IShellItem>, to: &Ref<IShellItem>) {
        if hr.is_ok() {
            self.0.borrow_mut().push((path_of(from), path_of(to)));
        }
    }
}
#[allow(non_snake_case)]
impl IFileOperationProgressSink_Impl for Sink_Impl {
    fn StartOperations(&self) -> Result<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> Result<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostRenameItem(&self, _: u32, i: Ref<IShellItem>, _: &PCWSTR, hr: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        self.note(hr, &i, &new);
        Ok(())
    }
    fn PreMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostMoveItem(&self, _: u32, i: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, hr: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        self.note(hr, &i, &new);
        Ok(())
    }
    fn PreCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostCopyItem(&self, _: u32, i: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, hr: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        self.note(hr, &i, &new);
        Ok(())
    }
    fn PreDeleteItem(&self, _: u32, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn PostDeleteItem(&self, _: u32, i: Ref<IShellItem>, hr: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        self.note(hr, &i, &new);
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, hr: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        if hr.is_ok() {
            self.0.borrow_mut().push((String::new(), path_of(&new)));
        }
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> {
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
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None) }
}
/// Let the engine do something. What it did is the answer; a stop by the user is none that needs a word.
fn engine(owner: isize, flags: FILEOPERATION_FLAGS, tell: impl FnOnce(&IFileOperation) -> Result<()>) -> Result<Vec<(String, String)>> {
    unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        op.SetOwnerWindow(hwnd(owner))?;
        op.SetOperationFlags(flags | FOFX_SHOWELEVATIONPROMPT | FOF_NOCONFIRMMKDIR)?;
        let done: Done = Rc::default();
        let sink: IFileOperationProgressSink = Sink(done.clone()).into();
        let cookie = op.Advise(&sink)?;
        tell(&op)?;
        let r = op.PerformOperations();
        let stopped = op.GetAnyOperationsAborted().is_ok_and(|b| b.as_bool());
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
        unsafe { SHChangeNotify(SHCNE_UPDATEDIR, SHCNF_PATHW, Some(HSTRING::from(dir).as_ptr() as _), None) }
    }
}
/// Move one thing to exactly there, never over something else.
fn back(owner: isize, from: &str, to: &str) -> Result<()> {
    if Path::new(to).exists() {
        return Err(Error::from_hresult(HRESULT::from_win32(ERROR_ALREADY_EXISTS.0)));
    }
    if let Some(dir) = parent_of(to) {
        let _ = std::fs::create_dir_all(&dir);
    }
    let moved = unsafe { MoveFileExW(&HSTRING::from(from), &HSTRING::from(to), MOVEFILE_COPY_ALLOWED) };
    if let Err(e) = moved {
        if e.code() == HRESULT::from_win32(ERROR_NOT_SAME_DEVICE.0) {
            let dir = parent_of(to).ok_or(e)?;
            let done = engine(owner, Default::default(), |op| unsafe { op.MoveItem(&item(from)?, &item(&dir)?, &HSTRING::from(name_of(to)), None) })?;
            if done.is_empty() {
                return Err(Error::from_hresult(HRESULT::from_win32(ERROR_CANCELLED.0)));
            }
        } else {
            return Err(e);
        }
    }
    // Out of the bin: the note next to it is of no use any more.
    if let (Some(dir), Some(rest)) = (parent_of(from), name_of(from).strip_prefix("$R")) {
        if dir.to_lowercase().contains("\\$recycle.bin\\") {
            let _ = std::fs::remove_file(join(&dir, &format!("$I{rest}")));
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
    let file = std::fs::File::open(from).map_err(|e| e.to_string())?;
    let out = std::process::Command::new(exe).current_dir(into).args(["-x", "-f", "-"]).stdin(file).creation_flags(CREATE_NO_WINDOW.0).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&out.stderr);
    Err(said.lines().next().unwrap_or("This did not work").trim_start_matches("tar.exe: ").to_string())
}

/// Do it, and say how it can be undone. Runs on a thread of its own.
pub fn run(owner: isize, op: Op) -> Msg {
    let bad = |e: String| Msg::Done { made: vec![], undo: None, error: Some(e) };
    let fine = |made: Vec<String>, undo: Option<Op>| Msg::Done { made, undo, error: None };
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
        move |n: &str| Path::new(&join(&dir, n)).exists()
    };
    match op {
        Op::Copy { from, into } => {
            // Next to itself a copy gets another name.
            let twin = from.iter().any(|f| parent_of(f).is_some_and(|p| p.trim_end_matches('\\').eq_ignore_ascii_case(into.trim_end_matches('\\'))));
            let r = engine(owner, if twin { FOF_RENAMEONCOLLISION } else { Default::default() }, |op| {
                let to = item(&into)?;
                from.iter().try_for_each(|f| unsafe { op.CopyItem(&item(f)?, &to, None, None) })
            });
            made_one(r.map(|v| asked(v, &from)))
        }
        Op::Move { from, into } => {
            let r = engine(owner, Default::default(), |op| {
                let to = item(&into)?;
                from.iter().try_for_each(|f| unsafe { op.MoveItem(&item(f)?, &to, None, None) })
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
        Op::Rename { path, name } => match engine(owner, Default::default(), |op| unsafe { op.RenameItem(&item(&path)?, &HSTRING::from(&name), None) }) {
            Ok(v) => {
                let new = v.into_iter().map(|p| p.1).find(|p| !p.is_empty());
                let undo = new.clone().map(|n| Op::Back { pairs: vec![(n, path)] });
                fine(new.into_iter().collect(), undo)
            }
            Err(e) => bad(e.message()),
        },
        Op::Delete { paths, forever } => {
            if paths.iter().all(|p| p.to_lowercase().contains("\\$recycle.bin\\")) {
                return empty_some(owner, paths);
            }
            // Into the bin without a question, but with a warning about whatever is too big for it. For good only
            // after Windows has asked.
            let flags = if forever { Default::default() } else { FOF_ALLOWUNDO | FOFX_RECYCLEONDELETE | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING };
            let r = engine(owner, flags, |op| paths.iter().try_for_each(|p| unsafe { op.DeleteItem(&item(p)?, None) }));
            if let Err(e) = r {
                return bad(e.message());
            }
            if forever {
                return fine(vec![], None);
            }
            // The newest thing in the bin that came from there.
            let bin = disk::bin();
            let pairs: Vec<_> = paths
                .into_iter()
                .filter(|p| !Path::new(p).exists())
                .filter_map(|p| bin.iter().filter(|b| b.is.was.eq_ignore_ascii_case(&p)).max_by_key(|b| b.is.deleted).map(|b| (b.path.clone(), p)))
                .collect();
            fine(vec![], (!pairs.is_empty()).then_some(Op::Back { pairs }))
        }
        Op::NewFolder { into } => {
            let name = raw::free_name("New folder", true, there(&into));
            made_one(engine(owner, Default::default(), |op| unsafe { op.NewItem(&item(&into)?, FILE_ATTRIBUTE_DIRECTORY.0, &HSTRING::from(&name), None, None) }))
        }
        Op::NewFile { into, name } => {
            let name = raw::free_name(&name, false, there(&into));
            made_one(engine(owner, Default::default(), |op| unsafe { op.NewItem(&item(&into)?, FILE_ATTRIBUTE_NORMAL.0, &HSTRING::from(&name), None, None) }))
        }
        Op::Zip { paths, into } => {
            let Some(first) = paths.first() else { return fine(vec![], None) };
            let base = if paths.len() == 1 { name_of(first) } else { name_of(&into) }.trim_end_matches([':', '\\']);
            let stem = if paths.len() == 1 && !Path::new(first).is_dir() { base.rfind('.').filter(|i| *i > 0).map_or(base, |i| &base[..i]) } else { base };
            let name = raw::free_name(&format!("{}.zip", if stem.is_empty() { "Files" } else { stem }), false, there(&into));
            let made = join(&into, &name);
            match pack::pack(&paths.iter().map(Into::into).collect::<Vec<_>>(), Path::new(&made)) {
                Ok(()) => fine(vec![made.clone()], Some(Op::Delete { paths: vec![made], forever: false })),
                Err(e) => bad(e),
            }
        }
        Op::Unzip { path, into } => {
            let base = name_of(&path);
            let stem = base.rfind('.').filter(|i| *i > 0).map_or(base, |i| &base[..i]).trim_end_matches(".tar");
            let dir = join(&into, &raw::free_name(stem, true, there(&into)));
            if let Err(e) = std::fs::create_dir(&dir) {
                return bad(e.to_string());
            }
            let done = if ext_of(&path) == "zip" { pack::unpack(Path::new(&path), Path::new(&dir)) } else { untar(&path, &dir) };
            match done {
                Ok(()) => fine(vec![dir.clone()], Some(Op::Delete { paths: vec![dir], forever: false })),
                Err(e) => {
                    let _ = std::fs::remove_dir_all(&dir);
                    bad(e)
                }
            }
        }
        Op::Back { pairs } => {
            let mut made = vec![];
            let mut error = None;
            for (from, to) in pairs {
                match back(owner, &from, &to) {
                    Ok(()) => made.push(to),
                    Err(e) if e.code() == HRESULT::from_win32(ERROR_ALREADY_EXISTS.0) || e.code() == HRESULT::from_win32(ERROR_FILE_EXISTS.0) => {
                        error = Some(format!("There already is something called {}", name_of(&to)));
                        break;
                    }
                    Err(e) => {
                        error = Some(e.message());
                        break;
                    }
                }
            }
            // Those who are in the bin at that moment see nothing arrive there.
            let made = made.into_iter().filter(|m| Path::new(m).exists()).collect();
            Msg::Done { made, undo: None, error }
        }
    }
}

/// Some things in the bin, for good.
fn empty_some(owner: isize, paths: Vec<String>) -> Msg {
    use windows::Win32::UI::WindowsAndMessaging::*;
    let what = if paths.len() == 1 { "Delete this item permanently?".to_string() } else { format!("Delete these {} items permanently?", paths.len()) };
    let sure = unsafe { MessageBoxW(Some(hwnd(owner)), &HSTRING::from(format!("{what}\nThis cannot be undone.")), w!("Recycle Bin"), MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) } == IDYES;
    let mut error = None;
    for p in paths.iter().filter(|_| sure) {
        let gone = if Path::new(p).is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) };
        match gone {
            Ok(()) => {
                if let (Some(dir), Some(rest)) = (parent_of(p), name_of(p).strip_prefix("$R")) {
                    let _ = std::fs::remove_file(join(&dir, &format!("$I{rest}")));
                }
            }
            Err(e) => error = Some(e.to_string()),
        }
    }
    unsafe { SHChangeNotify(SHCNE_UPDATEIMAGE, SHCNF_DWORD, None, None) };
    Msg::Done { made: vec![], undo: None, error }
}

static BUSY: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// Closing the window does not break off what it has begun.
pub fn finish() {
    while BUSY.load(std::sync::atomic::Ordering::Acquire) > 0 {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}
/// Counted from before its thread starts until it is done.
pub struct Busy;
impl Busy {
    pub fn new() -> Busy {
        BUSY.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        Busy
    }
}
impl Drop for Busy {
    fn drop(&mut self) {
        BUSY.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
    }
}
