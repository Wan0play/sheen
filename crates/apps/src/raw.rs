//! What Windows writes down in its own way, taken apart. No calls are made here, so all of it can be tested anywhere.

/// Do these attributes of a file say that its content is not on this PC? OneDrive and others leave a stand-in, and Windows fetches
/// the whole file as soon as somebody reads from it.
pub fn online(attributes: u32) -> bool {
    const OFFLINE: u32 = 0x1000;
    const RECALL_ON_OPEN: u32 = 0x4_0000;
    const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
    attributes & (OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS) != 0
}
fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}
fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}
fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?))
}
fn letters(b: &[u8]) -> String {
    let u: Vec<u16> = b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).take_while(|c| *c != 0).collect();
    String::from_utf16_lossy(&u)
}
/// Seconds since 1970 of a time Windows counts in tenths of microseconds since 1601.
pub fn unix(t: u64) -> i64 {
    (t / 10_000_000) as i64 - 11_644_473_600
}

/// What an `$I…` file in the bin says about the `$R…` one next to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Binned {
    pub size: u64,
    /// UTC.
    pub deleted: i64,
    /// The whole path it had.
    pub was: String,
}
pub fn binned(b: &[u8]) -> Option<Binned> {
    let version = u64_at(b, 0)?;
    let (size, deleted) = (u64_at(b, 8)?, unix(u64_at(b, 16)?));
    let was = match version {
        // Up to Windows 8: always room for 260 letters.
        1 => letters(b.get(24..)?),
        2 => {
            let n = u32_at(b, 24)? as usize;
            letters(b.get(28..28 + n.checked_mul(2)?)?)
        }
        _ => return None,
    };
    (!was.is_empty()).then_some(Binned { size, deleted, was })
}

/// One process, from the list the kernel keeps.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Raw {
    pub pid: u32,
    pub parent: u32,
    pub name: String,
    pub threads: u32,
    pub handles: u32,
    /// Memory only it uses, in bytes.
    pub memory: u64,
    pub created: u64,
    /// Processor time, in tenths of microseconds.
    pub used: u64,
    pub read: u64,
    pub written: u64,
}
/// `SYSTEM_PROCESS_INFORMATION` of 64-bit Windows, one after the other. `base` is where the buffer lies in memory, since
/// the names are pointed at.
pub fn processes(b: &[u8], base: usize) -> Vec<Raw> {
    let mut out = vec![];
    let mut at = 0;
    loop {
        let read = || -> Option<(Raw, usize)> {
            let p = b.get(at..)?;
            let (len, ptr) = (u16_at(p, 0x38)? as usize, u64_at(p, 0x40)? as usize);
            let name = ptr.checked_sub(base).and_then(|i| b.get(i..i.checked_add(len)?)).map(letters).unwrap_or_default();
            let raw = Raw {
                pid: u64_at(p, 0x50)? as u32,
                parent: u64_at(p, 0x58)? as u32,
                name,
                threads: u32_at(p, 0x04)?,
                handles: u32_at(p, 0x60)?,
                memory: u64_at(p, 0x08)?,
                created: u64_at(p, 0x20)?,
                used: u64_at(p, 0x28)?.wrapping_add(u64_at(p, 0x30)?),
                read: u64_at(p, 0xE8)?,
                written: u64_at(p, 0xF0)?,
            };
            Some((raw, u32_at(p, 0)? as usize))
        };
        let Some((raw, next)) = read() else { break };
        out.push(raw);
        if next == 0 {
            break;
        }
        at += next;
    }
    out
}
/// Idle time and all time of each core. Kernel time has the idle time in it.
pub fn cores(b: &[u8]) -> Vec<(u64, u64)> {
    b.as_chunks::<48>().0.iter().filter_map(|c| Some((u64_at(c, 0)?, u64_at(c, 8)?.wrapping_add(u64_at(c, 16)?)))).collect()
}

