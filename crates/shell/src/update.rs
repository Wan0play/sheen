//! Updating. The new version is fetched, checked and tried before anything is replaced. The old file
//! stays next to it, and that old program watches over the first seconds of the new one: if it does not
//! start, everything goes back to how it was.
use crate::jobs::{Link, Msg};
use crate::{guard, win};
use sheen_core::i18n::tr;
use sheen_core::release::{self, Memory, Release, LARGEST, REPO};
use sheen_core::store;
use sheen_platform::util::{self, sha256, thread, Event};
use sheen_platform::web;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{WaitForMultipleObjects, WaitForSingleObject, CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, DETACHED_PROCESS};

/// What came of looking for a new version.
pub enum Answer {
    Newest(Release),
    /// There is no release, or none this program could use.
    Nothing,
    Silence,
}

/// What is remembered between two runs.
pub fn memory_file() -> PathBuf {
    crate::app::file("update.json")
}
fn exe() -> PathBuf {
    std::env::current_exe().unwrap_or_default()
}
/// The files next to the program that updating needs: the one to come and the one before.
fn new(exe: &Path) -> PathBuf {
    exe.with_extension("new.exe")
}
fn old(exe: &Path) -> PathBuf {
    exe.with_extension("old.exe")
}
/// Clean only temporary staged downloads (`sheen.new.exe`), keeping `sheen.old.exe` as a
/// live rollback backup in case antivirus quarantines the updated binary later.
pub fn clean_temp() {
    let _ = std::fs::remove_file(new(&exe()));
}
/// Remove all updater artifacts (used during full uninstall).
pub fn clean() {
    for f in [new(&exe()), old(&exe())] {
        let _ = std::fs::remove_file(f);
    }
}

fn is_transient_fs_err(e: &std::io::Error) -> bool {
    matches!(e.raw_os_error(), Some(5 | 32 | 33))
}

fn retry_rename(from: &Path, to: &Path, timeout: Duration) -> std::io::Result<()> {
    let since = Instant::now();
    loop {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) if is_transient_fs_err(&e) && since.elapsed() < timeout => {
                std::thread::sleep(Duration::from_millis(120));
            }
            Err(e) => return Err(e),
        }
    }
}

/// Restore the previous working binary from `old_path` back to `exe_path`.
/// Handles both a broken `exe_path` still on disk AND an `exe_path` that antivirus
/// already deleted/quarantined, falling back to file copy if rename is transiently blocked.
pub(crate) fn restore_from_old(old_path: &Path, exe_path: &Path) -> bool {
    if !old_path.is_file() {
        log_update_issue(&format!("restore skipped: backup missing ({})", old_path.display()));
        return exe_path.is_file();
    }
    let staged = new(exe_path);
    let _ = std::fs::remove_file(&staged);
    if exe_path.exists() {
        let moved = retry_rename(exe_path, &staged, Duration::from_secs(4));
        if moved.is_err() && exe_path.exists() {
            let _ = std::fs::remove_file(exe_path);
        }
    }
    if retry_rename(old_path, exe_path, Duration::from_secs(5)).is_ok() && exe_path.is_file() {
        let _ = std::fs::remove_file(&staged);
        log_update_issue(&format!("restored {} from {}", exe_path.display(), old_path.display()));
        return true;
    }
    // Fallback when AV or an open handle blocks renaming `old_path` directly.
    let since = Instant::now();
    while since.elapsed() < Duration::from_secs(4) {
        if std::fs::copy(old_path, exe_path).is_ok() && exe_path.is_file() {
            let _ = std::fs::remove_file(&staged);
            log_update_issue(&format!("restored {} by copying {}", exe_path.display(), old_path.display()));
            return true;
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    log_update_issue(&format!("failed to restore {} from {}", exe_path.display(), old_path.display()));
    exe_path.is_file()
}

pub fn has_backup(exe_path: &Path) -> bool {
    old(exe_path).is_file()
}

/// If `exe_path` vanished while running (for example, quarantined by antivirus shortly after an
/// update) and the person wants the version before it back, restore `sheen.old.exe` -> `sheen.exe` and mark `failed_version`
/// in `update.json` so Sheen does not auto-loop back into the quarantined version.
pub fn recover_from_backup(exe_path: &Path, failed_version: &str) -> Option<PathBuf> {
    recover_from_backup_at(exe_path, failed_version, &memory_file())
}

fn recover_from_backup_at(exe_path: &Path, failed_version: &str, mem_path: &Path) -> Option<PathBuf> {
    if exe_path.is_file() {
        return None;
    }
    let backup = old(exe_path);
    if !backup.is_file() {
        return None;
    }
    if restore_from_old(&backup, exe_path) {
        let mut m: Memory = store::load(mem_path);
        if !failed_version.is_empty() {
            m.failed = failed_version.into();
        }
        let _ = store::save(mem_path, &m);
        Some(exe_path.to_path_buf())
    } else {
        None
    }
}

pub fn look(link: &Link) {
    // Windows updates that one.
    if sheen_core::in_store() {
        return link.send(Msg::Release(Answer::Nothing));
    }
    let link = link.clone();
    thread("update", move || {
        let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
        link.send(Msg::Release(match web::get(&url) {
            Ok(t) => release::read(&t).map_or(Answer::Nothing, Answer::Newest),
            Err(_) => Answer::Silence,
        }));
    });
}

/// Fetch it and put it in place. When `cancel` is set (quiet background updates),
/// returns `Ok(false)` without touching the running binary if the user starts interacting.
pub fn fetch(link: &Link, r: Release, trial: bool, cancel: Option<Arc<AtomicBool>>) {
    let link = link.clone();
    thread("update", move || {
        let cancelled = || cancel.as_ref().is_some_and(|c| c.load(SeqCst));
        if cancelled() {
            link.send(Msg::Updated(Ok(false)));
            return;
        }
        let done = bytes(&link, &r).and_then(|b| {
            if cancelled() {
                return Ok(false);
            }
            replace(&exe(), &b, &r, trial, &cancelled)
        });
        link.send(Msg::Updated(done));
    });
}

fn log_update_issue(msg: &str) {
    use std::io::Write;
    let path = crate::app::file("update.log");
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "[{}] {msg}", util::now());
    }
}

