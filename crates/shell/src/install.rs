//! Everything written outside the data folder: starting with Windows, the installed copy, and
//! the connection to Claude Code. All of it belongs to the current user and can be undone.
use crate::win::{call, Call};
use sheen_core::i18n::tr;
use sheen_core::store::write_atomic;
use sheen_core::APP;
use sheen_platform::{apps, logon, taskbar, util};
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;
use windows::core::{w, Error, HSTRING, PCWSTR};
use windows::ApplicationModel::{StartupTask, StartupTaskState};
use windows::Win32::Foundation::{CloseHandle, E_FAIL};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use windows::Win32::System::Threading::{WaitForSingleObject, CREATE_NO_WINDOW};
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::*;

type Done = windows::core::Result<()>;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Task Manager's switch for it.
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const REMOVE: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Sheen";

fn exe() -> PathBuf {
    std::env::current_exe().unwrap_or_default()
}
fn wrong(m: impl std::fmt::Display) -> Error {
    Error::new(E_FAIL, m.to_string())
}

/// The copy from the Store says in its manifest that it can start with Windows, and asks Windows to do so.
/// Waits for the answer on a thread of its own, since the caller has windows.
fn store_task<T: Send + 'static>(f: impl FnOnce(&StartupTask) -> windows::core::Result<T> + Send + 'static) -> windows::core::Result<T> {
    std::thread::spawn(move || {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
        f(&StartupTask::GetAsync(&HSTRING::from(APP))?.join()?)
    })
    .join()
    .unwrap_or_else(|_| Err(wrong("startup task")))
}
/// The first start of the copy from the Store takes over what another copy has kept. That one stays as it is.
pub fn bring_data() {
    let (from, to) = (util::usual_dir(), util::data_dir());
    if sheen_core::in_store() && from != to && from.is_dir() && !to.exists() {
        let _ = copy_tree(&from, &to);
    }
}
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)?.flatten() {
        let (a, b) = (e.path(), to.join(e.file_name()));
        // One file in use is no reason to leave out the rest.
        let _ = if e.file_type()?.is_dir() { copy_tree(&a, &b) } else { std::fs::copy(&a, &b).map(drop) };
    }
    Ok(())
}

/// Throwaway: what Windows allows from inside the package.
pub fn store_check() {
    bring_data();
    let say = |t: String| trace(&t);
    say(format!("package {:?} data {} instance {}", util::package(), util::data_dir().display(), util::instance_dir().display()));
    say(format!("HKCU write {:?}, read back {:?}", util::reg_set_text(HKEY_CURRENT_USER, r"Software\SheenCheck", "x", "1").is_ok(), util::reg_text(HKEY_CURRENT_USER, r"Software\SheenCheck", "x")));
    let line = "reg add HKCU\\Software\\SheenChild /v x /d 1 /f & reg query HKCU\\Software\\SheenCheck /v x";
    let child = Command::new(system32("cmd.exe")).raw_arg(format!("/c {line}")).creation_flags(CREATE_NO_WINDOW.0).output();
    say(format!("child: {:?}", child.map(|o| (String::from_utf8_lossy(&o.stdout).trim().replace("\r\n", " "), String::from_utf8_lossy(&o.stderr).trim().to_string()))));
    say(format!("autostart {:?}", store_task(|t| t.State())));
    if std::env::args().nth(2).as_deref() == Some("sta") {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let ask = StartupTask::GetAsync(&HSTRING::from(APP)).and_then(|o| o.join()).and_then(|t| t.RequestEnableAsync());
            say(format!("sta asked {:?}", ask.as_ref().map(drop)));
            if let Ok(o) = ask {
                for _ in 0..300 {
                    let mut m = MSG::default();
                    while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                        DispatchMessageW(&m);
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                say(format!("sta {:?} {:?}", o.Status(), o.GetResults()));
            }
        }
    }
    say(format!("on: {:?}", set_autostart(true).map_err(|e| e.to_string())));
    say(format!("now {}", autostart()));
    say(format!("off: {:?}", set_autostart(false).map_err(|e| e.to_string())));
    say(format!("now {}", autostart()));
}
/// Throwaway.
pub fn trace(t: &str) {
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() % 10_000_000);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(r"C:\Users\Public\sheen-trace.txt") {
        let _ = writeln!(f, "{ms} {} {t}", std::process::id());
    }
}

