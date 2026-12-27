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
    use sheen_shapes::color::Color;
    use sheen_shapes::rect;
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
            let g1 = Gfx::fast().expect("g1");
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
            let g2 = Gfx::fast().expect("g2");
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
}