fn verify_ed25519_release(r: &Release, bytes: &[u8], pubkey_hex: Option<&str>, fetch_sig: impl FnOnce(&str) -> Result<Vec<u8>, String>) -> Result<(), String> {
    let Some(hex) = pubkey_hex.filter(|s| !s.trim().is_empty()) else {
        return Ok(());
    };
    let pk = release::parse_ed25519_pubkey(hex).ok_or_else(|| format!("{} (pubkey)", tr("What arrived is not what was published")))?;
    let sig_url = r.sig_url.as_deref().ok_or_else(|| tr("Release signature is missing").to_string())?;
    let sig_bytes = fetch_sig(sig_url)?;
    let sig: [u8; 64] = sig_bytes.try_into().map_err(|_| format!("{} (sig length)", tr("What arrived is not what was published")))?;
    if !release::verify_ed25519(&pk, bytes, &sig) {
        return Err(format!("{} (sig)", tr("What arrived is not what was published")));
    }
    Ok(())
}

fn check_authenticode(res: Result<(), String>, _has_pubkey: bool) -> Result<(), String> {
    match res {
        Ok(()) => Ok(()),
        Err(e) if e.starts_with("unsigned:") => Ok(()),
        Err(e) => {
            log_update_issue(&format!("authenticode rejected: {e}"));
            Err(format!("{} ({e})", tr("What arrived is not what was published")))
        }
    }
}

fn verify_download_bytes(r: &Release, b: &[u8]) -> Result<(), String> {
    if b.len() as u64 != r.size {
        return Err(format!("{} ({} / {} B)", tr("What arrived is not what was published"), b.len(), r.size));
    }
    let got = sha256(b);
    if got != r.sum {
        return Err(format!("{} (SHA-256 {} != {})", tr("What arrived is not what was published"), &got[..got.len().min(12)], &r.sum[..r.sum.len().min(12)]));
    }
    Ok(())
}

fn fetch_verified_with_retries(r: &Release, mut attempt_fetch: impl FnMut(usize, &str, Option<&str>) -> Result<Vec<u8>, String>, mut on_retry: impl FnMut(usize)) -> Result<Vec<u8>, String> {
    let sources: [(&str, Option<&str>); 3] = [(&r.url, None), if !r.api.is_empty() { (&r.api, Some("application/octet-stream")) } else { (&r.url, None) }, (&r.url, None)];
    let mut last_err = String::new();
    for (idx, (url, accept)) in sources.iter().enumerate() {
        if idx > 0 {
            on_retry(idx);
        }
        match attempt_fetch(idx, url, *accept) {
            Ok(b) => match verify_download_bytes(r, &b) {
                Ok(()) => return Ok(b),
                Err(e) => {
                    log_update_issue(&format!("attempt {} mismatch from {url}: {e}", idx + 1));
                    last_err = e;
                }
            },
            Err(e) => {
                log_update_issue(&format!("attempt {} fetch error from {url}: {e}", idx + 1));
                last_err = e;
            }
        }
    }
    Err(last_err)
}