pub fn autostart() -> bool {
    if sheen_core::in_store() {
        return store_task(|t| t.State()).is_ok_and(|s| matches!(s, StartupTaskState::Enabled | StartupTaskState::EnabledByPolicy));
    }
    let off = util::reg_bytes(HKEY_CURRENT_USER, APPROVED, APP).is_some_and(|b| b.first().is_some_and(|b| b & 1 != 0));
    !off && util::reg_text(HKEY_CURRENT_USER, RUN, APP).is_some()
}
pub fn set_autostart(on: bool) -> Done {
    if sheen_core::in_store() {
        return store_task(move |t| {
            if !on {
                return t.Disable();
            }
            match t.RequestEnableAsync()?.join()? {
                StartupTaskState::Enabled | StartupTaskState::EnabledByPolicy => Ok(()),
                // Somebody switched it off in Windows, and only there can it be switched on again.
                _ => Err(wrong(tr("Windows has it switched off, under Settings > Apps > Startup"))),
            }
        });
    }
    util::reg_delete(HKEY_CURRENT_USER, APPROVED, APP);
    if on {
        util::reg_set_text(HKEY_CURRENT_USER, RUN, APP, &format!("\"{}\"", exe().display()))
    } else {
        util::reg_delete(HKEY_CURRENT_USER, RUN, APP);
        Ok(())
    }
}

/// Up to version 1.0.1 Files was the program for folders in the registry. Windows then waits up to 20 seconds for a window
/// of Explorer whenever a program shows a file in its folder, and that program waits along. So the entries go again, and
/// what stood there before comes back; new windows of Explorer are caught instead (`foldered` in the platform crate).
pub fn forget_folders() {
    const VERB: &str = "sheenfiles";
    for k in [r"Software\Classes\Directory\shell", r"Software\Classes\Drive\shell"] {
        let own = format!("{k}\\{VERB}");
        if util::reg_text(HKEY_CURRENT_USER, k, "").is_some_and(|v| v == VERB) {
            match util::reg_text(HKEY_CURRENT_USER, &own, "Before").filter(|b| !b.is_empty() && b != VERB) {
                Some(b) => drop(util::reg_set_text(HKEY_CURRENT_USER, k, "", &b)),
                None => util::reg_delete(HKEY_CURRENT_USER, k, ""),
            }
        }
        util::reg_delete_tree(HKEY_CURRENT_USER, &own);
    }
}

/// The place where Windows looks up what to start instead of a program. Process Explorer uses the same one for its
/// "Replace Task Manager". It belongs to the whole computer, so only an administrator can write there.
const INSTEAD: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\taskmgr.exe";
pub const EVERYWHERE: &str = "--tasks-everywhere";
pub const ELEVATED: &str = "--elevated";
const ELEVATED_TASK: &str = "Sheen";

fn debugger() -> Option<String> {
    util::reg_text(HKEY_LOCAL_MACHINE, INSTEAD, "Debugger")
}
fn is_sheen_debugger(c: &str) -> bool {
    c.to_lowercase().contains("sheen.exe")
}
fn matches_exe_debugger(c: &str, path: &Path) -> bool {
    let p = path.to_string_lossy().to_lowercase();
    !p.is_empty() && c.to_lowercase().contains(&p)
}
fn system32(name: &str) -> PathBuf {
    let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    root.join("System32").join(name)
}
fn run_elevated(target: &Path, args: &str) -> bool {
    let file = HSTRING::from(target.as_os_str());
    let params = HSTRING::from(args);
    let dir = target.parent().filter(|p| p.is_dir()).map(|p| HSTRING::from(p.as_os_str()));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        lpDirectory: dir.as_ref().map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        if ShellExecuteExW(&mut info).is_err() {
            return false;
        }
        if !info.hProcess.is_invalid() {
            let _ = WaitForSingleObject(info.hProcess, 15_000);
            let _ = CloseHandle(info.hProcess);
        }
        true
    }
}

