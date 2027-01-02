//! What the hand does with files: the clipboard, dragging, the menu of Windows, its dialogs. All of it on the thread of
//! the window, and never while the window draws.
use super::window::{self, MENU};
use sheen_apps::files::Op;
use sheen_apps::pack;
use sheen_apps::raw::{display_path, same_disk, within};
use sheen_apps::text::parent_of;
use sheen_platform::clipboard;
use sheen_platform::util::{self, hwnd};
use std::cell::{Cell, RefCell};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn format(cf: u16) -> FORMATETC {
    FORMATETC { cfFormat: cf, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 }
}
fn wish() -> FORMATETC {
    format(unsafe { RegisterClipboardFormatW(CFSTR_PREFERREDDROPEFFECT) } as u16)
}
fn paths(d: &IDataObject) -> Vec<String> {
    unsafe {
        let Ok(mut m) = d.GetData(&format(CF_HDROP.0)) else { return vec![] };
        let v = if m.tymed == TYMED_HGLOBAL.0 as u32 { clipboard::dropped(HDROP(m.u.hGlobal.0)) } else { vec![] };
        ReleaseStgMedium(&mut m);
        v
    }
}
fn effect_of(d: &IDataObject) -> Option<DROPEFFECT> {
    unsafe {
        let mut m = d.GetData(&wish()).ok()?;
        let mut out = None;
        if m.tymed == TYMED_HGLOBAL.0 as u32 && GlobalSize(m.u.hGlobal) >= 4 {
            let p = GlobalLock(m.u.hGlobal) as *const u32;
            if !p.is_null() {
                out = Some(DROPEFFECT(p.read_unaligned()));
                let _ = GlobalUnlock(m.u.hGlobal);
            }
        }
        ReleaseStgMedium(&mut m);
        out
    }
}
fn wish_for(d: &IDataObject, e: DROPEFFECT) -> Result<()> {
    unsafe {
        let g = GlobalAlloc(GMEM_MOVEABLE, 4)?;
        let p = GlobalLock(g) as *mut u32;
        if p.is_null() {
            let _ = GlobalFree(Some(g));
            return Err(E_OUTOFMEMORY.into());
        }
        p.write_unaligned(e.0);
        let _ = GlobalUnlock(g);
        let m = STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, u: STGMEDIUM_0 { hGlobal: g }, ..Default::default() };
        let r = d.SetData(&wish(), &m, true);
        if r.is_err() {
            let _ = GlobalFree(Some(g));
        }
        r
    }
}

