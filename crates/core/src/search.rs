//! Ranking for Start and Alt+Tab: accent-blind, forgiving, and fast enough to run on every key.

pub fn fold(c: char) -> char {
    match c.to_lowercase().next().unwrap_or(c) {
        'ą' | 'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
        'ć' | 'ç' | 'č' => 'c',
        'ę' | 'é' | 'è' | 'ê' | 'ë' | 'ě' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ł' => 'l',
        'ń' | 'ñ' | 'ň' => 'n',
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' => 'o',
        'ś' | 'š' | 'ß' => 's',
        'ú' | 'ù' | 'û' | 'ü' | 'ů' => 'u',
        'ź' | 'ż' | 'ž' => 'z',
        'ý' | 'ÿ' => 'y',
        c => c,
    }
}

pub fn fold_str(s: &str) -> String {
    s.chars().map(fold).collect()
}

/// Folds diacritics (e.g. `'Ś' -> 'S'`, `'ś' -> 's'`, `'Ł' -> 'L'`) while preserving case
/// so CamelCase word boundaries stay intact when pre-folding item names for `score_folded`.
pub fn fold_name(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii() {
                c
            } else {
                let folded = fold(c);
                if c.is_uppercase() && c.to_lowercase().next() != Some(folded) {
                    folded.to_ascii_uppercase()
                } else {
                    folded
                }
            }
        })
        .collect()
}

/// Higher is better; `None` when `query` does not match. Every query word must match somewhere.
pub fn score(query: &str, name: &str) -> Option<i32> {
    score_impl(query, name, true)
}

/// Zero-allocation variant of `score` when `folded_query` was produced by `fold_str`
/// and `folded_name` was produced by `fold_name` (preserving CamelCase) or `fold_str`.
pub fn score_folded(folded_query: &str, folded_name: &str) -> Option<i32> {
    score_impl(folded_query, folded_name, false)
}

#[inline]
fn fold_char(c: char, fold_inputs: bool) -> char {
    if fold_inputs {
        fold(c)
    } else if c.is_ascii() {
        c.to_ascii_lowercase()
    } else {
        fold(c)
    }
}

fn score_impl(query: &str, name: &str, fold_inputs: bool) -> Option<i32> {
    let mut total = 0;
    let mut any = false;
    let mut name_len = 0usize;
    let mut q_stack = ['\0'; 256];
    let mut q_heap: Vec<char> = Vec::new();
    let mut dp_stack = [-1i32; 256];
    let mut dp_heap: Vec<i32> = Vec::new();

    for word in query.split_whitespace() {
        any = true;
        let mut len = 0usize;
        for c in word.chars() {
            let fc = fold_char(c, fold_inputs);
            if len < 256 {
                q_stack[len] = fc;
                len += 1;
            } else {
                if q_heap.is_empty() {
                    q_heap.extend_from_slice(&q_stack);
                }
                q_heap.push(fc);
                len += 1;
            }
        }
        let q: &[char] = if len <= 256 { &q_stack[..len] } else { &q_heap[..] };
        let dp: &mut [i32] = if len <= 256 {
            dp_stack[..len].fill(-1);
            &mut dp_stack[..len]
        } else {
            dp_heap.clear();
            dp_heap.resize(len, -1);
            &mut dp_heap[..]
        };
        let (ws, nlen) = word_score(q, name, fold_inputs, dp);
        name_len = nlen;
        total += ws?;
        q_heap.clear();
    }
    any.then_some(total - (name_len as i32) / 4)
}

