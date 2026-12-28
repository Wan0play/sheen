//! Universal contextual action palette resolver (`Tab` / `Ctrl+K`).
use crate::calc::parse_color;
use crate::search::score;
use crate::stash::Transform;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActionTarget {
    File(String),
    Folder(String),
    Archive(String),
    Image(String),
    App(String),
    ClipText(u64),
    ClipImage(u64, String),
    Color(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActionKind {
    Open,
    ShowInFiles,
    CompressZip,
    ExtractAll,
    CopyPath,
    Checksums,
    FindLockers,
    PinToShelf,
    OpenTerminal,
    OcrImage,
    ConvertImage(&'static str),
    StripExif,
    Launch,
    LaunchAdmin,
    OpenLocation,
    PinToBar,
    KillApp,
    PastePlain,
    Transform(Transform),
    CopyText(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContextAction {
    pub id: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
    pub kind: ActionKind,
}

fn act(id: &'static str, label: &'static str, hint: &'static str, kind: ActionKind) -> ContextAction {
    ContextAction { id, label, hint, kind }
}

fn transform_meta(t: Transform) -> (&'static str, &'static str) {
    match t {
        Transform::PlainText => ("tx-plain-text", "Text"),
        Transform::TrimFlatten => ("tx-trim-flatten", "Whitespace"),
        Transform::PrettyJson => ("tx-pretty-json", "JSON"),
        Transform::ExtractUrls => ("tx-extract-urls", "URLs"),
        Transform::UpperLower => ("tx-upper-lower", "Case"),
        Transform::MinifyJson => ("tx-minify-json", "JSON"),
        Transform::DecodeJwt => ("tx-decode-jwt", "JWT"),
        Transform::Base64Decode => ("tx-base64-decode", "Base64"),
        Transform::CleanUrlTracking => ("tx-clean-url", "URL"),
        Transform::CaseCycle => ("tx-case-cycle", "Case"),
    }
}

/// Resolves the ordered contextual actions available for `target`.
pub fn actions_for(target: &ActionTarget) -> Vec<ContextAction> {
    match target {
        ActionTarget::File(_) => vec![
            act("open", "Open", "Enter", ActionKind::Open),
            act("show-in-files", "Show in Files", "Reveal", ActionKind::ShowInFiles),
            act("copy-path", "Copy path", "Clipboard", ActionKind::CopyPath),
            act("pin-to-shelf", "Pin to Shelf", "Drop shelf", ActionKind::PinToShelf),
            act("compress-zip", "Compress to ZIP", "Archive", ActionKind::CompressZip),
            act("checksums", "Copy checksums", "SHA-256 / MD5", ActionKind::Checksums),
            act("find-lockers", "Find file lockers", "Who is using this file", ActionKind::FindLockers),
        ],
        ActionTarget::Folder(_) => vec![
            act("open", "Open folder", "Enter", ActionKind::Open),
            act("open-terminal", "Open in Terminal", "Shell", ActionKind::OpenTerminal),
            act("copy-path", "Copy path", "Clipboard", ActionKind::CopyPath),
            act("compress-zip", "Compress to ZIP", "Archive", ActionKind::CompressZip),
            act("pin-to-shelf", "Pin to Shelf", "Drop shelf", ActionKind::PinToShelf),
            act("find-lockers", "Find file lockers", "Who is using this folder", ActionKind::FindLockers),
        ],
        ActionTarget::Archive(_) => vec![
            act("open", "Browse archive", "Enter", ActionKind::Open),
            act("extract-all", "Extract all", "Unpack", ActionKind::ExtractAll),
            act("show-in-files", "Show in Files", "Reveal", ActionKind::ShowInFiles),
            act("copy-path", "Copy path", "Clipboard", ActionKind::CopyPath),
            act("checksums", "Copy checksums", "SHA-256 / MD5", ActionKind::Checksums),
            act("pin-to-shelf", "Pin to Shelf", "Drop shelf", ActionKind::PinToShelf),
        ],
        ActionTarget::Image(_) => vec![
            act("open", "Open image", "Enter", ActionKind::Open),
            act("ocr-image", "Extract text (OCR)", "WinRT OCR", ActionKind::OcrImage),
            act("convert-png", "Convert to PNG", "Lossless", ActionKind::ConvertImage("png")),
            act("convert-jpg", "Convert to JPG", "Compressed", ActionKind::ConvertImage("jpg")),
            act("convert-webp", "Convert to WebP", "Modern", ActionKind::ConvertImage("webp")),
            act("strip-exif", "Strip EXIF metadata", "Privacy", ActionKind::StripExif),
            act("show-in-files", "Show in Files", "Reveal", ActionKind::ShowInFiles),
            act("copy-path", "Copy path", "Clipboard", ActionKind::CopyPath),
            act("pin-to-shelf", "Pin to Shelf", "Drop shelf", ActionKind::PinToShelf),
        ],
        ActionTarget::App(_) => vec![
            act("launch", "Launch", "Enter", ActionKind::Launch),
            act("launch-admin", "Run as administrator", "Elevated", ActionKind::LaunchAdmin),
            act("open-location", "Open file location", "Folder", ActionKind::OpenLocation),
            act("pin-to-bar", "Pin to bar", "Taskbar", ActionKind::PinToBar),
            act("copy-path", "Copy path", "Clipboard", ActionKind::CopyPath),
            act("kill-app", "End task", "Terminate", ActionKind::KillApp),
        ],
        ActionTarget::ClipText(_) => {
            let mut out = Vec::with_capacity(1 + Transform::ALL.len());
            out.push(act("paste-plain", "Paste as plain text", "Enter", ActionKind::PastePlain));
            for t in Transform::ALL {
                let (id, hint) = transform_meta(t);
                out.push(act(id, t.label(), hint, ActionKind::Transform(t)));
            }
            out
        }
        ActionTarget::ClipImage(_, _) => vec![
            act("ocr-image", "Extract text (OCR)", "WinRT OCR", ActionKind::OcrImage),
            act("open", "Open image", "Enter", ActionKind::Open),
            act("convert-png", "Convert to PNG", "Lossless", ActionKind::ConvertImage("png")),
            act("convert-jpg", "Convert to JPG", "Compressed", ActionKind::ConvertImage("jpg")),
            act("strip-exif", "Strip EXIF metadata", "Privacy", ActionKind::StripExif),
            act("show-in-files", "Show in Files", "Reveal", ActionKind::ShowInFiles),
            act("copy-path", "Copy path", "Clipboard", ActionKind::CopyPath),
            act("pin-to-shelf", "Pin to Shelf", "Drop shelf", ActionKind::PinToShelf),
        ],
        ActionTarget::Color(raw) => {
            if let Some(info) = parse_color(raw) {
                vec![
                    act("copy-hex", "Copy HEX", "Color", ActionKind::CopyText(info.hex)),
                    act("copy-rgb", "Copy RGB", "Color", ActionKind::CopyText(info.rgb)),
                    act("copy-hsl", "Copy HSL", "Color", ActionKind::CopyText(info.hsl)),
                    act("copy-oklch", "Copy OKLCH", "Color", ActionKind::CopyText(info.oklch)),
                ]
            } else {
                vec![act("copy-color", "Copy color", "Text", ActionKind::CopyText(raw.trim().to_string()))]
            }
        }
    }
}

/// Fuzzy-filters and ranks actions by `query`, preserving original order when `query` is empty.
pub fn filter_actions(actions: &[ContextAction], query: &str) -> Vec<ContextAction> {
    let q = query.trim();
    if q.is_empty() {
        return actions.to_vec();
    }
    let mut ranked: Vec<(i32, usize, &ContextAction)> = actions
        .iter()
        .enumerate()
        .filter_map(|(idx, a)| {
            let mut best = score(q, a.label);
            if let Some(s) = score(q, a.hint) {
                best = best.max(Some(s - 50));
            }
            if let Some(s) = score(q, a.id) {
                best = best.max(Some(s - 80));
            }
            let combined = format!("{} {}", a.label, a.hint);
            if let Some(s) = score(q, &combined) {
                best = best.max(Some(s - 30));
            }
            best.map(|s| (s, idx, a))
        })
        .collect();

    ranked.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    ranked.into_iter().map(|(_, _, a)| a.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn assert_unique_ids(actions: &[ContextAction]) {
        let ids: HashSet<&str> = actions.iter().map(|a| a.id).collect();
        assert_eq!(ids.len(), actions.len(), "duplicate action ids found");
    }

    #[test]
    fn resolves_actions_for_every_target_variant() {
        let file = actions_for(&ActionTarget::File(r"C:\docs\report.pdf".into()));
        assert_unique_ids(&file);
        assert!(file.iter().any(|a| a.kind == ActionKind::Open));
        assert!(file.iter().any(|a| a.kind == ActionKind::ShowInFiles));
        assert!(file.iter().any(|a| a.kind == ActionKind::CompressZip));
        assert!(file.iter().any(|a| a.kind == ActionKind::Checksums));
        assert!(file.iter().any(|a| a.kind == ActionKind::FindLockers));
        assert!(file.iter().any(|a| a.kind == ActionKind::PinToShelf));

        let folder = actions_for(&ActionTarget::Folder(r"C:\Projects".into()));
        assert_unique_ids(&folder);
        assert!(folder.iter().any(|a| a.kind == ActionKind::OpenTerminal));
        assert!(folder.iter().any(|a| a.kind == ActionKind::CompressZip));

        let archive = actions_for(&ActionTarget::Archive(r"C:\tmp\pack.zip".into()));
        assert_unique_ids(&archive);
        assert!(archive.iter().any(|a| a.kind == ActionKind::ExtractAll));
        assert!(archive.iter().any(|a| a.kind == ActionKind::Open));

        let image = actions_for(&ActionTarget::Image(r"C:\pic\shot.png".into()));
        assert_unique_ids(&image);
        assert!(image.iter().any(|a| a.kind == ActionKind::OcrImage));
        assert!(image.iter().any(|a| a.kind == ActionKind::ConvertImage("png")));
        assert!(image.iter().any(|a| a.kind == ActionKind::ConvertImage("jpg")));
        assert!(image.iter().any(|a| a.kind == ActionKind::StripExif));

        let app = actions_for(&ActionTarget::App(r"C:\Windows\notepad.exe".into()));
        assert_unique_ids(&app);
        assert!(app.iter().any(|a| a.kind == ActionKind::Launch));
        assert!(app.iter().any(|a| a.kind == ActionKind::LaunchAdmin));
        assert!(app.iter().any(|a| a.kind == ActionKind::OpenLocation));
        assert!(app.iter().any(|a| a.kind == ActionKind::PinToBar));
        assert!(app.iter().any(|a| a.kind == ActionKind::KillApp));

        let clip_text = actions_for(&ActionTarget::ClipText(7));
        assert_unique_ids(&clip_text);
        assert_eq!(clip_text[0].kind, ActionKind::PastePlain);
        for t in Transform::ALL {
            assert!(clip_text.iter().any(|a| a.kind == ActionKind::Transform(t)), "missing transform {t:?}");
        }

        let clip_img = actions_for(&ActionTarget::ClipImage(9, r"C:\stash\9.png".into()));
        assert_unique_ids(&clip_img);
        assert_eq!(clip_img[0].kind, ActionKind::OcrImage);
        assert!(clip_img.iter().any(|a| a.kind == ActionKind::StripExif));

        let color = actions_for(&ActionTarget::Color("#3b82f6".into()));
        assert_unique_ids(&color);
        assert_eq!(color.len(), 4);
        assert_eq!(color[0].kind, ActionKind::CopyText("#3b82f6".into()));
        assert_eq!(color[1].kind, ActionKind::CopyText("rgb(59, 130, 246)".into()));
        assert!(matches!(&color[2].kind, ActionKind::CopyText(s) if s.starts_with("hsl(")));
        assert!(matches!(&color[3].kind, ActionKind::CopyText(s) if s.starts_with("oklch(")));

        // Unparseable color degrades gracefully without panicking
        let fallback_color = actions_for(&ActionTarget::Color("rebeccapurple".into()));
        assert_eq!(fallback_color.len(), 1);
        assert_eq!(fallback_color[0].kind, ActionKind::CopyText("rebeccapurple".into()));
    }

    #[test]
    fn fuzzy_filters_actions_by_label_hint_and_multiword() {
        let clip_actions = actions_for(&ActionTarget::ClipText(1));
        assert_eq!(filter_actions(&clip_actions, ""), clip_actions);

        let jwt = filter_actions(&clip_actions, "jwt");
        assert_eq!(jwt.first().map(|a| &a.kind), Some(&ActionKind::Transform(Transform::DecodeJwt)));

        let url_clean = filter_actions(&clip_actions, "clean url");
        assert_eq!(url_clean.first().map(|a| &a.kind), Some(&ActionKind::Transform(Transform::CleanUrlTracking)));

        let img_actions = actions_for(&ActionTarget::Image("a.png".into()));
        let ocr = filter_actions(&img_actions, "winrt ocr");
        assert_eq!(ocr.first().map(|a| &a.kind), Some(&ActionKind::OcrImage));

        let exif = filter_actions(&img_actions, "exif");
        assert_eq!(exif.first().map(|a| &a.kind), Some(&ActionKind::StripExif));

        assert!(filter_actions(&img_actions, "zzzzz").is_empty());
    }
}
