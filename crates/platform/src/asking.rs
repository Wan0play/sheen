//! The dialog of Windows in which a program asks for files. Nothing of ours runs in that program: the dialog is made
//! invisible, Files asks instead, and what was chosen there is typed into the dialog, as a hand would.
use crate::foldered::see_through;
use crate::util::{hwnd, id};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The line with the name, a box with a list inside a box with pictures. Only dialogs that open files have it: one that
/// saves, and one that asks for a folder, have something else in its place.
const NAME: i32 = 0x47C;
const KINDS: i32 = 0x470;

/// A choice in the list of kinds: what it is called, and what the names have to look like. No patterns means anything.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Asked {
    pub kinds: Vec<String>,
    pub kind: usize,
    pub many: bool,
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

/// Is this a dialog that opens files?
pub fn is_one(h: isize) -> bool {
    let w = hwnd(h);
    class(w) == "#32770" && child(w, NAME).is_some_and(|c| class(c) == "ComboBoxEx32") && child(w, IDOK.0).is_some()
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
    let mut out = Asked { many: many(h), ..Default::default() };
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
/// May several files be chosen? The dialog tells only those who read it aloud.
fn many(h: isize) -> bool {
    let since = Instant::now();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Ok(a) = CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER) else { return false };
        let look = || -> Result<bool> {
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
        };
        while since.elapsed() < Duration::from_millis(2500) && there(h) {
            if let Ok(b) = look() {
                return b;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
    }
    false
}

/// The line the files go into: one file as it is, several in quotes.
fn line(files: &[String]) -> String {
    match files {
        [one] => one.clone(),
        v => v.iter().map(|f| format!("\"{f}\"")).collect::<Vec<_>>().join(" "),
    }
}
/// Hand the files over. `false` if the dialog did not take them; it is still open then.
pub fn answer(h: isize, files: &[String]) -> bool {
    let w = hwnd(h);
    let Some(name) = child(w, NAME) else { return false };
    let edit = send(name, WM_USER + 7, 0, 0).filter(|e| *e != 0).map_or(name, hwnd);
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
    let since = Instant::now();
    while there(h) {
        if since.elapsed() > wait {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_file_is_typed_bare_and_several_in_quotes() {
        assert_eq!(line(&["C:\\a b.txt".into()]), "C:\\a b.txt");
        assert_eq!(line(&["C:\\a b.txt".into(), "D:\\c.txt".into()]), "\"C:\\a b.txt\" \"D:\\c.txt\"");
    }
}
