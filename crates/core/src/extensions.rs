//! Declarative `.toml` extension loader and stdout parser.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::path::Path;

/// Maximum number of result items accepted from a single extension invocation.
pub const MAX_EXT_ITEMS: usize = 50;

/// Maximum stdout JSON payload size accepted from an extension (256 KB).
pub const MAX_EXT_OUTPUT_BYTES: usize = 256 * 1024;

/// Maximum manifest `.toml` file size read from disk (256 KB).
const MAX_MANIFEST_BYTES: u64 = 256 * 1024;

/// Default per-invocation subprocess timeout in milliseconds.
pub const DEFAULT_EXT_TIMEOUT_MS: u64 = 2500;

/// Maximum allowed subprocess timeout in milliseconds (30 seconds).
pub const MAX_EXT_TIMEOUT_MS: u64 = 30_000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExtensionManifest {
    pub id: String,
    pub name: String,
    pub prefix: String,
    pub command: String,
    pub args: Vec<String>,
    pub timeout_ms: u64,
    pub widget_interval_secs: u64,
    pub enabled: bool,
}

impl Default for ExtensionManifest {
    fn default() -> Self {
        Self { id: String::new(), name: String::new(), prefix: String::new(), command: String::new(), args: Vec::new(), timeout_ms: DEFAULT_EXT_TIMEOUT_MS, widget_interval_secs: 0, enabled: true }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExtAction {
    Copy(String),
    Open(String),
    Run(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtItem {
    pub title: String,
    pub subtitle: String,
    pub badge: String,
    pub action: ExtAction,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtWidget {
    pub id: String,
    pub label: String,
    pub detail: String,
}

/// Loads all valid `.toml` extension manifests from `dir`.
///
/// Missing directories, unreadable entries, oversized files, and malformed TOML files
/// are skipped gracefully without panicking.
pub fn load_manifests(dir: &Path) -> Vec<ExtensionManifest> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).filter(|p| p.is_file() && p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("toml"))).collect();
    paths.sort();

    let mut seen_ids = HashSet::new();
    let mut out = Vec::new();

    for path in paths {
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if meta.len() > MAX_MANIFEST_BYTES {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(mut m) = toml::from_str::<ExtensionManifest>(&text) else {
            continue;
        };

        m.id = m.id.trim().to_string();
        if m.id.is_empty() {
            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                m.id = stem.trim().to_string();
            }
        }
        m.name = m.name.trim().to_string();
        if m.name.is_empty() {
            m.name = m.id.clone();
        }
        m.prefix = m.prefix.trim().to_string();
        m.command = m.command.trim().to_string();

        if m.id.is_empty() || m.command.is_empty() {
            continue;
        }
        if m.prefix.is_empty() && m.widget_interval_secs == 0 {
            continue;
        }

        m.timeout_ms = if m.timeout_ms == 0 { DEFAULT_EXT_TIMEOUT_MS } else { m.timeout_ms.min(MAX_EXT_TIMEOUT_MS) };

        let id_key = m.id.to_lowercase();
        if seen_ids.insert(id_key) {
            out.push(m);
        }
    }

    out.sort_by(|a, b| a.id.to_lowercase().cmp(&b.id.to_lowercase()).then_with(|| a.name.cmp(&b.name)));
    out
}

/// Checks if `query` starts with `prefix` case-insensitively and returns the remaining slice
/// on a valid boundary (whitespace or end-of-input when `prefix` ends with an alphanumeric char).
fn strip_prefix_ci<'a>(query: &'a str, prefix: &str) -> Option<&'a str> {
    if prefix.is_empty() {
        return None;
    }
    let mut q_iter = query.char_indices();
    let mut end_byte = 0usize;
    let mut last_pref_char = '\0';

    for pc in prefix.chars() {
        let (_, qc) = q_iter.next()?;
        if !qc.to_lowercase().eq(pc.to_lowercase()) {
            return None;
        }
        end_byte += qc.len_utf8();
        last_pref_char = pc;
    }

    let rest = &query[end_byte..];
    if last_pref_char.is_alphanumeric() {
        if let Some(next_ch) = rest.chars().next() {
            if !next_ch.is_whitespace() {
                return None;
            }
        }
    }
    Some(rest.trim_start())
}

/// Finds the enabled extension with the longest matching prefix for `query`,
/// returning the manifest and the trimmed argument portion after the prefix.
pub fn match_prefix<'a>(exts: &'a [ExtensionManifest], query: &'a str) -> Option<(&'a ExtensionManifest, &'a str)> {
    let q = query.trim_start();
    if q.is_empty() {
        return None;
    }
    let mut best: Option<(&'a ExtensionManifest, &'a str, usize)> = None;
    for ext in exts {
        if !ext.enabled || ext.prefix.is_empty() {
            continue;
        }
        if let Some(arg) = strip_prefix_ci(q, &ext.prefix) {
            let plen = ext.prefix.chars().count();
            if best.is_none_or(|(_, _, best_len)| plen > best_len) {
                best = Some((ext, arg, plen));
            }
        }
    }
    best.map(|(ext, arg, _)| (ext, arg))
}

