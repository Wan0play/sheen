//! The dialog of Windows in which a program asks for files or folders. Nothing of ours runs in that program:
//! the dialog is made invisible, Files asks instead, and what was chosen there is typed into the dialog, as a hand would.
use crate::foldered::see_through;
use crate::util::{hwnd, id, CoInitGuard, Event, WinEventGuard};
use std::cell::Cell;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Controls::{EM_REPLACESEL, EM_SETSEL};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Common File Dialog control IDs (`ComboBoxEx32` filename/folder edit, filter kinds, `stc3` label, `SHBrowseForFolder` edit).
const NAME: i32 = 0x47C;
const KINDS: i32 = 0x470;
/// The field of a dialog that asks for a folder. The one for files is there as well, but hidden, and nobody reads it.
const FOLDER: i32 = 0x480;
const LABEL: i32 = 0x442;
const BROWSE_EDIT: i32 = 0x3744;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DialogKind {
    #[default]
    Open,
    Save,
    Folder,
}

/// What a dialog asks for: mode (Open / Save / Folder), the choices in its list of kinds, which one is on,
/// whether several files will do, and (for Save) the app's suggested filename and initial folder.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Asked {
    pub kinds: Vec<String>,
    pub kind: usize,
    pub many: bool,
    pub mode: DialogKind,
    pub name: String,
    pub folder: String,
}

fn child(h: HWND, n: i32) -> Option<HWND> {
    unsafe { GetDlgItem(Some(h), n).ok().filter(|c| !c.is_invalid()) }
}
/// Ask a window of another program, but do not wait for one that hangs.
fn send(h: HWND, m: u32, w: usize, l: isize) -> Option<isize> {
    let mut out = 0usize;
    let r = unsafe { SendMessageTimeoutW(h, m, WPARAM(w), LPARAM(l), SMTO_ABORTIFHUNG | SMTO_BLOCK, 2000, Some(&mut out)) };
    (r.0 != 0).then_some(out as isize)
}
fn class(h: HWND) -> String {
    let mut b = [0u16; 64];
    let n = unsafe { GetClassNameW(h, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}
fn win_text(h: HWND) -> String {
    let mut b = [0u16; 1024];
    let n = unsafe { GetWindowTextW(h, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}
/// Reads text from another process's `Edit` / `ComboBox` safely via `WM_GETTEXT`.
fn edit_text(h: HWND) -> String {
    let len = send(h, WM_GETTEXTLENGTH, 0, 0).unwrap_or(0).clamp(0, 4096) as usize;
    if len == 0 {
        return String::new();
    }
    let mut buf = vec![0u16; len + 2];
    let got = send(h, WM_GETTEXT, buf.len(), buf.as_mut_ptr() as isize).unwrap_or(0).clamp(0, len as isize) as usize;
    String::from_utf16_lossy(&buf[..got])
}

fn resolve_known_folder_display(label: &str) -> Option<String> {
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return None;
    }
    let _com = CoInitGuard::sta();
    let known: &[(&GUID, &[&str])] = &[
        (&FOLDERID_Downloads, &["downloads"]),
        (&FOLDERID_Documents, &["documents", "my documents"]),
        (&FOLDERID_Desktop, &["desktop"]),
        (&FOLDERID_Pictures, &["pictures", "my pictures"]),
        (&FOLDERID_Music, &["music", "my music"]),
        (&FOLDERID_Videos, &["videos", "my videos"]),
        (&FOLDERID_Profile, &[]),
    ];
    for &(fid, aliases) in known {
        let Ok(item) = (unsafe { SHGetKnownFolderItem::<IShellItem>(fid, KF_FLAG_DEFAULT, None) }) else {
            continue;
        };
        let display = unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) }.ok().map(crate::util::take).unwrap_or_default();
        let matched = (!display.is_empty() && display.eq_ignore_ascii_case(trimmed)) || aliases.iter().any(|a| a.eq_ignore_ascii_case(trimmed));
        if matched {
            if let Ok(pw_fs) = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) } {
                let fs_path = crate::util::take(pw_fs);
                if !fs_path.is_empty() && std::path::Path::new(&fs_path).is_dir() {
                    return Some(fs_path);
                }
            }
        }
    }
    None
}

fn parse_address_folder_with(text: &str, resolve_known: impl FnOnce(&str) -> Option<String>) -> Option<String> {
    let (_, rest) = text.split_once(": ")?;
    let trimmed = rest.trim();
    if trimmed.is_empty() {
        return None;
    }
    let b = trimmed.as_bytes();
    if b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        return Some(format!("{trimmed}\\"));
    }
    let is_fs = (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')) || trimmed.starts_with("\\\\");
    if is_fs {
        return Some(trimmed.to_string());
    }
    resolve_known(trimmed)
}

/// Extracts a directory path from Explorer's breadcrumb toolbar text (e.g. `"Address: C:\Users\..."`,
/// localized `"Adres: C:\Users\..."`, or known-folder display names like `"Address: Downloads"`).
fn parse_address_folder(text: &str) -> Option<String> {
    parse_address_folder_with(text, resolve_known_folder_display)
}

fn is_abs_dir(p: &str) -> bool {
    let path = std::path::Path::new(p);
    path.is_absolute() && path.is_dir()
}

