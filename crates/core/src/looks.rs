//! When to look at something that cannot say that it has changed, but leaves a mark somewhere when it does,
//! plus curated Looks Gallery theme presets.
use crate::config::{Glass, Look, MotionStyle, Theme};

/// So many looks follow a change: the mark may be there a moment before the thing itself.
const AFTER: u32 = 2;
/// And after so many turns without one there is a look anyway, in case the mark is wrong.
const ANYWAY: u32 = 40;

/// Asked once every turn, with the mark as it is now.
pub struct Looks<M> {
    mark: Option<M>,
    more: u32,
    skipped: u32,
}
impl<M> Default for Looks<M> {
    fn default() -> Self {
        Looks { mark: None, more: 0, skipped: 0 }
    }
}
impl<M: PartialEq> Looks<M> {
    /// Is it worth a look? Without a mark it always is.
    pub fn due(&mut self, mark: Option<M>) -> bool {
        if mark.is_none() || mark != self.mark {
            self.mark = mark;
            self.more = AFTER;
        } else if self.more > 0 {
            self.more -= 1;
        } else if self.skipped < ANYWAY {
            self.skipped += 1;
            return false;
        }
        self.skipped = 0;
        true
    }
    /// The last look was not the whole truth, or something is about to change.
    pub fn again(&mut self) {
        self.more = self.more.max(1);
    }
}

/// Curated one-click appearance preset for Settings -> Appearance (Looks Gallery).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LookPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub theme: Theme,
    pub glass: Glass,
    pub tint: f32,
    pub light: f32,
    pub style: MotionStyle,
    pub album_colour: bool,
    pub accent: &'static str,
}

pub const PRESETS: [LookPreset; 6] = [
    LookPreset { id: "smoked-glass", name: "Smoked Glass", theme: Theme::Dark, glass: Glass::Live, tint: 0.24, light: 0.85, style: MotionStyle::Springy, album_colour: true, accent: "" },
    LookPreset { id: "frosted-daylight", name: "Frosted Daylight", theme: Theme::Light, glass: Glass::Live, tint: 0.34, light: 0.90, style: MotionStyle::Springy, album_colour: true, accent: "" },
    LookPreset { id: "clear-liquid", name: "Clear Liquid", theme: Theme::Auto, glass: Glass::Mixed, tint: 0.12, light: 1.0, style: MotionStyle::Springy, album_colour: true, accent: "" },
    LookPreset { id: "oled-minimal", name: "OLED Minimal", theme: Theme::Dark, glass: Glass::Solid, tint: 0.92, light: 0.25, style: MotionStyle::Calm, album_colour: false, accent: "#60a5fa" },
    LookPreset {
        id: "vibrant-wallpaper",
        name: "Vibrant Wallpaper",
        theme: Theme::Auto,
        glass: Glass::Wallpaper,
        tint: 0.38,
        light: 0.80,
        style: MotionStyle::Springy,
        album_colour: true,
        accent: "",
    },
    LookPreset { id: "classic-solid", name: "Classic Solid", theme: Theme::Auto, glass: Glass::Solid, tint: 0.85, light: 0.35, style: MotionStyle::Calm, album_colour: false, accent: "windows" },
];

pub fn find_preset(id_or_name: &str) -> Option<&'static LookPreset> {
    let q = id_or_name.trim();
    PRESETS.iter().find(|p| p.id.eq_ignore_ascii_case(q) || p.name.eq_ignore_ascii_case(q))
}

pub fn apply_preset(look: &mut Look, preset: &LookPreset) {
    look.theme = preset.theme;
    look.glass = preset.glass;
    look.tint = preset.tint.clamp(0.05, 0.95);
    look.light = preset.light.clamp(0.0, 1.0);
    look.style = preset.style;
    look.album_colour = preset.album_colour;
    look.accent = preset.accent.to_string();
}

#[cfg(test)]
mod tests {
    use super::*;
    fn turns(l: &mut Looks<u32>, mark: Option<u32>, n: usize) -> usize {
        (0..n).filter(|_| l.due(mark)).count()
    }
    #[test]
    fn nothing_new_is_not_looked_at() {
        let mut l = Looks::default();
        assert!(l.due(Some(1)), "the first time there is always something to see");
        assert_eq!(turns(&mut l, Some(1), 40), AFTER as usize);
        assert!(l.due(Some(2)), "a change is seen in the same turn");
    }
    #[test]
    fn a_wrong_mark_only_delays() {
        let mut l = Looks::default();
        turns(&mut l, Some(1), 1 + AFTER as usize);
        assert_eq!(turns(&mut l, Some(1), ANYWAY as usize), 0);
        assert!(l.due(Some(1)));
        assert_eq!(turns(&mut l, Some(1), ANYWAY as usize), 0, "one look, then it is quiet again");
        assert_eq!(turns(&mut l, None, 5), 5, "no mark, no shortcut");
    }
    #[test]
    fn an_unfinished_look_is_repeated() {
        let mut l = Looks::default();
        turns(&mut l, Some(1), 10);
        for _ in 0..5 {
            l.again();
            assert!(l.due(Some(1)));
        }
        assert!(!l.due(Some(1)));
    }
    #[test]
    fn curated_look_presets_apply_cleanly() {
        assert_eq!(PRESETS.len(), 6);
        let mut look = Look::default();
        let oled = find_preset("OLED Minimal").unwrap();
        apply_preset(&mut look, oled);
        assert_eq!(look.theme, Theme::Dark);
        assert_eq!(look.glass, Glass::Solid);
        assert!(!look.album_colour);
        assert_eq!(look.accent, "#60a5fa");
        assert!(find_preset("smoked-glass").is_some());
        assert!(find_preset("frosted-daylight").is_some());
        assert!(find_preset("clear-liquid").is_some());
        assert!(find_preset("vibrant-wallpaper").is_some());
        assert!(find_preset("classic-solid").is_some());

        // Efficiency-first invariant: applying any curated preset keeps heavy GPU flags opt-in (false)
        // and preserves default odometer, adaptive_motion, and WCAG crossfade reduced mode.
        for preset in PRESETS {
            let mut l = Look::default();
            apply_preset(&mut l, &preset);
            assert!(!l.liquid_refraction, "{} must not enable liquid_refraction by default", preset.id);
            assert!(!l.blur_bridge, "{} must not enable blur_bridge by default", preset.id);
            assert!(l.odometer, "{} keeps odometer enabled by default", preset.id);
            assert!(l.adaptive_motion, "{} keeps adaptive_motion enabled by default", preset.id);
            assert!(!l.instant_reduced, "{} keeps WCAG crossfade reduced mode by default", preset.id);
        }
    }
}