/// Files for the clipboard, the way Explorer puts them there.
pub fn copy(v: &[String], cut: bool) -> bool {
    unsafe {
        (|| -> Result<()> {
            let d = crate::take::files(v)?;
            wish_for(&d, if cut { DROPEFFECT_MOVE } else { DROPEFFECT_COPY | DROPEFFECT_LINK })?;
            OleSetClipboard(&d)?;
            // What is copied can still be pasted when this window is closed.
            OleFlushClipboard()
        })()
        .is_ok()
    }
}
/// The files on the clipboard, and whether they were cut.
pub fn clip() -> (Vec<String>, bool) {
    unsafe {
        let Ok(d) = OleGetClipboard() else { return (vec![], false) };
        (paths(&d), effect_of(&d).is_some_and(|e| e.contains(DROPEFFECT_MOVE)))
    }
}
/// Files put into an object and taken out again.
#[cfg(feature = "check")]
pub fn round_trip(v: &[String]) -> Vec<String> {
    let made = unsafe { crate::take::files(v) }.and_then(|d| wish_for(&d, DROPEFFECT_MOVE).map(|_| d));
    made.map(|d| if effect_of(&d) == Some(DROPEFFECT_MOVE) { paths(&d) } else { vec!["the wish was lost".into()] }).unwrap_or_else(|e| vec![e.message()])
}
/// What pasting here means. Things that are no files yet, such as those in a letter, are left to Windows.
pub fn paste(h: isize, into: &str) -> Option<Op> {
    if let Some((archive, inner)) = pack::parse_entry_path(into) {
        let (from, _) = clip();
        let arch_clean = display_path(archive);
        let paths: Vec<String> = from.into_iter().filter(|f| pack::parse_entry_path(f).is_none() && !display_path(f).eq_ignore_ascii_case(&arch_clean) && !within(&arch_clean, f)).collect();
        return (!paths.is_empty()).then(|| Op::ZipAdd { archive: archive.to_string(), inner: inner.to_string(), paths });
    }
    let (from, cut) = clip();
    if from.is_empty() {
        unsafe {
            if let Ok(d) = OleGetClipboard() {
                let _ = hand_over(h, &d, into, MODIFIERKEYS_FLAGS(0));
            }
        }
        return None;
    }
    if cut {
        return moved(from, into);
    }
    Some(Op::Copy { from, into: into.into() })
}
/// Clear the clipboard after a cut-paste has moved at least one item.
pub fn clear_clip() {
    unsafe {
        let _ = OleSetClipboard(None);
    }
}
/// Leave out what is there already, and folders that would end up inside themselves.
fn moved(from: Vec<String>, into: &str) -> Option<Op> {
    let from: Vec<String> = from.into_iter().filter(|f| !within(into, f) && !parent_of(f).is_some_and(|p| p.trim_end_matches('\\').eq_ignore_ascii_case(into.trim_end_matches('\\')))).collect();
    (!from.is_empty()).then(|| Op::Move { from, into: into.into() })
}
/// Let a folder itself take what is dropped on it.
unsafe fn hand_over(h: isize, d: &IDataObject, into: &str, keys: MODIFIERKEYS_FLAGS) -> Result<DROPEFFECT> {
    unsafe {
        let i: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(into), None)?;
        let folder: IShellFolder = i.BindToHandler(None, &BHID_SFObject)?;
        let t: IDropTarget = folder.CreateViewObject(hwnd(h))?;
        let mut e = DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK;
        t.DragEnter(d, keys | MK_LBUTTON, POINTL::default(), &mut e)?;
        let mut e = DROPEFFECT_COPY;
        t.Drop(d, keys, POINTL::default(), &mut e)?;
        Ok(e)
    }
}

/// Drag files out. Windows runs this until the button is let go.
pub fn drag(h: isize, v: &[String]) {
    unsafe {
        if let Ok(d) = crate::take::files(v) {
            let _ = SHDoDragDrop(Some(hwnd(h)), &d, None, DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK);
        }
    }
}