fn bytes(link: &Link, r: &Release) -> Result<Vec<u8>, String> {
    let b = fetch_verified_with_retries(
        r,
        |_idx, url, accept| {
            let mut told = 0;
            let part = |n: usize| {
                let p = (n as u64 * 100 / r.size.max(1)).min(100);
                if p >= told + 2 {
                    told = p;
                    link.send(Msg::Fetched(p as f32 / 100.0));
                }
            };
            web::fetch_binary(url, LARGEST as usize, accept, part).map_err(|e| e.message())
        },
        |idx| {
            link.send(Msg::Fetched(0.0));
            std::thread::sleep(Duration::from_millis(if idx == 1 { 500 } else { 1500 }));
        },
    )?;
    verify_ed25519_release(r, &b, release::RELEASE_PUBKEY_HEX, |url| web::fetch_binary(url, 256, None, |_| {}).map_err(|e| e.message()))?;
    Ok(b)
}

/// `Ok(false)`: somebody came back while it was looked at, so nothing has changed.
fn replace(exe: &Path, bytes: &[u8], r: &Release, trial: bool, cancelled: &dyn Fn() -> bool) -> Result<bool, String> {
    let (new, old) = (new(exe), old(exe));
    let write = || {
        use std::io::Write;
        let mut f = std::fs::File::create(&new)?;
        f.write_all(bytes)?;
        f.sync_all()
    };
    // A folder that belongs to administrators, for example.
    write().map_err(|e| format!("{} {e}", tr("Sheen cannot change its own file:")))?;
    if let Err(e) = check_authenticode(util::verify_authenticode(&new), release::RELEASE_PUBKEY_HEX.is_some()) {
        let _ = std::fs::remove_file(&new);
        return Err(e);
    }
    if says(&new).as_deref() != Some(&format!("{} {}", sheen_core::APP, r.version)) {
        let _ = std::fs::remove_file(&new);
        return Err(tr("The new version does not start on this computer").into());
    }
    // Verify the staged binary was not quarantined by antivirus right after `--version` exited.
    if new.metadata().map(|m| m.len()).ok() != Some(bytes.len() as u64) {
        let _ = std::fs::remove_file(&new);
        return Err(tr("Update was blocked or removed — restored previous version").into());
    }
    make_room(&old, Duration::from_secs(30)).inspect_err(|_| drop(std::fs::remove_file(&new)))?;
    // Virus scanners can hold up everything until here for half a minute, and from here on there is no way back.
    if cancelled() {
        let _ = std::fs::remove_file(&new);
        return Ok(false);
    }
    // Windows lets a program that is running be renamed, but not overwritten.
    retry_rename(exe, &old, Duration::from_secs(5)).map_err(|e| {
        let _ = std::fs::remove_file(&new);
        format!("{} {e}", tr("Sheen cannot change its own file:"))
    })?;
    if let Err(e) = retry_rename(&new, exe, Duration::from_secs(5)) {
        log_update_issue(&format!("swap new->exe failed: {e}"));
        let _ = restore_from_old(&old, exe);
        return Err(if !new.exists() { tr("Update was blocked or removed — restored previous version").into() } else { format!("{} {e}", tr("Sheen cannot change its own file:")) });
    }
    if !exe.is_file() {
        log_update_issue("new exe disappeared immediately after swap; restoring old backup");
        let _ = restore_from_old(&old, exe);
        return Err(tr("Update was blocked or removed — restored previous version").into());
    }
    let ready_name = format!("Local\\SheenReady_{}", std::process::id());
    let mut c = Command::new(&old);
    c.args(["--handover", &std::process::id().to_string(), &r.version.to_string()]);
    if trial {
        c.arg("--try");
    }
    c.args(["--ready-event", &ready_name]);
    c.creation_flags(CREATE_NEW_PROCESS_GROUP.0 | DETACHED_PROCESS.0).spawn().map(|_| true).map_err(|e| {
        log_update_issue(&format!("handover spawn failed: {e}"));
        let _ = restore_from_old(&old, exe);
        e.to_string()
    })
}
/// Right after an update the program before it still watches over this one, and Windows keeps the file of whatever is running.
fn make_room(old: &Path, time: Duration) -> Result<(), String> {
    let since = Instant::now();
    while std::fs::remove_file(old).is_err() && old.exists() && since.elapsed() < time {
        std::thread::sleep(Duration::from_millis(200));
    }
    if old.exists() {
        Err(format!("{} {}", tr("Sheen cannot change its own file:"), old.display()))
    } else {
        Ok(())
    }
}
/// What a program answers to `--version`, if it does so within a moment.
/// Retries spawn briefly in case real-time antivirus scanning holds a transient sharing lock.
fn says(exe: &Path) -> Option<String> {
    let mut p = None;
    for attempt in 0..5 {
        match Command::new(exe).arg("--version").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW.0).spawn() {
            Ok(child) => {
                p = Some(child);
                break;
            }
            Err(e) if attempt < 4 && matches!(e.raw_os_error(), Some(5 | 32 | 33)) => {
                std::thread::sleep(Duration::from_millis(250));
            }
            Err(_) => return None,
        }
    }
    let mut p = p?;
    // Whoever looks for viruses wants to see a new program first, and may take a while.
    let end = wait(&mut p, Duration::from_secs(20));
    if end.is_none() {
        let _ = p.kill();
    }
    let out = p.wait_with_output().ok()?;
    end.filter(|ok| *ok).map(|_| String::from_utf8_lossy(&out.stdout).trim().to_string())
}
/// `Some(true)`: it has ended well. `None`: it is still running after that time.
fn wait(p: &mut Child, time: Duration) -> Option<bool> {
    let handle = HANDLE(p.as_raw_handle() as _);
    let ms = u32::try_from(time.as_millis()).unwrap_or(u32::MAX - 1);
    let r = unsafe { WaitForSingleObject(handle, ms) };
    if r == WAIT_OBJECT_0 {
        p.try_wait().ok().flatten().map(|s| s.success())
    } else {
        None
    }
}

