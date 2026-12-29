use sheen_motion::{Animated, Motion, Spring, Style};
use std::time::{Duration, Instant};

#[test]
fn motion_nan_and_out_of_range_inputs_are_bounded() {
    let m = Motion::default();
    assert_eq!(m.wave(f32::NAN), Duration::ZERO);
    assert_eq!(m.wave(f32::INFINITY), Duration::ZERO);

    let s_hi = m.emerge(5.0).unwrap();
    let s_one = m.emerge(1.0).unwrap();
    assert!(s_hi.zeta > 0.0 && s_hi == s_one);

    assert!(Spring::new(0.0, 1.0).period() > Duration::ZERO);
    assert!(Spring::new(f32::NAN, 1.0).period() > Duration::ZERO);

    let calm = Motion { style: Style::Calm, ..Default::default() };
    assert_eq!(calm.emerge(5.0).unwrap().overshoot(), 0.0);
}

#[test]
fn large_displacement_animated_does_not_snap_prematurely() {
    let t0 = Instant::now();
    let spring = Spring::new(20.0, 1.0);
    let mut a = Animated::new(0.0);
    a.go(t0, 3000.0, Some(spring));
    let unit_settle = Duration::from_secs_f32(spring.settle(0.0005));
    assert!(!a.settled(t0 + unit_settle));
    assert!((a.value(t0 + unit_settle) - 3000.0).abs() > 1.0);
    assert!(a.left(t0, 1.0) > unit_settle);
}

#[test]
fn wcag_reduced_motion_crossfade_vs_instant_reduced() {
    // Default reduced motion preserves gentle pure-opacity crossfades while removing all spatial springs.
    let wcag = Motion { reduced: true, ..Default::default() };
    assert!(!wcag.instant_reduced);
    for spring in [wcag.panel(), wcag.retreat(), wcag.ring(), wcag.follow(), wcag.emerge(1.0), wcag.sink(), wcag.bounce(), wcag.swing(), wcag.feedback(), wcag.effects(), wcag.reflex()] {
        assert!(spring.is_none());
    }
    for spatial_dur in [wcag.wave(160.0), wcag.hop(), wcag.bloom(), wcag.flight(), wcag.gleam(), wcag.depart()] {
        assert_eq!(spatial_dur, Duration::ZERO);
    }
    assert_eq!(wcag.content_in(), Duration::from_millis(120));
    assert_eq!(wcag.content_out(), Duration::from_millis(90));
    assert_eq!(wcag.popover(), Duration::from_millis(120));
    assert_eq!(wcag.reflex_time(), Duration::from_millis(90));
    assert_eq!(wcag.reduced_fade(), Duration::from_millis(120));

    // Opt-in instant_reduced turns every duration into a 0 ms jump-cut.
    let instant = Motion { reduced: true, instant_reduced: true, ..Default::default() };
    assert!(instant.panel().is_none() && instant.effects().is_none() && instant.reflex().is_none());
    for d in [
        instant.content_in(),
        instant.content_out(),
        instant.popover(),
        instant.reflex_time(),
        instant.reduced_fade(),
        instant.wave(160.0),
        instant.hop(),
        instant.bloom(),
        instant.flight(),
        instant.gleam(),
        instant.depart(),
    ] {
        assert_eq!(d, Duration::ZERO);
    }
}

#[test]
fn four_motion_styles_dual_track_reflex_and_slow_mo() {
    let springy = Motion { style: Style::Springy, ..Default::default() };
    let calm = Motion { style: Style::Calm, ..Default::default() };
    let crisp = Motion { style: Style::Crisp, ..Default::default() };
    let expressive = Motion { style: Style::Expressive, ..Default::default() };

    for m in [springy, calm, crisp, expressive] {
        let eff = m.effects().expect("effects spring active");
        assert_eq!(eff.zeta, 1.0);
        assert_eq!(eff.overshoot(), 0.0);

        let rx = m.reflex().expect("reflex spring active");
        assert!((0.96..=1.0).contains(&rx.zeta));
        assert!(rx.omega > m.panel().unwrap().omega);
        assert!(m.reflex_time() > Duration::ZERO && m.reflex_time() < m.popover());

        assert_eq!(m.retreat().unwrap().overshoot(), 0.0);
        assert_eq!(m.sink().unwrap().overshoot(), 0.0);
        assert_eq!(m.ring().unwrap().overshoot(), 0.0);
        assert_eq!(m.feedback().unwrap().overshoot(), 0.0);
    }

    assert!(calm.hop().is_zero() && calm.flight().is_zero());
    assert!(crisp.panel().unwrap().omega > springy.panel().unwrap().omega);
    assert!(crisp.panel().unwrap().zeta >= 0.94);
    assert!(crisp.hop() < springy.hop() && crisp.flight() < springy.flight());
    assert!(expressive.panel().unwrap().omega < springy.panel().unwrap().omega);
    assert!(expressive.panel().unwrap().overshoot() > springy.panel().unwrap().overshoot());
    assert!(expressive.bounce().unwrap().zeta >= 0.42);

    let slow = Motion { slow_mo: true, ..springy };
    assert!((slow.panel().unwrap().omega - springy.panel().unwrap().omega * 0.25).abs() < 1e-4);
    assert!((slow.reflex().unwrap().omega - springy.reflex().unwrap().omega * 0.25).abs() < 1e-4);
    assert!(slow.popover().abs_diff(springy.popover() * 4) <= Duration::from_micros(10));
    assert!(slow.reflex_time().abs_diff(springy.reflex_time() * 4) <= Duration::from_micros(10));
}