fn parse_action(obj: &serde_json::Map<String, Value>, title: &str) -> ExtAction {
    // Support tagged enum format: `{ "action": { "Copy"|"Open"|"Run": "target" } }`.
    if let Some(act_obj) = obj.get("action").and_then(Value::as_object) {
        if let Some(v) = act_obj.get("Copy").or_else(|| act_obj.get("copy")).and_then(Value::as_str) {
            return ExtAction::Copy(v.to_string());
        }
        if let Some(v) = act_obj.get("Open").or_else(|| act_obj.get("open")).and_then(Value::as_str) {
            return ExtAction::Open(v.to_string());
        }
        if let Some(v) = act_obj.get("Run").or_else(|| act_obj.get("run")).and_then(Value::as_str) {
            return ExtAction::Run(v.to_string());
        }
    }

    // Primary declarative format: `{ "action_type": "copy"|"open"|"run", "target": "..." }`.
    let kind = obj.get("action_type").and_then(Value::as_str).or_else(|| obj.get("action").and_then(Value::as_str)).unwrap_or("copy").trim();
    let target = obj.get("target").and_then(Value::as_str).unwrap_or("").to_string();

    if kind.eq_ignore_ascii_case("open") {
        ExtAction::Open(target)
    } else if kind.eq_ignore_ascii_case("run") {
        ExtAction::Run(target)
    } else {
        let text = if target.is_empty() { title.to_string() } else { target };
        ExtAction::Copy(text)
    }
}

/// Parses structured JSON stdout from an extension into up to 50 [`ExtItem`] results.
///
/// Rejects payloads larger than 256 KB (`MAX_EXT_OUTPUT_BYTES`) and invalid JSON.
/// Accepts either `{ "items": [...] }` (recommended) or a top-level JSON array `[...]`.
pub fn parse_output(json: &str) -> Result<Vec<ExtItem>, String> {
    if json.len() > MAX_EXT_OUTPUT_BYTES {
        return Err(format!("extension output exceeds {MAX_EXT_OUTPUT_BYTES} byte limit"));
    }
    let trimmed = json.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let root: Value = serde_json::from_str(trimmed).map_err(|e| format!("invalid extension JSON: {e}"))?;

    let arr = match &root {
        Value::Object(map) => map.get("items").and_then(Value::as_array).ok_or_else(|| "extension JSON object must contain an 'items' array".to_string())?,
        Value::Array(items) => items,
        _ => return Err("extension JSON must be an object with 'items' or an array".to_string()),
    };

    let mut out = Vec::with_capacity(arr.len().min(MAX_EXT_ITEMS));
    for raw in arr {
        if out.len() >= MAX_EXT_ITEMS {
            break;
        }
        let Some(obj) = raw.as_object() else {
            return Err("extension item must be a JSON object".to_string());
        };
        let title = obj.get("title").and_then(Value::as_str).unwrap_or("").trim().to_string();
        if title.is_empty() {
            continue;
        }
        let subtitle = obj.get("subtitle").and_then(Value::as_str).unwrap_or("").to_string();
        let badge = obj.get("badge").and_then(Value::as_str).unwrap_or("").to_string();
        let action = parse_action(obj, &title);
        out.push(ExtItem { title, subtitle, badge, action });
    }
    Ok(out)
}

