use sheen_compose::thumbs::fit_rect;
use sheen_compose::{Align, Backdrop, Bitmap, Gfx, Glass, GlassStyle, TextStyle, Thumbs};
use sheen_shapes::color::{rgb, Color, Palette};
use sheen_shapes::rect;
use std::alloc::{GlobalAlloc, Layout, System};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::Mutex;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT};

struct CountingAlloc;

static WATCH_TID: AtomicU32 = AtomicU32::new(0);
static ALLOC_COUNT: AtomicUsize = AtomicUsize::new(0);
static ALLOC_GUARD: Mutex<()> = Mutex::new(());

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if WATCH_TID.load(Ordering::Relaxed) == GetCurrentThreadId() {
            ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        }
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout)
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn with_gfx<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::spawn(move || {
        let opts = DispatcherQueueOptions { dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
        let _dq = unsafe { CreateDispatcherQueueController(opts) }.expect("dispatcher queue");
        f()
    })
    .join()
    .expect("regression test thread panicked")
}

#[test]
fn width_cache_uses_borrowed_lookups_with_zero_hit_allocations_and_bounded_lru() {
    let shared = Gfx::fonts().expect("fonts");
    let cap = shared.width_cache_cap();
    assert!(cap >= 2048);

    // Warm up one entry and verify repeated hits do zero heap allocations on the lookup path.
    let first = shared.measure("Sheen Status Pill 12:34", 13.0, 500, None);
    assert!(first.0 > 0.0 && first.1 > 0.0);

    {
        let _lock = ALLOC_GUARD.lock().unwrap();
        let tid = unsafe { GetCurrentThreadId() };
        ALLOC_COUNT.store(0, Ordering::SeqCst);
        WATCH_TID.store(tid, Ordering::SeqCst);
        for _ in 0..32 {
            let m = shared.measure("Sheen Status Pill 12:34", 13.0, 500, None);
            assert_eq!(m, first);
        }
        WATCH_TID.store(0, Ordering::SeqCst);
        assert_eq!(ALLOC_COUNT.load(Ordering::SeqCst), 0, "width cache hit must not allocate");
    }

    // Fill past capacity; cache must evict single LRU entries rather than wiping to zero.
    for i in 0..(cap + 64) {
        let s = format!("item-{i:04}");
        let m = shared.measure(&s, 13.0, 400, None);
        assert!(m.0 > 0.0);
        // Keep the initial key hot so it is not evicted.
        if i % 500 == 0 {
            assert_eq!(shared.measure("Sheen Status Pill 12:34", 13.0, 500, None), first);
        }
    }
    assert_eq!(shared.width_cache_len(), cap, "width cache must stay bounded at LRU capacity without wiping");

    // Hot entry must still be a zero-alloc hit after overflow.
    {
        let _lock = ALLOC_GUARD.lock().unwrap();
        let tid = unsafe { GetCurrentThreadId() };
        ALLOC_COUNT.store(0, Ordering::SeqCst);
        WATCH_TID.store(tid, Ordering::SeqCst);
        assert_eq!(shared.measure("Sheen Status Pill 12:34", 13.0, 500, None), first);
        WATCH_TID.store(0, Ordering::SeqCst);
        assert_eq!(ALLOC_COUNT.load(Ordering::SeqCst), 0, "hot entry should remain in LRU cache");
    }
}

#[test]
fn utf16_stack_and_heap_fallback_layout_measurement_and_lru_bound() {
    with_gfx(|| {
        let gfx = Gfx::new().expect("gfx");
        let sh = &gfx.shared;

        // Short ASCII & non-ASCII BMP (fits in [u16; 256] stack buffer).
        let short = "Zażółć gęślą jaźń 12:00";
        let m_short = sh.measure(short, 14.0, 400, None);
        assert!(m_short.0 > 0.0 && m_short.1 > 0.0);
        assert!(sh.char_at(short, 14.0, 400, m_short.0 * 0.5) > 0);

        // > 256 UTF-16 code units via surrogate pairs (160 * 2 = 320 UTF-16 code units -> heap fallback).
        let emoji_long = "🚀".repeat(160);
        let m_emoji = sh.measure(&emoji_long, 14.0, 400, Some(240.0));
        assert!(m_emoji.0 > 0.0 && m_emoji.1 > m_short.1);

        // > 256 ASCII chars -> heap fallback for Painter::text as well.
        let ascii_long = "Long label segment ".repeat(24);
        let style = TextStyle { size: 13.0, weight: 400, align: Align::Left, color: Color::WHITE, wrap: true };
        let px = gfx
            .offscreen(300, 120, 1.0, |p| {
                p.text(short, rect(4.0, 4.0, 280.0, 24.0), TextStyle { wrap: false, ..style });
                p.text(&ascii_long, rect(4.0, 32.0, 280.0, 80.0), style);
            })
            .expect("offscreen text");
        assert!(px.as_chunks::<4>().0.iter().any(|bgra| bgra[3] > 0), "expected drawn text pixels");

        // Layout cache stays bounded at its LRU capacity.
        let lcap = sh.layout_cache_cap();
        for i in 0..(lcap + 32) {
            let s = format!("layout-entry-{i}");
            let _ = sh.measure(&s, 12.0, 400, Some(180.0));
        }
        assert_eq!(sh.layout_cache_len(), lcap);
    });
}