fn word_score(q: &[char], name: &str, fold_name_chars: bool, dp: &mut [i32]) -> (Option<i32>, usize) {
    let n = q.len();
    if n == 0 {
        return (None, 0);
    }
    let mut best_sub: Option<i32> = None;
    let mut init_idx = 0usize;
    let mut init_ok = true;
    let mut min_gaps: Option<i32> = None;
    let mut prev_raw = '\0';
    let mut prev_fc = '\0';
    let mut i = 0usize;

    for (byte_idx, raw_c) in name.char_indices() {
        let fc = fold_char(raw_c, fold_name_chars);
        let is_start = i == 0 || !prev_fc.is_alphanumeric() || (raw_c.is_uppercase() && prev_raw.is_lowercase()) || (fc.is_ascii_digit() && !prev_fc.is_ascii_digit());

        if fc == q[0] {
            let mut it = name[byte_idx..].chars();
            let mut matched = true;
            for &qc in q {
                let Some(nc) = it.next() else {
                    matched = false;
                    break;
                };
                if fold_char(nc, fold_name_chars) != qc {
                    matched = false;
                    break;
                }
            }
            if matched {
                let s = if i == 0 && it.next().is_none() {
                    1000
                } else if i == 0 {
                    800
                } else if is_start {
                    600
                } else {
                    300 - i.min(40) as i32
                };
                best_sub = best_sub.max(Some(s + n as i32 * 4));
            }
        }

        if init_ok && fc.is_alphanumeric() && is_start && init_idx < n {
            if fc == q[init_idx] {
                init_idx += 1;
            } else {
                init_ok = false;
            }
        }

        if n >= 3 {
            for j in (1..n).rev() {
                if fc == q[j] && dp[j - 1] >= 0 {
                    if j == n - 1 {
                        let gaps = i as i32 - dp[j - 1] - (n as i32 - 1);
                        min_gaps = Some(min_gaps.map_or(gaps, |m: i32| m.min(gaps)));
                    }
                    dp[j] = dp[j].max(dp[j - 1]);
                }
            }
            if fc == q[0] && is_start {
                dp[0] = dp[0].max(i as i32);
            }
        }

        prev_raw = raw_c;
        prev_fc = fc;
        i += 1;
    }

    if best_sub.is_some() {
        return (best_sub, i);
    }
    if n >= 2 && init_ok && init_idx == n {
        return (Some(500 + n as i32 * 4), i);
    }
    if n >= 3 {
        if let Some(gaps) = min_gaps {
            if gaps <= n as i32 {
                return (Some(200 - gaps * 15), i);
            }
        }
    }
    (None, i)
}

/// For when `score` finds nothing anywhere: `chorme` for Chrome, `phtosop` for Photoshop. Letters may be swapped, missing, wrong
/// or one too many, once in a short word and twice in a long one. Lower than any proper match.
pub fn near(folded_query: &str, name: &str) -> Option<i32> {
    let mut worst = 0;
    let name: Vec<char> = fold_str(name).chars().collect();
    let mut any = false;
    for word in folded_query.split_whitespace() {
        any = true;
        let q: Vec<char> = word.chars().take(32).collect();
        let allowed = match q.len() {
            0..=3 => 0,
            4..=6 => 1,
            _ => 2,
        };
        let starts = (0..name.len()).filter(|&i| name[i].is_alphanumeric() && (i == 0 || !name[i - 1].is_alphanumeric()));
        worst = worst.max(starts.map(|i| slips(&q, &name[i..], allowed)).min().filter(|&d| d <= allowed)?);
    }
    any.then_some(190 - 50 * worst as i32 - (name.len() as i32 / 4).min(30))
}
/// How many slips of the fingers lie between `q` and the best beginning of `name`. Swapped neighbours are one.
fn slips(q: &[char], name: &[char], allowed: usize) -> usize {
    let name = &name[..name.len().min(q.len() + allowed)];
    let mut before: Vec<usize> = vec![];
    let mut last: Vec<usize> = (0..=name.len()).collect();
    for i in 1..=q.len() {
        let mut row = vec![i; name.len() + 1];
        for j in 1..=name.len() {
            row[j] = (last[j - 1] + (q[i - 1] != name[j - 1]) as usize).min(last[j] + 1).min(row[j - 1] + 1);
            if i > 1 && j > 1 && q[i - 1] == name[j - 2] && q[i - 2] == name[j - 1] {
                row[j] = row[j].min(before[j - 2] + 1);
            }
        }
        (before, last) = (last, row);
    }
    last.into_iter().min().unwrap_or(q.len())
}