/// Our Task Manager opens wherever that of Windows would: from Ctrl+Alt+Del, other programs, the Run box.
pub fn tasks_everywhere() -> bool {
    debugger().is_some_and(|c| matches_exe_debugger(&c, &exe()))
}
/// Runs in a copy of the program that was started as administrator.
pub fn set_tasks_everywhere(on: bool) -> Done {
    if on {
        return util::reg_set_text(HKEY_LOCAL_MACHINE, INSTEAD, "Debugger", &format!("\"{}\" --tasks", exe().display()));
    }
    // Somebody else's entry stays.
    if debugger().is_some_and(|c| is_sheen_debugger(&c)) {
        util::reg_delete(HKEY_LOCAL_MACHINE, INSTEAD, "Debugger");
    }
    Ok(())
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        let rep = match ch {
            '&' => "&amp;",
            '<' => "&lt;",
            '>' => "&gt;",
            '"' => "&quot;",
            '\'' => "&apos;",
            _ => {
                out.push(ch);
                continue;
            }
        };
        out.push_str(rep);
    }
    out
}

fn current_user_id() -> String {
    let user = std::env::var("USERNAME").unwrap_or_default();
    let domain = std::env::var("USERDOMAIN").unwrap_or_default();
    if !domain.is_empty() && !user.is_empty() {
        format!("{domain}\\{user}")
    } else {
        user
    }
}

/// Build Task Scheduler XML for starting Sheen elevated (`HighestAvailable`) at logon without UAC prompts.
pub(crate) fn build_elevated_task_xml(exe_path: &Path, user_id: &str) -> String {
    let cmd = xml_escape(&exe_path.to_string_lossy());
    let work = exe_path.parent().map(|p| xml_escape(&p.to_string_lossy())).unwrap_or_default();
    let user_xml = if user_id.is_empty() { String::new() } else { format!("<UserId>{}</UserId>", xml_escape(user_id)) };
    format!(
        "<Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\r\n\
           <Triggers>\r\n\
             <LogonTrigger>\r\n\
               <Enabled>true</Enabled>\r\n\
               {user_xml}\r\n\
             </LogonTrigger>\r\n\
           </Triggers>\r\n\
           <Principals>\r\n\
             <Principal id=\"Author\">\r\n\
               {user_xml}\r\n\
               <LogonType>InteractiveToken</LogonType>\r\n\
               <RunLevel>HighestAvailable</RunLevel>\r\n\
             </Principal>\r\n\
           </Principals>\r\n\
           <Settings>\r\n\
             <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>\r\n\
             <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>\r\n\
             <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>\r\n\
             <AllowHardTerminate>false</AllowHardTerminate>\r\n\
             <StartWhenAvailable>false</StartWhenAvailable>\r\n\
             <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>\r\n\
             <Priority>5</Priority>\r\n\
           </Settings>\r\n\
           <Actions Context=\"Author\">\r\n\
             <Exec>\r\n\
               <Command>{cmd}</Command>\r\n\
               <WorkingDirectory>{work}</WorkingDirectory>\r\n\
             </Exec>\r\n\
           </Actions>\r\n\
         </Task>\r\n"
    )
}

/// Whether the elevated logon scheduled task (`Sheen`) is registered.
pub fn elevated_task() -> bool {
    logon::exists(ELEVATED_TASK)
}

