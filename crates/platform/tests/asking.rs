//! Real dialogs of Windows, answered the way Files answers them: hidden, and nobody at the keyboard.
use sheen_platform::asking::{self, Asked, DialogKind};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use windows::core::{Interface, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// One dialog at a time, so that each test finds its own.
static ONE: Mutex<()> = Mutex::new(());
fn alone() -> MutexGuard<'static, ()> {
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

struct Place(PathBuf);
impl Place {
    fn new(name: &str) -> Place {
        let dir = std::env::temp_dir().join(format!("sheen-asking-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for d in ["here", "there"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        // Without short names, as a program would write it.
        let dir = dir.canonicalize().unwrap();
        Place(dir.to_string_lossy().trim_start_matches(r"\\?\").into())
    }
    fn at(&self, rest: &str) -> String {
        self.0.join(rest).to_string_lossy().into_owned()
    }
}
impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A program that asks: what it came back with, the file and the number of the kind that was on.
type Came = Receiver<Option<(String, u32)>>;
fn program(clsid: windows::core::GUID, folder: String, name: &'static str, kinds: &'static [(&'static str, &'static str)], more: FILEOPENDIALOGOPTIONS) -> Came {
    let (tx, rx) = channel();
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let show = || -> windows::core::Result<(String, u32)> {
            let d: IFileDialog = CoCreateInstance(&clsid, None, CLSCTX_ALL)?;
            let text: Vec<(HSTRING, HSTRING)> = kinds.iter().map(|(a, b)| (HSTRING::from(*a), HSTRING::from(*b))).collect();
            let specs: Vec<COMDLG_FILTERSPEC> = text.iter().map(|(a, b)| COMDLG_FILTERSPEC { pszName: PCWSTR(a.as_ptr()), pszSpec: PCWSTR(b.as_ptr()) }).collect();
            if !specs.is_empty() {
                d.SetFileTypes(&specs)?;
            }
            d.SetOptions(d.GetOptions()? | FOS_FORCEFILESYSTEM | more)?;
            d.SetFolder(&SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(folder), None)?)?;
            if !name.is_empty() {
                d.SetFileName(&HSTRING::from(name))?;
            }
            d.Show(None)?;
            let path = d.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let s = path.to_string().unwrap_or_default();
            CoTaskMemFree(Some(path.0 as _));
            Ok((s, d.cast::<IFileDialog>()?.GetFileTypeIndex()?))
        };
        let _ = tx.send(show().ok());
    });
    rx
}

fn dialogs(title: &str) -> Vec<isize> {
    unsafe extern "system" fn each(h: HWND, state: LPARAM) -> windows::core::BOOL {
        let mut pid = 0;
        let mut b = [0u16; 32];
        unsafe {
            GetWindowThreadProcessId(h, Some(&mut pid));
            let n = GetClassNameW(h, &mut b) as usize;
            if pid == GetCurrentProcessId() && IsWindowVisible(h).as_bool() && String::from_utf16_lossy(&b[..n]) == "#32770" {
                (*(state.0 as *mut Vec<isize>)).push(h.0 as isize);
            }
        }
        true.into()
    }
    let mut v: Vec<isize> = vec![];
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut v as *mut _ as isize));
    }
    v.retain(|h| {
        let mut b = [0u16; 64];
        let n = unsafe { GetWindowTextW(HWND(*h as _), &mut b) } as usize;
        String::from_utf16_lossy(&b[..n]).starts_with(title)
    });
    v
}
fn wait_for(title: &str) -> isize {
    let since = Instant::now();
    loop {
        if let [h, ..] = dialogs(title)[..] {
            return h;
        }
        assert!(since.elapsed() < Duration::from_secs(20), "no dialog {title:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}
/// Hidden and read, as soon as it is there.
fn asked(title: &str) -> (isize, Asked) {
    let h = wait_for(title);
    assert!(asking::hold(h));
    (h, asking::read(h).expect("a plain dialog"))
}
/// What stands in it, for whoever reads why a test failed.
fn inside(h: isize) -> String {
    unsafe extern "system" fn each(h: HWND, state: LPARAM) -> windows::core::BOOL {
        let (mut c, mut b) = ([0u16; 64], [0u16; 512]);
        unsafe {
            let n = GetClassNameW(h, &mut c) as usize;
            let class = String::from_utf16_lossy(&c[..n]);
            if IsWindowVisible(h).as_bool() && matches!(class.as_str(), "Edit" | "Button" | "Static" | "ToolbarWindow32") {
                let n = SendMessageW(h, WM_GETTEXT, Some(windows::Win32::Foundation::WPARAM(b.len())), Some(LPARAM(b.as_mut_ptr() as isize))).0 as usize;
                *(state.0 as *mut String) += &format!("\n  {class} {:x} {:?}", GetDlgCtrlID(h), String::from_utf16_lossy(&b[..n]));
            }
        }
        true.into()
    }
    let mut s = String::new();
    unsafe {
        let _ = EnumChildWindows(Some(HWND(h as _)), Some(each), LPARAM(&mut s as *mut _ as isize));
    }
    s
}
fn came(rx: &Came) -> Option<(String, u32)> {
    rx.recv_timeout(Duration::from_secs(15)).expect("the dialog is still open")
}
fn same(a: &str, b: &str) -> bool {
    // The folder of temporary files may be written in its short form.
    let long = |p: &str| Path::new(p).parent().and_then(|d| d.canonicalize().ok()).map(|d| d.join(Path::new(p).file_name().unwrap()));
    long(a) == long(b)
}
const TEXT: &[(&str, &str)] = &[("Text (*.txt)", "*.txt"), ("Markdown (*.md)", "*.md"), ("All files (*.*)", "*.*")];
const ALL: &[(&str, &str)] = &[("All files (*.*)", "*.*")];

#[test]
fn a_file_is_saved_in_the_folder_and_under_the_name_that_were_chosen() {
    let _one = alone();
    let p = Place::new("save");
    for (what, name, want) in [
        ("another folder", "report.txt", "there\\report.txt"),
        ("another name", "report.txt", "here\\renamed.txt"),
        ("both", "report.txt", "there\\renamed.txt"),
        ("neither", "report.txt", "here\\report.txt"),
        ("no name suggested", "", "there\\first.txt"),
    ] {
        let rx = program(FileSaveDialog, p.at("here"), name, TEXT, FOS_OVERWRITEPROMPT);
        let (h, a) = asked("Save As");
        assert_eq!(a.mode, DialogKind::Save, "{what}");
        assert!(asking::answer(h, &a, &[p.at(want)]), "{what}: the dialog did not take it");
        let (got, _) = came(&rx).unwrap_or_else(|| panic!("{what}: nothing came back"));
        assert!(same(&got, &p.at(want)), "{what}: wanted {want}, got {got}");
    }
}

/// Windows does not show the ending of a name unless told to, so the field says `notes.v2` here.
#[test]
fn a_name_that_was_kept_keeps_its_ending() {
    let _one = alone();
    let p = Place::new("ending");
    for want in ["there\\notes.v2.json", "here\\notes.v2.json"] {
        let rx = program(FileSaveDialog, p.at("here"), "notes.v2.json", ALL, FOS_OVERWRITEPROMPT);
        let (h, a) = asked("Save As");
        let chosen = Path::new(&p.at(want)).with_file_name(&a.name).to_string_lossy().into_owned();
        assert!(asking::answer(h, &a, &[chosen]));
        let (got, _) = came(&rx).expect("nothing came back");
        assert!(same(&got, &p.at(want)), "wanted {want}, got {got}");
    }
}

#[test]
fn a_program_hears_which_kind_of_file_was_chosen() {
    let _one = alone();
    let p = Place::new("kind");
    let rx = program(FileSaveDialog, p.at("here"), "report.txt", TEXT, FOS_OVERWRITEPROMPT | FOS_STRICTFILETYPES);
    let (h, a) = asked("Save As");
    assert_eq!((a.kinds.len(), a.kind), (3, 0));
    assert!(asking::answer(h, &a, &[p.at("there\\report.md")]));
    let (got, kind) = came(&rx).expect("nothing came back");
    assert!(same(&got, &p.at("there\\report.md")), "{got}");
    assert_eq!(kind, 2);
}

/// Windows asks before a file is replaced, and the program hears nothing before that is answered.
#[test]
fn a_file_that_is_there_already_is_replaced_only_after_a_yes() {
    let _one = alone();
    let p = Place::new("replace");
    std::fs::write(p.at("there\\report.txt"), "old").unwrap();
    let rx = program(FileSaveDialog, p.at("here"), "report.txt", TEXT, FOS_OVERWRITEPROMPT);
    let (h, a) = asked("Save As");
    let chosen = p.at("there\\report.txt");
    let yes = std::thread::spawn(move || {
        let q = wait_for("Confirm Save As");
        // Longer than an answer usually takes.
        std::thread::sleep(Duration::from_secs(4));
        unsafe extern "system" fn press(h: HWND, _: LPARAM) -> windows::core::BOOL {
            let mut b = [0u16; 16];
            let n = unsafe { GetWindowTextW(h, &mut b) } as usize;
            if String::from_utf16_lossy(&b[..n]).replace('&', "") != "Yes" {
                return true.into();
            }
            unsafe { SendMessageW(h, BM_CLICK, None, None) };
            false.into()
        }
        unsafe {
            let _ = EnumChildWindows(Some(HWND(q as _)), Some(press), LPARAM(0));
        }
    });
    assert!(asking::answer(h, &a, std::slice::from_ref(&chosen)));
    yes.join().unwrap();
    assert!(same(&came(&rx).expect("nothing came back").0, &chosen));
}

/// Nothing can be saved in *This PC* itself. The dialog said so and stayed, whatever had been chosen.
#[test]
fn a_dialog_that_opens_where_nothing_can_be_saved_takes_the_folder_that_was_chosen() {
    let _one = alone();
    let p = Place::new("this-pc");
    for want in ["there\\report.txt", "there\\renamed.txt"] {
        let rx = program(FileSaveDialog, "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}".into(), "report.txt", TEXT, FOS_OVERWRITEPROMPT);
        let (h, a) = asked("Save As");
        assert_eq!(a.folder, "");
        let took = asking::answer(h, &a, &[p.at(want)]);
        println!("{want}: {a:?}, dialogs left {}", dialogs("").len());
        assert!(took);
        let (got, _) = came(&rx).expect("nothing came back");
        assert!(same(&got, &p.at(want)), "wanted {want}, got {got}");
    }
}

#[test]
fn files_to_open_are_the_ones_that_were_chosen() {
    let _one = alone();
    let p = Place::new("open");
    for f in ["there\\a.txt", "there\\b c.txt"] {
        std::fs::write(p.at(f), "x").unwrap();
    }
    let rx = program(FileOpenDialog, p.at("here"), "", TEXT, FOS_FILEMUSTEXIST);
    let (h, a) = asked("Open");
    assert_eq!((a.mode, a.many), (DialogKind::Open, false));
    assert!(asking::answer(h, &a, &[p.at("there\\b c.txt")]));
    assert!(same(&came(&rx).unwrap().0, &p.at("there\\b c.txt")));
}

#[test]
fn a_folder_that_was_chosen_reaches_the_program() {
    let _one = alone();
    let p = Place::new("folder");
    std::fs::create_dir_all(p.at("here\\in it")).unwrap();
    for want in ["there", "here\\in it", "here"] {
        let rx = program(FileOpenDialog, p.at("here"), "", &[], FOS_PICKFOLDERS);
        let (h, a) = asked("Select Folder");
        assert_eq!(a.mode, DialogKind::Folder);
        let took = asking::answer(h, &a, &[p.at(want)]);
        assert!(took, "{want}: {a:?} {:?}", dialogs("").into_iter().map(inside).collect::<Vec<_>>());
        let (got, _) = came(&rx).expect("nothing came back");
        assert!(same(&got, &p.at(want)), "wanted {want}, got {got}");
    }
}
