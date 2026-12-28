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
    let c = c.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
pub fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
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
        let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
        let hp = h.rem_euclid(360.0) / 60.0;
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
}

impl Palette {
    pub fn lit(mut self, how: f32) -> Self {
        self.lit = if how.is_finite() { how.clamp(0.0, 1.0) } else { 0.0 };
        self
    }
    /// The cut edge of the glass at rest, from top to bottom: the sky in the upper edge, the ground in the lower one.
    pub fn edge(&self) -> [(f32, Color); 4] {
        let w = Color::WHITE;
        if self.dark {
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
        most * x.powf(bend) + least
    }
    /// The light at the pointer: white, with a breath of the accent.
    pub fn spark(&self) -> Color {
        Color::WHITE.mix_oklab(self.accent.alpha(1.0), 0.14)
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
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
}