/// Register or remove the elevated logon scheduled task (`HighestAvailable`) and optionally
/// restart the running shell instance at the requested privilege level.
pub fn set_elevated_task(on: bool, relaunch: bool) -> Done {
    let exe_path = exe();
    if on {
        logon::register(ELEVATED_TASK, &build_elevated_task_xml(&exe_path, &current_user_id()))?;
        // Avoid launching a second non-elevated copy at login.
        util::reg_delete(HKEY_CURRENT_USER, APPROVED, APP);
        util::reg_delete(HKEY_CURRENT_USER, RUN, APP);
        if relaunch {
            if let Some(pid) = call(Call::Quit) {
                crate::guard::ended(pid, Duration::from_secs(5));
            }
            Command::new(&exe_path).spawn().map_err(wrong)?;
        }
        return Ok(());
    }
    let _ = logon::remove(ELEVATED_TASK);
    if relaunch {
        if let Some(pid) = call(Call::Quit) {
            crate::guard::ended(pid, Duration::from_secs(5));
        }
        if !util::run_unelevated(&exe_path.to_string_lossy(), "") {
            let _ = Command::new(&exe_path).spawn();
        }
    }
    Ok(())
}

fn folder(var: &str, rest: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(var).unwrap_or_default()).join(rest)
}
fn home() -> PathBuf {
    folder("LOCALAPPDATA", r"Programs\Sheen")
}
fn shortcut() -> PathBuf {
    folder("APPDATA", r"Microsoft\Windows\Start Menu\Programs\Sheen.lnk")
}

