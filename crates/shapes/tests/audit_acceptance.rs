use sheen_shapes::color::{accent, rgb, Color, Palette};
use sheen_shapes::rect;

#[test]
fn split_hue_accent_returns_some_and_color_parse_rejects_plus() {
    let c1 = Color::from_hsl(15.0, 0.9, 0.5);
    let c2 = Color::from_hsl(35.0, 0.9, 0.5);
    let px_of = |c: Color| [(c.r * 255.0).round() as u8, (c.g * 255.0).round() as u8, (c.b * 255.0).round() as u8, 255];
    let mut px = Vec::new();
    for _ in 0..50 {
        px.extend_from_slice(&px_of(c1));
        px.extend_from_slice(&px_of(c2));
    }
    assert!(accent(&px).is_some(), "two peaks with an empty bin between them must still yield an accent");
    assert_eq!(Color::parse("#+000ff"), None);
    assert_eq!(Color::parse("#0000ff"), Some(rgb(0x0000ff)));
}

#[test]
fn palette_new_nan_strength_and_rect_clamping() {
    for dark in [true, false] {
        let p = Palette::new(dark, rgb(0x2ee6d6), f32::NAN);
        assert!(p.tint.0.a.is_finite() && (0.0..=1.0).contains(&p.tint.0.a));
        assert!(p.tint.1.a.is_finite() && (0.0..=1.0).contains(&p.tint.1.a));
    }

    let mut r = rect(10.0, 20.0, 100.0, 50.0);
    assert_eq!(r.cut_left(-15.0).w, 0.0);
    assert_eq!(r.cut_top(-10.0).h, 0.0);
    assert_eq!(r.cut_right(-5.0).w, 0.0);
    assert_eq!(r.cut_bottom(-5.0).h, 0.0);
    assert_eq!(r, rect(10.0, 20.0, 100.0, 50.0));
    assert!(r.columns(0, 8.0).is_empty());
    let cols = rect(0.0, 0.0, 10.0, 20.0).columns(4, 12.0);
    assert_eq!(cols.len(), 4);
    assert!(cols.iter().all(|c| c.w >= 0.0));
}
