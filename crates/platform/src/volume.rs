//! Disks as things that can be formatted: which one a letter stands for, and what keeps it busy.
use crate::util::text;
use std::collections::BTreeSet;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Ioctl::*;
use windows::Win32::System::ProcessStatus::K32EnumPageFilesW;
use windows::Win32::System::IO::{DeviceIoControl, IO_STATUS_BLOCK};

fn root(letter: char) -> HSTRING {
    HSTRING::from(format!("{letter}:\\"))
}
struct Open(HANDLE);
impl Open {
    /// Without any rights, which nobody is refused and which does not wake a disk up.
    fn new(path: &str) -> Option<Open> {
        let all = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
        unsafe { CreateFileW(&HSTRING::from(path), FILE_READ_ATTRIBUTES.0, all, None, OPEN_EXISTING, Default::default(), None).ok().map(Open) }
    }
}
impl Drop for Open {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Which disk has this letter now. `None` where there is nothing to format: a folder that was given a letter (`subst`), a disk in the
/// network, and one that a program only makes up.
pub fn id(letter: char) -> Option<String> {
    let (mut name, mut serial) = ([0u16; 64], 0);
    unsafe {
        GetVolumeNameForVolumeMountPointW(&root(letter), &mut name).ok()?;
        // A card reader has the same name with every card in it.
        let _ = GetVolumeInformationW(&root(letter), None, Some(&mut serial), None, None, None);
    }
    Some(format!("{} {serial:08x}", text(&name)))
}
/// Whether there is a disk, but nothing on it that Windows can read. One that is locked with BitLocker does not count.
pub fn blank(letter: char) -> bool {
    unsafe { GetVolumeInformationW(&root(letter), None, None, None, None, None) }.is_err_and(|e| e.code() == ERROR_UNRECOGNIZED_VOLUME.to_hresult())
}

/// What its maker calls the device a letter is on. Empty if it does not say.
pub fn device(letter: char) -> String {
    let Some(h) = Open::new(&format!(r"\\.\{letter}:")) else { return String::new() };
    let ask = STORAGE_PROPERTY_QUERY { PropertyId: StorageDeviceProperty, QueryType: PropertyStandardQuery, ..Default::default() };
    let (mut b, mut n) = ([0u64; 128], 0u32);
    let done =
        unsafe { DeviceIoControl(h.0, IOCTL_STORAGE_QUERY_PROPERTY, Some(&raw const ask as _), size_of_val(&ask) as u32, Some(b.as_mut_ptr() as _), size_of_val(&b) as u32, Some(&mut n), None) };
    if done.is_err() || (n as usize) < size_of::<STORAGE_DEVICE_DESCRIPTOR>() {
        return String::new();
    }
    let (d, all) = unsafe { (&*(b.as_ptr() as *const STORAGE_DEVICE_DESCRIPTOR), std::slice::from_raw_parts(b.as_ptr() as *const u8, (n as usize).min(size_of_val(&b)))) };
    called(all, d.VendorIdOffset as usize, d.ProductIdOffset as usize)
}
/// Maker and product out of an answer of Windows, where each ends with a zero.
fn called(all: &[u8], vendor: usize, product: usize) -> String {
    let part = |at: usize| -> String {
        let s: String = all.get(at..).filter(|_| at > 0).unwrap_or_default().iter().take_while(|b| **b != 0).map(|b| *b as char).collect();
        s.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let (vendor, product) = (part(vendor), part(product));
    // For what is built in, this is only the way it is connected.
    if vendor.is_empty() || ["ata", "nvme", "sata", "scsi"].contains(&vendor.to_lowercase().as_str()) {
        product
    } else {
        format!("{vendor} {product}").trim().to_string()
    }
}

/// Whether Windows has a page file on this disk. It never lets go of that before it is started again.
pub fn has_page_file(letter: char) -> bool {
    unsafe extern "system" fn each(out: *mut core::ffi::c_void, _: *mut windows::Win32::System::ProcessStatus::ENUM_PAGE_FILE_INFORMATION, name: PCWSTR) -> BOOL {
        unsafe {
            let out = &mut *(out as *mut Vec<String>);
            out.extend(name.to_string().ok());
        }
        true.into()
    }
    let mut files: Vec<String> = vec![];
    let _ = unsafe { K32EnumPageFilesW(Some(each), &raw mut files as _) };
    let mut b = [0u16; 512];
    let n = unsafe { QueryDosDeviceW(&HSTRING::from(format!("{letter}:")), Some(&mut b)) };
    let device = if n > 0 { text(&b) } else { String::new() };
    files.iter().any(|f| is_on(f, letter, &device))
}
/// Windows names such a file by its letter or by the device behind it.
fn is_on(file: &str, letter: char, device: &str) -> bool {
    let file = file.to_lowercase();
    let file = file.strip_prefix(r"\??\").unwrap_or(&file);
    let device = device.to_lowercase();
    file.starts_with(&format!("{}:\\", letter.to_ascii_lowercase())) || (!device.is_empty() && file.strip_prefix(&device).is_some_and(|r| r.starts_with('\\')))
}

/// Programs that run from this disk, or have its folder or one right below it open. Nobody without administrator rights gets to know
/// more, so an empty list promises nothing. Ours are left out, since they let go of a disk when they are asked to.
pub fn users(letter: char) -> Vec<String> {
    let me = std::env::current_exe().map(|p| p.to_string_lossy().to_lowercase()).unwrap_or_default();
    let top = format!("{letter}:\\").to_lowercase();
    let mut pids: BTreeSet<u32> = BTreeSet::new();
    let mut exes: BTreeSet<String> = BTreeSet::new();
    let root = format!("{letter}:\\");
    pids.extend(with_open(&root));
    for e in std::fs::read_dir(&root).into_iter().flatten().flatten().take(200) {
        pids.extend(with_open(&e.path().to_string_lossy()));
    }
    for pid in crate::stats::pids() {
        let Some(exe) = crate::util::process_path(pid).filter(|e| e.to_lowercase() != me) else { continue };
        if pids.contains(&pid) || exe.to_lowercase().starts_with(&top) {
            exes.insert(exe);
        }
    }
    let mut names: Vec<String> = exes.iter().map(|e| crate::wins::describe(e)).collect();
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    names
}
/// Processes with this very file or folder open. It is what Windows asks itself to say who is in the way.
fn with_open(path: &str) -> Vec<u32> {
    use windows::Wdk::Storage::FileSystem::{FileProcessIdsUsingFileInformation, NtQueryInformationFile};
    let flags = FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT;
    let all = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    let Some(h) = unsafe { CreateFileW(&HSTRING::from(path), FILE_READ_ATTRIBUTES.0, all, None, OPEN_EXISTING, flags, None) }.ok().map(Open) else { return vec![] };
    // A number of processes, and then one place for each.
    let (mut b, mut io) = ([0usize; 512], IO_STATUS_BLOCK::default());
    let r = unsafe { NtQueryInformationFile(h.0, &mut io, b.as_mut_ptr() as _, size_of_val(&b) as u32, FileProcessIdsUsingFileInformation) };
    if r.is_err() {
        return vec![];
    }
    let n = (b[0] as u32 as usize).min(b.len() - 1);
    b[1..=n].iter().map(|p| *p as u32).filter(|p| *p > 4 && *p != std::process::id()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_file_goes_by_letter_or_device() {
        let device = r"\Device\HarddiskVolume4";
        assert!(is_on(r"D:\pagefile.sys", 'D', device) && is_on(r"\??\d:\pagefile.sys", 'D', ""));
        assert!(is_on(r"\Device\HarddiskVolume4\pagefile.sys", 'D', device));
        assert!(!is_on(r"\Device\HarddiskVolume42\pagefile.sys", 'D', device) && !is_on(r"C:\pagefile.sys", 'D', device));
        assert!(!is_on(r"\Device\HarddiskVolume4\pagefile.sys", 'E', ""));
    }
    #[test]
    fn devices_go_by_what_people_know() {
        let all = b"\0\0\0\0Samsung \0PSSD  T7  \0NVMe\0WD_BLACK SN850X\0";
        assert_eq!(called(all, 4, 13), "Samsung PSSD T7");
        assert_eq!(called(all, 24, 29), "WD_BLACK SN850X");
        assert_eq!((called(all, 0, 29), called(all, 0, 0), called(all, 900, 900)), ("WD_BLACK SN850X".into(), String::new(), String::new()));
    }
    /// The disk with Windows on it is there on every PC.
    #[test]
    fn knows_the_disk_of_windows() {
        let l = std::env::var("SystemDrive").unwrap().chars().next().unwrap();
        let id = id(l).expect("a disk of its own");
        assert!(id.starts_with(r"\\?\Volume{"), "{id}");
        assert!(!blank(l));
        assert!(!users(l).is_empty(), "something always runs from there");
        println!("{id}: '{}', page file: {}, used by {:?}", device(l), has_page_file(l), users(l));
    }
    #[test]
    fn who_sits_in_a_folder_is_found() {
        let dir = std::env::temp_dir().join(format!("sheen-sits-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut p = std::process::Command::new("cmd").args(["/d", "/c", "pause >nul"]).current_dir(&dir).stdin(std::process::Stdio::piped()).spawn().unwrap();
        let since = std::time::Instant::now();
        let mut found = false;
        while !found && since.elapsed().as_secs() < 5 {
            found = with_open(&dir.to_string_lossy()).contains(&p.id());
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let _ = p.kill();
        let _ = p.wait();
        let _ = std::fs::remove_dir(&dir);
        assert!(found);
    }
    #[test]
    fn a_folder_with_a_letter_is_no_disk() {
        let free = ('G'..='Z').rev().find(|l| unsafe { GetDriveTypeW(&root(*l)) } == 1).expect("a free letter");
        let (name, dir) = (HSTRING::from(format!("{free}:")), HSTRING::from(std::env::temp_dir().as_os_str()));
        unsafe { DefineDosDeviceW(DEFINE_DOS_DEVICE_FLAGS(0), &name, &dir) }.unwrap();
        let id = id(free);
        unsafe { DefineDosDeviceW(DDD_REMOVE_DEFINITION, &name, &dir) }.unwrap();
        assert_eq!(id, None);
    }
}