/// Sanitizes the raw text read from a Save dialog's filename edit control.
/// Strips surrounding quotes, extracts a leaf filename (and valid parent directory fallback),
/// and rejects empty/wildcard/invalid filenames so legacy patterns like `"*.txt"` or `"*.*"`
/// never poison `SAVE_NAME`.
fn sanitize_save_edit(raw: &str) -> (Option<String>, Option<String>) {
    let trimmed = raw.trim();
    let unquoted = trimmed.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(trimmed).trim();
    if unquoted.is_empty() {
        return (None, None);
    }
    if is_abs_dir(unquoted) {
        return (None, Some(unquoted.to_string()));
    }
    let (leaf, fallback_folder) = if let Some(sep) = unquoted.rfind(['\\', '/']) {
        let raw_dir = &unquoted[..sep];
        let b = raw_dir.as_bytes();
        let dir_str = if b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
            format!("{raw_dir}\\")
        } else if raw_dir.is_empty() {
            "\\".into()
        } else {
            raw_dir.to_string()
        };
        if is_abs_dir(&dir_str) {
            (unquoted[sep + 1..].trim(), Some(dir_str))
        } else {
            (unquoted, None)
        }
    } else {
        (unquoted, None)
    };
    let valid_leaf = !leaf.is_empty() && leaf != "." && leaf != ".." && !leaf.ends_with('.') && !leaf.contains(['*', '?', '<', '>', '|', ':', '/', '\\', '"']) && !leaf.chars().any(char::is_control);
    (valid_leaf.then(|| leaf.to_string()), fallback_folder)
}

#[derive(Default)]
struct ChildProbe {
    has_nested_dialog: bool,
    has_dui: bool,
    has_browse_tree: bool,
    /// Built-in Windows 11 `IFileSaveDialog` filename `Edit` inside `FloatNotifySink -> ComboBox -> Edit`.
    float_name_edit: Option<HWND>,
    /// Built-in Windows 11 `IFileSaveDialog` filter dropdown inside `FloatNotifySink -> ComboBox` (no `Edit`).
    float_kinds_combo: Option<HWND>,
    /// Any additional visible `FloatNotifySink` beyond the standard Save filename + type combos
    /// (e.g. Notepad's Encoding dropdown or `IFileDialogCustomize` checkboxes/combos).
    extra_visible_floats: usize,
    /// Total count of visible `FloatNotifySink` children (used to reject customized `IFileOpenDialog`s).
    visible_floats: usize,
    /// Initial folder from Explorer's breadcrumb address toolbar, if it is a filesystem path.
    address_folder: Option<String>,
}

fn find_direct_child_edit(combo: HWND) -> Option<HWND> {
    unsafe extern "system" fn each(h: HWND, state: LPARAM) -> BOOL {
        let out = unsafe { &mut *(state.0 as *mut Option<HWND>) };
        if class(h) == "Edit" {
            *out = Some(h);
            return false.into();
        }
        true.into()
    }
    let mut out = None;
    unsafe {
        let _ = EnumChildWindows(Some(combo), Some(each), LPARAM(&mut out as *mut Option<HWND> as isize));
    }
    out
}

fn direct_first_child(parent: HWND) -> Option<HWND> {
    unsafe { GetWindow(parent, GW_CHILD).ok().filter(|c| !c.is_invalid()) }
}

fn probe_children(h: HWND) -> ChildProbe {
    unsafe extern "system" fn each(c: HWND, state: LPARAM) -> BOOL {
        let st = unsafe { &mut *(state.0 as *mut ChildProbe) };
        let cls = class(c);
        match cls.as_str() {
            // Legacy OFN_ENABLETEMPLATE custom child dialog.
            "#32770" => {
                if unsafe { IsWindowVisible(c).as_bool() } {
                    st.has_nested_dialog = true;
                }
            }
            "DUIViewWndClassName" => st.has_dui = true,
            "SHBrowseForFolder ShellNameSpace Control" => st.has_browse_tree = true,
            "FloatNotifySink" => {
                if unsafe { IsWindowVisible(c).as_bool() } {
                    st.visible_floats += 1;
                    // On Windows 11, standard `IFileSaveDialog` hosts its built-in File name ComboBox
                    // (which contains an `Edit` child) and Save as type ComboBox (dropdown list, no `Edit`)
                    // inside `DUIViewWndClassName -> DirectUIHWND -> FloatNotifySink`.
                    let first = direct_first_child(c);
                    if let Some(ctrl) = first.filter(|k| class(*k) == "ComboBox") {
                        if let Some(edit) = find_direct_child_edit(ctrl) {
                            if st.float_name_edit.is_none() {
                                st.float_name_edit = Some(edit);
                            } else {
                                st.extra_visible_floats += 1;
                            }
                        } else if st.float_kinds_combo.is_none() {
                            st.float_kinds_combo = Some(ctrl);
                        } else {
                            st.extra_visible_floats += 1;
                        }
                    } else {
                        st.extra_visible_floats += 1;
                    }
                }
            }
            "ToolbarWindow32" if st.address_folder.is_none() && unsafe { IsWindowVisible(c).as_bool() } => {
                if let Some(dir) = parse_address_folder(&win_text(c)) {
                    if std::path::Path::new(&dir).is_dir() {
                        st.address_folder = Some(dir);
                    }
                }
            }
            _ => {}
        }
        true.into()
    }
    let mut st = ChildProbe::default();
    unsafe {
        let _ = EnumChildWindows(Some(h), Some(each), LPARAM(&mut st as *mut ChildProbe as isize));
    }
    st
}