/// Ask the running copy to leave, and wait until its file is free.
fn stop(file: &Path) -> Done {
    call(Call::Quit);
    for _ in 0..60 {
        if !file.exists() || std::fs::OpenOptions::new().write(true).open(file).is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(wrong(tr("Sheen is still running")))
}

/// Copy this program to the user's programs, with a shortcut and an entry in Installed apps.
pub fn install() -> Done {
    if sheen_core::in_store() {
        return Ok(());
    }
    // Shortcuts are written by a COM object.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    let (from, to) = (exe(), home().join("sheen.exe"));
    if from != to {
        stop(&to)?;
        std::fs::create_dir_all(home()).map_err(wrong)?;
        std::fs::copy(&from, &to).map_err(wrong)?;
    }
    let path = to.to_string_lossy();
    apps::write_link(&shortcut(), &path, "", tr("A shell for Windows 11"))?;
    let size = to.metadata().map(|m| m.len() / 1024).unwrap_or(0) as u32;
    for (k, v) in [
        ("DisplayName", APP),
        ("DisplayVersion", env!("CARGO_PKG_VERSION")),
        ("Publisher", "Wan0play"),
        ("DisplayIcon", &path),
        ("InstallLocation", &home().to_string_lossy()),
        ("UninstallString", &format!("\"{path}\" --uninstall")),
    ] {
        util::reg_set_text(HKEY_CURRENT_USER, REMOVE, k, v)?;
    }
    for (k, v) in [("EstimatedSize", size), ("NoModify", 1), ("NoRepair", 1)] {
        util::reg_set_u32(HKEY_CURRENT_USER, REMOVE, k, v)?;
    }
    if from != to {
        // From now on Windows starts the installed copy, not the downloaded one.
        if util::reg_text(HKEY_CURRENT_USER, RUN, APP).is_some() {
            util::reg_set_text(HKEY_CURRENT_USER, RUN, APP, &format!("\"{path}\""))?;
        }
        if debugger().is_some_and(|c| is_sheen_debugger(&c) && !matches_exe_debugger(&c, &to)) {
            run_elevated(&to, &format!("{EVERYWHERE} on"));
        }
        if elevated_task() {
            run_elevated(&to, &format!("{ELEVATED} on --no-relaunch"));
        }
        Command::new(&to).spawn().map_err(wrong)?;
    }
    Ok(())
}

/// After an update: *Installed apps* in Windows should show the version that is there now.
pub fn refresh() {
    let to = home().join("sheen.exe");
    if exe() != to || util::reg_text(HKEY_CURRENT_USER, REMOVE, "DisplayVersion").is_none() {
        return;
    }
    let size = to.metadata().map(|m| m.len() / 1024).unwrap_or(0) as u32;
    let _ = util::reg_set_text(HKEY_CURRENT_USER, REMOVE, "DisplayVersion", env!("CARGO_PKG_VERSION"));
    let _ = util::reg_set_u32(HKEY_CURRENT_USER, REMOVE, "EstimatedSize", size);
}

/// A running program cannot delete its own file, but it can move it. Among the temporary files Windows clears it away.
fn put_away(file: &Path, temp: &Path) -> std::io::Result<()> {
    std::fs::rename(file, temp.join(format!("sheen-removed-{}.exe", std::process::id())))
}

/// Undo all of it. Settings and lists are deleted only when the user says so.
pub fn uninstall() -> Done {
    if sheen_core::in_store() {
        return Ok(());
    }
    let ask = |text: &str, kind| unsafe { MessageBoxW(None, &HSTRING::from(text), &HSTRING::from(APP), kind | MB_SETFOREGROUND) };
    if ask(tr("Remove Sheen from this computer?"), MB_YESNO | MB_ICONQUESTION) != IDYES {
        return Ok(());
    }
    let to = home().join("sheen.exe");
    if let Some(pid) = call(Call::Quit) {
        crate::guard::ended(pid, Duration::from_secs(5));
    }
    taskbar::restore();
    let _ = claude_undo();
    set_autostart(false)?;
    forget_folders();
    if debugger().is_some_and(|c| is_sheen_debugger(&c)) {
        // Without this, Windows would look for a Task Manager that is gone.
        run_elevated(&exe(), &format!("{EVERYWHERE} off"));
    }
    if elevated_task() {
        run_elevated(&exe(), &format!("{ELEVATED} off --no-relaunch"));
    }
    let _ = std::fs::remove_file(shortcut());
    if exe() == to {
        crate::update::clean();
    }
    util::reg_delete_tree(HKEY_CURRENT_USER, REMOVE);
    // A folder chosen by a variable may hold more than our files.
    let ours = std::env::var_os("SHEEN_HOME").is_none() && util::data_dir().exists();
    if ours && ask(tr("Delete your settings, notes and lists too?"), MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) == IDYES {
        let _ = std::fs::remove_dir_all(util::data_dir());
    }
    // The folder this runs in cannot be removed either.
    let temp = std::env::temp_dir();
    let _ = std::env::set_current_dir(&temp);
    let left = if exe() == to { put_away(&to, &temp) } else { std::fs::remove_file(&to) };
    let _ = std::fs::remove_dir(home());
    if left.is_err() && to.exists() {
        ask(&format!("{}\n\n{}", tr("Sheen has been removed. This one file is still in use, and you can delete it later:"), to.display()), MB_OK | MB_ICONINFORMATION);
    } else {
        ask(tr("Sheen has been removed."), MB_OK | MB_ICONINFORMATION);
    }
    Ok(())
}

pub fn failed(e: &Error) {
    if std::env::var_os("SHEEN_TEST").is_some() {
        return eprintln!("{e}");
    }
    unsafe {
        MessageBoxW(None, &HSTRING::from(e.message()), w!("Sheen"), MB_OK | MB_ICONERROR);
    }
}

// Claude Code tells its status line command how much of the limits is used. Being that command
// is the documented way to know, and needs no access to the user's account.

const FLAG: &str = "--claude-statusline";

fn claude_settings() -> PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).unwrap_or_else(|| folder("USERPROFILE", ".claude")).join("settings.json")
}
/// The status line the user had before, which keeps working.
fn earlier_line() -> PathBuf {
    util::data_dir().join("claude-line.txt")
}
fn read_settings() -> Result<serde_json::Map<String, serde_json::Value>, String> {
    let p = claude_settings();
    match std::fs::read_to_string(&p) {
        Ok(t) if t.trim().is_empty() => Ok(Default::default()),
        Ok(t) => match serde_json::from_str(t.trim_start_matches('\u{feff}')) {
            Ok(serde_json::Value::Object(m)) => Ok(m),
            // Better not to touch a file we do not understand.
            _ => Err(format!("{}: {}", tr("This file cannot be read"), p.display())),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
        Err(e) => Err(e.to_string()),
    }
}
fn write_settings(m: serde_json::Map<String, serde_json::Value>) -> Result<(), String> {
    let text = serde_json::to_string_pretty(&serde_json::Value::Object(m)).map_err(|e| e.to_string())?;
    write_atomic(&claude_settings(), (text + "\n").as_bytes()).map_err(|e| e.to_string())
}
fn line_of(m: &serde_json::Map<String, serde_json::Value>) -> Option<&str> {
    m.get("statusLine")?.get("command")?.as_str()
}
pub fn claude_ready() -> bool {
    read_settings().is_ok_and(|m| line_of(&m).is_some_and(|c| c.contains(FLAG)))
}
/// Finds an installed Claude Code CLI executable, if present.
pub fn claude_cli() -> Option<PathBuf> {
    let mut places = Vec::new();
    if let Some(u) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        places.push(u.join(r".local\bin\claude.exe"));
        places.push(u.join(r".claude\local\claude.exe"));
    }
    if let Some(a) = std::env::var_os("APPDATA").map(PathBuf::from) {
        places.push(a.join(r"npm\claude.cmd"));
    }
    if let Some(path) = std::env::var_os("PATH") {
        for d in std::env::split_paths(&path).filter(|d| d.is_absolute()) {
            places.push(d.join("claude.exe"));
            places.push(d.join("claude.cmd"));
        }
    }
    places.into_iter().find(|p| p.is_file())
}
/// Opens Claude Code CLI in a terminal if installed, or Claude's usage settings page in the browser.
pub fn open_claude() {
    if let Some(cli) = claude_cli() {
        let cli_s = cli.to_string_lossy().into_owned();
        util::thread("open-claude", move || {
            if !util::run_unelevated("wt.exe", &format!("\"{cli_s}\"")) {
                let _ = util::run_unelevated("cmd.exe", &format!("/k \"\"{cli_s}\"\""));
            }
        });
    } else {
        util::thread("open-claude-web", || {
            util::open("https://claude.ai/settings/usage");
        });
    }
}
/// Called only when the user asks for it.
pub fn claude_setup() -> Result<(), String> {
    let mut m = read_settings()?;
    let p = claude_settings();
    if !p.parent().is_some_and(|d| d.is_dir()) {
        return Err(tr("Claude Code was not found on this computer").into());
    }
    match line_of(&m) {
        Some(c) if c.contains(FLAG) => {}
        Some(c) => write_atomic(&earlier_line(), c.as_bytes()).map_err(|e| e.to_string())?,
        None => {
            let _ = std::fs::remove_file(earlier_line());
        }
    }
    let copy = p.with_extension("json.before-sheen");
    if p.exists() && !copy.exists() {
        std::fs::copy(&p, &copy).map_err(|e| e.to_string())?;
    }
    // Runs in whatever shell Claude Code uses: forward slashes work in all of them.
    // The folder of a copy from the Store has the version in its name. Windows keeps a name for it that stays.
    let me = if sheen_core::in_store() { folder("LOCALAPPDATA", r"Microsoft\WindowsApps\sheen.exe") } else { exe() };
    let path = util::short_path(&me).replace('\\', "/");
    let path = if path.contains(' ') { format!("\"{path}\"") } else { path };
    let mut line = m.get("statusLine").and_then(|l| l.as_object()).cloned().unwrap_or_default();
    line.insert("type".into(), "command".into());
    line.insert("command".into(), format!("{path} {FLAG}").into());
    m.insert("statusLine".into(), line.into());
    write_settings(m)
}
fn claude_undo() -> Result<(), String> {
    let mut m = read_settings()?;
    if !line_of(&m).is_some_and(|c| c.contains(FLAG)) {
        return Ok(());
    }
    match std::fs::read_to_string(earlier_line()) {
        Ok(c) => m["statusLine"]["command"] = c.into(),
        Err(_) => {
            m.shift_remove("statusLine");
        }
    }
    write_settings(m)
}