/// Parses JSON stdout from a periodic bar widget extension (`{ "label": "...", "detail": "..." }`).
pub fn parse_widget(id: &str, json: &str) -> Result<ExtWidget, String> {
    if json.len() > MAX_EXT_OUTPUT_BYTES {
        return Err(format!("widget output exceeds {MAX_EXT_OUTPUT_BYTES} byte limit"));
    }
    let root: Value = serde_json::from_str(json.trim()).map_err(|e| format!("invalid widget JSON: {e}"))?;
    let obj = root.as_object().ok_or_else(|| "widget JSON must be an object".to_string())?;
    let label = obj.get("label").and_then(Value::as_str).unwrap_or("").trim().to_string();
    if label.is_empty() {
        return Err("widget JSON missing non-empty 'label'".to_string());
    }
    let detail = obj.get("detail").and_then(Value::as_str).unwrap_or("").to_string();
    Ok(ExtWidget { id: id.to_string(), label, detail })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("sheen-ext-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn load_manifests_parses_valid_and_skips_malformed() {
        let dir = temp_dir("load");
        std::fs::write(
            dir.join("docker.toml"),
            r#"
id = "docker-ps"
name = "Docker Containers"
prefix = ">dk"
command = "powershell"
args = ["-NoProfile", "-Command", "echo {}"]
timeout_ms = 2500
widget_interval_secs = 0
"#,
        )
        .unwrap();
        // Broken TOML must be ignored without panic.
        std::fs::write(dir.join("broken.toml"), "id = [unclosed").unwrap();
        // Missing command must be ignored.
        std::fs::write(dir.join("empty.toml"), "id = \"nocmd\"\nprefix = \">x\"").unwrap();
        // Widget-only manifest with omitted id/enabled uses stem and enabled=true.
        std::fs::write(dir.join("weather-mini.toml"), "command = \"curl\"\nwidget_interval_secs = 60\n").unwrap();

        let exts = load_manifests(&dir);
        assert_eq!(exts.len(), 2);
        assert_eq!(exts[0].id, "docker-ps");
        assert!(exts[0].enabled);
        assert_eq!(exts[0].prefix, ">dk");
        assert_eq!(exts[1].id, "weather-mini");
        assert_eq!(exts[1].widget_interval_secs, 60);
        assert_eq!(exts[1].timeout_ms, DEFAULT_EXT_TIMEOUT_MS);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn match_prefix_prefers_longest_respects_boundaries_and_enabled() {
        let exts = vec![
            ExtensionManifest { id: "short".into(), name: "Short".into(), prefix: ">d".into(), command: "cmd".into(), enabled: true, ..Default::default() },
            ExtensionManifest { id: "docker".into(), name: "Docker".into(), prefix: ">dk".into(), command: "cmd".into(), enabled: true, ..Default::default() },
            ExtensionManifest { id: "off".into(), name: "Off".into(), prefix: "!off".into(), command: "cmd".into(), enabled: false, ..Default::default() },
            ExtensionManifest { id: "sym".into(), name: "Sym".into(), prefix: "!".into(), command: "cmd".into(), enabled: true, ..Default::default() },
        ];

        let (m, arg) = match_prefix(&exts, "  >DK  nginx  ").unwrap();
        assert_eq!(m.id, "docker");
        assert_eq!(arg, "nginx  ");

        // Word-boundary check: ">dk2" must not match ">dk" or ">d".
        assert!(match_prefix(&exts, ">dk2 foo").is_none());

        // Disabled extension is ignored; symbol prefix "!" still matches "!off" only if enabled.
        let (m2, arg2) = match_prefix(&exts, "!off test").unwrap();
        assert_eq!(m2.id, "sym");
        assert_eq!(arg2, "off test");

        // Exact prefix with empty argument works.
        let (m3, arg3) = match_prefix(&exts, ">dk").unwrap();
        assert_eq!(m3.id, "docker");
        assert_eq!(arg3, "");
    }

    #[test]
    fn parse_output_handles_formats_errors_and_limits() {
        let json = r#"{
            "items": [
                {"title": "nginx", "subtitle": "Up 2h", "badge": "run", "action_type": "copy", "target": "docker logs nginx"},
                {"title": "docs", "subtitle": "Open", "badge": "web", "action_type": "open", "target": "https://example.com"},
                {"title": "restart", "subtitle": "Restart", "badge": "act", "action": {"Run": "docker restart nginx"}}
            ]
        }"#;
        let items = parse_output(json).unwrap();
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].action, ExtAction::Copy("docker logs nginx".into()));
        assert_eq!(items[1].action, ExtAction::Open("https://example.com".into()));
        assert_eq!(items[2].action, ExtAction::Run("docker restart nginx".into()));

        // Malformed JSON rejected cleanly.
        assert!(parse_output("{not json").is_err());
        assert!(parse_output(r#"{"wrong": []}"#).is_err());

        // Size cap enforced (> 256 KB).
        let huge = " ".repeat(MAX_EXT_OUTPUT_BYTES + 1);
        assert!(parse_output(&huge).is_err());

        // Item count capped at 50.
        let many: Vec<String> = (0..75).map(|i| format!(r#"{{"title":"item-{i}"}}"#)).collect();
        let big_json = format!(r#"{{"items":[{}]}}"#, many.join(","));
        let parsed = parse_output(&big_json).unwrap();
        assert_eq!(parsed.len(), MAX_EXT_ITEMS);
        assert_eq!(parsed[0].title, "item-0");
        assert_eq!(parsed[49].title, "item-49");

        // Widget parsing.
        let w = parse_widget("w1", r#"{"label":"3 up","detail":"docker"}"#).unwrap();
        assert_eq!(w, ExtWidget { id: "w1".into(), label: "3 up".into(), detail: "docker".into() });
    }
}