#[test]
fn painter_brush_and_bitmap_lru_caches_draw_and_trim_cleanly() {
    with_gfx(|| {
        let gfx = Gfx::new().expect("gfx");
        let bcap = gfx.bitmap_cache_cap();
        assert!(bcap >= 64);

        let mut bitmaps: Vec<Rc<Bitmap>> = Vec::with_capacity(bcap + 24);
        for i in 0..(bcap + 24) {
            let v = (i % 255) as u8;
            bitmaps.push(Bitmap::new(4, 4, [v, 128, 255, 255].repeat(16)));
        }

        let px = gfx
            .offscreen(64, 64, 1.0, |p| {
                // Multiple colors reusing cached ID2D1SolidColorBrush.
                p.fill(rect(0.0, 0.0, 32.0, 32.0), 6.0, rgb(0xe63333));
                p.stroke(rect(2.0, 2.0, 28.0, 28.0), 4.0, 2.0, Color::WHITE);
                p.circle(48.0, 16.0, 10.0, rgb(0x33cc4d));
                p.ring(48.0, 48.0, 10.0, 2.0, 0.65, Color::WHITE, Color::WHITE.alpha(0.2));

                for b in &bitmaps {
                    p.image(b, rect(0.0, 32.0, 24.0, 24.0), 4.0, 0.9);
                }
            })
            .expect("offscreen painter");
        assert!(px.as_chunks::<4>().0.iter().any(|bgra| bgra[3] > 0));
        assert_eq!(gfx.bitmap_cache_len(), bcap, "bitmap/brush cache must stay bounded");

        gfx.trim();
        assert_eq!(gfx.bitmap_cache_len(), 0, "trim must release cached GPU bitmaps/brushes");
    });
}

#[test]
fn glass_style_retains_shadow_layer_and_clear_backdrop_skips_frost_blur() {
    with_gfx(|| {
        let gfx = Gfx::new().expect("gfx");
        let pal = Palette::new(true, rgb(0x3380f2), 1.0);
        let lens = sheen_compose::parts::Lens::new(&gfx).expect("lens");

        let style_live = GlassStyle::new(&gfx, Backdrop::Live, 1.25, 1.0).expect("live style");
        assert!(!style_live.shadow_stale());

        let glass = Glass::new(&gfx, (400.0, 200.0), &lens, 1.0).expect("glass");
        glass.over().expect("over");
        assert!(glass.has_frost());

        glass.style(&style_live, &pal).expect("apply live");
        assert!(glass.frost_active(), "Backdrop::Live should enable frost blur when Glass::over() is used");

        let style_clear_none = GlassStyle::new(&gfx, Backdrop::Clear(None), 1.25, 1.0).expect("clear none");
        glass.style(&style_clear_none, &pal).expect("apply clear none");
        assert!(!glass.frost_active(), "Backdrop::Clear(None) must suppress frost blur");

        let wall_layer = gfx.layer().expect("wall layer");
        wall_layer.paint(16.0, 16.0, 1.0, |p| p.fill(p.area(), 0.0, rgb(0x1a334d))).expect("wall paint");
        let haze_brush: windows::UI::Composition::CompositionBrush = windows::core::Interface::cast(wall_layer.brush()).expect("cast brush");
        let style_clear_haze = GlassStyle::new(&gfx, Backdrop::Clear(Some(haze_brush)), 1.25, 1.0).expect("clear haze");
        glass.style(&style_clear_haze, &pal).expect("apply clear haze");
        assert!(!glass.frost_active(), "Backdrop::Clear(Some(_)) must suppress frost blur");

        // Standalone Gfx::recover() must mark the retained shadow layer stale, and style/glass recovery restores it.
        gfx.invalidate();
        assert!(gfx.recover());
        assert!(style_clear_haze.shadow_stale(), "retained shadow layer must detect stale generation after Gfx::recover()");
        glass.recover(&style_clear_haze, &pal).expect("recover glass and shadow");
        assert!(!style_clear_haze.shadow_stale(), "Glass::recover must repaint retained shadow layer");
    });
}

