//! What an app had open last, from the list Windows keeps for each of them. It is the one its own taskbar shows on a right-click.
use crate::util::take;
use windows::core::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::Common::IObjectArray;
use windows::Win32::UI::Shell::*;

/// Explorer keeps folders, and there the ones that are used often say more than the last ones.
const EXPLORER: &str = "Microsoft.Windows.Explorer";

/// Paths, the last one first. `app` is what Windows knows it by, or the path of its program. Reads files, so not on the thread of
/// the interface.
pub fn of(app: &str, most: usize) -> Vec<String> {
    let kind = if app == EXPLORER { ADLT_FREQUENT } else { ADLT_RECENT };
    let mut v = names(app).iter().map(|n| list(n, kind, most * 2).unwrap_or_default()).find(|v| !v.is_empty()).unwrap_or_default();
    v.retain(|p| there(p));
    v.truncate(most);
    v
}
fn list(app: &str, kind: APPDOCLISTTYPE, most: usize) -> Result<Vec<String>> {
    unsafe {
        let l: IApplicationDocumentLists = CoCreateInstance(&ApplicationDocumentLists, None, CLSCTX_INPROC_SERVER)?;
        l.SetAppID(&HSTRING::from(app))?;
        let v: IObjectArray = l.GetList(kind, most as u32)?;
        // Links to single pages and the like are in there too; what has a path is a file or a folder.
        let path = |i| Some(take(v.GetAt::<IShellItem>(i).ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?));
        Ok((0..v.GetCount()?).filter_map(path).collect())
    }
}
/// A program without a name of its own goes by its path, in which the usual folders are written as numbers.
fn names(app: &str) -> Vec<String> {
    let mut v = vec![app.to_string()];
    if app.contains(":\\") {
        for id in [FOLDERID_ProgramFilesX64, FOLDERID_ProgramFilesX86, FOLDERID_System, FOLDERID_Windows] {
            let Some(dir) = (unsafe { SHGetKnownFolderPath(&id, KF_FLAG_DEFAULT, None).ok().map(take) }) else { continue };
            if let Some(rest) = app.get(..dir.len()).filter(|a| a.eq_ignore_ascii_case(&dir)).and_then(|_| app.get(dir.len()..)).filter(|r| r.starts_with('\\')) {
                v.push(format!("{{{id:?}}}{rest}"));
                break;
            }
        }
    }
    v
}
/// Asking a server that is off takes many seconds, so what is on one is believed.
fn there(path: &str) -> bool {
    path.starts_with("\\\\") || std::fs::symlink_metadata(path).is_ok()
}

/// Open a file in this app, whatever opens such files otherwise.
pub fn open(app: &str, target: &str, path: &str) -> bool {
    if target.to_ascii_lowercase().ends_with(".exe") && !path.contains('"') {
        return crate::util::run(target, &format!("\"{path}\""), false);
    }
    let package = || unsafe {
        let m: IApplicationActivationManager = CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_ALL)?;
        let one: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path), None)?;
        m.ActivateForFile(&HSTRING::from(app), &SHCreateShellItemArrayFromShellItem::<_, IShellItemArray>(&one)?, w!("open"))
    };
    app.contains('!') && package().is_ok() || crate::util::run(path, "", false)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_program_goes_by_its_path_with_numbers() {
        assert_eq!(names("Some.App_1!App"), ["Some.App_1!App"]);
        let Some(dir) = (unsafe { SHGetKnownFolderPath(&FOLDERID_Windows, KF_FLAG_DEFAULT, None).ok().map(take) }) else { return };
        assert_eq!(names(&format!("{dir}\\notepad.exe"))[1], "{F38BF404-1D43-42F2-9305-67DE0B28FC23}\\notepad.exe");
        assert_eq!(names("Q:\\tools\\x.exe").len(), 1);
        assert_eq!(names(&format!("{dir}er\\x.exe")).len(), 1, "a folder that only begins like it");
    }
    #[test]
    fn what_is_gone_is_not_offered() {
        assert!(!there("C:\\no such folder\\no file.txt"));
        assert!(there(&std::env::temp_dir().to_string_lossy()));
        assert!(there("\\\\server\\share\\file.txt"));
    }
}
