//! Finding files through the index Windows already keeps. Nothing is indexed here.
use windows::core::*;
use windows::Storage::Search::*;
use windows::Storage::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub name: String,
    pub path: String,
    pub folder: bool,
}

/// Files and folders under the user's profile whose name contains every word of `query`.
pub fn search(query: &str, max: usize) -> Result<Vec<Hit>> {
    let Some((home, names)) = home().zip(names(query)) else { return Ok(vec![]) };
    find(&home, &names, max)
}
/// The same everywhere else, for those who let Windows index more than their own folders. A disk it does not index has
/// nothing to say, and says so at once.
pub fn elsewhere(query: &str, max: usize) -> Vec<Hit> {
    let Some((home, names)) = home().zip(names(query)) else { return vec![] };
    let filter = format!("{names} AND NOT System.ItemPathDisplay:~<\"{home}\\\"");
    let mut out = vec![];
    for disk in crate::stats::fixed() {
        if out.len() < max {
            out.extend(find(&format!("{disk}:\\"), &filter, max - out.len()).unwrap_or_default());
        }
    }
    out
}

/// What programs keep for themselves, and shortcuts to apps, which are found as apps.
const OF_NO_USE: [&str; 2] = [r"\appdata\", r"\start menu\"];

fn home() -> Option<String> {
    std::env::var("USERPROFILE").ok().filter(|h| !h.is_empty())
}
/// The question to the index: every word somewhere in the name.
fn names(query: &str) -> Option<String> {
    let words: Vec<String> = query.split_whitespace().map(|w| w.replace(['"', '*', '(', ')', ':'], "")).filter(|w| !w.is_empty()).collect();
    (!words.is_empty()).then(|| words.iter().map(|w| format!("System.FileName:~=\"{w}\"")).collect::<Vec<_>>().join(" AND "))
}
fn fetch_limit(max: usize) -> u32 {
    max.saturating_mul(4).min(1000) as u32
}
fn filter_hits(hits: impl IntoIterator<Item = Hit>, max: usize) -> Vec<Hit> {
    let mut out: Vec<Hit> = hits
        .into_iter()
        .filter(|h| {
            let low = h.path.to_lowercase();
            !h.path.is_empty() && !OF_NO_USE.iter().any(|p| low.contains(p))
        })
        .collect();
    out.truncate(max);
    out
}
fn find(dir: &str, filter: &str, max: usize) -> Result<Vec<Hit>> {
    if max == 0 {
        return Ok(vec![]);
    }
    let o = QueryOptions::new()?;
    o.SetFolderDepth(FolderDepth::Deep)?;
    o.SetIndexerOption(IndexerOption::OnlyUseIndexer)?;
    o.SetUserSearchFilter(&HSTRING::from(filter))?;
    let sort = o.SortOrder()?;
    sort.Clear()?;
    sort.Append(&SortEntry { PropertyName: h!("System.DateModified").clone(), AscendingOrder: false })?;
    let dir = StorageFolder::GetFolderFromPathAsync(&HSTRING::from(dir))?.join()?;
    let items = dir.CreateItemQueryWithOptions(&o)?.GetItemsAsync(0, fetch_limit(max))?.join()?;
    Ok(filter_hits(
        items.into_iter().filter_map(|i| Some(Hit { name: i.Name().ok()?.to_string(), path: i.Path().ok()?.to_string(), folder: i.IsOfType(StorageItemTypes::Folder).unwrap_or(false) })),
        max,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_unwanted_paths_after_overfetch_and_truncates() {
        assert_eq!(fetch_limit(0), 0);
        assert_eq!(fetch_limit(8), 32);
        assert_eq!(fetch_limit(500), 1000);

        let hits = vec![
            Hit { name: "a".into(), path: r"C:\Users\me\AppData\Local\a.txt".into(), folder: false },
            Hit { name: "b".into(), path: r"C:\Users\me\Start Menu\b.lnk".into(), folder: false },
            Hit { name: "c".into(), path: r"C:\Users\me\Docs\c.txt".into(), folder: false },
            Hit { name: "d".into(), path: r"C:\Users\me\Docs\d.txt".into(), folder: false },
            Hit { name: "e".into(), path: r"C:\Users\me\Docs\e.txt".into(), folder: false },
        ];
        let kept = filter_hits(hits, 2);
        assert_eq!(kept.iter().map(|h| h.name.as_str()).collect::<Vec<_>>(), ["c", "d"]);
    }
}