#[test]
fn gfx_generation_and_layer_recovery_invariants() {
    with_gfx(|| {
        let gfx = Gfx::new().expect("gfx");
        assert_eq!(gfx.generation(), 1);
        assert!(!gfx.needs_recover());
        assert!(!gfx.recover(), "healthy device must not trigger redundant recovery");
        assert_eq!(gfx.generation(), 1);

        let layer = gfx.layer().expect("layer");
        layer.paint(40.0, 20.0, 1.5, |p| p.fill(p.area(), 4.0, Color::WHITE)).expect("initial layer paint");
        assert!(!layer.stale());

        let bmp = Bitmap::new(2, 2, vec![255; 16]);
        let _ = gfx.offscreen(8, 8, 1.0, |p| p.image(&bmp, p.area(), 2.0, 1.0)).expect("populate bitmap cache");
        assert_eq!(gfx.bitmap_cache_len(), 1);

        let g2 = gfx.force_recover().expect("force recover");
        assert_eq!(g2, 2);
        assert_eq!(gfx.generation(), 2);
        assert!(!gfx.needs_recover());
        assert_eq!(gfx.bitmap_cache_len(), 0, "recovery must clear old-device bitmap cache");
        assert!(layer.stale(), "layer must be marked stale after generation bump");

        // Repainting both Layer and Gfx::offscreen succeeds on the recovered device.
        layer.paint(40.0, 20.0, 1.5, |p| p.fill(p.area(), 4.0, Color::WHITE)).expect("post-recover layer paint");
        assert!(!layer.stale());
        let px = gfx.offscreen(8, 8, 1.0, |p| p.image(&bmp, p.area(), 2.0, 1.0)).expect("post-recover offscreen");
        assert_eq!(px.len(), 8 * 8 * 4);
        assert_eq!(gfx.bitmap_cache_len(), 1);

        let g3 = gfx.force_recover().expect("second recover");
        assert_eq!(g3, 3);
    });
}

#[test]
fn thumbs_fit_rect_and_headless_zero_size_invariants() {
    assert_eq!(fit_rect((0, 100), rect(0.0, 0.0, 100.0, 100.0)), None);
    assert_eq!(fit_rect((100, 0), rect(0.0, 0.0, 100.0, 100.0)), None);
    assert_eq!(fit_rect((-10, 100), rect(0.0, 0.0, 100.0, 100.0)), None);
    assert_eq!(fit_rect((100, 100), rect(0.0, 0.0, 0.0, 100.0)), None);
    assert_eq!(fit_rect((100, 100), rect(0.0, 0.0, 100.0, -5.0)), None);
    assert_eq!(fit_rect((100, 100), rect(0.0, 0.0, f32::NAN, 100.0)), None);
    assert_eq!(fit_rect((100, 100), rect(f32::NAN, 0.0, 100.0, 100.0)), None);
    assert_eq!(fit_rect((100, 100), rect(0.0, f32::NAN, 100.0, 100.0)), None);
    assert_eq!(fit_rect((100, 100), rect(f32::INFINITY, 0.0, 100.0, 100.0)), None);

    // Extreme aspect ratios never round down to a 0-dimension rect.
    let (r_wide, _) = fit_rect((10000, 1), rect(0.0, 0.0, 100.0, 100.0)).expect("extreme wide fit");
    assert!(r_wide.w >= 1.0 && r_wide.w <= 100.0 && r_wide.h >= 1.0 && r_wide.h <= 100.0);
    let (r_tall, _) = fit_rect((1, 10000), rect(0.0, 0.0, 100.0, 100.0)).expect("extreme tall fit");
    assert!(r_tall.w >= 1.0 && r_tall.w <= 100.0 && r_tall.h >= 1.0 && r_tall.h <= 100.0);

    // 1920x1080 source fitted into 320x240 slot -> k = 320/1920 = 1/6, 320x180 centered vertically.
    let (r1, k1) = fit_rect((1920, 1080), rect(10.0, 20.0, 320.0, 240.0)).expect("16:9 fit");
    assert!((k1 - (320.0 / 1920.0)).abs() < 1e-4);
    assert_eq!(r1, rect(10.0, 50.0, 320.0, 180.0));

    // Small source (100x80) inside large slot (400x400) never upscales past 1.0.
    let (r2, k2) = fit_rect((100, 80), rect(0.0, 0.0, 400.0, 400.0)).expect("no upscale");
    assert_eq!(k2, 1.0);
    assert_eq!(r2, rect(150.0, 160.0, 100.0, 80.0));

    // Headless Thumbs(0) safely skips zero-size and non-window entries without panicking or creating a tree.
    let mut t = Thumbs::new(0);
    t.show(&[(1, rect(0.0, 0.0, 0.0, 100.0)), (2, rect(0.0, 0.0, 100.0, 0.0))], 8.0);
    assert!(t.is_empty());
    assert!(!t.has_tree());
    t.show(&[(123456, rect(0.0, 0.0, 120.0, 80.0))], 8.0);
    assert_eq!(t.len(), 0);
    t.clear();
}
