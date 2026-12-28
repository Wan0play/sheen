//! Black-box acceptance tests for Sheen v1.2 `sheen-platform` (V2, V9, F2, F4, F5, F6, F7, F9, 1.1.1/1.1.2 invariants).
use sheen_core::config::Hotkeys;
use sheen_platform::audio::{route_app_output, Session, Sound};
use sheen_platform::clipboard::{owner, read_changed, read_changed_with_privacy, Clip};
use sheen_platform::image::{icon_fill_ratio, normalize_icon, Pixels};
use sheen_platform::keys::{parse_combo, set_hotkeys, Bindings};
use sheen_platform::locker::{suspend_process, who_locks};
use sheen_platform::media::pick_session_index;
use sheen_platform::netproc::{connections, Proto};
use sheen_platform::power::{display_rates, kelvin_gamma_ramp, linked_brightness_targets, Screen};
use sheen_platform::taskbar::{kept_free, PLACE};
use sheen_platform::tray::{double_click_time, owner_pid, Icon};
use sheen_platform::wallpaper::{blurred, dither, Picture};
use sheen_platform::wins::{format_guid, is_start, parse_guid_bytes, parse_guid_str, parse_virtual_desktop_ids, virtual_desktops};
use std::io::Write;
use std::net::TcpListener;
use std::time::Duration;

#[test]
fn v2_wallpaper_dither_is_deterministic_non_uniform_and_preserves_alpha() {
    let mut pix = Pixels { w: 24, h: 24, bgra: (0..(24 * 24)).flat_map(|i| [((i * 3) % 150) as u8, ((i * 5) % 150) as u8, 120, if i % 7 == 0 { 160 } else { 255 }]).collect() };
    let original = pix.clone();
    let mut second = pix.clone();

    dither(&mut pix);
    dither(&mut second);

    assert_eq!(pix, second, "dither must be deterministic");
    assert_ne!(pix.bgra, original.bgra, "dither must perturb gradients");

    for (before, after) in original.bgra.as_chunks::<4>().0.iter().zip(pix.bgra.as_chunks::<4>().0) {
        assert_eq!(before[3], after[3], "alpha must remain unchanged");
        for c in 0..3 {
            assert!((after[c] as i16 - before[c] as i16).abs() <= 1, "delta must be within +-1 LSB");
            assert!(after[c] <= after[3], "premultiplied BGRA bound B,G,R <= A");
        }
    }

    // Zero-alpha pixels stay zero-alpha and zero RGB.
    let mut transparent = Pixels { w: 8, h: 8, bgra: vec![0; 8 * 8 * 4] };
    dither(&mut transparent);
    assert!(transparent.bgra.iter().all(|&b| b == 0));

    let haze = blurred(&Picture::Colour(30, 60, 110), 16, 16, 2, true).expect("blurred solid");
    assert_eq!((haze.w, haze.h), (16, 16));
}

#[test]
fn v9_normalize_icon_scales_full_bleed_square_to_86_percent_and_keeps_circle_at_100_percent() {
    let square = Pixels { w: 64, h: 64, bgra: [210, 140, 60, 255].repeat(64 * 64) };
    assert!(icon_fill_ratio(&square) >= 0.78);
    let norm_sq = normalize_icon(square);
    assert_eq!((norm_sq.w, norm_sq.h), (64, 64));
    assert_eq!(norm_sq.bgra[3], 0, "outer border after 86% optical scale must be transparent");
    let area_frac = norm_sq.bgra.as_chunks::<4>().0.iter().filter(|q| q[3] > 128).count() as f32 / (64.0 * 64.0);
    assert!((0.68..=0.79).contains(&area_frac), "expected ~0.86^2 (~0.74) opaque area, got {area_frac}");
    assert_eq!(normalize_icon(norm_sq.clone()), norm_sq);

    // Circular icon silhouette has lower fill ratio & empty corners -> stays at 100%.
    let mut circle = Pixels { w: 64, h: 64, bgra: vec![0; 64 * 64 * 4] };
    let (cx, cy, r) = (31.5f32, 31.5f32, 30.0f32);
    for y in 0..64 {
        for x in 0..64 {
            let d = (x as f32 - cx).hypot(y as f32 - cy);
            let a = ((r + 0.5 - d).clamp(0.0, 1.0) * 255.0).round() as u8;
            let at = (y * 64 + x) * 4;
            circle.bgra[at..at + 4].copy_from_slice(&[a, a, a, a]);
        }
    }
    assert!(icon_fill_ratio(&circle) < 0.80);
    assert_eq!(normalize_icon(circle.clone()), circle);
}