/// Whether something that starts with Windows may: the first byte is odd when it was switched off.
pub fn approved(b: Option<&[u8]>) -> bool {
    b.and_then(|b| b.first()).is_none_or(|v| v & 1 == 0)
}
/// The same, to be written. `now` is a time of Windows.
pub fn approve(on: bool, now: u64) -> [u8; 12] {
    let mut out = [0; 12];
    out[0] = if on { 2 } else { 3 };
    if !on {
        out[4..].copy_from_slice(&now.to_le_bytes());
    }
    out
}

/// The program and the rest of a line that starts something. `there` says whether a file exists: without quotes only
/// that tells where a name with spaces ends.
pub fn command(line: &str, there: impl Fn(&str) -> bool) -> (String, String) {
    let line = line.trim();
    if let Some(rest) = line.strip_prefix('"') {
        return match rest.split_once('"') {
            Some((exe, args)) => (exe.into(), args.trim().into()),
            None => (rest.into(), String::new()),
        };
    }
    if there(line) {
        return (line.into(), String::new());
    }
    for (i, _) in line.match_indices(' ') {
        let exe = &line[..i];
        if there(exe) || there(&format!("{exe}.exe")) {
            return (exe.into(), line[i..].trim().into());
        }
    }
    match line.split_once(' ') {
        Some((exe, args)) => (exe.into(), args.trim().into()),
        None => (line.into(), String::new()),
    }
}

fn normalize_path(p: &str) -> String {
    let p = p.replace('/', "\\").to_lowercase();
    if let Some(r) = p.strip_prefix("\\\\?\\unc\\") {
        format!("\\\\{r}")
    } else if let Some(r) = p.strip_prefix("\\\\?\\") {
        r.to_string()
    } else {
        p
    }
}

/// Strip Win32 extended-length prefixes (`\\?\`, `\\?\UNC\`) for user-facing display and Shell APIs.
pub fn display_path(p: &str) -> String {
    let p = p.replace('/', "\\");
    let lower = p.to_ascii_lowercase();
    if lower.starts_with(r"\\?\unc\") {
        format!(r"\\{}", &p[8..])
    } else if let Some(rest) = p.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        p
    }
}

