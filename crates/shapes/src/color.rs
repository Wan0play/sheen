//! Colours: the accent taken from the wallpaper and the palettes built from it.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Oklab {
    pub l: f32,
    pub a: f32,
    pub b: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Oklch {
    pub l: f32,
    pub c: f32,
    pub h: f32,
}

#[inline]
pub fn srgb_to_linear(c: f32) -> f32 {
    let c = clamp01(c);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
pub fn linear_to_srgb(c: f32) -> f32 {
    let c = clamp01(c);
    if c <= 0.0031308 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

#[inline]
fn oklab_to_linear_srgb(lab: Oklab) -> (f32, f32, f32) {
    let (ll, la, lb) = (lab.l as f64, lab.a as f64, lab.b as f64);
    let l_ = ll + 0.3963377774 * la + 0.2158037573 * lb;
    let m_ = ll - 0.1055613458 * la - 0.0638541728 * lb;
    let s_ = ll - 0.0894841775 * la - 1.2914855480 * lb;
    let l = l_ * l_ * l_;
    let m = m_ * m_ * m_;
    let s = s_ * s_ * s_;
    (
        (4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s) as f32,
        (-1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s) as f32,
        (-0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s) as f32,
    )
}

#[inline]
fn in_srgb_gamut(r: f32, g: f32, b: f32) -> bool {
    const EPS: f32 = 1e-4;
    (-EPS..=1.0 + EPS).contains(&r) && (-EPS..=1.0 + EPS).contains(&g) && (-EPS..=1.0 + EPS).contains(&b)
}

pub const fn rgb(hex: u32) -> Color {
    Color { r: ((hex >> 16) & 255) as f32 / 255.0, g: ((hex >> 8) & 255) as f32 / 255.0, b: (hex & 255) as f32 / 255.0, a: 1.0 }
}

impl Color {
    pub const WHITE: Color = rgb(0xffffff);
    pub const BLACK: Color = rgb(0);
    pub const fn alpha(self, a: f32) -> Color {
        Color { a, ..self }
    }
    pub fn mix(self, o: Color, t: f32) -> Color {
        self.mix_oklab(o, t)
    }
    pub fn to_oklab(self) -> Oklab {
        let lr = srgb_to_linear(self.r) as f64;
        let lg = srgb_to_linear(self.g) as f64;
        let lb = srgb_to_linear(self.b) as f64;
        let l = (0.4122214708 * lr + 0.5363325363 * lg + 0.0514459929 * lb).cbrt();
        let m = (0.2119034982 * lr + 0.6806995451 * lg + 0.1073969566 * lb).cbrt();
        let s = (0.0883024619 * lr + 0.2817188376 * lg + 0.6299787005 * lb).cbrt();
        Oklab {
            l: (0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s) as f32,
            a: (1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s) as f32,
            b: (0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s) as f32,
        }
    }
    pub fn from_oklab(lab: Oklab) -> Color {
        if !lab.l.is_finite() || !lab.a.is_finite() || !lab.b.is_finite() {
            return Color::BLACK;
        }
        let l = lab.l.clamp(0.0, 1.0);
        let (mut r, mut g, mut b) = oklab_to_linear_srgb(Oklab { l, ..lab });
        if !in_srgb_gamut(r, g, b) {
            // Preserve lightness and hue by scaling chroma inward to the sRGB gamut boundary.
            let mut lo = 0.0f32;
            let mut hi = 1.0f32;
            for _ in 0..14 {
                let mid = 0.5 * (lo + hi);
                let (tr, tg, tb) = oklab_to_linear_srgb(Oklab { l, a: lab.a * mid, b: lab.b * mid });
                if in_srgb_gamut(tr, tg, tb) {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            (r, g, b) = oklab_to_linear_srgb(Oklab { l, a: lab.a * lo, b: lab.b * lo });
        }
        Color { r: linear_to_srgb(r), g: linear_to_srgb(g), b: linear_to_srgb(b), a: 1.0 }
    }
    pub fn to_oklch(self) -> Oklch {
        let lab = self.to_oklab();
        let c = lab.a.hypot(lab.b);
        let h = if c < 1e-6 { 0.0 } else { lab.b.atan2(lab.a).to_degrees().rem_euclid(360.0) };
        Oklch { l: lab.l, c, h }
    }
    pub fn from_oklch(lch: Oklch) -> Color {
        if !lch.l.is_finite() || !lch.c.is_finite() || !lch.h.is_finite() {
            return Color::BLACK;
        }
        let rad = lch.h.to_radians();
        let c = lch.c.max(0.0);
        Self::from_oklab(Oklab { l: lch.l, a: c * rad.cos(), b: c * rad.sin() })
    }
    pub fn mix_oklab(self, o: Color, t: f32) -> Color {
        let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
        let a = self.to_oklab();
        let b = o.to_oklab();
        let m = |x: f32, y: f32| x + (y - x) * t;
        Self::from_oklab(Oklab { l: m(a.l, b.l), a: m(a.a, b.a), b: m(a.b, b.b) }).alpha(m(self.a, o.a))
    }
    pub fn luminance(self) -> f32 {
        0.2126 * srgb_to_linear(self.r) + 0.7152 * srgb_to_linear(self.g) + 0.0722 * srgb_to_linear(self.b)
    }
    pub fn contrast(self, o: Color) -> f32 {
        let (a, b) = (self.luminance(), o.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
    /// Adjust OKLCH lightness (preserving hue and chroma as far as sRGB gamut permits)
    /// until `|apca_lc(result, bg)| >= min_abs_lc`.
    /// For translucent colors whose alpha alone caps contrast, alpha is raised minimally only
    /// after lightness reaches its bound.
    pub fn ensure_apca(self, bg: Color, min_abs_lc: f32) -> Color {
        if !min_abs_lc.is_finite() || min_abs_lc <= 0.0 {
            return self;
        }
        let target = min_abs_lc.min(108.0);
        if apca_lc(self, bg).abs() >= target {
            return self;
        }
        let alpha = clamp01(self.a);
        let lch = self.to_oklch();
        let bg_l = bg.to_oklch().l;

        let make = |l: f32, a: f32| Color::from_oklch(Oklch { l, c: lch.c, h: lch.h }).alpha(a);
        let solve_dir = |lighter: bool| -> (Color, f32, bool) {
            let end_l = if lighter { 1.0 } else { 0.0 };
            let extreme = make(end_l, alpha);
            let extreme_lc = apca_lc(extreme, bg).abs();
            if extreme_lc >= target {
                let mut lo = lch.l;
                let mut hi = end_l;
                for _ in 0..20 {
                    let mid = 0.5 * (lo + hi);
                    if apca_lc(make(mid, alpha), bg).abs() >= target {
                        hi = mid;
                    } else {
                        lo = mid;
                    }
                }
                let best = make(hi, alpha);
                return (best, apca_lc(best, bg).abs(), true);
            }
            if alpha < 1.0 {
                let opaque = make(end_l, 1.0);
                let opaque_lc = apca_lc(opaque, bg).abs();
                if opaque_lc >= target {
                    let mut lo = alpha;
                    let mut hi = 1.0;
                    for _ in 0..18 {
                        let mid = 0.5 * (lo + hi);
                        if apca_lc(make(end_l, mid), bg).abs() >= target {
                            hi = mid;
                        } else {
                            lo = mid;
                        }
                    }
                    let best = make(end_l, hi);
                    return (best, apca_lc(best, bg).abs(), true);
                }
                return (opaque, opaque_lc, false);
            }
            (extreme, extreme_lc, false)
        };

        let prefer_lighter = if (lch.l - bg_l).abs() > 1e-3 { lch.l > bg_l } else { apca_lc(make(1.0, 1.0), bg).abs() >= apca_lc(make(0.0, 1.0), bg).abs() };

        let first = solve_dir(prefer_lighter);
        if first.2 {
            return first.0;
        }
        let second = solve_dir(!prefer_lighter);
        if second.2 || second.1 > first.1 {
            second.0
        } else {
            first.0
        }
    }
    pub fn hsl(self) -> (f32, f32, f32) {
        let (mx, mn) = (self.r.max(self.g).max(self.b), self.r.min(self.g).min(self.b));
        let (l, d) = ((mx + mn) / 2.0, mx - mn);
        if d < 1e-5 {
            return (0.0, 0.0, l);
        }
        let s = d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-5);
        let h = if mx == self.r {
            ((self.g - self.b) / d).rem_euclid(6.0)
        } else if mx == self.g {
            (self.b - self.r) / d + 2.0
        } else {
            (self.r - self.g) / d + 4.0
        };
        (h * 60.0, s.min(1.0), l)
    }
    pub fn from_hsl(h: f32, s: f32, l: f32) -> Color {
        let h = if h.is_finite() { h.rem_euclid(360.0) } else { 0.0 };
        let s = clamp01(s);
        let l = clamp01(l);
        let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
        let hp = h / 60.0;
        let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
        let (r, g, b) = match hp as u32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let m = l - c / 2.0;
        Color { r: r + m, g: g + m, b: b + m, a: 1.0 }
    }
    pub fn hex(self) -> String {
        let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        format!("#{:02x}{:02x}{:02x}", q(self.r), q(self.g), q(self.b))
    }
    pub fn parse(s: &str) -> Option<Color> {
        let h = s.trim().trim_start_matches('#');
        (h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit())).then(|| u32::from_str_radix(h, 16).ok()).flatten().map(rgb)
    }
}

#[inline]
fn clamp01(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[inline]
fn composite_srgb(fg: Color, bg: Color) -> Color {
    let a = clamp01(fg.a);
    let inv = 1.0 - a;
    Color {
        r: (clamp01(fg.r) * a + clamp01(bg.r) * inv).clamp(0.0, 1.0),
        g: (clamp01(fg.g) * a + clamp01(bg.g) * inv).clamp(0.0, 1.0),
        b: (clamp01(fg.b) * a + clamp01(bg.b) * inv).clamp(0.0, 1.0),
        a: 1.0,
    }
}

/// Soft off-white luminance ceiling for dark-mode body text (`#EEF2F6`) to prevent OLED/LCD halation.
pub const HALATION_CAP: Color = rgb(0xeef2f6);

/// APCA (SAPC 0.0.98G-4g) perceptual lightness contrast `Lc` in approximately `[-108, +106]`.
///
/// Positive `Lc` indicates dark text on a lighter background; negative `Lc` indicates light text
/// on a darker background. Translucent `text` (`text.a < 1.0`) is alpha-composited over `bg`.
pub fn apca_lc(text: Color, bg: Color) -> f32 {
    const MAIN_TRC: f32 = 2.4;
    const S_RCO: f32 = 0.2126729;
    const S_GCO: f32 = 0.7151522;
    const S_BCO: f32 = 0.0721750;
    const BLK_THRS: f32 = 0.022;
    const BLK_CLMP: f32 = 1.414;
    const DELTA_Y_MIN: f32 = 0.0005;
    const NORM_BG: f32 = 0.56;
    const NORM_TXT: f32 = 0.57;
    const REV_BG: f32 = 0.65;
    const REV_TXT: f32 = 0.62;
    const SCALE_BOW: f32 = 1.14;
    const SCALE_WOB: f32 = 1.14;
    const LO_CLIP: f32 = 0.1;
    const LO_OFFSET: f32 = 0.027;

    let bg_rgb = Color { r: clamp01(bg.r), g: clamp01(bg.g), b: clamp01(bg.b), a: 1.0 };
    let txt_rgb = if text.a < 1.0 { composite_srgb(text, bg_rgb) } else { Color { r: clamp01(text.r), g: clamp01(text.g), b: clamp01(text.b), a: 1.0 } };

    let y = |c: Color| {
        let raw = S_RCO * c.r.powf(MAIN_TRC) + S_GCO * c.g.powf(MAIN_TRC) + S_BCO * c.b.powf(MAIN_TRC);
        if raw > BLK_THRS {
            raw
        } else {
            raw + (BLK_THRS - raw).powf(BLK_CLMP)
        }
    };

    let y_txt = y(txt_rgb);
    let y_bg = y(bg_rgb);
    if (y_bg - y_txt).abs() < DELTA_Y_MIN {
        return 0.0;
    }
    if y_bg > y_txt {
        let sapc = (y_bg.powf(NORM_BG) - y_txt.powf(NORM_TXT)) * SCALE_BOW;
        if sapc < LO_CLIP {
            0.0
        } else {
            (sapc - LO_OFFSET) * 100.0
        }
    } else {
        let sapc = (y_bg.powf(REV_BG) - y_txt.powf(REV_TXT)) * SCALE_WOB;
        if sapc > -LO_CLIP {
            0.0
        } else {
            (sapc + LO_OFFSET) * 100.0
        }
    }
}

/// The hue covering the most of an image, weighted towards colours that read as colours in OKLCH.
/// `None` for a grey image.
pub fn accent(rgba: &[u8]) -> Option<Color> {
    let mut w = [0f32; 36];
    let mut sum = [(0f32, 0f32, 0f32); 36];
    let mut n = 0f32;
    for p in rgba.as_chunks::<4>().0.iter().filter(|p| p[3] > 128) {
        let c = Color { r: p[0] as f32 / 255.0, g: p[1] as f32 / 255.0, b: p[2] as f32 / 255.0, a: 1.0 };
        let lab = c.to_oklab();
        let chroma = lab.a.hypot(lab.b);
        n += 1.0;
        let k = chroma * (1.0 - (2.0 * lab.l - 1.0).abs()).powf(0.6);
        if k < 0.025 {
            continue;
        }
        let h = lab.b.atan2(lab.a).to_degrees().rem_euclid(360.0);
        let i = (h / 10.0) as usize % 36;
        w[i] += k;
        sum[i].0 += lab.l * k;
        sum[i].1 += lab.a * k;
        sum[i].2 += lab.b * k;
    }
    let smooth = |i: usize| w[i] + 0.6 * (w[(i + 1) % 36] + w[(i + 35) % 36]);
    let i = (0..36).filter(|&i| w[i] > 0.0).max_by(|&a, &b| smooth(a).total_cmp(&smooth(b)))?;
    if w[i] < n * 0.002 {
        return None;
    }
    let c = Color::from_oklab(Oklab { l: sum[i].0 / w[i], a: sum[i].1 / w[i], b: sum[i].2 / w[i] });
    Some(vivid(c))
}

/// Same perceptual hue, tuned in OKLCH so blues/violets stay rich and yellows stay crisp.
pub fn vivid(c: Color) -> Color {
    let lch = c.to_oklch();
    if lch.c < 0.015 {
        return readable(c);
    }
    // Yellow/warm-lime hues peak naturally at higher perceptual lightness without washing out.
    let yellow_band = ((lch.h - 95.0).abs() / 40.0).min(1.0);
    let target_l = lch.l.clamp(0.67 + 0.11 * (1.0 - yellow_band), 0.78 + 0.06 * (1.0 - yellow_band));
    let target_c = lch.c.clamp(0.14, 0.24);
    readable(Color::from_oklch(Oklch { l: target_l, c: target_c, h: lch.h }))
}
/// Same colour, only perceptually lighter in OKLCH where it would be lost on dark glass. A grey one stays grey.
pub fn readable(out: Color) -> Color {
    let bg = rgb(0x131318);
    if out.contrast(bg) >= 5.0 {
        return out;
    }
    let mut lch = out.to_oklch();
    let mut best = out;
    for _ in 0..30 {
        if best.contrast(bg) >= 5.0 {
            break;
        }
        lch.l = (lch.l + 0.035).min(0.99);
        best = Color::from_oklch(lch);
    }
    best
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    pub text: Color,
    pub dim: Color,
    pub faint: Color,
    pub card: Color,
    /// Buttons and the empty part of sliders, rings and switches.
    pub track: Color,
    /// What fields and pickers sit in, and what lies on top there: the chosen item.
    pub well: Color,
    pub raised: Color,
    /// Under the pointer.
    pub glow: Color,
    pub line: Color,
    pub accent: Color,
    pub on_accent: Color,
    /// Glass tint, top and bottom.
    pub tint: (Color, Color),
    /// The opaque fallback when Windows' transparency effects are off.
    pub solid: Color,
    pub rim: Color,
    /// How strongly the light at the pointer plays on the glass, 0–1.
    pub lit: f32,
    pub good: Color,
    pub warn: Color,
    pub bad: Color,
    /// The colours are those of a contrast theme of Windows. Nothing may soften them.
    pub contrast: bool,
}

impl Palette {
    pub fn lit(mut self, how: f32) -> Self {
        self.lit = if how.is_finite() { how.clamp(0.0, 1.0) } else { 0.0 };
        self
    }
    /// The cut edge of the glass at rest, from top to bottom: the sky in the upper edge, the ground in the lower one.
    pub fn edge(&self) -> [(f32, Color); 4] {
        let w = Color::WHITE;
        if self.contrast {
            [(0.0, self.rim), (0.30, self.rim), (0.72, self.rim), (1.0, self.rim)]
        } else if self.dark {
            [(0.0, w.alpha(0.44)), (0.30, w.alpha(0.15)), (0.72, w.alpha(0.07)), (1.0, w.alpha(0.22))]
        } else {
            [(0.0, w.alpha(0.95)), (0.30, w.alpha(0.70)), (0.72, w.alpha(0.45)), (1.0, w.alpha(0.75))]
        }
    }
    /// What the glass makes of the light behind it: `most`, `bend` and `least` of `most * x ^ bend + least`.
    pub fn curve(&self) -> (f32, f32, f32) {
        if self.dark {
            (0.50, 0.66, 0.03)
        } else {
            (0.50, 1.0, 0.50)
        }
    }
    pub fn through(&self, x: f32) -> f32 {
        let (most, bend, least) = self.curve();
        most * clamp01(x).powf(bend) + least
    }
    /// The light at the pointer: white, with a breath of the accent.
    pub fn spark(&self) -> Color {
        Color::WHITE.mix_oklab(self.accent.alpha(1.0), 0.14)
    }
    /// The colours somebody chose in Windows because they can tell them apart: what is written on, what is written, what
    /// marks the chosen thing, and what is written on that.
    pub fn of_contrast([back, text, pick, on_pick]: [Color; 4]) -> Self {
        let dark = back.luminance() < 0.25;
        Self {
            dark,
            text,
            dim: text,
            faint: text,
            card: text.alpha(0.07),
            track: text.alpha(0.24),
            well: text.alpha(0.07),
            raised: text.alpha(0.26),
            glow: text.alpha(0.16),
            line: text.alpha(0.70),
            accent: pick,
            on_accent: on_pick,
            tint: (back, back),
            solid: back,
            rim: text,
            contrast: true,
            ..Self::new(dark, pick, 0.95)
        }
    }
    pub fn new(dark: bool, accent: Color, strength: f32) -> Self {
        let lch = accent.to_oklch();
        let h = lch.h;
        let tint_c = if lch.c < 0.015 { 0.0 } else { 1.0 };
        let strength = if strength.is_finite() { strength.clamp(0.05, 0.95) } else { 0.5 };
        let on_accent = if accent.contrast(rgb(0x101014)) >= accent.contrast(Color::WHITE) { rgb(0x101014) } else { Color::WHITE };
        if dark {
            let base = Color::from_oklch(Oklch { l: 0.155, c: 0.018 * tint_c, h });
            let deep = Color::from_oklch(Oklch { l: 0.120, c: 0.022 * tint_c, h });
            let solid = Color::from_oklch(Oklch { l: 0.170, c: 0.012 * tint_c, h });
            Self {
                dark,
                text: rgb(0xf6f6f8),
                dim: Color::WHITE.alpha(0.66),
                faint: Color::WHITE.alpha(0.42),
                card: Color::WHITE.alpha(0.065),
                track: Color::WHITE.alpha(0.12),
                well: Color::WHITE.alpha(0.065),
                raised: Color::WHITE.alpha(0.17),
                glow: Color::WHITE.alpha(0.065),
                line: Color::WHITE.alpha(0.09),
                accent,
                on_accent,
                tint: (base.alpha(strength), deep.alpha((strength + 0.08).min(0.97))),
                solid,
                rim: Color::WHITE.alpha(0.16),
                lit: 0.0,
                good: rgb(0x4ade80),
                warn: rgb(0xfbbf24),
                bad: rgb(0xf87171),
                contrast: false,
            }
        } else {
            // White glass needs more body than black, or a dark wallpaper makes it look dirty.
            let strength = 1.0 - (1.0 - strength) * 0.62;
            let base = Color::from_oklch(Oklch { l: 0.975, c: 0.014 * tint_c, h });
            let deep = Color::from_oklch(Oklch { l: 0.935, c: 0.022 * tint_c, h });
            let solid = Color::from_oklch(Oklch { l: 0.955, c: 0.010 * tint_c, h });
            let mut lch_acc = accent.to_oklch();
            let mut accent = accent;
            for _ in 0..24 {
                if accent.contrast(Color::WHITE) >= 4.5 {
                    break;
                }
                lch_acc.l = (lch_acc.l - 0.035).max(0.24);
                accent = Color::from_oklch(lch_acc);
            }
            Self {
                dark,
                text: rgb(0x16161a),
                dim: Color::BLACK.alpha(0.62),
                faint: Color::BLACK.alpha(0.44),
                card: Color::WHITE.alpha(0.46),
                track: Color::BLACK.alpha(0.08),
                well: Color::BLACK.alpha(0.055),
                raised: Color::WHITE.alpha(0.88),
                glow: Color::BLACK.alpha(0.045),
                line: Color::BLACK.alpha(0.08),
                accent,
                on_accent: Color::WHITE,
                tint: (base.alpha(strength), deep.alpha((strength + 0.06).min(0.97))),
                solid,
                rim: Color::WHITE.alpha(0.7),
                lit: 0.0,
                good: rgb(0x16a34a),
                warn: rgb(0xb45309),
                bad: rgb(0xdc2626),
                contrast: false,
            }
        }
    }

    /// Adapt foreground contrast tokens, surfaces, and scrim opacity floor for the relative
    /// luminance (`0.0..=1.0`) of the backdrop currently sitting behind the glass.
    ///
    /// - Dark mode caps primary text luminance at soft off-white (`#EEF2F6`) to avoid halation
    ///   while keeping body text `|Lc| >= 75` and secondary `dim` text `|Lc| >= 60`, boosting
    ///   scrim opacity when bright windows or wallpapers appear behind the glass.
    /// - Light mode boosts scrim opacity over dark backdrops to keep body `Lc >= 75` and `dim`
    ///   `Lc >= 60`, and subtly strengthens card/track separation over bright white backdrops.
    pub fn for_backdrop_luminance(self, bg_luma: f32) -> Palette {
        if self.contrast {
            return self;
        }
        let bg_luma = if bg_luma.is_finite() {
            bg_luma.clamp(0.0, 1.0)
        } else if self.dark {
            0.1
        } else {
            0.9
        };
        let bg_v = linear_to_srgb(bg_luma);
        let bg = Color { r: bg_v, g: bg_v, b: bg_v, a: 1.0 };

        let worst_surface = |fg: Color, tint: (Color, Color)| -> (f32, Color) {
            let candidates = [composite_srgb(tint.0, bg), composite_srgb(tint.1, bg), bg.mix_oklab(tint.0.alpha(1.0), clamp01(tint.0.a)), bg.mix_oklab(tint.1.alpha(1.0), clamp01(tint.1.a))];
            let mut min_lc = f32::INFINITY;
            let mut worst_bg = candidates[0];
            for seen in candidates {
                let lc = apca_lc(fg, seen).abs();
                if lc < min_lc {
                    min_lc = lc;
                    worst_bg = seen;
                }
            }
            (min_lc, worst_bg)
        };

        let a0_base = clamp01(self.tint.0.a).clamp(0.05, 0.95);
        let a1_base = clamp01(self.tint.1.a).clamp(0.05, 0.95);
        let tint_with = |boost: f32| -> (Color, Color) {
            let a0 = (a0_base + boost).clamp(0.05, 0.95);
            let a1 = (a1_base + boost).max(a0).clamp(0.05, 0.95);
            (self.tint.0.alpha(a0), self.tint.1.alpha(a1))
        };

        let solve_scrim = |body_ref: Color, dim_ref: Color| -> (Color, Color) {
            let ok = |boost: f32| {
                let t = tint_with(boost);
                worst_surface(body_ref, t).0 >= 76.0 && worst_surface(dim_ref, t).0 >= 61.0
            };
            if ok(0.0) {
                return tint_with(0.0);
            }
            let max_boost = (0.95 - a0_base).max(0.0);
            if !ok(max_boost) {
                return tint_with(max_boost);
            }
            let mut lo = 0.0f32;
            let mut hi = max_boost;
            for _ in 0..18 {
                let mid = 0.5 * (lo + hi);
                if ok(mid) {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            tint_with(hi)
        };

        let lift_alpha = |base: Color, tint: (Color, Color), target_lc: f32, max_a: f32| -> Color {
            let min_a = clamp01(base.a);
            let max_a = max_a.clamp(min_a, 1.0);
            if worst_surface(base.alpha(min_a), tint).0 >= target_lc {
                return base.alpha(min_a);
            }
            if worst_surface(base.alpha(max_a), tint).0 < target_lc {
                return base.alpha(max_a);
            }
            let mut lo = min_a;
            let mut hi = max_a;
            for _ in 0..16 {
                let mid = 0.5 * (lo + hi);
                if worst_surface(base.alpha(mid), tint).0 >= target_lc {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            base.alpha(hi)
        };

        if self.dark {
            let cap_luma = HALATION_CAP.luminance();
            let cap_l = HALATION_CAP.to_oklch().l;
            let mut text = if self.text.to_oklch().c < 0.015 && self.text.luminance() >= cap_luma {
                HALATION_CAP
            } else if self.text.luminance() > cap_luma {
                let lch = self.text.to_oklch();
                Color::from_oklch(Oklch { l: lch.l.min(cap_l), ..lch }).alpha(self.text.a)
            } else {
                self.text
            };

            let dim_base = if self.dim.to_oklch().c < 0.015 { HALATION_CAP.alpha(self.dim.a) } else { self.dim };
            let tint = solve_scrim(text, dim_base.alpha(clamp01(dim_base.a).clamp(0.76, 0.86)));

            let (body_lc, worst_bg) = worst_surface(text, tint);
            if body_lc < 75.0 {
                text = text.ensure_apca(worst_bg, 75.0);
                if text.luminance() > cap_luma {
                    let lch = text.to_oklch();
                    text = Color::from_oklch(Oklch { l: lch.l.min(cap_l), ..lch }).alpha(text.a);
                }
            }

            let dim = lift_alpha(dim_base, tint, 60.5, 0.88);
            let faint_base = if self.faint.to_oklch().c < 0.015 { HALATION_CAP.alpha(self.faint.a) } else { self.faint };
            let faint_cap = (dim.a - 0.10).max(faint_base.a).clamp(0.20, 0.76);
            let faint = lift_alpha(faint_base, tint, 40.0, faint_cap);

            let bright = ((bg_luma - 0.35) / 0.65).clamp(0.0, 1.0);
            let card = self.card.alpha((self.card.a + 0.045 * bright).clamp(0.04, 0.16));
            let track = self.track.alpha((self.track.a + 0.06 * bright).clamp(0.08, 0.24));
            let line = self.line.alpha((self.line.a + 0.04 * bright).clamp(0.06, 0.18));

            Palette { text, dim, faint, card, track, line, tint, ..self }
        } else {
            let tint = solve_scrim(self.text, self.dim.alpha(clamp01(self.dim.a).clamp(0.74, 0.86)));
            let (body_lc, worst_bg) = worst_surface(self.text, tint);
            let text = if body_lc < 75.0 { self.text.ensure_apca(worst_bg, 75.0) } else { self.text };

            let dim = lift_alpha(self.dim, tint, 60.5, 0.88);
            let faint_cap = (dim.a - 0.10).max(self.faint.a).clamp(0.20, 0.74);
            let faint = lift_alpha(self.faint, tint, 40.0, faint_cap);

            let whiteout = ((bg_luma - 0.60) / 0.40).clamp(0.0, 1.0);
            let dark_behind = ((0.40 - bg_luma) / 0.40).clamp(0.0, 1.0);
            let card = if whiteout > 0.0 {
                self.card.mix_oklab(rgb(0xe8edf3).alpha((self.card.a + 0.16 * whiteout).min(0.72)), whiteout * 0.75)
            } else {
                self.card.alpha((self.card.a + 0.16 * dark_behind).clamp(0.30, 0.76))
            };
            let track = self.track.alpha((self.track.a + 0.06 * whiteout + 0.03 * dark_behind).clamp(0.06, 0.22));
            let line = self.line.alpha((self.line.a + 0.05 * whiteout + 0.03 * dark_behind).clamp(0.06, 0.20));

            Palette { text, dim, faint, card, track, line, tint, ..self }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_contrast_theme_keeps_its_colours() {
        // The four that come with Windows 11.
        for theme in [[0x202020, 0xffffff, 0x8ee3f0, 0x263b50], [0xfffaef, 0x3d3d3d, 0x903909, 0xfff5e3], [0x000000, 0xffffff, 0xd6b4fd, 0x2b2b2b], [0x2d3236, 0xffffff, 0xabcfe2, 0x212d3b]] {
            let p = Palette::of_contrast(theme.map(rgb));
            assert_eq!((p.text, p.dim, p.faint, p.solid, p.tint.0), (rgb(theme[1]), rgb(theme[1]), rgb(theme[1]), rgb(theme[0]), rgb(theme[0])));
            assert_eq!(p.dark, theme[0] != 0xfffaef);
            assert_eq!(p.for_backdrop_luminance(1.0), p, "nothing softens them");
            assert!(p.text.contrast(p.solid) >= 7.0 && p.on_accent.contrast(p.accent) >= 4.5, "{theme:06x?}");
            assert!(p.edge().iter().all(|(_, c)| *c == p.text));
        }
    }
    #[test]
    fn hsl_round_trip() {
        for c in [0x336699, 0xffcc00, 0x10ff80, 0x7f7f7f, 0xd76689] {
            let (h, s, l) = rgb(c).hsl();
            assert_eq!(Color::from_hsl(h, s, l).hex(), rgb(c).hex());
        }
    }
    #[test]
    fn oklab_and_oklch_round_trip() {
        for hex in [0x000000, 0xffffff, 0x3b82f6, 0x8b5cf6, 0xfacc15, 0x10b981, 0xef4444, 0x7f7f7f] {
            let c = rgb(hex);
            let lab = c.to_oklab();
            let rt = Color::from_oklab(lab);
            assert!((c.r - rt.r).abs() < 1e-3 && (c.g - rt.g).abs() < 1e-3 && (c.b - rt.b).abs() < 1e-3, "{hex:06x}: {c:?} vs {rt:?}");
            let lch = c.to_oklch();
            let rt2 = Color::from_oklch(lch);
            assert!((c.r - rt2.r).abs() < 1e-3 && (c.g - rt2.g).abs() < 1e-3 && (c.b - rt2.b).abs() < 1e-3, "{hex:06x}: {c:?} vs {rt2:?}");
        }
        let m = rgb(0x3b82f6).mix_oklab(rgb(0xfacc15), 0.5);
        assert!(m.to_oklch().l > 0.65 && m.r.is_finite());
    }
    #[test]
    fn vivid_keeps_blues_rich_and_yellows_crisp() {
        let blue = vivid(rgb(0x2563eb));
        let violet = vivid(rgb(0x7c3aed));
        let yellow = vivid(rgb(0xfacc15));
        assert!(blue.to_oklch().c >= 0.12 && blue.contrast(rgb(0x131318)) >= 5.0);
        assert!(violet.to_oklch().c >= 0.12 && violet.contrast(rgb(0x131318)) >= 5.0);
        assert!(yellow.to_oklch().c >= 0.12 && yellow.to_oklch().l >= 0.72);
    }
    #[test]
    fn a_dull_colour_becomes_readable_and_keeps_its_hue() {
        let c = readable(rgb(0x7b797d));
        assert!(c.contrast(rgb(0x131318)) >= 5.0);
        assert!(c.hsl().1 < 0.1, "grey stays grey");
        assert_eq!(readable(Color::WHITE), Color::WHITE);
        assert!(readable(Color::BLACK).contrast(rgb(0x131318)) >= 5.0);
        let light_white_accent = Palette::new(false, Color::WHITE, 0.5);
        assert!(light_white_accent.accent.contrast(Color::WHITE) >= 4.5);
    }
    #[test]
    fn accent_follows_the_image() {
        let img = |hex: u32, n: usize| [(hex >> 16) as u8, (hex >> 8) as u8, hex as u8, 255].repeat(n);
        let mut px = img(0x808080, 600);
        px.extend(img(0xd05070, 300));
        px.extend(img(0x3060c0, 100));
        let (h, ..) = accent(&px).unwrap().hsl();
        assert!(!(20.0..=330.0).contains(&h), "{h}");
        assert_eq!(accent(&img(0x404040, 100)), None);
        assert_eq!(accent(&[]), None);
    }
    #[test]
    fn light_stays_within_its_bounds() {
        for (dark, lit) in [(true, 0.5), (true, 7.0), (false, 1.0), (true, f32::NAN)] {
            let p = Palette::new(dark, rgb(0x2ee6d6), 0.2).lit(lit);
            assert!((0.0..=1.0).contains(&p.lit));
            for (at, c) in p.edge().into_iter().chain([(0.0, p.spark())]) {
                assert!((0.0..=1.0).contains(&at) && [c.r, c.g, c.b, c.a].iter().all(|v| (0.0..=1.0).contains(v)), "{at} {c:?}");
            }
        }
    }
    #[test]
    fn text_is_readable_on_clear_glass() {
        // Whatever is behind it, a white page included.
        for h in (0..360).step_by(15) {
            let accent = vivid(Color::from_hsl(h as f32, 0.9, 0.4));
            for (dark, tint) in [(true, 0.2), (false, 0.5)] {
                let p = Palette::new(dark, accent, tint);
                for behind in [0.0, 0.2, 0.5, 0.8, 1.0] {
                    let v = p.through(behind);
                    for t in [p.tint.0, p.tint.1] {
                        let seen = Color { r: v, g: v, b: v, a: 1.0 }.mix(t.alpha(1.0), t.a);
                        assert!(p.text.contrast(seen) > 4.5, "dark {dark} hue {h} over {behind}: {}", p.text.contrast(seen));
                    }
                }
            }
        }
    }
    #[test]
    fn text_is_readable_on_every_accent() {
        for h in (0..360).step_by(15) {
            for dark in [true, false] {
                let p = Palette::new(dark, vivid(Color::from_hsl(h as f32, 0.9, 0.4)), 0.7);
                assert!(p.text.contrast(p.solid) > 7.0);
                assert!(p.on_accent.contrast(p.accent) > 3.0, "hue {h} dark {dark}: {}", p.on_accent.contrast(p.accent));
            }
        }
    }
    #[test]
    fn split_hue_accent_and_input_validation() {
        // Two peaks around 15 deg (bin 1) and 35 deg (bin 3) with empty bin 2 between them.
        let c1 = Color::from_hsl(15.0, 0.9, 0.5);
        let c2 = Color::from_hsl(35.0, 0.9, 0.5);
        let px_of = |c: Color| [(c.r * 255.0).round() as u8, (c.g * 255.0).round() as u8, (c.b * 255.0).round() as u8, 255];
        let mut px = Vec::new();
        for _ in 0..50 {
            px.extend_from_slice(&px_of(c1));
            px.extend_from_slice(&px_of(c2));
        }
        assert!(accent(&px).is_some());
        assert_eq!(Color::parse("#+000ff"), None);
        assert!(Color::parse("#0000ff").is_some());
        for dark in [true, false] {
            let p = Palette::new(dark, rgb(0x2ee6d6), f32::NAN);
            assert!(p.tint.0.a.is_finite() && p.tint.1.a.is_finite());
        }
    }

    #[test]
    fn apca_lc_polarity_range_and_reference_vectors() {
        let bow = apca_lc(Color::BLACK, Color::WHITE);
        let wob = apca_lc(Color::WHITE, Color::BLACK);
        assert!(bow > 105.0 && bow < 107.0, "black on white should be ~+106.04, got {bow}");
        assert!(wob < -107.0 && wob > -109.0, "white on black should be ~-107.88, got {wob}");
        assert_eq!(apca_lc(rgb(0x808080), rgb(0x808080)), 0.0);

        // SAPC 0.0.98G-4g polarity asymmetry on mid-grey (#888888): ~+63.1 on white vs ~-38.6 on black.
        let mid_on_white = apca_lc(rgb(0x888888), Color::WHITE);
        let mid_on_black = apca_lc(rgb(0x888888), Color::BLACK);
        assert!((mid_on_white - 63.1).abs() < 0.6, "expected ~+63.1, got {mid_on_white}");
        assert!((mid_on_black + 38.6).abs() < 0.6, "expected ~-38.6, got {mid_on_black}");

        // Translucent text composites over bg and reduces contrast monotonically.
        let opaque = apca_lc(Color::WHITE, rgb(0x131318)).abs();
        let semi = apca_lc(Color::WHITE.alpha(0.6), rgb(0x131318)).abs();
        assert!(semi < opaque && semi > 30.0);
        assert_eq!(apca_lc(Color::WHITE.alpha(0.0), rgb(0x131318)), 0.0);
    }

    #[test]
    fn ensure_apca_adjusts_oklch_lightness_preserving_hue_and_chroma() {
        let dark_bg = rgb(0x14161c);
        let dull_blue = rgb(0x28458a);
        let orig_lch = dull_blue.to_oklch();
        let lifted = dull_blue.ensure_apca(dark_bg, 75.0);
        let lifted_lch = lifted.to_oklch();
        assert!(apca_lc(lifted, dark_bg).abs() >= 75.0, "lc={}", apca_lc(lifted, dark_bg));
        assert!((lifted_lch.h - orig_lch.h).abs() < 2.5, "hue drifted: {} -> {}", orig_lch.h, lifted_lch.h);
        assert!(lifted_lch.c > 0.04, "chroma collapsed: {}", lifted_lch.c);
        assert_eq!(lifted.a, 1.0);

        let light_bg = rgb(0xf4f6f9);
        let pale_green = rgb(0x8ce8a8);
        let orig_g = pale_green.to_oklch();
        let darkened = pale_green.ensure_apca(light_bg, 75.0);
        assert!(apca_lc(darkened, light_bg) >= 75.0, "lc={}", apca_lc(darkened, light_bg));
        assert!((darkened.to_oklch().h - orig_g.h).abs() < 2.5);
        assert!(darkened.to_oklch().c > 0.04);

        // Already-compliant color returns unchanged; NaN/non-positive target is a no-op.
        let high = rgb(0xeef2f6);
        assert_eq!(high.ensure_apca(dark_bg, 75.0), high);
        assert_eq!(dull_blue.ensure_apca(dark_bg, 0.0), dull_blue);
        assert_eq!(dull_blue.ensure_apca(dark_bg, f32::NAN), dull_blue);
    }

    #[test]
    fn palette_for_backdrop_luminance_guards_dark_and_light_modes_and_caps_halation() {
        let accent = vivid(rgb(0x3b82f6));
        let cap_luma = HALATION_CAP.luminance();

        for dark in [true, false] {
            for strength in [0.2f32, 0.5, 0.8] {
                let base = Palette::new(dark, accent, strength);
                for bg_luma in [0.0f32, 0.15, 0.45, 0.75, 1.0] {
                    let p = base.for_backdrop_luminance(bg_luma);
                    let v = linear_to_srgb(bg_luma);
                    let bg = Color { r: v, g: v, b: v, a: 1.0 };

                    if dark {
                        assert!(p.text.luminance() <= cap_luma + 1e-4, "dark halation cap exceeded: {:?} luma={} > {}", p.text, p.text.luminance(), cap_luma);
                    }
                    assert!((0.05..=0.95).contains(&p.tint.0.a));
                    assert!((0.05..=0.95).contains(&p.tint.1.a));

                    for t in [p.tint.0, p.tint.1] {
                        let seen_srgb = composite_srgb(t, bg);
                        let seen_oklab = bg.mix_oklab(t.alpha(1.0), t.a);
                        for seen in [seen_srgb, seen_oklab] {
                            let body_lc = apca_lc(p.text, seen).abs();
                            let dim_lc = apca_lc(p.dim, seen).abs();
                            assert!(body_lc >= 75.0, "dark={dark} s={strength} luma={bg_luma}: body |Lc|={body_lc} < 75");
                            assert!(dim_lc >= 60.0, "dark={dark} s={strength} luma={bg_luma}: dim |Lc|={dim_lc} < 60");
                        }
                    }
                }
            }
        }

        // Dark glass boosts scrim alpha when a bright white window sits behind clear glass.
        let dark_clear = Palette::new(true, accent, 0.30);
        let over_dark = dark_clear.for_backdrop_luminance(0.05);
        let over_bright = dark_clear.for_backdrop_luminance(0.95);
        assert!(over_bright.tint.0.a > over_dark.tint.0.a + 0.15, "expected scrim boost over bright backdrop: {} vs {}", over_bright.tint.0.a, over_dark.tint.0.a);
        assert!(over_bright.card.a > over_dark.card.a && over_bright.track.a > over_dark.track.a);

        // Light glass boosts scrim alpha over dark wallpaper and strengthens track over bright white.
        let light_clear = Palette::new(false, accent, 0.25);
        let l_over_dark = light_clear.for_backdrop_luminance(0.02);
        let l_over_bright = light_clear.for_backdrop_luminance(0.98);
        assert!(l_over_dark.tint.0.a > l_over_bright.tint.0.a + 0.10, "expected light scrim boost over dark backdrop: {} vs {}", l_over_dark.tint.0.a, l_over_bright.tint.0.a);
        assert!(l_over_bright.track.a > light_clear.track.a);

        // Non-finite backdrop luminance stays finite and safe.
        let safe = dark_clear.for_backdrop_luminance(f32::NAN);
        assert!(safe.tint.0.a.is_finite() && safe.text.r.is_finite());
    }

    #[test]
    fn color_math_sanitizes_non_finite_and_out_of_range_inputs() {
        assert_eq!(srgb_to_linear(f32::NAN), 0.0);
        assert_eq!(linear_to_srgb(f32::NAN), 0.0);
        let c1 = Color::from_oklab(Oklab { l: 0.5, a: f32::INFINITY, b: 0.1 });
        assert!(c1.r.is_finite() && c1.g.is_finite() && c1.b.is_finite());
        let c2 = Color::from_oklch(Oklch { l: 0.5, c: 0.2, h: f32::NAN });
        assert!(c2.r.is_finite() && c2.g.is_finite() && c2.b.is_finite());
        let c3 = Color::from_hsl(f32::INFINITY, f32::NAN, 0.5);
        assert!(c3.r.is_finite() && c3.g.is_finite() && c3.b.is_finite());
        let p = Palette::new(true, rgb(0x3b82f6), 0.5);
        assert!(p.through(-0.5).is_finite() && p.through(f32::NAN).is_finite());
    }
}