struct DialogProbe<'a> {
    has_direct_name_box: bool,
    has_float_name_box: bool,
    has_ok: bool,
    has_nested_dialog: bool,
    visible_floats: usize,
    extra_visible_floats: usize,
    has_dui: bool,
    has_browse_tree: bool,
    has_kinds_visible: bool,
    ok_text: &'a str,
    title: &'a str,
    label_text: &'a str,
}

fn classify_dialog(p: &DialogProbe<'_>) -> Option<DialogKind> {
    if !p.has_ok || p.has_nested_dialog {
        return None;
    }
    if p.has_browse_tree {
        return (p.visible_floats == 0).then_some(DialogKind::Folder);
    }
    if !p.has_direct_name_box && !p.has_float_name_box && !p.has_dui {
        return None;
    }
    let ok = p.ok_text.replace('&', "").trim().to_lowercase();
    let ttl = p.title.trim().to_lowercase();
    let lbl = p.label_text.replace('&', "").trim().to_lowercase();

    let is_save = matches!(ok.as_str(), "save" | "save as" | "zapisz" | "zapisz jako") || (ttl.starts_with("save") || ttl.starts_with("zapisz")) && !ok.contains("open") && !ok.contains("otwórz");
    if is_save {
        // Standard `IFileSaveDialog` uses up to two visible `FloatNotifySink`s (filename + filter).
        // Any extra visible `FloatNotifySink` (e.g. Notepad's Encoding selector) means a customized dialog.
        if p.extra_visible_floats > 0 {
            return None;
        }
        return Some(DialogKind::Save);
    }
    // `IFileOpenDialog` keeps its filename (`0x47C`) and filter (`0x470`) directly under `#32770`,
    // so any visible `FloatNotifySink` on an Open/Folder dialog indicates app-added `IFileDialogCustomize` controls.
    if p.visible_floats > 0 {
        return None;
    }
    if matches!(ok.as_str(), "select folder" | "choose folder" | "wybierz folder" | "select")
        || (!p.has_kinds_visible && (ok.contains("folder") || ttl.contains("folder") || lbl.contains("folder") || lbl.contains("katalog")))
    {
        return Some(DialogKind::Folder);
    }
    Some(DialogKind::Open)
}

/// Detect what kind of file/folder dialog `h` is (`Open`, `Save`, or `Folder`), or `None` if unsupported/customized.
pub fn dialog_kind(h: isize) -> Option<DialogKind> {
    let w = hwnd(h);
    if class(w) != "#32770" {
        return None;
    }
    let probe = probe_children(w);
    let has_direct_name_box = child(w, NAME).is_some_and(|c| matches!(class(c).as_str(), "ComboBoxEx32" | "Edit"));
    let ok_btn = child(w, IDOK.0);
    let has_ok = ok_btn.is_some();
    let has_kinds_visible = child(w, KINDS).is_some_and(|k| unsafe { IsWindowVisible(k).as_bool() }) || probe.float_kinds_combo.is_some();
    let ok_text = ok_btn.map(win_text).unwrap_or_default();
    let title = win_text(w);
    let label_text = child(w, LABEL).map(win_text).unwrap_or_default();
    classify_dialog(&DialogProbe {
        has_direct_name_box,
        has_float_name_box: probe.float_name_edit.is_some(),
        has_ok,
        has_nested_dialog: probe.has_nested_dialog,
        visible_floats: probe.visible_floats,
        extra_visible_floats: probe.extra_visible_floats,
        has_dui: probe.has_dui,
        has_browse_tree: probe.has_browse_tree,
        has_kinds_visible,
        ok_text: &ok_text,
        title: &title,
        label_text: &label_text,
    })
}

/// Is this a standard Open, Save, or Folder dialog without custom app-added panels?
pub fn is_one(h: isize) -> bool {
    dialog_kind(h).is_some()
}
/// The window the dialog belongs to.
pub fn owner(h: isize) -> Option<isize> {
    unsafe { GetWindow(hwnd(h), GW_OWNER).ok().filter(|o| !o.is_invalid()).map(id) }
}
/// Dialogs that nobody can see because we ended before they were answered.
pub fn rescue() {
    unsafe extern "system" fn each(h: HWND, _: LPARAM) -> BOOL {
        let mut alpha = 255u8;
        unsafe {
            if class(h) == "#32770" && GetLayeredWindowAttributes(h, None, Some(&mut alpha), None).is_ok() && alpha == 0 && is_one(id(h)) {
                see_through(id(h), false);
            }
        }
        true.into()
    }
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(0));
    }
}

