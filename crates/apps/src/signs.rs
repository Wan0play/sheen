//! Our own icons for files: a sheet of glass, and on it what kind of thing it is, in the colour that kind has everywhere here.
use crate::space::{bucket_of, FileBucket};
use crate::ui::{g, Ui};
use crate::{rect, Color, Rect};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Film,
    Sound,
    Picture,
    /// Something an app keeps its work in.
    Project,
    Document,
    Table,
    Slides,
    Text,
    Code,
    Archive,
    Letters,
}
/// `None` for what has a face of its own, such as programs, and for what nobody here has heard of: Windows knows better then.
pub fn kind_of(ext: &str) -> Option<Kind> {
    Some(match ext {
        "drp" | "dra" | "drt" | "drb" | "prproj" | "aep" | "aepx" | "mogrt" | "fcpxml" | "veg" | "kdenlive" | "blend" | "blend1" | "uproject" | "umap" | "uasset" | "c4d" | "ma" | "mb" | "max"
        | "hip" | "hiplc" | "nk" | "spp" | "ztl" | "als" | "flp" | "rpp" | "ptx" | "logicx" | "cpr" | "aup3" | "sesx" | "sln" | "unity" | "godot" | "fig" | "xd" | "sketch" | "indd" | "psb"
        | "kra" | "xcf" | "afdesign" | "afphoto" | "clip" => Kind::Project,
        "pdf" | "doc" | "docx" | "odt" | "rtf" | "pages" | "epub" | "mobi" | "xps" => Kind::Document,
        "xls" | "xlsx" | "xlsm" | "ods" | "csv" | "tsv" | "numbers" => Kind::Table,
        "ppt" | "pptx" | "odp" | "key" => Kind::Slides,
        "txt" | "log" | "md" | "srt" | "vtt" | "ass" | "nfo" => Kind::Text,
        "ttf" | "otf" | "woff" | "woff2" | "ttc" => Kind::Letters,
        "ai" | "eps" => Kind::Picture,
        _ => match bucket_of(ext) {
            FileBucket::Video => Kind::Film,
            FileBucket::Audio => Kind::Sound,
            FileBucket::Images => Kind::Picture,
            FileBucket::Archives => Kind::Archive,
            FileBucket::Code => Kind::Code,
            FileBucket::Apps | FileBucket::Other => return None,
        },
    })
}
impl Kind {
    fn glyph(self) -> char {
        match self {
            Kind::Film => g::VIDEO,
            Kind::Sound => g::MUSIC,
            Kind::Picture => g::PICTURES,
            Kind::Project => g::LAYERS,
            Kind::Document => g::FILE_TEXT,
            Kind::Table => g::GRID,
            Kind::Slides => g::DESKTOP,
            Kind::Text => g::LINES,
            Kind::Code => g::CODE,
            Kind::Archive => g::ZIP,
            Kind::Letters => g::LETTERS,
        }
    }
    /// Hue and how much of it.
    fn hue(self) -> (f32, f32) {
        match self {
            Kind::Film => (285.0, 0.62),
            Kind::Sound => (340.0, 0.66),
            Kind::Picture => (150.0, 0.52),
            Kind::Project => (222.0, 0.72),
            Kind::Document => (212.0, 0.62),
            Kind::Table => (140.0, 0.48),
            Kind::Slides => (20.0, 0.74),
            Kind::Text | Kind::Letters => (215.0, 0.14),
            Kind::Code => (190.0, 0.60),
            Kind::Archive => (38.0, 0.72),
        }
    }
}

/// `k` is how much of it there is to see.
pub fn sheet(ui: &mut Ui, r: Rect, kind: Kind, ext: &str, k: f32) {
    let h = r.h.min(r.w) * 0.96;
    let p = r.center(h * 0.80, h);
    let q = (h * 0.14).clamp(2.5, 16.0);
    let dark = ui.p.dark;
    let (hue, sat) = kind.hue();
    let tone = |l: f32, a: f32| Color::from_hsl(hue, sat, l).alpha(a * k);
    // The sheet itself has only a breath of the colour, so that a full folder stays calm.
    let (top, low) = if dark { (Color::from_hsl(hue, sat * 0.30, 0.34), Color::from_hsl(hue, sat * 0.34, 0.22)) } else { (Color::WHITE, Color::from_hsl(hue, sat * 0.45, 0.925)) };
    ui.c.gradient(p, q, &[(0.0, top.alpha(k)), (1.0, low.alpha(k))], false);
    ui.c.stroke(p, q, 1.0, if dark { Color::WHITE.alpha(0.17 * k) } else { tone(0.40, 0.30) });
    let ink = if dark { tone(0.74, 1.0) } else { tone(0.42, 1.0) };
    let named = h >= 62.0 && (1..=5).contains(&ext.chars().count());
    let size = if h < 34.0 { h * 0.58 } else { h * 0.40 };
    let up = if named { h * 0.09 } else { 0.0 };
    ui.c.icon(kind.glyph(), p.offset(0.0, -up), size.round().max(9.0), ink);
    if named {
        ui.say_mid(&ext.to_uppercase(), rect(p.x, p.bottom() - h * 0.29, p.w, h * 0.17), (h * 0.125).clamp(9.0, 20.0), 700, ink.alpha(ink.a * 0.85));
    }
}
/// Where the app that opens a file has its mark.
pub fn mark(r: Rect) -> Rect {
    let h = r.h.min(r.w);
    let s = (h * 0.34).round();
    let p = r.center(h * 0.80, h * 0.96);
    rect(p.right() - s * 0.72, p.bottom() - s * 0.86, s, s)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_kind_is_known_by_its_name() {
        for (ext, kind) in [
            ("mp4", Kind::Film),
            ("wav", Kind::Sound),
            ("drp", Kind::Project),
            ("docx", Kind::Document),
            ("csv", Kind::Table),
            ("pptx", Kind::Slides),
            ("srt", Kind::Text),
            ("rs", Kind::Code),
            ("7z", Kind::Archive),
            ("png", Kind::Picture),
            ("ttf", Kind::Letters),
        ] {
            assert_eq!(kind_of(ext), Some(kind), "{ext}");
        }
        for ext in ["exe", "lnk", "dll", "", "whatever"] {
            assert_eq!(kind_of(ext), None, "{ext}");
        }
    }
    #[test]
    fn the_mark_stays_with_the_sheet() {
        let r = rect(10.0, 10.0, 100.0, 100.0);
        let m = mark(r);
        assert!(m.right() <= r.right() + 4.0 && m.bottom() <= r.bottom() + 4.0 && m.x > r.cx());
    }
}