#[test]
fn f2_virtual_desktop_guids_is_start_and_hotkeys_bindings() {
    let raw = [0x44, 0x33, 0x22, 0x11, 0x66, 0x55, 0x88, 0x77, 0x99, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF, 0x00];
    let guid = parse_guid_bytes(&raw).expect("guid");
    let formatted = format_guid(&guid);
    assert_eq!(formatted, "{11223344-5566-7788-99AA-BBCCDDEEFF00}");
    assert_eq!(parse_guid_str(&formatted), Some(guid));

    let mut blob = raw.to_vec();
    blob.extend_from_slice(&[1, 0, 0, 0, 2, 0, 3, 0, 4, 5, 6, 7, 8, 9, 10, 11]);
    assert_eq!(parse_virtual_desktop_ids(&blob).len(), 2);

    // Live virtual_desktops() enumeration never panics.
    let _ = virtual_desktops();

    // 1.1.1 invariant: invalid/zero HWND is never Start menu.
    assert!(!is_start(0));

    // Configurable hotkeys parse & bind cleanly without breaking Win+Q/Win+S alt.
    let hk = Hotkeys::default();
    let b = Bindings::from_hotkeys(&hk);
    assert!(b.shortcuts.is_some());
    assert!(b.mic_mute.is_some());
    assert!(b.search.is_some());
    assert!(b.search_alt.is_some());
    assert_eq!(parse_combo("Win"), None);
    assert!(parse_combo("Win+Shift+M").is_some_and(|c| c.win && c.shift && !c.ctrl && !c.alt));
    set_hotkeys(&hk);
}

#[test]
fn f4_audio_defaults_and_safe_route_probe() {
    let sess = Session::default();
    assert_eq!(sess.output_id, None);
    assert_eq!(sess.pid, 0);

    let snd = Sound::default();
    assert!(!snd.mic_muted);
    assert!(!snd.has_mic);
    assert!(snd.devices.is_empty());

    // Safe route probe on invalid PID/device must not panic (either Err or graceful no-op).
    let _ = route_app_output(0, "");
}

#[test]
fn f5_clipboard_privacy_read_signatures_are_non_destructive() {
    let _ = owner();
    let mut seq = 0u32;
    let first: Option<(Clip, bool)> = read_changed_with_privacy(0, &mut seq);
    if seq != 0 {
        assert_eq!(read_changed(0, &mut seq), None, "unchanged sequence must return None");
        assert_eq!(read_changed_with_privacy(0, &mut seq), None);
    }
    let _ = first;
}

#[test]
fn f6_locker_who_locks_netproc_connections_and_suspend_safety() {
    let path = std::env::temp_dir().join(format!("sheen-v12-lock-{}.tmp", std::process::id()));
    let mut file = std::fs::OpenOptions::new().create(true).write(true).truncate(true).open(&path).unwrap();
    writeln!(file, "locked").unwrap();
    file.flush().unwrap();

    let lockers = who_locks(&path.to_string_lossy()).expect("who_locks");
    let me = std::process::id();
    assert!(lockers.iter().any(|l| l.pid == me), "current pid {me} must appear in {lockers:?}");
    drop(file);
    let _ = std::fs::remove_file(&path);

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let conns = connections();
    assert!(conns.iter().any(|c| c.pid == me && c.proto == Proto::Tcp && c.local_port == port));
    drop(listener);

    // Invalid/self/system PIDs must never be suspended.
    assert!(!suspend_process(0, true));
    assert!(!suspend_process(me, true));
    assert!(!suspend_process(me, false));
}

#[test]
fn f7_power_kelvin_gamma_ramp_bounds_linked_brightness_and_display_rates() {
    let warm = kelvin_gamma_ramp(2700);
    let neutral = kelvin_gamma_ramp(6500);
    assert_eq!(kelvin_gamma_ramp(1500), warm, "below 2700K must clamp");
    assert_eq!(kelvin_gamma_ramp(9000), neutral, "above 6500K must clamp");
    assert!(warm[255] > warm[256 + 255] && warm[256 + 255] > warm[512 + 255]);
    for ch in 0..3 {
        assert!(warm[ch * 256..(ch + 1) * 256].windows(2).all(|w| w[0] <= w[1]));
    }

    let screens = [Screen { monitor: 10, level: 0.5 }, Screen { monitor: 20, level: 0.25 }];
    assert_eq!(linked_brightness_targets(&screens, 10, 0.75), vec![(10, 0.75), (20, 0.5)]);

    // Enumerating display rates never panics.
    let rates = display_rates();
    for m in &rates {
        assert!(m.width > 0 && m.height > 0);
    }
}

#[test]
fn f9_media_pick_session_index_prioritizes_pinned_player() {
    let apps = vec!["msedge.exe".to_string(), "Spotify.exe".to_string(), "vlc.exe".to_string()];
    assert_eq!(pick_session_index(&apps, Some("spotify"), Some("msedge.exe"), Some("msedge.exe")), Some(1));
    assert_eq!(pick_session_index(&apps, Some("missing.exe"), Some("vlc"), Some("msedge.exe")), Some(2));
    assert_eq!(pick_session_index(&apps, None, None, Some("msedge.exe")), Some(0));
    assert_eq!(pick_session_index(&[], Some("spotify"), None, None), None);
}

#[test]
fn tray_and_taskbar_1_1_2_invariants() {
    assert_eq!(PLACE, "--strip");
    let mut icon = Icon::default();
    assert!(!icon.available(), "icon without image is not available");
    icon.image = Some(std::sync::Arc::new(Pixels { w: 16, h: 16, bgra: vec![255; 16 * 16 * 4] }));
    assert!(icon.available());
    assert!(!icon.of_windows());
    assert_eq!(owner_pid(&icon), 0);
    assert!(double_click_time() >= Duration::from_millis(50));

    let _ = kept_free(|_| None);
}