/// Call `front` whenever the dialog gets the keyboard, and `gone` when it is closed by somebody else.
pub fn follow(h: isize, front: impl Fn() + 'static, gone: impl Fn() + 'static) {
    type Calls = (isize, Box<dyn Fn()>, Box<dyn Fn()>, bool);
    thread_local! {
        static CALLS: std::cell::RefCell<Option<Calls>> = const { std::cell::RefCell::new(None) };
    }
    unsafe extern "system" fn hook(_: HWINEVENTHOOK, ev: u32, h: HWND, obj: i32, child: i32, _: u32, _: u32) {
        if obj != OBJID_WINDOW.0 || child != 0 {
            return;
        }
        CALLS.with_borrow_mut(|c| {
            if let Some((w, front, gone, quitting)) = c.as_mut().filter(|c| c.0 == id(h)) {
                match ev {
                    EVENT_SYSTEM_FOREGROUND if !*quitting => front(),
                    _ if !*quitting && (ev == EVENT_OBJECT_DESTROY || !there(*w)) => {
                        *quitting = true;
                        gone();
                        unsafe { PostQuitMessage(0) };
                    }
                    _ => {}
                }
            }
        });
    }
    unsafe {
        CALLS.set(Some((h, Box::new(front), Box::new(gone), false)));
        let mut p = 0;
        let t = GetWindowThreadProcessId(hwnd(h), Some(&mut p));
        let mut guards = Vec::new();
        if t != 0 {
            for (a, b) in [(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND), (EVENT_OBJECT_DESTROY, EVENT_OBJECT_DESTROY), (EVENT_OBJECT_HIDE, EVENT_OBJECT_HIDE)] {
                if let Some(g) = WinEventGuard::install(a, b, Some(hook), p, t, WINEVENT_OUTOFCONTEXT) {
                    guards.push(g);
                }
            }
        }
        // It may have happened before anybody listened.
        CALLS.with_borrow_mut(|c| {
            if let Some((w, front, gone, quitting)) = c.as_mut() {
                if !there(*w) {
                    *quitting = true;
                    gone();
                    PostQuitMessage(0);
                } else if GetForegroundWindow() == hwnd(*w) {
                    front();
                }
            }
        });
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            DispatchMessageW(&m);
        }
        drop(guards);
        CALLS.set(None);
    }
}
/// Nobody sees it from here on. `false` where Windows does not let us, because the program is an administrator's.
pub fn hold(h: isize) -> bool {
    see_through(h, true)
}
pub fn give_back(h: isize) {
    see_through(h, false);
    unsafe {
        let _ = SetForegroundWindow(hwnd(h));
    }
}
pub fn there(h: isize) -> bool {
    unsafe { IsWindow(Some(hwnd(h))).as_bool() && IsWindowVisible(hwnd(h)).as_bool() }
}

fn resolve_name_edit(w: HWND, probe: &ChildProbe) -> Option<HWND> {
    let seen = |n| child(w, n).filter(|c| unsafe { IsWindowVisible(*c).as_bool() });
    if seen(NAME).is_none() {
        if let Some(edit) = seen(FOLDER).filter(|c| class(*c) == "Edit") {
            return Some(edit);
        }
    }
    if let Some(name) = child(w, NAME) {
        if let Some(edit) = send(name, WM_USER + 7, 0, 0).filter(|e| *e != 0).map(hwnd) {
            return Some(edit);
        }
        if class(name) != "Edit" {
            if let Some(edit) = find_direct_child_edit(name) {
                return Some(edit);
            }
        }
        return Some(name);
    }
    if let Some(edit) = probe.float_name_edit {
        return Some(edit);
    }
    child(w, BROWSE_EDIT)
}

/// Waits (event-driven, zero spin-polling) for `DirectUIHWND` inside `IFileSaveDialog` to finish
/// materializing its filename/filter `FloatNotifySink` children after `EVENT_OBJECT_SHOW`.
fn wait_for_controls(h: isize) {
    let w = hwnd(h);
    let ready = || {
        if !there(h) {
            return true;
        }
        if child(w, NAME).is_some() || child(w, BROWSE_EDIT).is_some() {
            return true;
        }
        let p = probe_children(w);
        p.float_name_edit.is_some() || p.has_browse_tree || p.extra_visible_floats > 0 || p.has_nested_dialog
    };
    if ready() {
        return;
    }
    let Ok(wake) = Event::new_auto(None) else { return };
    thread_local! {
        static CTL_WAKE: Cell<isize> = const { Cell::new(0) };
    }
    unsafe extern "system" fn hook(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
        let h = CTL_WAKE.get();
        if h != 0 {
            let _ = unsafe { windows::Win32::System::Threading::SetEvent(HANDLE(h as _)) };
        }
    }
    CTL_WAKE.set(wake.handle().0 as isize);
    let mut p = 0;
    let t = unsafe { GetWindowThreadProcessId(w, Some(&mut p)) };
    let _guards = if t != 0 {
        [
            WinEventGuard::install(EVENT_OBJECT_CREATE, EVENT_OBJECT_SHOW, Some(hook), p, t, WINEVENT_OUTOFCONTEXT),
            WinEventGuard::install(EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE, Some(hook), p, t, WINEVENT_OUTOFCONTEXT),
        ]
    } else {
        [None, None]
    };
    wait_until(Instant::now() + Duration::from_millis(1500), &wake, ready);
    CTL_WAKE.set(0);
}

/// What it asks for. Waits for the dialog's controls to materialize and returns `None` if the
/// dialog closed or turned out to contain custom app-added controls (`IFileDialogCustomize`).
pub fn read(h: isize) -> Option<Asked> {
    wait_for_controls(h);
    if !there(h) {
        return None;
    }
    let mode = dialog_kind(h)?;
    let w = hwnd(h);
    let probe = probe_children(w);
    let mut out = Asked { many: mode == DialogKind::Open && many(h), mode, folder: probe.address_folder.clone().unwrap_or_default(), ..Default::default() };
    if mode == DialogKind::Save {
        if let Some(edit) = resolve_name_edit(w, &probe) {
            let (clean_name, fallback_folder) = sanitize_save_edit(&edit_text(edit));
            if out.folder.is_empty() {
                if let Some(dir) = fallback_folder {
                    out.folder = dir;
                }
            }
            if let Some(name) = clean_name {
                out.name = name;
            }
        }
    }
    if let Some(c) = child(w, KINDS).or(probe.float_kinds_combo) {
        let n = send(c, CB_GETCOUNT, 0, 0).unwrap_or(0).clamp(0, 200) as usize;
        for i in 0..n {
            let len = send(c, CB_GETLBTEXTLEN, i, 0).unwrap_or(0).clamp(0, 1 << 16) as usize;
            let mut b = vec![0u16; len + 2];
            let got = send(c, CB_GETLBTEXT, i, b.as_mut_ptr() as isize).unwrap_or(0).clamp(0, len as isize) as usize;
            out.kinds.push(String::from_utf16_lossy(&b[..got]));
        }
        out.kind = send(c, CB_GETCURSEL, 0, 0).unwrap_or(0).max(0) as usize;
    }
    Some(out)
}

