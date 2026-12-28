//! Black-box acceptance tests for Sheen v1.2 `sheen-shapes` (V1 OKLab / OKLCH perceptual color & Palette).
use sheen_shapes::color::{accent, linear_to_srgb, readable, rgb, srgb_to_linear, vivid, Color, Oklab, Oklch, Palette};

#[test]
fn v1_srgb_oklab_oklch_roundtrips_and_mix_oklab() {
    for c in [0.0f32, 0.01, 0.04045, 0.1, 0.5, 0.85, 1.0] {
        let rt = linear_to_srgb(srgb_to_linear(c));
        assert!((rt - c).abs() < 1e-5, "sRGB roundtrip failed for {c}: {rt}");
    }

    for hex in [0x000000, 0xffffff, 0x1d4ed8, 0x3b82f6, 0x7c3aed, 0xfacc15, 0x10b981, 0xef4444, 0x7f7f7f] {
        let c = rgb(hex);
        let lab: Oklab = c.to_oklab();
        let rt_lab = Color::from_oklab(lab);
        assert!((c.r - rt_lab.r).abs() < 1e-3 && (c.g - rt_lab.g).abs() < 1e-3 && (c.b - rt_lab.b).abs() < 1e-3, "OKLab roundtrip mismatch for #{hex:06x}: {c:?} vs {rt_lab:?}");

        let lch: Oklch = c.to_oklch();
        let rt_lch = Color::from_oklch(lch);
        assert!((c.r - rt_lch.r).abs() < 1e-3 && (c.g - rt_lch.g).abs() < 1e-3 && (c.b - rt_lch.b).abs() < 1e-3, "OKLCH roundtrip mismatch for #{hex:06x}: {c:?} vs {rt_lch:?}");
    }

    // Blue + yellow in OKLab must not dip into muddy grey/brown luminance.
    let mixed = rgb(0x2563eb).mix_oklab(rgb(0xfacc15), 0.5);
    assert!(mixed.to_oklch().l > 0.65);
    assert_eq!(rgb(0x2563eb).mix(rgb(0xfacc15), 0.5), mixed);
    assert!((rgb(0xff0000).alpha(0.2).mix_oklab(rgb(0x00ff00).alpha(0.8), 0.5).a - 0.5).abs() < 1e-6);
}

#[test]
fn v1_accent_vivid_and_readable_keep_blues_rich_and_yellows_crisp() {
    // Rich blue & violet remain saturated and contrast-safe on dark glass.
    for hex in [0x1e40af, 0x2563eb, 0x6d28d9, 0x7c3aed] {
        let v = vivid(rgb(hex));
        assert!(v.to_oklch().c >= 0.12, "washed out chroma for #{hex:06x}: {:?}", v.to_oklch());
        assert!(v.contrast(rgb(0x131318)) >= 5.0, "low contrast for #{hex:06x}");
    }

    // Yellow retains crisp perceptual lightness and chroma.
    let y = vivid(rgb(0xeab308));
    assert!(y.to_oklch().l >= 0.72 && y.to_oklch().c >= 0.12);

    // Grey & pure black stay neutral and reach >= 5.0 contrast on dark glass.
    let g = readable(rgb(0x52525b));
    assert!(g.contrast(rgb(0x131318)) >= 5.0);
    assert!(g.to_oklch().c < 0.02);
    let blk = readable(Color::BLACK);
    assert!(blk.contrast(rgb(0x131318)) >= 5.0, "readable(BLACK) contrast={}", blk.contrast(rgb(0x131318)));

    // Wallpaper accent extraction picks dominant blue over neutral background.
    let px_of = |hex: u32, n: usize| [(hex >> 16) as u8, (hex >> 8) as u8, hex as u8, 255].repeat(n);
    let mut img = px_of(0x404040, 500);
    img.extend(px_of(0x2563eb, 400));
    let acc = accent(&img).expect("expected blue accent");
    let h = acc.to_oklch().h;
    assert!((220.0..=280.0).contains(&h), "expected blue OKLCH hue, got {h}");
}

#[test]
fn v1_palette_dark_and_light_contrast_and_smoked_glass_tints() {
    for hex in [0x2563eb, 0x7c3aed, 0xfacc15, 0x10b981, 0xef4444] {
        for dark in [true, false] {
            for strength in [0.15, 0.5, 0.85] {
                let p = Palette::new(dark, vivid(rgb(hex)), strength);
                assert!(p.text.contrast(p.solid) >= 7.0, "dark={dark} hex=#{hex:06x} solid contrast={}", p.text.contrast(p.solid));
                assert!(p.on_accent.contrast(p.accent) >= 3.0, "dark={dark} hex=#{hex:06x} on_accent contrast={}", p.on_accent.contrast(p.accent));
                // Dark base/deep stay dark; light base/deep stay bright.
                let base_l = p.tint.0.alpha(1.0).to_oklch().l;
                let deep_l = p.tint.1.alpha(1.0).to_oklch().l;
                if dark {
                    assert!(base_l < 0.25 && deep_l <= base_l, "dark tints too bright: {base_l} / {deep_l}");
                } else {
                    assert!(base_l > 0.90 && deep_l >= 0.88, "light tints too dark: {base_l} / {deep_l}");
                }
            }
        }
    }
}
