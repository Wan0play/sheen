//! Films and sounds in a list and in a preview: what is said about them, and which of their pictures is shown when.
use crate::Picture;
use sheen_shapes::Rect;
use std::sync::Arc;

/// Pictures taken from all over a film, to look through it by moving across it.
pub const PICTURES: usize = 16;
/// How long those are kept once nobody looks at them, in seconds.
pub const KEPT: f64 = 20.0;

const FILMS: &[&str] = &["mp4", "mov", "mkv", "avi", "webm", "wmv", "m4v", "mts", "m2ts", "mxf", "mpg", "mpeg", "3gp"];
const SOUNDS: &[&str] = &["wav", "mp3", "flac", "m4a", "aac", "ogg", "opus", "wma", "aif", "aiff"];
pub fn is_film(ext: &str) -> bool {
    FILMS.contains(&ext)
}
pub fn is_sound(ext: &str) -> bool {
    SOUNDS.contains(&ext)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Film {
    pub secs: f64,
    /// 0 for a sound.
    pub w: u32,
    pub h: u32,
    pub fps: f32,
}
impl Film {
    /// Short enough for a column: `MP4 · 3:12 · 4K`.
    pub fn line(&self, ext: &str) -> String {
        let mut s = ext.to_uppercase();
        if self.secs > 0.0 {
            s += &format!(" · {}", clock(self.secs));
        }
        if self.w > 0 && self.h > 0 {
            s += &format!(" · {}", self.size());
        }
        s
    }
    /// What people call a size, or the numbers where it has no name.
    pub fn size(&self) -> String {
        match (self.w, self.h) {
            (7680, 4320) => "8K".into(),
            (3840, 2160) => "4K".into(),
            (_, 1440 | 1080 | 720) if self.w * 9 == self.h * 16 => format!("{}p", self.h),
            (w, h) => format!("{w}×{h}"),
        }
    }
    /// All of it: `3840 × 2160, 23.976 fps`.
    pub fn long(&self) -> String {
        let fps = format!("{:.3}", self.fps);
        let fps = fps.trim_end_matches('0').trim_end_matches('.');
        if self.fps > 0.0 {
            format!("{} × {}, {fps} fps", self.w, self.h)
        } else {
            format!("{} × {}", self.w, self.h)
        }
    }
}
/// `0:04`, `3:12`, `1:02:03`.
pub fn clock(secs: f64) -> String {
    let s = if secs.is_finite() { secs.max(0.0) as u64 } else { 0 };
    match (s / 3600, s / 60 % 60, s % 60) {
        (0, m, s) => format!("{m}:{s:02}"),
        (h, m, s) => format!("{h}:{m:02}:{s:02}"),
    }
}

/// The pictures out of one film, as far as they are there.
pub struct Skim {
    pub path: String,
    pub pictures: Vec<Option<Arc<Picture>>>,
    /// When it was looked at last.
    pub last: f64,
}
impl Skim {
    pub fn new(path: &str, now: f64) -> Skim {
        Skim { path: path.into(), pictures: vec![None; PICTURES], last: now }
    }
    /// The one for this place, or the nearest there is.
    pub fn near(&self, n: usize) -> Option<&Arc<Picture>> {
        (0..self.pictures.len()).filter(|i| self.pictures[*i].is_some()).min_by_key(|i| i.abs_diff(n)).and_then(|i| self.pictures[i].as_ref())
    }
}

/// What a preview wants to be played, and where.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub path: String,
    /// Where the picture goes. Nothing wide is a sound.
    pub r: Rect,
    pub on: bool,
    pub muted: bool,
    /// Go there, once.
    pub seek: Option<f64>,
    /// False while something lies on top of it.
    pub seen: bool,
}
/// And how that is going.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Playing {
    pub path: String,
    pub at: f64,
    pub len: f64,
    pub playing: bool,
    pub ready: bool,
    pub failed: bool,
    pub size: (u32, u32),
}
/// The largest box of this shape in the middle of another one.
pub fn fit(a: Rect, w: f32, h: f32) -> Rect {
    if w <= 0.0 || h <= 0.0 {
        return a;
    }
    let k = (a.w / w).min(a.h / h);
    a.center(w * k, h * k)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sheen_shapes::rect;
    #[test]
    fn a_film_in_few_words() {
        let f = |secs, w, h, fps| Film { secs, w, h, fps };
        assert_eq!(f(192.4, 3840, 2160, 23.976).line("mp4"), "MP4 · 3:12 · 4K");
        assert_eq!(f(4.0, 0, 0, 0.0).line("wav"), "WAV · 0:04");
        assert_eq!(f(3723.0, 1080, 1920, 29.97).line("mov"), "MOV · 1:02:03 · 1080×1920");
        assert_eq!(f(0.0, 2560, 1440, 0.0).line("mkv"), "MKV · 1440p");
        assert_eq!(f(0.0, 3440, 1440, 0.0).size(), "3440×1440", "1440p is something else");
        assert_eq!(f(0.0, 3840, 2160, 23.976).long(), "3840 × 2160, 23.976 fps");
        assert_eq!(f(0.0, 1920, 1080, 60.0).long(), "1920 × 1080, 60 fps");
        assert_eq!(f(0.0, 1920, 1080, 0.0).long(), "1920 × 1080");
        assert_eq!(clock(f64::NAN), "0:00");
    }
    #[test]
    fn the_nearest_picture_stands_in() {
        let mut s = Skim::new("a", 0.0);
        assert!(s.near(3).is_none());
        let p = |w| Picture::new(w, 1, vec![0; w as usize * 4]);
        s.pictures[2] = Some(p(2));
        s.pictures[9] = Some(p(9));
        assert_eq!((s.near(0).unwrap().w, s.near(5).unwrap().w, s.near(6).unwrap().w, s.near(15).unwrap().w), (2, 2, 9, 9));
    }
    #[test]
    fn a_picture_keeps_its_shape() {
        assert_eq!(fit(rect(0.0, 0.0, 200.0, 100.0), 1.0, 1.0), rect(50.0, 0.0, 100.0, 100.0));
        assert_eq!(fit(rect(0.0, 0.0, 200.0, 100.0), 0.0, 1.0), rect(0.0, 0.0, 200.0, 100.0));
    }
}
