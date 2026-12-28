//! The drawing side of the shell. Containers live in the system compositor, which animates
//! them on its own; what is inside them is painted with Direct2D only when it changes.
pub mod effect;
pub mod gfx;
pub mod glass;
pub mod painter;
pub mod parts;
pub mod play;
pub mod thumbs;

pub use gfx::{Gfx, Layer};
pub use glass::{Backdrop, Glass, GlassStyle, Shape};
pub use painter::{Align, Bitmap, Painter, TextStyle};
pub use thumbs::Thumbs;

#[cfg(test)]
mod tests {
    use super::*;
    use sheen_motion::Spring;
    use sheen_shapes::color::{rgb, Color, Palette};
    use sheen_shapes::rect;
    use std::time::Duration;
    use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT};

    fn with_gfx<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
        std::thread::spawn(move || {
            let opts = DispatcherQueueOptions { dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
            let _dq = unsafe { CreateDispatcherQueueController(opts) }.expect("dispatcher queue");
            f()
        })
        .join()
        .expect("test thread panicked")
    }

    #[test]
    #[should_panic]
    fn bitmap_new_rejects_u32_overflow() {
        let _ = Bitmap::new(65536, 16384, Vec::new());
    }

    #[test]
    #[should_panic(expected = "bitmap dimensions overflow")]
    fn bitmap_new_rejects_usize_overflow() {
        let _ = Bitmap::new(u32::MAX, u32::MAX, Vec::new());
    }

    #[test]
    fn gfx_ids_separate_and_offscreen_guards() {
        with_gfx(|| {
            let bmp = Bitmap::new(2, 2, vec![255; 16]);
            let g1 = Gfx::new().expect("g1");
            let id1 = g1.id();

            // Zero-dimension offscreen returns empty without error.
            assert!(g1.offscreen(0, 10, 1.0, |_| {}).unwrap().is_empty());
            assert!(g1.offscreen(10, 0, 1.0, |_| {}).unwrap().is_empty());
            // Overflowing offscreen dimensions return Err instead of panicking or wrapping.
            assert!(g1.offscreen(65536, 16384, 1.0, |_| {}).is_err());

            // Upload `bmp` onto `g1` at generation 1.
            let px1 = g1.offscreen(4, 4, 1.0, |p| {
                assert!(!p.sees(rect(1.0, 1.0, 0.0, 2.0)));
                assert!(!p.sees(rect(1.0, 1.0, 2.0, 0.0)));
                p.text("hi", rect(0.0, 0.0, 4.0, 0.0), TextStyle { size: 12.0, weight: 400, align: Align::Left, color: Color::WHITE, wrap: false });
                p.image(&bmp, p.area(), 0.0, 1.0);
                p.image_fit(&bmp, p.area(), 1.0);
            });
            assert_eq!(px1.unwrap().len(), 4 * 4 * 4);

            // Second Gfx also starts at generation 1, has a distinct id, and must re-upload `bmp`
            // instead of reusing `g1`'s ID2D1Bitmap1 (which would fail with WRONG_RESOURCE_DOMAIN).
            let g2 = Gfx::new().expect("g2");
            assert_ne!(id1, g2.id());
            assert_eq!(g1.generation(), g2.generation());
            let px2 = g2.offscreen(4, 4, 1.0, |p| {
                p.image(&bmp, p.area(), 0.0, 1.0);
            });
            assert_eq!(px2.unwrap().len(), 4 * 4 * 4);
        });
    }

    #[test]
    fn marquee_gradient_stops_stay_ordered() {
        for w in [0.0f32, 0.5, 4.0, 8.5, 20.0, 200.0] {
            let stops = parts::marquee_stops(w, 8.0, Color::WHITE);
            for pair in stops.windows(2) {
                assert!(pair[0].0 < pair[1].0, "stops out of order for w={w}: {:?}", stops.map(|s| s.0));
            }
        }
    }

    #[test]
    fn soft_edges_clamps_view_and_keeps_top_below_bottom() {
        assert_eq!(parts::clamped_soft(0.0, 24.0), 0.0);
        assert_eq!(parts::clamped_soft(-10.0, 24.0), 0.0);
        for (view, soft) in [(10.0f32, 30.0f32), (24.0, 24.0), (48.0, 24.0), (400.0, 24.0)] {
            let s = parts::clamped_soft(view, soft);
            let max_top = s / view;
            let min_bottom = 1.0 - s / view;
            assert!(max_top < min_bottom, "inverted stops for view={view}, soft={soft}: {max_top} >= {min_bottom}");
        }
    }

    #[test]
    fn thumbs_ignores_zero_size_rects() {
        let mut t = Thumbs::new(0);
        t.show(&[(1, rect(0.0, 0.0, 0.0, 100.0)), (2, rect(0.0, 0.0, 100.0, 0.0))], 8.0);
        assert!(!t.any(&[(1, rect(0.0, 0.0, 10.0, 10.0))]));
        assert!(!t.any(&[(2, rect(0.0, 0.0, 10.0, 10.0))]));
    }

    #[test]
    fn painter_pixel_snapping_produces_crisp_physical_lines() {
        for scale in [1.0f32, 1.25, 1.5, 1.75, 2.0] {
            for v in [0.0f32, 1.3, 4.2, 10.7, 33.33] {
                let p = Painter::snap_px(v, scale);
                let phys = p * scale;
                assert!((phys - phys.round()).abs() < 1e-4, "snap_px({v}, {scale}) = {p} -> {phys}");
            }
            assert_eq!(Painter::snap_stroke(0.0, scale), 0.0);
            assert_eq!(Painter::snap_stroke(-1.0, scale), 0.0);
            let s1 = Painter::snap_stroke(1.0 / scale, scale);
            assert!((s1 * scale - 1.0).abs() < 1e-4, "1 physical px stroke at {scale}: {s1}");
        }

        with_gfx(|| {
            let gfx = Gfx::new().expect("gfx");
            // At 125% DPI (scale = 1.25), 0.8 DIP == 1.0 physical pixel.
            // 50x50 physical pixels = 40x40 DIPs.
            let px = gfx
                .offscreen(50, 50, 1.25, |p| {
                    p.fill(rect(4.2, 10.3, 24.0, 0.8), 0.0, Color::WHITE);
                    p.stroke(rect(4.2, 16.3, 16.0, 12.0), 0.0, 0.8, Color::WHITE);
                })
                .expect("offscreen snap");
            let row_alpha = |y: usize| -> u8 { (0..50).map(|x| px[(y * 50 + x) * 4 + 3]).max().unwrap_or(0) };
            // Snapped horizontal 1-px divider: exactly one physical row is solid 255, neighbors are 0.
            let solid_divider_rows: Vec<_> = (10..=16).filter(|&y| row_alpha(y) == 255).collect();
            assert_eq!(solid_divider_rows.len(), 1, "expected single crisp physical divider row, got {solid_divider_rows:?}");
            let r = solid_divider_rows[0];
            assert_eq!(row_alpha(r - 1), 0);
            assert_eq!(row_alpha(r + 1), 0);

            // Snapped stroke must also produce solid 255 alpha edges with no half-pixel smear.
            assert!(row_alpha(20) == 255 || row_alpha(21) == 255);
        });
    }

    #[test]
    fn shadow_pixels_circular_corners_dither_tint_gaussian_and_top_edge() {
        let (reach, corner) = (34.0f32, 20.0f32);
        let n = ((reach + corner) * 2.0) as u32 + 2;
        let half = n as f32 / 2.0;
        let edge = half - reach;

        // V2 + V5 + V6: tinted cool blue shadow, bottom-docked vs top-docked.
        let tint = rgb(0x183060);
        let bot = glass::shadow_pixels(n, reach, corner, 1.0, tint, false);
        let top = glass::shadow_pixels(n, reach, corner, 1.0, tint, true);
        assert_eq!(bot.len(), (n * n * 4) as usize);
        assert_eq!(bot, glass::shadow_pixels(n, reach, corner, 1.0, tint, false), "dither must be deterministic");

        // Premultiplied BGRA invariant and interior zero-alpha invariant.
        for chunk in bot.as_chunks::<4>().0 {
            let [b, g, r, a] = [chunk[0], chunk[1], chunk[2], chunk[3]];
            assert!(b <= a && g <= a && r <= a, "invalid premultiplied BGRA: [{b}, {g}, {r}, {a}]");
            if a > 20 {
                assert!(b >= g && g >= r, "cool blue tint should preserve B >= G >= R, got [{b}, {g}, {r}, {a}]");
            }
        }
        // Center pixel inside glass has zero alpha.
        let c_idx = ((n / 2) * n + (n / 2)) as usize * 4;
        assert_eq!(&bot[c_idx..c_idx + 4], &[0, 0, 0, 0]);

        // Outer border of the shadow sprite must be completely transparent (no bounding-box edge).
        for x in 0..n {
            assert_eq!(bot[x as usize * 4 + 3], 0, "top sprite edge alpha must be 0 at x={x}");
            assert_eq!(bot[((n - 1) * n + x) as usize * 4 + 3], 0, "bottom sprite edge alpha must be 0 at x={x}");
        }
        for y in 0..n {
            assert_eq!(bot[(y * n) as usize * 4 + 3], 0, "left sprite edge alpha must be 0 at y={y}");
            assert_eq!(bot[(y * n + (n - 1)) as usize * 4 + 3], 0, "right sprite edge alpha must be 0 at y={y}");
        }

        // Circular corner alignment: just outside a p=2 circular corner (0.78*corner on the 45°
        // diagonal, beyond 0.707*corner), the shadow must already be active so there is no gap or
        // squared-off box outside rounded pills.
        let diag = (edge - corner) + 0.78 * corner;
        let cx_p = (half + diag).floor() as u32;
        let cy_p = (half + diag).floor() as u32;
        assert!(bot[(cy_p * n + cx_p) as usize * 4 + 3] > 0, "shadow should hug p=2 circular pill corners tightly");

        // V6 Smooth monotonic Gaussian/erfc falloff along centerline below bottom edge.
        let cx = n / 2;
        let start_y = (half + edge + 1.0).ceil() as u32;
        let mut prev_a = u8::MAX;
        let mut diffs = 0u32;
        for y in start_y..n {
            let a = bot[(y * n + cx) as usize * 4 + 3];
            assert!(a <= prev_a, "non-monotonic jump along NineGrid seam at y={y}: {prev_a} -> {a}");
            if a != prev_a {
                diffs += 1;
            }
            prev_a = a;
        }
        assert!(diffs > 8, "expected smooth multi-step Gaussian falloff");

        // V6 Top-edge mirroring: bottom-docked casts stronger shadow below; top-docked casts stronger shadow above.
        let probe_off = (edge + 4.0) as u32;
        let bot_below = bot[((n / 2 + probe_off) * n + cx) as usize * 4 + 3];
        let bot_above = bot[((n / 2 - probe_off) * n + cx) as usize * 4 + 3];
        let top_below = top[((n / 2 + probe_off) * n + cx) as usize * 4 + 3];
        let top_above = top[((n / 2 - probe_off) * n + cx) as usize * 4 + 3];
        assert!(bot_below > bot_above, "bottom-docked shadow must favor downward drop: {bot_below} vs {bot_above}");
        assert!(top_above > top_below, "top-docked shadow must favor upward drop: {top_above} vs {top_below}");
    }

    #[test]
    fn glass_style_builder_dwrite_params_and_frame_radius_spring_warp() {
        with_gfx(|| {
            let gfx = Gfx::new().expect("gfx");
            let pal_dark = Palette::new(true, rgb(0x3b82f6), 0.7);
            let pal_light = Palette::new(false, rgb(0x3b82f6), 0.7);
            let lens = parts::Lens::new(&gfx).expect("lens");

            // V5 & V6: GlassStyle::new preserves neutral defaults; new_styled & builders update tint/top_edge.
            let base = GlassStyle::new(&gfx, Backdrop::Solid, 1.25, 1.0).expect("base style");
            assert_eq!(base.shadow_tint(), Color::BLACK);
            assert!(!base.top_edge());

            let styled = GlassStyle::new_styled(&gfx, Backdrop::Live, 1.25, 0.9, rgb(0x102040), true);
            let styled = styled.expect("styled");
            assert_eq!(styled.shadow_tint(), rgb(0x102040));
            assert!(styled.top_edge());

            let built = GlassStyle::new(&gfx, Backdrop::Solid, 1.0, 0.8).expect("built").with_tint(rgb(0x1a2a44)).with_top_edge(true);
            assert_eq!(built.shadow_tint(), rgb(0x1a2a44));
            assert!(built.top_edge());
            built.repaint().expect("repaint");

            let glass = Glass::new(&gfx, (400.0, 200.0), &lens, 1.0).expect("glass");
            glass.style(&base, &pal_dark).expect("style bottom");
            glass.style(&styled, &pal_light).expect("style top");

            // V7: Custom DirectWrite rendering params on dark & light glass.
            let style_text = TextStyle { size: 14.0, weight: 500, align: Align::Left, color: Color::WHITE, wrap: false };
            let px_dark = gfx
                .offscreen(120, 40, 1.25, |p| {
                    p.set_dark_glass(true);
                    p.text("Sheen Glass", rect(4.0, 4.0, 110.0, 30.0), style_text);
                })
                .expect("dark glass text");
            let px_light = gfx
                .offscreen(120, 40, 1.25, |p| {
                    p.set_dark_glass(false);
                    p.text("Sheen Glass", rect(4.0, 4.0, 110.0, 30.0), TextStyle { color: Color::BLACK, ..style_text });
                })
                .expect("light glass text");
            assert!(px_dark.as_chunks::<4>().0.iter().any(|c| c[3] > 0));
            assert!(px_light.as_chunks::<4>().0.iter().any(|c| c[3] > 0));

            // V10: Frame GPU spring CornerRadius.X / CornerRadius.Y morphing.
            let frame = parts::Frame::new(&gfx, (300.0, 100.0), 0.0, rgb(0x3b82f6)).expect("frame");
            let spring = Some(Spring::new(14.0, 0.85));
            frame.go(rect(10.0, 10.0, 12.0, 12.0), 6.0, None, Duration::ZERO).expect("initial dot");
            frame.go(rect(24.0, 10.0, 44.0, 12.0), 6.0, spring, Duration::from_millis(80)).expect("morph to pill");
            frame.go(rect(24.0, 10.0, 44.0, 12.0), 2.0, spring, Duration::ZERO).expect("morph radius only");
            frame.squeeze(1.5, spring).expect("squeeze");
            frame.hide(Duration::from_millis(80)).expect("hide");
        });
    }

    #[test]
    fn compose_guards_nan_negative_radii_and_zero_scales() {
        with_gfx(|| {
            let gfx = Gfx::new().expect("gfx");
            let bmp = Bitmap::new(2, 2, vec![255; 16]);
            let px = gfx
                .offscreen(32, 32, 1.0, |p| {
                    p.fill(rect(0.0, 0.0, 16.0, 16.0), -5.0, Color::WHITE);
                    p.fill_gradient(rect(0.0, 0.0, 16.0, 16.0), f32::NAN, &[(0.0, Color::WHITE), (1.0, Color::BLACK)], true);
                    p.stroke(rect(2.0, 2.0, 12.0, 12.0), -2.0, 1.0, Color::WHITE);
                    p.image(&bmp, rect(0.0, 0.0, 16.0, 16.0), -4.0, 1.0);
                    p.image_fit(&bmp, rect(0.0, 0.0, 16.0, 16.0), f32::NAN);
                    p.arc(16.0, 16.0, 8.0, 2.0, f32::NAN, 1.0, Color::WHITE);
                    p.ring(16.0, 16.0, 8.0, 2.0, f32::NAN, Color::WHITE, Color::WHITE.alpha(0.2));
                    p.icon('\u{E768}', rect(0.0, 0.0, 16.0, 16.0), 0.0, Color::WHITE);
                })
                .expect("offscreen guards");
            assert_eq!(px.len(), 32 * 32 * 4);

            let lens = parts::Lens::new(&gfx).expect("lens");
            let glass = Glass::new(&gfx, (200.0, 100.0), &lens, 1.0).expect("glass");
            glass.move_to(Shape { rect: rect(0.0, 0.0, 100.0, 40.0), radius: 12.0 }, None).expect("move");
            glass.move_to(Shape { rect: rect(f32::NAN, 0.0, 100.0, 40.0), radius: 12.0 }, None).expect("nan move ignored");
            glass.gleam(0.0, Duration::from_millis(100), Duration::ZERO).expect("zero scale gleam");
            glass.gleam(f32::NAN, Duration::from_millis(100), Duration::ZERO).expect("nan scale gleam");

            let _ = GlassStyle::new(&gfx, Backdrop::Solid, 0.0, f32::NAN).expect("sanitized glass style");
            let _ = play::bloom(&gfx, rect(0.0, 0.0, -10.0, 20.0), -5.0, (5.0, 5.0), Color::WHITE, Duration::from_millis(100)).expect("bloom");
            let dummy = gfx.compositor.CreateSpriteVisual().expect("sprite");
            let dummy_vis: windows::UI::Composition::Visual = windows::core::Interface::cast(&dummy).expect("visual");
            lens.attach(&dummy_vis, 0.0, 1.5).expect("zero reach lens");
        });
    }
}
