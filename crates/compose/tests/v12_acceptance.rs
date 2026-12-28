//! Black-box acceptance tests for Sheen v1.2 `sheen-compose` (V2, V3, V4, V5, V6, V7, V10) using WARP `Gfx::new()`.
use sheen_compose::parts::{Frame, Lens};
use sheen_compose::{Align, Backdrop, Gfx, Glass, GlassStyle, Painter, TextStyle};
use sheen_motion::Spring;
use sheen_shapes::color::{rgb, Color, Palette};
use sheen_shapes::rect;
use std::time::Duration;
use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT};

fn with_warp_gfx<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::spawn(move || {
        let opts = DispatcherQueueOptions { dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
        let _dq = unsafe { CreateDispatcherQueueController(opts) }.expect("dispatcher queue");
        f()
    })
    .join()
    .expect("compose acceptance test thread panicked")
}

#[test]
fn v3_painter_snap_px_and_snap_stroke_at_fractional_dpi_scales() {
    for scale in [1.25f32, 1.5, 1.75] {
        for coord in [0.1f32, 1.3, 7.6, 15.25, 42.8] {
            let snapped = Painter::snap_px(coord, scale);
            let phys = snapped * scale;
            assert!((phys - phys.round()).abs() < 1e-4, "scale={scale} coord={coord} -> {snapped} ({phys})");
        }
        assert_eq!(Painter::snap_stroke(0.0, scale), 0.0);
        assert_eq!(Painter::snap_stroke(-2.0, scale), 0.0);
        let hairline = Painter::snap_stroke(1.0 / scale, scale);
        assert!((hairline * scale - 1.0).abs() < 1e-4, "hairline at {scale} -> {hairline}");
    }

    with_warp_gfx(|| {
        let gfx = Gfx::new().expect("WARP Gfx::new");
        // 1.25x DPI: 40x40 DIP -> 50x50 physical pixels; 0.8 DIP = 1 physical pixel.
        let px = gfx
            .offscreen(50, 50, 1.25, |p| {
                p.fill(rect(4.2, 10.3, 24.0, 0.8), 0.0, Color::WHITE);
                p.stroke(rect(4.2, 18.3, 16.0, 12.0), 0.0, 0.8, Color::WHITE);
            })
            .expect("offscreen");

        // Premultiplied BGRA invariant and crisp single-row horizontal divider.
        for chunk in px.as_chunks::<4>().0 {
            assert!(chunk[0] <= chunk[3] && chunk[1] <= chunk[3] && chunk[2] <= chunk[3]);
        }
        let row_max_alpha = |y: usize| -> u8 { (0..50).map(|x| px[(y * 50 + x) * 4 + 3]).max().unwrap_or(0) };
        let crisp_rows: Vec<usize> = (10..=16).filter(|&y| row_max_alpha(y) == 255).collect();
        assert_eq!(crisp_rows.len(), 1, "expected 1 crisp physical divider row at 1.25x, got {crisp_rows:?}");
        assert_eq!(row_max_alpha(crisp_rows[0] - 1), 0);
        assert_eq!(row_max_alpha(crisp_rows[0] + 1), 0);
    });
}

#[test]
fn v2_v4_v5_v6_v7_v10_glass_style_dwrite_and_frame_spring_on_warp() {
    with_warp_gfx(|| {
        let gfx = Gfx::new().expect("WARP Gfx::new");
        let lens = Lens::new(&gfx).expect("lens");
        let pal_dark = Palette::new(true, rgb(0x3b82f6), 0.7).lit(0.9);
        let pal_light = Palette::new(false, rgb(0x3b82f6), 0.7).lit(0.9);

        // V5 & V6: GlassStyle::new preserves default black tint & bottom edge; new_styled/builders apply ambient tint & top_edge.
        let default_style = GlassStyle::new(&gfx, Backdrop::Solid, 1.5, 1.0).expect("default style");
        assert_eq!(default_style.shadow_tint(), Color::BLACK);
        assert!(!default_style.top_edge());

        let top_cool = GlassStyle::new_styled(&gfx, Backdrop::Live, 1.5, 0.9, rgb(0x102244), true).expect("top styled");
        assert_eq!(top_cool.shadow_tint(), rgb(0x102244));
        assert!(top_cool.top_edge());
        assert!(!top_cool.shadow_stale());

        let built = GlassStyle::new(&gfx, Backdrop::Clear(None), 1.25, 0.8).expect("clear style").with_tint(rgb(0x1a2b4c)).with_top_edge(true);
        assert_eq!(built.shadow_tint(), rgb(0x1a2b4c));
        assert!(built.top_edge());
        built.repaint().expect("repaint");

        // Apply bottom and top edge styles onto Glass without DirectComposition errors.
        let glass = Glass::new(&gfx, (480.0, 240.0), &lens, 1.0).expect("glass");
        glass.style(&default_style, &pal_dark).expect("style dark bottom");
        glass.style(&top_cool, &pal_light).expect("style light top");
        glass.style(&built, &pal_light).expect("style clear top");

        // V7: Custom DirectWrite rendering params on dark & light glass produce valid premultiplied BGRA output.
        let text_style = TextStyle { size: 14.0, weight: 500, align: Align::Left, color: Color::WHITE, wrap: false };
        let dark_px = gfx
            .offscreen(140, 48, 1.5, |p| {
                p.set_dark_glass(true);
                p.text("Sheen v1.2", rect(6.0, 6.0, 128.0, 36.0), text_style);
            })
            .expect("dark glass text");
        let light_px = gfx
            .offscreen(140, 48, 1.5, |p| {
                p.set_dark_glass(false);
                p.text("Sheen v1.2", rect(6.0, 6.0, 128.0, 36.0), TextStyle { color: Color::BLACK, ..text_style });
            })
            .expect("light glass text");

        for buf in [&dark_px, &light_px] {
            assert!(buf.as_chunks::<4>().0.iter().any(|c| c[3] > 0), "expected rendered glyphs");
            assert!(buf.as_chunks::<4>().0.iter().all(|c| c[0] <= c[3] && c[1] <= c[3] && c[2] <= c[3]));
        }
        // Dark vs light text rendering params + colors yield distinct rendered pixels.
        assert_ne!(dark_px, light_px);

        // V10: Frame GPU spring corner-radius morphing (dot -> active pill -> card) without D3D/DComp errors.
        let frame = Frame::new(&gfx, (400.0, 120.0), 0.0, rgb(0x3b82f6)).expect("frame");
        let spring = Some(Spring::new(14.0, 0.85));
        frame.go(rect(16.0, 16.0, 6.0, 6.0), 3.0, None, Duration::ZERO).expect("dot");
        assert_eq!(frame.at(), Some(rect(16.0, 16.0, 6.0, 6.0)));
        frame.go(rect(16.0, 16.0, 24.0, 6.0), 3.0, spring, Duration::from_millis(80)).expect("active pill");
        frame.go(rect(40.0, 12.0, 120.0, 40.0), 14.0, spring, Duration::ZERO).expect("rounded rect");
        frame.squeeze(1.5, spring).expect("squeeze");
        frame.hide(Duration::from_millis(80)).expect("hide");
        assert_eq!(frame.at(), None);
    });
}