/// Windows would look in its own folder first and find the `bash` of its Linux subsystem there.
fn git_bash() -> Option<PathBuf> {
    let windows = std::env::var("SystemRoot").unwrap_or("C:\\Windows".into()).to_lowercase();
    let path = std::env::var_os("PATH")?;
    let told = std::env::var_os("CLAUDE_CODE_GIT_BASH_PATH").map(PathBuf::from);
    let found = std::env::split_paths(&path).filter(|d| {
        let d = d.to_string_lossy().to_lowercase();
        !d.starts_with(&windows) && !d.contains("windowsapps")
    });
    told.into_iter().chain(found.map(|d| d.join("bash.exe"))).find(|p| p.is_file())
}

/// The status line itself: remember the limits, then print what the user's own line prints.
pub fn claude_line() {
    let mut json = String::new();
    let _ = std::io::stdin().read_to_string(&mut json);
    let plan = sheen_core::usage::claude(&json, util::now());
    if plan.is_some() {
        let _ = write_atomic(&crate::jobs::claude_file(), json.as_bytes());
    }
    if let Ok(line) = std::fs::read_to_string(earlier_line()) {
        let bash = (std::env::var_os("MSYSTEM").is_some() || std::env::var_os("SHELL").is_some()).then(git_bash).flatten();
        let args = if bash.is_some() { &["-c"][..] } else { &["-NoProfile", "-Command"][..] };
        let mut c = Command::new(bash.unwrap_or_else(|| system32(r"WindowsPowerShell\v1.0\powershell.exe")));
        c.args(args).arg(line).stdin(Stdio::piped()).creation_flags(CREATE_NO_WINDOW.0);
        if let Ok(mut p) = c.spawn() {
            if let Some(mut i) = p.stdin.take() {
                let _ = i.write_all(json.as_bytes());
            }
            let _ = p.wait();
            return;
        }
    }
    let v: serde_json::Value = serde_json::from_str(&json).unwrap_or_default();
    let ai = sheen_core::config::Config::load(&crate::app::file("config.toml")).ai;
    let left = if ai.count == sheen_core::config::Count::Left { " left" } else { "" };
    let mut out = v.pointer("/model/display_name").and_then(|m| m.as_str()).unwrap_or("Claude").to_string();
    for w in plan.iter().flat_map(|p| &p.windows) {
        out += &format!(" · {} {:.0}%{left}", if w.length < 86400 { "5h" } else { "7d" }, ai.shown(w.used / 100.0) * 100.0);
    }
    println!("{out}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_of_a_removed_copy_ends_up_among_the_temporary_ones() {
        let dir = std::env::temp_dir().join(format!("sheen-put-away-{}", std::process::id()));
        let temp = dir.join("temp");
        std::fs::create_dir_all(&temp).unwrap();
        let file = dir.join("sheen.exe");
        std::fs::write(&file, b"x").unwrap();
        put_away(&file, &temp).unwrap();
        assert!(!file.exists());
        assert_eq!(std::fs::read_dir(&temp).unwrap().count(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn elevated_task_xml_escapes_and_allows_unlimited_battery_runtime() {
        let xml = build_elevated_task_xml(Path::new(r#"E:\Apps & Games\Sheen's <1>\sheen.exe"#), r"PC\Wano&1");
        assert!(xml.contains("<RunLevel>HighestAvailable</RunLevel>"));
        assert!(xml.contains("<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>"));
        assert!(xml.contains("<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>"));
        assert!(xml.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"));
        assert!(xml.contains("E:\\Apps &amp; Games\\Sheen&apos;s &lt;1&gt;\\sheen.exe"));
        assert!(xml.contains("<UserId>PC\\Wano&amp;1</UserId>"));
    }
}