/// Wait on Windows messages and an event handle up to `deadline` without spin-polling.
fn wait_until(deadline: Instant, wake: &Event, mut check: impl FnMut() -> bool) -> bool {
    if check() {
        return true;
    }
    let handles = [wake.handle()];
    loop {
        let rem = deadline.saturating_duration_since(Instant::now());
        if rem.is_zero() {
            return check();
        }
        let ms = rem.as_millis().min(u32::MAX as u128 - 1) as u32;
        let r = unsafe { MsgWaitForMultipleObjectsEx(Some(&handles), ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        if r == WAIT_OBJECT_0 {
            if check() {
                return true;
            }
        } else if r == WAIT_OBJECT_0.0.checked_add(1).map_or(WAIT_FAILED, WAIT_EVENT) {
            let mut msg = MSG::default();
            unsafe {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            if check() {
                return true;
            }
        } else {
            return check();
        }
    }
}

/// May several files be chosen? Driven by `WinEventGuard` rather than spin-polling.
fn many(h: isize) -> bool {
    let _com = CoInitGuard::mta();
    let Ok(a) = (unsafe { CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }) else { return false };
    let look = || -> Result<bool> {
        unsafe {
            let list = a.CreatePropertyCondition(UIA_ControlTypePropertyId, &windows::Win32::System::Variant::VARIANT::from(UIA_ListControlTypeId.0))?;
            let e = a.ElementFromHandle(hwnd(h))?.FindAll(TreeScope_Descendants, &list)?;
            for i in 0..e.Length()? {
                let e = e.GetElement(i)?;
                if e.CurrentClassName()? != "UIItemsView" {
                    continue;
                }
                return Ok(e.GetCurrentPatternAs::<IUIAutomationSelectionPattern>(UIA_SelectionPatternId)?.CurrentCanSelectMultiple()?.as_bool());
            }
            Err(E_FAIL.into())
        }
    };
    if let Ok(b) = look() {
        return b;
    }
    let Ok(wake) = Event::new_auto(None) else { return false };
    thread_local! {
        static WAKE_HANDLE: Cell<isize> = const { Cell::new(0) };
    }
    unsafe extern "system" fn hook(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
        let h = WAKE_HANDLE.get();
        if h != 0 {
            let _ = unsafe { windows::Win32::System::Threading::SetEvent(HANDLE(h as _)) };
        }
    }
    WAKE_HANDLE.set(wake.handle().0 as isize);
    let mut p = 0;
    let t = unsafe { GetWindowThreadProcessId(hwnd(h), Some(&mut p)) };
    let _guards = if t != 0 {
        [
            WinEventGuard::install(EVENT_OBJECT_CREATE, EVENT_OBJECT_SHOW, Some(hook), p, t, WINEVENT_OUTOFCONTEXT),
            WinEventGuard::install(EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE, Some(hook), p, t, WINEVENT_OUTOFCONTEXT),
        ]
    } else {
        [None, None]
    };
    let mut result = false;
    wait_until(Instant::now() + Duration::from_millis(2500), &wake, || {
        if !there(h) {
            return true;
        }
        if let Ok(b) = look() {
            result = b;
            return true;
        }
        false
    });
    WAKE_HANDLE.set(0);
    result
}

/// The line the files go into: one file as it is, several in quotes.
fn line(files: &[String]) -> String {
    match files {
        [one] => one.clone(),
        v => v.iter().map(|f| format!("\"{f}\"")).collect::<Vec<_>>().join(" "),
    }
}
/// Checks whether `dialog` currently owns a visible modal child popup (e.g. `"Confirm Save As"`).
fn has_owned_popup(dialog: HWND) -> bool {
    struct State {
        owner: HWND,
        found: bool,
    }
    unsafe extern "system" fn each(h: HWND, state: LPARAM) -> BOOL {
        let st = unsafe { &mut *(state.0 as *mut State) };
        if h != st.owner && unsafe { IsWindowVisible(h).as_bool() } && unsafe { GetWindow(h, GW_OWNER).ok() == Some(st.owner) } {
            st.found = true;
            return false.into();
        }
        true.into()
    }
    let mut st = State { owner: dialog, found: false };
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut st as *mut State as isize));
    }
    st.found
}

/// Put `text` into a field the way typing does. The Save dialog of Windows 11 shows what `WM_SETTEXT` puts there, but goes on
/// with the name and folder it had: only a change by hand makes its field tell it that there is something new.
fn type_in(edit: HWND, text: &str) -> bool {
    let t = HSTRING::from(text);
    let there = || send(edit, WM_GETTEXTLENGTH, 0, 0) == Some(t.len() as isize);
    let typed = send(edit, EM_SETSEL, 0, -1).is_some() && send(edit, EM_REPLACESEL, 1, t.as_ptr() as isize).is_some();
    // A field may take less by hand than it can hold, which matters for the names of many files.
    typed && there() || send(edit, WM_SETTEXT, 0, t.as_ptr() as isize).is_some()
}

