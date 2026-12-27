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
