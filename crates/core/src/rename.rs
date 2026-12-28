//! Pure-Rust batch rename engine with live preview and collision detection.
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CaseTransform {
    #[default]
    Keep,
    Lower,
    Upper,
    Title,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenameSpec {
    pub find: String,
    pub replace: String,
    pub prefix: String,
    pub suffix: String,
    /// Optional template supporting `{n}`, `{name}`, `{ext}` (e.g. `photo_{n}`).
    pub pattern: String,
    pub case: CaseTransform,
    pub start_index: usize,
    pub pad_width: usize,
}

impl Default for RenameSpec {
    fn default() -> Self {
        Self { find: String::new(), replace: String::new(), prefix: String::new(), suffix: String::new(), pattern: String::new(), case: CaseTransform::Keep, start_index: 1, pad_width: 1 }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenamePreview {
    pub original: String,
    pub renamed: String,
    pub collision: bool,
    pub valid: bool,
}

fn split_name(name: &str) -> (&str, &str) {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() => (stem, ext),
        _ => (name, ""),
    }
}

fn apply_case(s: &str, case: CaseTransform) -> String {
    match case {
        CaseTransform::Keep => s.to_string(),
        CaseTransform::Lower => s.to_lowercase(),
        CaseTransform::Upper => s.to_uppercase(),
        CaseTransform::Title => {
            let mut out = String::with_capacity(s.len());
            let mut cap = true;
            for c in s.chars() {
                if !c.is_alphanumeric() {
                    cap = true;
                    out.push(c);
                } else if cap {
                    out.extend(c.to_uppercase());
                    cap = false;
                } else {
                    out.extend(c.to_lowercase());
                }
            }
            out
        }
    }
}

fn is_valid_filename(name: &str) -> bool {
    if name.trim().is_empty() || name == "." || name == ".." || name.ends_with([' ', '.']) {
        return false;
    }
    if name.chars().any(|c| matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control()) {
        return false;
    }
    let stem = name.split('.').next().unwrap_or("").trim().to_ascii_uppercase();
    let reserved = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str()) || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && matches!(stem.as_bytes()[3], b'1'..=b'9'));
    !reserved
}

pub fn apply_spec(original: &str, index: usize, spec: &RenameSpec) -> String {
    let (raw_stem, raw_ext) = split_name(original);
    let stem = if spec.find.is_empty() { raw_stem.to_string() } else { raw_stem.replace(&spec.find, &spec.replace) };
    let num = spec.start_index.saturating_add(index);
    let num_str = if spec.pad_width > 1 { format!("{num:0width$}", width = spec.pad_width) } else { num.to_string() };

    let base = if spec.pattern.trim().is_empty() {
        let mut s = format!("{}{stem}{}", spec.prefix, spec.suffix);
        s = apply_case(&s, spec.case);
        if raw_ext.is_empty() {
            s
        } else {
            let ext = match spec.case {
                CaseTransform::Lower => raw_ext.to_lowercase(),
                CaseTransform::Upper => raw_ext.to_uppercase(),
                CaseTransform::Keep | CaseTransform::Title => raw_ext.to_string(),
            };
            format!("{s}.{ext}")
        }
    } else {
        let has_ext_token = spec.pattern.contains("{ext}");
        let mut expanded = spec.pattern.replace("{n}", &num_str).replace("{name}", &stem).replace("{ext}", raw_ext);
        if !spec.prefix.is_empty() || !spec.suffix.is_empty() {
            expanded = format!("{}{expanded}{}", spec.prefix, spec.suffix);
        }
        expanded = apply_case(&expanded, spec.case);
        if !has_ext_token && !raw_ext.is_empty() && !expanded.ends_with('.') {
            format!("{expanded}.{raw_ext}")
        } else {
            expanded.trim_end_matches('.').to_string()
        }
    };
    base
}

/// Generates live rename previews for `names` and detects duplicate targets (case-insensitive).
pub fn preview_batch(names: &[&str], spec: &RenameSpec) -> Vec<RenamePreview> {
    preview_batch_with_existing(names, &[], spec)
}

/// Generates live rename previews for `names`, detecting both internal duplicates and collisions
/// against `other_existing` filenames in the same directory.
pub fn preview_batch_with_existing(names: &[&str], other_existing: &[&str], spec: &RenameSpec) -> Vec<RenamePreview> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut existing_set: HashMap<String, usize> = HashMap::new();
    for &e in other_existing {
        *existing_set.entry(e.to_lowercase()).or_default() += 1;
    }

    let renamed_list: Vec<String> = names.iter().enumerate().map(|(i, orig)| apply_spec(orig, i, spec)).collect();
    for r in &renamed_list {
        *counts.entry(r.to_lowercase()).or_default() += 1;
    }

    names
        .iter()
        .zip(renamed_list)
        .map(|(&orig, renamed)| {
            let key = renamed.to_lowercase();
            let valid = is_valid_filename(&renamed);
            let dup_in_batch = counts.get(&key).copied().unwrap_or(0) > 1;
            let hits_other = existing_set.contains_key(&key);
            RenamePreview { original: orig.to_string(), renamed, collision: dup_in_batch || hits_other, valid }
        })
        .collect()
}

pub fn has_collisions(previews: &[RenamePreview]) -> bool {
    previews.iter().any(|p| p.collision || !p.valid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renames_with_find_replace_prefix_suffix_pattern_and_case() {
        let spec = RenameSpec { find: "draft".into(), replace: "final".into(), prefix: "v1_".into(), suffix: "_ok".into(), case: CaseTransform::Title, ..Default::default() };
        let p = preview_batch(&["my draft report.txt", "draft_notes.md"], &spec);
        assert_eq!(p[0].renamed, "V1_My Final Report_Ok.txt");
        assert_eq!(p[1].renamed, "V1_Final_Notes_Ok.md");
        assert!(!has_collisions(&p));

        let pat = RenameSpec { pattern: "shot_{n}".into(), start_index: 1, pad_width: 3, ..Default::default() };
        let p2 = preview_batch(&["a.png", "b.jpg"], &pat);
        assert_eq!(p2[0].renamed, "shot_001.png");
        assert_eq!(p2[1].renamed, "shot_002.jpg");
        assert!(!has_collisions(&p2));
    }

    #[test]
    fn detects_batch_and_existing_collisions() {
        let spec = RenameSpec { pattern: "same".into(), ..Default::default() };
        let p = preview_batch(&["a.txt", "B.TXT"], &spec);
        assert!(has_collisions(&p));
        assert!(p.iter().all(|x| x.collision));

        let p2 = preview_batch_with_existing(&["a.txt"], &["b.txt"], &RenameSpec { find: "a".into(), replace: "b".into(), ..Default::default() });
        assert!(has_collisions(&p2));
        assert!(p2[0].collision);

        let bad = preview_batch(&["a.txt"], &RenameSpec { pattern: "bad:name.{ext}".into(), ..Default::default() });
        assert!(!bad[0].valid);
        assert!(has_collisions(&bad));

        for reserved in ["CON", "con", "NUL", "prn", "aux", "COM1", "lpt9"] {
            let res = preview_batch(&["a.txt"], &RenameSpec { pattern: reserved.into(), ..Default::default() });
            assert!(!res[0].valid, "reserved Windows device name {reserved} must be invalid");
            assert!(has_collisions(&res));
        }
        let non_reserved = preview_batch(&["a.txt"], &RenameSpec { pattern: "console".into(), ..Default::default() });
        assert!(non_reserved[0].valid);
    }
}