/// The endings of a kind, such as `Pictures (*.png;*.jpg)`. Empty if it says none, or lets everything through.
fn endings(kind: &str) -> Vec<String> {
    let list = kind.rfind(')').and_then(|end| Some(&kind[kind[..end].rfind('(')? + 1..end])).unwrap_or_default();
    list.split([';', ',']).filter_map(|p| p.trim().strip_prefix('*')).filter(|e| e.len() > 1 && *e != ".*").map(str::to_lowercase).collect()
}
/// Whether a file still has the name that the program suggested. Windows may not show the ending of that name, and Files
/// adds the one of the kind that is on.
fn kept_name(asked: &Asked, leaf: &str) -> bool {
    !asked.name.is_empty() && leaf.strip_prefix(asked.name.as_str()).is_some_and(|more| more.is_empty() || asked.kinds.get(asked.kind).is_some_and(|k| endings(k).contains(&more.to_lowercase())))
}
/// The kind that belongs to a file, if that is not the one the dialog has on. Many programs write what the dialog names, not
/// what the file is called.
fn other_kind(asked: &Asked, leaf: &str) -> Option<usize> {
    let end = format!(".{}", std::path::Path::new(leaf).extension()?.to_string_lossy().to_lowercase());
    let now = endings(asked.kinds.get(asked.kind)?);
    (!now.is_empty() && !now.contains(&end)).then(|| asked.kinds.iter().position(|k| endings(k).contains(&end))).flatten()
}
/// Choose a kind as a hand would. Setting it alone does not tell the dialog.
fn choose_kind(list: HWND, n: usize) {
    let Ok(parent) = (unsafe { GetParent(list) }) else { return };
    let number = unsafe { GetDlgCtrlID(list) } as usize & 0xffff;
    send(list, CB_SETCURSEL, n, 0);
    for said in [CBN_SELENDOK, CBN_SELCHANGE] {
        send(parent, WM_COMMAND, (said as usize) << 16 | number, id(list));
    }
}
/// One folder can be written in several ways, with short names for example.
fn same_folder(a: &std::path::Path, b: &std::path::Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}
fn press_ok(w: HWND) {
    let ok = child(w, IDOK.0).unwrap_or_default();
    unsafe {
        let _ = PostMessageW(Some(w), WM_COMMAND, WPARAM(IDOK.0 as usize), LPARAM(id(ok)));
    }
}
/// Have a Save dialog go to another folder: with a folder in its field, *Save* opens that folder, and the name comes back.
fn walk(h: isize, edit: HWND, folder: &str, name: &str) -> bool {
    if !type_in(edit, folder) {
        return false;
    }
    press_ok(hwnd(h));
    let since = Instant::now();
    while since.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(15));
        if !there(h) || has_owned_popup(hwnd(h)) {
            return false;
        }
        if edit_text(edit) == name {
            return true;
        }
    }
    false
}