/// `yt lofi`, `!yt lofi`, `!g rust` and friends. Returns the label and the address.
pub fn shortcut(query: &str) -> Option<(&'static str, String)> {
    let (key, rest) = query.trim().split_once(' ')?;
    let rest = rest.trim();
    if rest.is_empty() {
        return None;
    }
    let key = key.to_ascii_lowercase();
    let (name, base) = match key.as_str() {
        "yt" | "!yt" => ("YouTube", "https://www.youtube.com/results?search_query="),
        "gh" | "!gh" => ("GitHub", "https://github.com/search?q="),
        "wiki" | "w" | "!wiki" | "!w" => ("Wikipedia", "https://en.wikipedia.org/w/index.php?search="),
        "!g" => ("Google", "https://www.google.com/search?q="),
        "!ddg" => ("DuckDuckGo", "https://duckduckgo.com/?q="),
        "maps" | "!maps" => ("Google Maps", "https://www.google.com/maps/search/"),
        "so" | "!so" => ("Stack Overflow", "https://stackoverflow.com/search?q="),
        "crates" | "!crates" => ("crates.io", "https://crates.io/search?q="),
        _ => return None,
    };
    Some((name, format!("{base}{}", encode(rest))))
}

pub fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// `example.com/x` typed into search is an address, `file.txt` is not.
pub fn as_url(q: &str) -> Option<String> {
    let q = q.trim();
    if q.is_empty() || q.contains(char::is_whitespace) {
        return None;
    }
    let scheme_len = if q.get(..8).is_some_and(|p| p.eq_ignore_ascii_case("https://")) {
        Some(8)
    } else if q.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("http://")) {
        Some(7)
    } else {
        None
    };
    if let Some(n) = scheme_len {
        let rest = &q[n..];
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        let host = match authority.rsplit_once(':') {
            Some((h, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => h,
            Some(_) => return None,
            None => authority,
        };
        if q.len() <= 7 || host.is_empty() || host.split('.').any(|l| l.is_empty()) {
            return None;
        }
        return Some(format!("{}{}", q[..n].to_ascii_lowercase(), rest));
    }
    let authority = q.split(['/', '?', '#']).next()?;
    let host = match authority.rsplit_once(':') {
        Some((h, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => h,
        Some(_) => return None,
        None => authority,
    };
    if host.is_empty() || !host.contains('.') || host.split('.').any(|l| l.is_empty()) {
        return None;
    }
    let tld = host.rsplit('.').next()?.to_ascii_lowercase();
    let known = ["com", "org", "net", "io", "dev", "pl", "eu", "de", "uk", "app", "ai", "gg", "tv", "me", "co", "gov", "edu", "xyz", "rs"];
    known.contains(&tld.as_str()).then(|| format!("https://{q}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn best<'a>(q: &str, names: &[&'a str]) -> Option<&'a str> {
        names.iter().filter_map(|n| score(q, n).map(|s| (s, *n))).max_by_key(|x| x.0).map(|x| x.1)
    }
    #[test]
    fn ranks() {
        let apps = ["Visual Studio Code", "Discord", "Disk Cleanup", "Microsoft Edge", "Settings", "Źródło", "Paint 3D", "Notepad++", "Steam"];
        assert_eq!(best("disc", &apps), Some("Discord"));
        assert_eq!(best("vsc", &apps), Some("Visual Studio Code"));
        assert_eq!(best("code", &apps), Some("Visual Studio Code"));
        assert_eq!(best("zrodlo", &apps), Some("Źródło"));
        assert_eq!(best("edge mic", &apps), Some("Microsoft Edge"));
        assert_eq!(best("dscrd", &apps), Some("Discord"));
        assert_eq!(best("qqq", &apps), None);
        assert_eq!(best("", &apps), None);
        assert!(score("steam", "Steam") > score("steam", "Steam Support Center"));
        assert_eq!(score_folded(&fold_str("zrodlo"), &fold_str("Źródło")), score("zrodlo", "Źródło"));
        assert_eq!(score_folded(&fold_str("vsc"), &fold_str("Visual Studio Code")), score("vsc", "Visual Studio Code"));
        assert_eq!(score_folded(&fold_str("ps"), &fold_name("PowerShell")), score("ps", "PowerShell"));
        assert_eq!(score_folded(&fold_str("msa"), &fold_name("MySpecialApp")), score("msa", "MySpecialApp"));
        assert_eq!(score("msa", "MySpecialApp"), Some(509));
        assert_eq!(score_folded(&fold_str("zazolc"), &fold_name("ZażółćGęślą")), score("zazolc", "ZażółćGęślą"));
        assert_eq!(score_folded(&fold_str("zg"), &fold_name("ZażółćGęślą")), score("zg", "ZażółćGęślą"));
        let long_name = format!("{} needle {}", "a".repeat(300), "b".repeat(50));
        assert!(score("needle", &long_name).is_some());
        let long_q = "x".repeat(300);
        assert!(score(&long_q, &long_q).is_some());
    }
    #[test]
    fn slips_of_the_fingers() {
        let find = |q: &str, names: &[&'static str]| names.iter().filter_map(|n| Some((near(&fold_str(q), n)?, *n))).max_by_key(|x| x.0).map(|x| x.1);
        let apps = ["Google Chrome", "DaVinci Resolve", "Adobe Photoshop 2026", "Discord", "Steam", "Źródło", "Notepad", "7-Zip File Manager"];
        for (q, name) in [
            ("chorme", "Google Chrome"),
            ("crome", "Google Chrome"),
            ("resolev", "DaVinci Resolve"),
            ("rezolve", "DaVinci Resolve"),
            ("phtosop", "Adobe Photoshop 2026"),
            ("disocrd", "Discord"),
            ("staem", "Steam"),
            ("zrolo", "Źródło"),
            ("davnci resovle", "DaVinci Resolve"),
        ] {
            assert_eq!(find(q, &apps), Some(name), "{q}");
        }
        for q in ["", "stm", "xqzw", "weather", "calculator", "google drive"] {
            assert_eq!(find(q, &apps), None, "{q}");
        }
        // Never above something that matches properly.
        assert!(near("chorme", "Chrome").unwrap() < score("cre", "Chrome").unwrap());
        assert!(near(&"x".repeat(5000), &"y".repeat(5000)).is_none());
    }
    #[test]
    fn urls_and_shortcuts() {
        assert_eq!(as_url("github.com/x").as_deref(), Some("https://github.com/x"));
        assert_eq!(as_url("example.com:8080/api").as_deref(), Some("https://example.com:8080/api"));
        assert_eq!(as_url("HTTP://a.co").as_deref(), Some("http://a.co"));
        assert_eq!(as_url("notes.txt"), None);
        assert_eq!(as_url("hello world.com"), None);
        assert_eq!(as_url("a..com"), None);
        assert_eq!(as_url("example.com."), None);
        assert_eq!(as_url("https://"), None);
        assert_eq!(shortcut("yt lo fi").unwrap().1, "https://www.youtube.com/results?search_query=lo%20fi");
        assert_eq!(shortcut("!yt lo fi").unwrap().1, "https://www.youtube.com/results?search_query=lo%20fi");
        assert_eq!(shortcut("!gh sheen").unwrap().1, "https://github.com/search?q=sheen");
        assert_eq!(shortcut("!w rust").unwrap().1, "https://en.wikipedia.org/w/index.php?search=rust");
        assert_eq!(shortcut("!g rust").unwrap().1, "https://www.google.com/search?q=rust");
        assert_eq!(shortcut("!ddg rust").unwrap().1, "https://duckduckgo.com/?q=rust");
        assert_eq!(shortcut("!maps warsaw").unwrap().1, "https://www.google.com/maps/search/warsaw");
        assert_eq!(shortcut("g rust"), None);
        assert_eq!(encode("zażółć"), "za%C5%BC%C3%B3%C5%82%C4%87");
    }
}