type Post = Box<dyn Fn(Op)>;
#[implement(IDropTarget)]
struct Target {
    win: isize,
    from: RefCell<Vec<String>>,
    good: Cell<bool>,
    helper: Option<IDropTargetHelper>,
    post: Post,
}
impl Target {
    /// Where it would land and what would happen there.
    fn over(&self, keys: MODIFIERKEYS_FLAGS, pt: &POINTL) -> (Option<String>, DROPEFFECT) {
        if !self.good.get() {
            return (None, DROPEFFECT_NONE);
        }
        let Some(to) = window::dragged(Some((pt.x, pt.y))) else { return (None, DROPEFFECT_NONE) };
        let from = self.from.borrow();
        if let Some((archive, _)) = pack::parse_entry_path(&to) {
            if from.is_empty() {
                return (None, DROPEFFECT_NONE);
            }
            let arch_clean = display_path(archive);
            let ok = from.iter().any(|f| pack::parse_entry_path(f).is_none() && !display_path(f).eq_ignore_ascii_case(&arch_clean) && !within(&arch_clean, f));
            return if ok { (Some(to), DROPEFFECT_COPY) } else { (None, DROPEFFECT_NONE) };
        }
        let e = match from.first() {
            None => DROPEFFECT_COPY,
            _ if keys.contains(MK_CONTROL) => DROPEFFECT_COPY,
            Some(f) if keys.contains(MK_SHIFT) || same_disk(f, &to) => {
                if moved(from.clone(), &to).is_some() {
                    DROPEFFECT_MOVE
                } else {
                    DROPEFFECT_NONE
                }
            }
            Some(_) => DROPEFFECT_COPY,
        };
        // Nothing can be copied into itself.
        if e == DROPEFFECT_COPY && from.iter().any(|f| within(&to, f)) {
            return (None, DROPEFFECT_NONE);
        }
        (Some(to), e)
    }
}
#[allow(non_snake_case)]
impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, d: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, out: *mut DROPEFFECT) -> Result<()> {
        let v = d.as_ref().map(paths).unwrap_or_default();
        let virtual_files = format(unsafe { RegisterClipboardFormatW(CFSTR_FILEDESCRIPTORW) } as u16);
        self.good.set(!v.is_empty() || d.as_ref().is_some_and(|d| unsafe { d.QueryGetData(&virtual_files).is_ok() }));
        self.from.replace(v);
        let e = self.over(keys, pt).1;
        unsafe {
            *out = e;
            if let (Some(h), Some(d)) = (&self.helper, d.as_ref()) {
                let _ = h.DragEnter(hwnd(self.win), d, &POINT { x: pt.x, y: pt.y }, e);
            }
        }
        Ok(())
    }
    fn DragOver(&self, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, out: *mut DROPEFFECT) -> Result<()> {
        let e = self.over(keys, pt).1;
        unsafe {
            *out = e;
            if let Some(h) = &self.helper {
                let _ = h.DragOver(&POINT { x: pt.x, y: pt.y }, e);
            }
        }
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        if let Some(h) = &self.helper {
            unsafe {
                let _ = h.DragLeave();
            }
        }
        window::dragged(None);
        Ok(())
    }
    fn Drop(&self, d: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, out: *mut DROPEFFECT) -> Result<()> {
        let (to, e) = self.over(keys, pt);
        window::dragged(None);
        // Where we move something ourselves, whoever it came from must not delete it as well.
        unsafe { *out = if e == DROPEFFECT_MOVE { DROPEFFECT_NONE } else { e } };
        let Some(d) = d.as_ref() else { return Ok(()) };
        if let Some(h) = &self.helper {
            unsafe {
                let _ = h.Drop(d, &POINT { x: pt.x, y: pt.y }, e);
            }
        }
        let from = self.from.take();
        match to {
            Some(into) if e == DROPEFFECT_COPY && pack::parse_entry_path(&into).is_some() => {
                if let Some((archive, inner)) = pack::parse_entry_path(&into) {
                    let arch_clean = display_path(archive);
                    let paths: Vec<String> =
                        from.into_iter().filter(|f| pack::parse_entry_path(f).is_none() && !display_path(f).eq_ignore_ascii_case(&arch_clean) && !within(&arch_clean, f)).collect();
                    if !paths.is_empty() {
                        (self.post)(Op::ZipAdd { archive: archive.to_string(), inner: inner.to_string(), paths });
                    }
                }
            }
            Some(into) if e == DROPEFFECT_MOVE => moved(from, &into).into_iter().for_each(|o| (self.post)(o)),
            Some(into) if e == DROPEFFECT_COPY && from.is_empty() => unsafe {
                let _ = hand_over(self.win, d, &into, keys);
            },
            Some(into) if e == DROPEFFECT_COPY => (self.post)(Op::Copy { from, into }),
            _ => {}
        }
        Ok(())
    }
}
pub fn accept(win: isize, post: Post) {
    unsafe {
        let helper = CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER).ok();
        let t: IDropTarget = Target { win, from: RefCell::default(), good: Cell::new(false), helper, post }.into();
        let _ = RegisterDragDrop(hwnd(win), &t);
    }
}