/// A dialog that asks for a folder first opens the one that was typed, and takes it only when it is told so again. Nothing
/// is said again unless it is there, since it would take the folder it shows.
fn arrived(h: isize, edit: HWND, folder: &str) -> bool {
    let since = Instant::now();
    while since.elapsed() < Duration::from_secs(3) && there(h) && !has_owned_popup(hwnd(h)) {
        let shown = edit_text(edit);
        let here = match probe_children(hwnd(h)).address_folder {
            Some(at) => same_folder(std::path::Path::new(&at), std::path::Path::new(folder)),
            None => !shown.is_empty(),
        };
        if here && shown != folder {
            return true;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    false
}

/// Hand the files or folder over. `false` if the dialog did not take them; it is still open then.
pub fn answer(h: isize, asked: &Asked, files: &[String]) -> bool {
    if files.is_empty() {
        return false;
    }
    let w = hwnd(h);
    let probe = probe_children(w);
    let Some(edit) = resolve_name_edit(w, &probe) else {
        return false;
    };
    // The dialog knows the whole name it suggested, but may show it without the ending, as Windows does with every file. Who
    // keeps that name keeps the ending too, so then only the folder is told.
    let path = std::path::Path::new(&files[0]);
    let kept = match (path.parent(), path.file_name()) {
        (Some(dir), Some(leaf)) if asked.mode == DialogKind::Save && kept_name(asked, &leaf.to_string_lossy()) => {
            same_folder(dir, std::path::Path::new(&asked.folder)) || walk(h, edit, &dir.to_string_lossy(), &asked.name)
        }
        (_, Some(leaf)) if asked.mode == DialogKind::Save => {
            if let (Some(n), Some(list)) = (other_kind(asked, &leaf.to_string_lossy()), child(w, KINDS).or(probe.float_kinds_combo)) {
                choose_kind(list, n);
            }
            false
        }
        // It has this folder open already, and *Select folder* takes it.
        _ => asked.mode == DialogKind::Folder && same_folder(path, std::path::Path::new(&asked.folder)),
    };
    if !kept && !type_in(edit, &line(files)) {
        return false;
    }
    press_ok(w);
    if asked.mode == DialogKind::Folder && !kept && arrived(h, edit, &files[0]) {
        press_ok(w);
    }
    gone_or_popup(h, Duration::from_secs(3))
}
pub fn cancel(h: isize) -> bool {
    unsafe {
        let _ = PostMessageW(Some(hwnd(h)), WM_COMMAND, WPARAM(IDCANCEL.0 as usize), LPARAM(0));
    }
    gone(h, Duration::from_secs(3))
}
/// Waits for `h` to close after submitting an answer. If Windows displays an owned confirmation
/// popup (such as `"Confirm Save As"` when overwriting an existing file), waits calmly until
/// the user responds instead of timing out and flashing the hidden Save dialog behind it.
fn gone_or_popup(h: isize, wait: Duration) -> bool {
    if gone(h, wait) {
        return true;
    }
    let w = hwnd(h);
    if !has_owned_popup(w) {
        return false;
    }
    let Ok(wake) = Event::new_auto(None) else {
        return !there(h);
    };
    thread_local! {
        static POPUP_WAKE: Cell<isize> = const { Cell::new(0) };
    }
    unsafe extern "system" fn hook(_: HWINEVENTHOOK, _: u32, _: HWND, obj: i32, child: i32, _: u32, _: u32) {
        if obj != OBJID_WINDOW.0 || child != 0 {
            return;
        }
        let evt = POPUP_WAKE.get();
        if evt != 0 {
            let _ = unsafe { windows::Win32::System::Threading::SetEvent(HANDLE(evt as _)) };
        }
    }
    POPUP_WAKE.set(wake.handle().0 as isize);
    let mut p = 0;
    let t = unsafe { GetWindowThreadProcessId(w, Some(&mut p)) };
    let _g = (t != 0).then(|| WinEventGuard::install(EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE, Some(hook), p, t, WINEVENT_OUTOFCONTEXT));
    // Wait up to 2 minutes for user interaction with the confirmation popup.
    wait_until(Instant::now() + Duration::from_secs(120), &wake, || !there(h) || !has_owned_popup(w));
    POPUP_WAKE.set(0);
    if !there(h) {
        return true;
    }
    gone(h, Duration::from_secs(2))
}
fn gone(h: isize, wait: Duration) -> bool {
    if !there(h) {
        return true;
    }
    let Ok(wake) = Event::new_auto(None) else {
        return !there(h);
    };
    thread_local! {
        static GONE_WAKE: Cell<(isize, isize)> = const { Cell::new((0, 0)) };
    }
    unsafe extern "system" fn hook(_: HWINEVENTHOOK, _: u32, ev_h: HWND, obj: i32, child: i32, _: u32, _: u32) {
        if obj != OBJID_WINDOW.0 || child != 0 {
            return;
        }
        let (target, evt) = GONE_WAKE.get();
        if evt != 0 && id(ev_h) == target {
            let _ = unsafe { windows::Win32::System::Threading::SetEvent(HANDLE(evt as _)) };
        }
    }
    GONE_WAKE.set((h, wake.handle().0 as isize));
    let mut p = 0;
    let t = unsafe { GetWindowThreadProcessId(hwnd(h), Some(&mut p)) };
    let _g = (t != 0).then(|| WinEventGuard::install(EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE, Some(hook), p, t, WINEVENT_OUTOFCONTEXT));
    let res = wait_until(Instant::now() + wait, &wake, || !there(h));
    GONE_WAKE.set((0, 0));
    res
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_file_is_typed_bare_and_several_in_quotes() {
        assert_eq!(line(&["C:\\a b.txt".into()]), "C:\\a b.txt");
        assert_eq!(line(&["C:\\a b.txt".into(), "D:\\c.txt".into()]), "\"C:\\a b.txt\" \"D:\\c.txt\"");
    }

    #[test]
    fn a_suggested_name_is_kept_with_or_without_the_ending_of_its_kind() {
        let asked =
            |name: &str, kind| Asked { kinds: vec!["Text (*.txt;*.log)".into(), "MD File".into(), "All files (*.*)".into()], kind, name: name.into(), mode: DialogKind::Save, ..Default::default() };
        assert!(kept_name(&asked("report", 0), "report"));
        assert!(kept_name(&asked("report", 0), "report.txt"));
        assert!(kept_name(&asked("report", 0), "report.LOG"));
        assert!(!kept_name(&asked("report", 0), "report.md"), "another kind");
        assert!(!kept_name(&asked("report", 0), "report2.txt"));
        assert!(kept_name(&asked("notes.v2", 1), "notes.v2"));
        assert!(!kept_name(&asked("notes", 1), "notes.md"));
        assert!(!kept_name(&asked("notes", 2), "notes.txt"));
        assert!(!kept_name(&asked("", 2), "notes.txt"));
    }

    #[test]
    fn a_name_of_another_kind_brings_that_kind() {
        let asked = |kind| Asked { kinds: vec!["PNG (*.png)".into(), "JPEG (*.jpg;*.jpeg)".into(), "All files (*.*)".into()], kind, mode: DialogKind::Save, ..Default::default() };
        assert_eq!(other_kind(&asked(0), "a.JPEG"), Some(1));
        assert_eq!(other_kind(&asked(0), "a.png"), None);
        assert_eq!(other_kind(&asked(0), "a.gif"), None);
        assert_eq!(other_kind(&asked(0), "a"), None);
        assert_eq!(other_kind(&asked(2), "a.jpg"), None, "anything goes already");
    }

    #[test]
    fn classifies_open_save_folder_and_customized_dialogs() {
        let base = |ok_text: &'static str, title: &'static str, label_text: &'static str| DialogProbe {
            has_direct_name_box: true,
            has_float_name_box: false,
            has_ok: true,
            has_nested_dialog: false,
            visible_floats: 0,
            extra_visible_floats: 0,
            has_dui: true,
            has_browse_tree: false,
            has_kinds_visible: true,
            ok_text,
            title,
            label_text,
        };
        // Standard IFileOpenDialog
        assert_eq!(classify_dialog(&base("&Open", "Open", "File &name:")), Some(DialogKind::Open));
        // Legacy direct-child Save As
        assert_eq!(classify_dialog(&base("&Save", "Save As", "File &name:")), Some(DialogKind::Save));
        assert_eq!(classify_dialog(&base("&Zapisz", "Zapisz jako", "Nazwa pliku:")), Some(DialogKind::Save));
        // Modern Windows 11 IFileSaveDialog (FloatNotifySink hosts filename + filter combos, direct 0x47C absent!)
        let win11_save = DialogProbe { has_direct_name_box: false, has_float_name_box: true, visible_floats: 2, extra_visible_floats: 0, ..base("&Save", "Save As", "") };
        assert_eq!(classify_dialog(&win11_save), Some(DialogKind::Save));
        // Same Save dialog at EVENT_OBJECT_SHOW before FloatNotifySink children finish showing
        let win11_save_early =
            DialogProbe { has_direct_name_box: false, has_float_name_box: false, visible_floats: 0, extra_visible_floats: 0, has_kinds_visible: false, ..base("&Save", "Save As", "") };
        assert_eq!(classify_dialog(&win11_save_early), Some(DialogKind::Save));
        // Customized IFileSaveDialog (e.g. Notepad's extra visible "Encoding" FloatNotifySink) -> rejected!
        let customized_save = DialogProbe { has_direct_name_box: false, has_float_name_box: true, visible_floats: 3, extra_visible_floats: 1, ..base("&Save", "Save As", "") };
        assert_eq!(classify_dialog(&customized_save), None);
        // Customized IFileOpenDialog with any visible FloatNotifySink -> rejected!
        let customized_open = DialogProbe { visible_floats: 1, extra_visible_floats: 1, ..base("&Open", "Open", "File &name:") };
        assert_eq!(classify_dialog(&customized_open), None);
        // Legacy nested #32770 custom template -> rejected!
        let nested = DialogProbe { has_nested_dialog: true, ..base("&Open", "Open", "File &name:") };
        assert_eq!(classify_dialog(&nested), None);
        // Folder pickers
        let folder = DialogProbe { has_kinds_visible: false, ..base("Select Folder", "Select Folder", "Folder:") };
        assert_eq!(classify_dialog(&folder), Some(DialogKind::Folder));
        let browse = DialogProbe { has_direct_name_box: false, has_dui: false, has_browse_tree: true, has_kinds_visible: false, ..base("OK", "Browse For Folder", "") };
        assert_eq!(classify_dialog(&browse), Some(DialogKind::Folder));

        // Breadcrumb address parser
        assert_eq!(parse_address_folder("Address: C:\\Users\\Demo\\Downloads"), Some("C:\\Users\\Demo\\Downloads".into()));
        assert_eq!(parse_address_folder("Adres: E:\\apps\\Sheen"), Some("E:\\apps\\Sheen".into()));
        assert_eq!(parse_address_folder("Address: \\\\server\\share"), Some("\\\\server\\share".into()));
        assert_eq!(parse_address_folder("Address: C:"), Some("C:\\".into()));
        assert_eq!(parse_address_folder("Address: Quick access"), None);
        assert_eq!(parse_address_folder("Navigation buttons"), None);
        assert_eq!(parse_address_folder_with("Address: Downloads", |name| (name == "Downloads").then(|| "C:\\Users\\Demo\\Downloads".into())), Some("C:\\Users\\Demo\\Downloads".into()));
    }

    #[test]
    fn sanitize_save_edit_strips_quotes_rejects_wildcards_and_extracts_leaf() {
        assert_eq!(sanitize_save_edit("draft.txt"), (Some("draft.txt".into()), None));
        assert_eq!(sanitize_save_edit("  \"report final.md\"  "), (Some("report final.md".into()), None));
        assert_eq!(sanitize_save_edit(""), (None, None));
        assert_eq!(sanitize_save_edit("   "), (None, None));
        assert_eq!(sanitize_save_edit("*.txt"), (None, None));
        assert_eq!(sanitize_save_edit("*.*"), (None, None));
        assert_eq!(sanitize_save_edit("\"*.png\""), (None, None));
        assert_eq!(sanitize_save_edit("a?b.txt"), (None, None));
        assert_eq!(sanitize_save_edit("foo:bar"), (None, None));
        assert_eq!(sanitize_save_edit("foo<bar>"), (None, None));
        assert_eq!(sanitize_save_edit("foo|bar"), (None, None));
        assert_eq!(sanitize_save_edit("bad\nname.txt"), (None, None));
        assert_eq!(sanitize_save_edit("."), (None, None));
        assert_eq!(sanitize_save_edit(".."), (None, None));
        assert_eq!(sanitize_save_edit("trailing."), (None, None));
        assert_eq!(sanitize_save_edit("nonexistent/dir/file.txt"), (None, None));

        let temp = std::env::temp_dir();
        let temp_str = temp.to_string_lossy().trim_end_matches(['\\', '/']).to_string();
        assert_eq!(sanitize_save_edit(&temp_str), (None, Some(temp_str.clone())));
        let with_leaf = format!("{temp_str}\\output.json");
        assert_eq!(sanitize_save_edit(&format!("\"{with_leaf}\"")), (Some("output.json".into()), Some(temp_str.clone())));
        let with_wild = format!("{temp_str}\\*.json");
        assert_eq!(sanitize_save_edit(&with_wild), (None, Some(temp_str)));
    }
}