fn target_from_old(me: &Path) -> Option<PathBuf> {
    let name = me.file_name()?.to_str()?;
    let stem = (name.len() > 8 && name[name.len() - 8..].eq_ignore_ascii_case(".old.exe")).then(|| &name[..name.len() - 8])?;
    Some(me.with_file_name(format!("{stem}.exe")))
}

fn parse_handover_args(args: &[String]) -> (bool, Option<String>) {
    let mut trial = false;
    let mut ready_event = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--try" => trial = true,
            "--ready-event" => {
                if let Some(name) = args.get(i + 1) {
                    ready_event = Some(name.clone());
                    i += 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    (trial, ready_event)
}

/// The old program, started under its new name: wait for the running copy to end, start the new one,
/// and take its place again if it ends badly or never gets anywhere.
pub fn hand_over(pid: u32, version: &str, args: &[String]) {
    if !guard::ended(pid, Duration::from_secs(20)) {
        sheen_platform::wins::end(pid);
    }
    let me = exe();
    // sheen.old.exe → sheen.exe
    let Some(exe) = target_from_old(&me) else { return };
    if exe == me {
        return;
    }
    let (trial, ready_opt) = parse_handover_args(args);
    let ready_name = ready_opt.unwrap_or_else(|| format!("Local\\SheenReady_{}", std::process::id()));
    let ready = Event::new_manual(Some(&ready_name)).ok();
    let mut child_args = Vec::new();
    if trial {
        child_args.push("--try".to_string());
    }
    if ready.is_some() {
        child_args.push("--ready-event".to_string());
        child_args.push(ready_name);
    }
    let start = |a: &[String]| Command::new(&exe).args(a).creation_flags(CREATE_NEW_PROCESS_GROUP.0 | DETACHED_PROCESS.0).spawn();
    let ok = exe.is_file()
        && start(&child_args).is_ok_and(|mut p| {
            let child_pid = p.id();
            let child_handle = HANDLE(p.as_raw_handle() as _);
            if let Some(ref ev) = ready {
                let handles = [ev.handle(), child_handle];
                let r = unsafe { WaitForMultipleObjects(&handles, false, 20_000) };
                if r == WAIT_OBJECT_0 || ev.wait(0) || win::host_pid() == Some(child_pid) {
                    return true;
                }
                if r.0 == WAIT_OBJECT_0.0 + 1 {
                    return false;
                }
                let _ = p.kill();
                let _ = p.wait();
                false
            } else {
                let r = unsafe { WaitForSingleObject(child_handle, 20_000) };
                if r == WAIT_OBJECT_0 {
                    return false;
                }
                if win::host_pid() == Some(child_pid) {
                    return true;
                }
                let _ = p.kill();
                let _ = p.wait();
                false
            }
        });
    if ok {
        return;
    }
    // Always restore `sheen.old.exe -> sheen.exe`, even when antivirus already deleted `sheen.exe`.
    if restore_from_old(&me, &exe) {
        let mut m: Memory = store::load(&memory_file());
        m.failed = version.into();
        let _ = store::save(&memory_file(), &m);
    }
    let rollback_args: Vec<String> = trial.then(|| "--try".to_string()).into_iter().collect();
    let _ = start(&rollback_args);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_of_the_files() {
        let exe = Path::new(r"C:\Some.folder\sheen.exe");
        assert_eq!(new(exe), Path::new(r"C:\Some.folder\sheen.new.exe"));
        assert_eq!(target_from_old(&old(exe)).as_deref(), Some(exe));
        assert_eq!(target_from_old(exe), None);
        assert_eq!(target_from_old(Path::new(r"C:\a\sheen-1.0.4.OLD.EXE")), Some(PathBuf::from(r"C:\a\sheen-1.0.4.exe")));
    }
    /// Two updates in a row: the second one waits for the watch of the first to end.
    #[test]
    fn waits_for_a_file_in_use() {
        use std::os::windows::fs::OpenOptionsExt;
        let old = std::env::temp_dir().join(format!("sheen-room-{}.exe", std::process::id()));
        std::fs::write(&old, "the one before").unwrap();
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&old).unwrap();
        assert!(make_room(&old, Duration::from_millis(100)).is_err());
        assert!(old.exists());
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(held);
        });
        assert!(make_room(&old, Duration::from_secs(20)).is_ok());
        assert!(!old.exists());
        t.join().unwrap();
    }
    /// Something that is not the program must leave the running one alone.
    #[test]
    fn a_wrong_file_changes_nothing() {
        let dir = std::env::temp_dir().join(format!("sheen-update-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("sheen.exe");
        std::fs::write(&exe, "the old one").unwrap();
        let r = Release { version: release::Version(9, 9, 9), notes: vec![], url: String::new(), api: String::new(), size: 0, sum: String::new(), page: String::new(), sig_url: None };
        assert!(replace(&exe, b"not a program", &r, false, &|| false).is_err());
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "the old one");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn ed25519_verification_enforces_pubkey_when_configured() {
        let seed = [0x42u8; 32];
        let payload = b"signed binary payload";
        let (pk, sig) = release::sign_ed25519(&seed, payload);
        let pk_hex: String = pk.iter().map(|b| format!("{b:02x}")).collect();
        let rel = Release {
            version: release::Version(1, 0, 5),
            notes: vec![],
            url: String::new(),
            api: String::new(),
            size: payload.len() as u64,
            sum: sha256(payload),
            page: String::new(),
            sig_url: Some("https://github.com/Wan0play/sheen/releases/download/v1.0.5/sheen.exe.sig".into()),
        };

        // Configured pubkey + valid signature -> Ok.
        assert!(verify_ed25519_release(&rel, payload, Some(&pk_hex), |_| Ok(sig.to_vec())).is_ok());
        // Configured pubkey + tampered payload -> Err.
        assert!(verify_ed25519_release(&rel, b"tampered", Some(&pk_hex), |_| Ok(sig.to_vec())).is_err());
        // Configured pubkey + bad sig length -> Err.
        assert!(verify_ed25519_release(&rel, payload, Some(&pk_hex), |_| Ok(vec![0u8; 10])).is_err());
        // Configured pubkey + missing sig_url -> Err.
        let mut no_sig = rel.clone();
        no_sig.sig_url = None;
        assert!(verify_ed25519_release(&no_sig, payload, Some(&pk_hex), |_| Ok(sig.to_vec())).is_err());
        // Unconfigured pubkey (dev build) -> Ok.
        assert!(verify_ed25519_release(&no_sig, payload, None, |_| unreachable!()).is_ok());
    }

    #[test]
    fn authenticode_policy_rejects_tampered_and_untrusted() {
        assert!(check_authenticode(Ok(()), true).is_ok());
        assert!(check_authenticode(Ok(()), false).is_ok());
        assert!(check_authenticode(Err("unsigned: TRUST_E_NOSIGNATURE".into()), true).is_ok());
        assert!(check_authenticode(Err("unsigned: TRUST_E_NOSIGNATURE".into()), false).is_ok());
        assert!(check_authenticode(Err("tampered: TRUST_E_BAD_DIGEST".into()), true).is_err());
        assert!(check_authenticode(Err("tampered: TRUST_E_BAD_DIGEST".into()), false).is_err());
        assert!(check_authenticode(Err("untrusted: CERT_E_UNTRUSTEDROOT".into()), true).is_err());
        assert!(check_authenticode(Err("untrusted: CERT_E_UNTRUSTEDROOT".into()), false).is_err());
    }

    #[test]
    fn parses_handover_flags_preserving_try_and_ready_event() {
        assert_eq!(parse_handover_args(&[]), (false, None));
        assert_eq!(parse_handover_args(&["--try".into()]), (true, None));
        assert_eq!(parse_handover_args(&["--try".into(), "--ready-event".into(), "Local\\SheenReady_42".into()]), (true, Some("Local\\SheenReady_42".into())));
        assert_eq!(parse_handover_args(&["--ready-event".into(), "Local\\SheenReady_99".into()]), (false, Some("Local\\SheenReady_99".into())));
    }

    #[test]
    fn download_retries_recover_from_truncation_and_use_api_fallback() {
        let payload = b"valid sheen binary bytes".to_vec();
        let rel = Release {
            version: release::Version(2, 0, 2),
            notes: vec![],
            url: "https://github.com/Wan0play/sheen/releases/download/v2.0.2/sheen.exe".into(),
            api: "https://api.github.com/repos/Wan0play/sheen/releases/assets/99".into(),
            size: payload.len() as u64,
            sum: sha256(&payload),
            page: String::new(),
            sig_url: None,
        };

        let mut seen = Vec::new();
        let got = fetch_verified_with_retries(
            &rel,
            |idx, url, accept| {
                seen.push((idx, url.to_string(), accept.map(str::to_string)));
                if idx == 0 {
                    Ok(payload[..5].to_vec()) // truncated first attempt
                } else {
                    Ok(payload.clone())
                }
            },
            |_| {},
        )
        .expect("should succeed on API fallback retry");
        assert_eq!(got, payload);
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[1].1, rel.api);
        assert_eq!(seen[1].2.as_deref(), Some("application/octet-stream"));

        // Permanent size mismatch surfaces concrete byte counts in diagnostic error.
        let err = fetch_verified_with_retries(&rel, |_, _, _| Ok(vec![0u8; 3]), |_| {}).unwrap_err();
        assert!(err.contains("3 / "), "expected byte counts in error: {err}");
    }

    #[test]
    fn restore_from_old_recovers_when_exe_was_deleted_by_antivirus() {
        let dir = std::env::temp_dir().join(format!("sheen-av-restore-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("sheen.exe");
        let backup = old(&exe);
        std::fs::write(&backup, b"known-good-previous-sheen").unwrap();
        // Simulate AV deleting `sheen.exe` during handover: `exe` no longer exists.
        assert!(!exe.exists());
        assert!(restore_from_old(&backup, &exe));
        assert!(exe.is_file());
        assert_eq!(std::fs::read(&exe).unwrap(), b"known-good-previous-sheen");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn restore_from_old_replaces_broken_exe_when_both_exist() {
        let dir = std::env::temp_dir().join(format!("sheen-both-restore-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("sheen.exe");
        let backup = old(&exe);
        std::fs::write(&exe, b"broken-new-sheen").unwrap();
        std::fs::write(&backup, b"working-old-sheen").unwrap();
        assert!(restore_from_old(&backup, &exe));
        assert_eq!(std::fs::read(&exe).unwrap(), b"working-old-sheen");
        assert!(!new(&exe).exists(), "broken staged binary should be cleaned up");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn recover_from_backup_restores_missing_exe_and_records_failed_version() {
        let dir = std::env::temp_dir().join(format!("sheen-guard-recover-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("sheen.exe");
        let backup = old(&exe);
        let mem = dir.join("update.json");
        std::fs::write(&backup, b"previous-version-bytes").unwrap();
        let restored = recover_from_backup_at(&exe, "2.0.4", &mem).expect("should restore missing exe");
        assert_eq!(restored, exe);
        assert_eq!(std::fs::read(&exe).unwrap(), b"previous-version-bytes");
        let saved: Memory = store::load(&mem);
        assert_eq!(saved.failed, "2.0.4");
        // Calling again when `exe` already exists is a no-op.
        assert!(recover_from_backup_at(&exe, "2.0.4", &mem).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