/// The menu Explorer would show, with everything other programs added to it.
pub fn more(h: isize, v: &[String], dir: &str) {
    let _ = unsafe { more_of(h, v, dir) };
    MENU.set(None);
}
unsafe fn more_of(h: isize, v: &[String], dir: &str) -> Result<()> {
    unsafe {
        let menu: IContextMenu = if v.is_empty() {
            let i: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(dir), None)?;
            let folder: IShellFolder = i.BindToHandler(None, &BHID_SFObject)?;
            folder.CreateViewObject(hwnd(h))?
        } else {
            let ids: Vec<_> = v.iter().map(|p| ILCreateFromPathW(&HSTRING::from(p)) as *const Common::ITEMIDLIST).filter(|p| !p.is_null()).collect();
            if ids.is_empty() {
                return Err(E_FAIL.into());
            }
            let all = SHCreateShellItemArrayFromIDLists(&ids);
            ids.iter().for_each(|p| ILFree(Some(*p)));
            all?.BindToHandler(None, &BHID_SFUIObject)?
        };
        let popup = CreatePopupMenu()?;
        let mut flags = CMF_NORMAL | CMF_EXPLORE;
        if util::pressed(windows::Win32::UI::Input::KeyboardAndMouse::VK_SHIFT) {
            flags |= CMF_EXTENDEDVERBS;
        }
        let r = menu.QueryContextMenu(popup, 0, 1, 0x7FFF, flags);
        if r.is_err() {
            let _ = DestroyMenu(popup);
            return r.ok();
        }
        MENU.set(menu.cast().ok());
        let (x, y) = util::cursor();
        let n = TrackPopupMenuEx(popup, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, x, y, hwnd(h), None).0;
        if n > 0 {
            let verb = (n - 1) as usize;
            let at = HSTRING::from(dir);
            let narrow = std::ffi::CString::new(dir).unwrap_or_default();
            let info = CMINVOKECOMMANDINFOEX {
                cbSize: size_of::<CMINVOKECOMMANDINFOEX>() as u32,
                // Wide strings, and where the pointer was.
                fMask: SEE_MASK_UNICODE | CMIC_MASK_PTINVOKE,
                hwnd: hwnd(h),
                lpVerb: PCSTR(verb as *const u8),
                lpVerbW: PCWSTR(verb as *const u16),
                lpDirectory: PCSTR(narrow.as_ptr() as _),
                lpDirectoryW: PCWSTR(at.as_ptr()),
                nShow: SW_SHOWNORMAL.0,
                ptInvoke: POINT { x, y },
                ..Default::default()
            };
            let _ = menu.InvokeCommand(&info as *const _ as *const CMINVOKECOMMANDINFO);
        }
        let _ = DestroyMenu(popup);
        Ok(())
    }
}

pub fn properties(h: isize, v: &[String]) {
    unsafe {
        match v {
            [] => {}
            [one] => {
                let file = HSTRING::from(one);
                let mut i = SHELLEXECUTEINFOW {
                    cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
                    fMask: SEE_MASK_INVOKEIDLIST | SEE_MASK_FLAG_NO_UI,
                    hwnd: hwnd(h),
                    lpVerb: w!("properties"),
                    lpFile: PCWSTR(file.as_ptr()),
                    nShow: SW_SHOWNORMAL.0,
                    ..Default::default()
                };
                let _ = ShellExecuteExW(&mut i);
            }
            v => {
                if let Ok(d) = crate::take::files(v) {
                    let _ = SHMultiFileProperties(&d, 0);
                }
            }
        }
    }
}
pub fn empty_bin(h: isize) {
    // Windows asks before it does.
    unsafe {
        let _ = SHEmptyRecycleBinW(Some(hwnd(h)), None, 0);
    }
}

/// The format window of Windows. It asks for the details, warns, asks for an administrator where it needs one, and refuses the disk with
/// Windows on it. Comes back when it is closed.
pub fn format_drive(h: isize, letter: char) {
    unsafe {
        SHFormatDrive(hwnd(h), letter as u32 - 'A' as u32, SHFMT_ID_DEFAULT, SHFMT_OPT_FULL);
    }
}

/// Open files with the programs they belong to; ask which one where there is none.
pub fn open(h: isize, v: &[String]) -> Option<String> {
    for f in v {
        let actual = if let Some((archive, inner)) = pack::parse_entry_path(f) {
            match pack::extract_one(std::path::Path::new(archive), inner, &super::disk::zip_temp_dir(archive)) {
                Ok(p) => p.to_string_lossy().into_owned(),
                Err(e) => return Some(e),
            }
        } else {
            f.clone()
        };
        let file = HSTRING::from(&actual);
        let dir = HSTRING::from(parent_of(&actual).unwrap_or_default());
        let mut i = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            hwnd: hwnd(h),
            lpFile: PCWSTR(file.as_ptr()),
            lpDirectory: PCWSTR(dir.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        unsafe {
            if let Err(e) = ShellExecuteExW(&mut i) {
                if e.code() == HRESULT::from_win32(ERROR_NO_ASSOCIATION.0) {
                    let info = OPENASINFO { pcszFile: PCWSTR(file.as_ptr()), pcszClass: PCWSTR::null(), oaifInFlags: OAIF_ALLOW_REGISTRATION | OAIF_EXEC };
                    let _ = SHOpenWithDialog(Some(hwnd(h)), &info);
                } else if e.code() != HRESULT::from_win32(ERROR_CANCELLED.0) {
                    return Some(e.message());
                }
            }
        }
    }
    None
}
