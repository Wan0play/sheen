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
use windows::Win32::UI::WindowsAndMessaging::*;

/// Common File Dialog control IDs (`ComboBoxEx32` filename/folder edit, filter kinds, `stc3` label, `SHBrowseForFolder` edit).
const NAME: i32 = 0x47C;
const KINDS: i32 = 0x470;
const LABEL: i32 = 0x442;
const BROWSE_EDIT: i32 = 0x3744;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DialogKind {
    #[default]
    Open,
    Save,
    Folder,
}

/// What a dialog asks for: mode (Open / Save / Folder), the choices in its list of kinds, which one is on, and whether several files will do.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Asked {
    pub kinds: Vec<String>,
    pub kind: usize,
    pub many: bool,
    pub mode: DialogKind,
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
    let mut b = [0u16; 256];
    let n = unsafe { GetWindowTextW(h, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}

#[derive(Default)]
struct ChildProbe {
    has_more: bool,
    has_dui: bool,
    has_browse_tree: bool,
}

fn probe_children(h: HWND) -> ChildProbe {
    unsafe extern "system" fn each(h: HWND, state: LPARAM) -> BOOL {
        let st = unsafe { &mut *(state.0 as *mut ChildProbe) };
        let c = class(h);
        match c.as_str() {
            // What newer programs add sits in the first, what older ones add in the second.
            "FloatNotifySink" | "#32770" => {
                st.has_more = true;
                return false.into();
            }
            "DUIViewWndClassName" => st.has_dui = true,
            "SHBrowseForFolder ShellNameSpace Control" => st.has_browse_tree = true,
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
    has_name_box: bool,
    has_ok: bool,
    has_more: bool,
    has_dui: bool,
    has_browse_tree: bool,
    has_kinds_visible: bool,
    ok_text: &'a str,
    title: &'a str,
    label_text: &'a str,
}

fn classify_dialog(p: &DialogProbe<'_>) -> Option<DialogKind> {
    if !p.has_ok || p.has_more {
        return None;
    }
    if p.has_browse_tree {
        return Some(DialogKind::Folder);
    }
    if !p.has_name_box && !p.has_dui {
        return None;
    }
    let ok = p.ok_text.replace('&', "").trim().to_lowercase();
    let ttl = p.title.trim().to_lowercase();
    let lbl = p.label_text.replace('&', "").trim().to_lowercase();

    if matches!(ok.as_str(), "save" | "save as" | "zapisz" | "zapisz jako") || (ttl.starts_with("save") || ttl.starts_with("zapisz")) && !ok.contains("open") && !ok.contains("otwórz") {
        return Some(DialogKind::Save);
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
    let has_name_box = child(w, NAME).is_some_and(|c| matches!(class(c).as_str(), "ComboBoxEx32" | "Edit"));
    let ok_btn = child(w, IDOK.0);
    let has_ok = ok_btn.is_some();
    let has_kinds_visible = child(w, KINDS).is_some_and(|k| unsafe { IsWindowVisible(k).as_bool() });
    let ok_text = ok_btn.map(win_text).unwrap_or_default();
    let title = win_text(w);
    let label_text = child(w, LABEL).map(win_text).unwrap_or_default();
    classify_dialog(&DialogProbe {
        has_name_box,
        has_ok,
        has_more: probe.has_more,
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
                    _ if !*quitting && !there(*w) => {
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

/// What it asks for. This waits for the dialog to be ready: not for the interface.
pub fn read(h: isize) -> Asked {
    let mode = dialog_kind(h).unwrap_or_default();
    let mut out = Asked { many: mode == DialogKind::Open && many(h), mode, ..Default::default() };
    if let Some(c) = child(hwnd(h), KINDS) {
        let n = send(c, CB_GETCOUNT, 0, 0).unwrap_or(0).clamp(0, 200) as usize;
        for i in 0..n {
            let len = send(c, CB_GETLBTEXTLEN, i, 0).unwrap_or(0).clamp(0, 1 << 16) as usize;
            let mut b = vec![0u16; len + 2];
            let got = send(c, CB_GETLBTEXT, i, b.as_mut_ptr() as isize).unwrap_or(0).clamp(0, len as isize) as usize;
            out.kinds.push(String::from_utf16_lossy(&b[..got]));
        }
        out.kind = send(c, CB_GETCURSEL, 0, 0).unwrap_or(0).max(0) as usize;
    }
    out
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
/// Hand the files or folder over. `false` if the dialog did not take them; it is still open then.
pub fn answer(h: isize, files: &[String]) -> bool {
    if files.is_empty() {
        return false;
    }
    let w = hwnd(h);
    let edit = if let Some(name) = child(w, NAME) {
        send(name, WM_USER + 7, 0, 0).filter(|e| *e != 0).map_or(name, hwnd)
    } else if let Some(browse_edit) = child(w, BROWSE_EDIT) {
        browse_edit
    } else {
        return false;
    };
    let text = HSTRING::from(line(files));
    if send(edit, WM_SETTEXT, 0, text.as_ptr() as isize).is_none() {
        return false;
    }
    let ok = child(w, IDOK.0).unwrap_or_default();
    unsafe {
        let _ = PostMessageW(Some(w), WM_COMMAND, WPARAM(IDOK.0 as usize), LPARAM(id(ok)));
    }
    gone(h, Duration::from_secs(3))
}
pub fn cancel(h: isize) -> bool {
    unsafe {
        let _ = PostMessageW(Some(hwnd(h)), WM_COMMAND, WPARAM(IDCANCEL.0 as usize), LPARAM(0));
    }
    gone(h, Duration::from_secs(3))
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
    fn classifies_open_save_folder_and_customized_dialogs() {
        let p = |has_name_box, has_ok, has_more, has_dui, has_browse_tree, has_kinds_visible, ok_text, title, label_text| DialogProbe {
            has_name_box,
            has_ok,
            has_more,
            has_dui,
            has_browse_tree,
            has_kinds_visible,
            ok_text,
            title,
            label_text,
        };
        assert_eq!(classify_dialog(&p(true, true, false, true, false, true, "&Open", "Open", "File &name:")), Some(DialogKind::Open));
        assert_eq!(classify_dialog(&p(true, true, false, true, false, true, "&Save", "Save As", "File &name:")), Some(DialogKind::Save));
        assert_eq!(classify_dialog(&p(true, true, false, true, false, true, "&Zapisz", "Zapisz jako", "Nazwa pliku:")), Some(DialogKind::Save));
        assert_eq!(classify_dialog(&p(true, true, false, true, false, false, "Select Folder", "Select Folder", "Folder:")), Some(DialogKind::Folder));
        assert_eq!(classify_dialog(&p(false, true, false, false, true, false, "OK", "Browse For Folder", "")), Some(DialogKind::Folder));
        assert_eq!(classify_dialog(&p(true, true, true, true, false, true, "&Open", "Open", "File &name:")), None);
    }
}