/// Normalize an absolute Windows path to extended-length Win32 `\\?\` or `\\?\UNC\` form.
/// Preserves relative paths, device paths (`\\.\`), and shell GUIDs (`::{...}`).
pub fn long_path(p: &str) -> String {
    let clean = p.replace('/', "\\");
    if clean.is_empty() || clean.starts_with(r"\\?\") || clean.starts_with(r"\\.\") || clean.starts_with("::{") {
        return clean;
    }
    if let Some(rest) = clean.strip_prefix(r"\\") {
        let trimmed = rest.trim_start_matches('\\');
        return format!(r"\\?\UNC\{trimmed}");
    }
    let b = clean.as_bytes();
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        if b.len() == 2 {
            return format!(r"\\?\{clean}\");
        }
        if b[2] == b'\\' {
            let mut out = String::with_capacity(clean.len() + 4);
            out.push_str(r"\\?\");
            out.push_str(&clean[..3]);
            let mut prev_sep = true;
            for ch in clean[3..].chars() {
                if ch == '\\' {
                    if !prev_sep {
                        out.push('\\');
                    }
                    prev_sep = true;
                } else {
                    prev_sep = false;
                    out.push(ch);
                }
            }
            return out;
        }
    }
    clean
}

/// Two paths on the same disk, or in the same share: between those things are moved, not copied.
pub fn same_disk(a: &str, b: &str) -> bool {
    fn root(p: &str) -> String {
        let p = normalize_path(p);
        match p.strip_prefix("\\\\") {
            Some(r) => r.split('\\').take(2).collect::<Vec<_>>().join("\\"),
            None => p.chars().take(2).collect(),
        }
    }
    root(a) == root(b)
}
/// Whether `p` is `dir` or somewhere below it.
pub fn within(p: &str, dir: &str) -> bool {
    let (p, d) = (normalize_path(p), normalize_path(dir));
    let (p, d) = (p.trim_end_matches('\\'), d.trim_end_matches('\\'));
    p == d || p.strip_prefix(d).is_some_and(|r| r.starts_with('\\'))
}
/// `name`, or `name (2)` and so on: the first that is not there yet.
pub fn free_name(name: &str, dir: bool, there: impl Fn(&str) -> bool) -> String {
    if !there(name) {
        return name.into();
    }
    let dot = if dir { None } else { name.rfind('.').filter(|i| *i > 0) };
    let (stem, ext) = dot.map_or((name, ""), |i| name.split_at(i));
    (2..=100_000).map(|n| format!("{stem} ({n}){ext}")).find(|n| !there(n)).unwrap_or_else(|| name.into())
}
/// Does a name have every word of a search in it? `*` and `?` stand for anything and one letter, as they always did.
pub fn matches(name: &str, words: &[String]) -> bool {
    let name = name.to_lowercase();
    words.iter().all(|w| if w.contains(['*', '?']) { wild(&name.chars().collect::<Vec<_>>(), &w.chars().collect::<Vec<_>>()) } else { name.contains(w.as_str()) })
}
fn wild(s: &[char], p: &[char]) -> bool {
    let (mut i, mut j, mut star, mut from) = (0, 0, None, 0);
    while i < s.len() {
        if j < p.len() && p[j] == '*' {
            (star, from) = (Some(j), i);
            j += 1;
        } else if j < p.len() && (p[j] == '?' || p[j] == s[i]) {
            (i, j) = (i + 1, j + 1);
        } else if let Some(k) = star {
            from += 1;
            (i, j) = (from, k + 1);
        } else {
            return false;
        }
    }
    p[j..].iter().all(|c| *c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;
    fn wide(s: &str) -> Vec<u8> {
        s.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }
    #[test]
    fn what_the_bin_remembers() {
        let path = "E:\\Videos\\déjà vu.mp4";
        let mut b = 2u64.to_le_bytes().to_vec();
        b.extend(1234u64.to_le_bytes());
        b.extend(((1_700_000_000u64 + 11_644_473_600) * 10_000_000).to_le_bytes());
        b.extend((path.encode_utf16().count() as u32 + 1).to_le_bytes());
        b.extend(wide(path));
        b.extend([0, 0]);
        assert_eq!(binned(&b), Some(Binned { size: 1234, deleted: 1_700_000_000, was: path.into() }));
        assert_eq!(binned(&b[..40]), None, "cut short");
        b[0] = 9;
        assert_eq!(binned(&b), None);
        let mut old = 1u64.to_le_bytes().to_vec();
        old.extend([0; 16]);
        old.extend(wide("C:\\a.txt"));
        old.resize(24 + 520, 0);
        assert_eq!(binned(&old).unwrap().was, "C:\\a.txt");
    }
    #[test]
    fn the_list_of_the_kernel() {
        let base = 0x10_0000usize;
        let mut b = vec![0u8; 0x100 * 2 + 40];
        let mut put = |at: usize, v: &[u8]| b[at..at + v.len()].copy_from_slice(v);
        put(0, &0x100u32.to_le_bytes());
        put(0x50, &0u64.to_le_bytes());
        let p = 0x100;
        put(p + 4, &7u32.to_le_bytes());
        put(p + 8, &4096u64.to_le_bytes());
        put(p + 0x28, &10u64.to_le_bytes());
        put(p + 0x30, &5u64.to_le_bytes());
        put(p + 0x38, &10u16.to_le_bytes());
        put(p + 0x40, &((base + 0x200) as u64).to_le_bytes());
        put(p + 0x50, &42u64.to_le_bytes());
        put(p + 0x58, &4u64.to_le_bytes());
        put(p + 0xF0, &99u64.to_le_bytes());
        put(0x200, &wide("a.exe"));
        let v = processes(&b, base);
        assert_eq!(v.len(), 2);
        assert_eq!(v[1], Raw { pid: 42, parent: 4, name: "a.exe".into(), threads: 7, memory: 4096, used: 15, written: 99, ..Default::default() });
        // A name outside the buffer is no reason to look there.
        assert_eq!(processes(&b, base + 0x1000)[1].name, "");
        assert!(processes(&b[..20], base).is_empty());
    }
    #[test]
    fn what_starts_can_be_switched_off() {
        assert!(approved(None) && approved(Some(&[2, 0])) && approved(Some(&[6])));
        assert!(!approved(Some(&[3, 0])) && !approved(Some(&approve(false, 77))));
        assert_eq!(approve(false, 77)[4], 77);
        assert_eq!(approve(true, 77), [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    }
    #[test]
    fn lines_come_apart() {
        let there = |p: &str| p == "C:\\Program Files\\A\\a.exe" || p == "D:\\b.exe";
        let c = |s: &str| command(s, there);
        let own = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(c("\"C:\\X Y\\z.exe\" --min"), own("C:\\X Y\\z.exe", "--min"));
        assert_eq!(c("C:\\Program Files\\A\\a.exe -x 1"), own("C:\\Program Files\\A\\a.exe", "-x 1"));
        assert_eq!(c("D:\\b"), own("D:\\b", ""));
        assert_eq!(c("cmd /k dir"), own("cmd", "/k dir"));
        assert_eq!(c("ms-settings:display"), own("ms-settings:display", ""));
    }
    #[test]
    fn disks_folders_and_free_names() {
        assert!(same_disk("E:\\a", "e:\\b") && !same_disk("E:\\a", "D:\\a"));
        assert!(same_disk(r"\\?\C:\a", r"C:\b") && same_disk(r"\\?\UNC\pc\s\a", r"//PC/S/b"));
        assert!(same_disk("\\\\pc\\s\\a", "\\\\PC\\S\\b") && !same_disk("\\\\pc\\s\\a", "\\\\pc\\t"));
        assert!(within("E:\\a\\b", "E:\\A") && within(r"\\?\E:\a\b", "E:/A") && within("E:\\a", "E:\\a\\") && !within("E:\\ab", "E:\\a"));
        let there = |n: &str| ["a.txt", "a (2).txt", "x.y"].contains(&n);
        assert_eq!(free_name("a.txt", false, there), "a (3).txt");
        assert_eq!(free_name("x.y", true, there), "x.y (2)");
        assert_eq!(free_name("new", false, there), "new");
        assert_eq!(free_name("loop.txt", false, |_| true), "loop.txt");
    }
    #[test]
    fn long_path_and_display_path_handle_extended_and_unc() {
        assert_eq!(long_path(r"C:/Users/me/file.txt"), r"\\?\C:\Users\me\file.txt");
        assert_eq!(long_path(r"\\?\C:\Users\me"), r"\\?\C:\Users\me");
        assert_eq!(long_path(r"\\nas\share\a/b"), r"\\?\UNC\nas\share\a\b");
        assert_eq!(long_path(r"\\?\UNC\nas\share"), r"\\?\UNC\nas\share");
        assert_eq!(long_path("C:"), r"\\?\C:\");
        assert_eq!(long_path("::{20D04FE0-3AEA-1069-A2D8-08002B30309D}"), "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}");
        assert_eq!(display_path(r"\\?\C:\Users\me"), r"C:\Users\me");
        assert_eq!(display_path(r"\\?\UNC\nas\share\a"), r"\\nas\share\a");
        let deep = format!(r"C:\{}\file.txt", "a".repeat(300));
        let lp = long_path(&deep);
        assert!(lp.starts_with(r"\\?\C:\") && lp.len() > 300);
        assert_eq!(display_path(&lp), deep);
    }
    #[test]
    fn searching_names() {
        let w = |s: &str| s.split_whitespace().map(str::to_string).collect::<Vec<_>>();
        assert!(matches("Holiday Final v2.mp4", &w("final hol")));
        assert!(!matches("Holiday.mp4", &w("final")));
        assert!(matches("shot_01.png", &w("*.png")) && matches("shot_01.png", &w("shot_??.p*")));
        assert!(!matches("shot_01.jpg", &w("*.png")));
    }
}
