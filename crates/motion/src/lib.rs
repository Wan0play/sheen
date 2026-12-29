//! Springs that can be interrupted at any moment without a jump, and the motion
//! tokens the shell is built from. No OS code.

use std::time::{Duration, Instant};

/// A mass-1 spring. `omega` is the undamped angular frequency in rad/s, `zeta` the damping ratio.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    pub omega: f32,
    pub zeta: f32,
}

impl Spring {
    pub const fn new(omega: f32, zeta: f32) -> Self {
        Self { omega, zeta }
    }

    /// What Windows calls the period of a spring animation. Despite the name it is not the time of
    /// one oscillation but the inverse of the angular frequency (measured, not documented).
    pub fn period(&self) -> Duration {
        let omega = if self.omega.is_finite() { self.omega.max(1e-3) } else { 1.0 };
        Duration::from_secs_f32(1.0 / omega)
    }

    /// Position and velocity `t` seconds after starting at `x0` with velocity `v0`.
    pub fn sample(&self, x0: f32, v0: f32, target: f32, t: f32) -> (f32, f32) {
        let (w, z) = (self.omega, self.zeta);
        if !w.is_finite() || w <= 0.0 || !z.is_finite() || !t.is_finite() || t <= 0.0 || !x0.is_finite() || !v0.is_finite() || !target.is_finite() {
            return (x0, v0);
        }
        let z = z.max(0.0);
        let d = x0 - target;
        if (z - 1.0).abs() < 1e-3 {
            let c = v0 + w * d;
            let e = (-w * t).exp();
            return (target + (d + c * t) * e, (c - w * (d + c * t)) * e);
        }
        if z < 1.0 {
            let wd = w * (1.0 - z * z).sqrt();
            let e = (-z * w * t).exp();
            let b = (v0 + z * w * d) / wd;
            let (s, c) = (wd * t).sin_cos();
            let x = e * (d * c + b * s);
            let v = -z * w * x + e * wd * (b * c - d * s);
            return (target + x, v);
        }
        let s = (z * z - 1.0).sqrt();
        let r1 = -w / (z + s);
        let r2 = -w * (z + s);
        let c2 = (v0 - r1 * d) / (r2 - r1);
        let c1 = d - c2;
        let (e1, e2) = ((r1 * t).exp(), (r2 * t).exp());
        (target + c1 * e1 + c2 * e2, c1 * r1 * e1 + c2 * r2 * e2)
    }

    /// Time until the envelope is within `eps` of the travelled distance.
    pub fn settle(&self, eps: f32) -> f32 {
        if !self.omega.is_finite() || self.omega <= 0.0 || !self.zeta.is_finite() || self.zeta <= 0.0 {
            return 0.0;
        }
        let eps = if eps.is_finite() { eps.clamp(1e-9, 0.9999) } else { 1e-4 };
        let decay = if self.zeta <= 1.0 { self.zeta * self.omega } else { self.omega / (self.zeta + (self.zeta * self.zeta - 1.0).sqrt()) };
        if !decay.is_finite() || decay <= 1e-6 {
            return 0.0;
        }
        -eps.ln() / decay
    }

    pub fn overshoot(&self) -> f32 {
        if !self.zeta.is_finite() || self.zeta >= 1.0 {
            0.0
        } else {
            let z = self.zeta.max(0.0);
            (-z * std::f32::consts::PI / (1.0 - z * z).sqrt()).exp()
        }
    }
}

/// A value on a spring. Mirrors what the compositor runs, so a new target can start
/// from the exact position and velocity on screen.
#[derive(Clone, Copy, Debug)]
pub struct Animated {
    pub spring: Spring,
    from: f32,
    velocity: f32,
    target: f32,
    start: Instant,
    instant: bool,
}

impl Animated {
    pub fn new(value: f32) -> Self {
        Self { spring: Spring::new(15.0, 1.0), from: value, velocity: 0.0, target: value, start: Instant::now(), instant: true }
    }
    pub fn target(&self) -> f32 {
        self.target
    }
    fn settle_time(&self) -> f32 {
        let span = (self.from - self.target).abs().max((self.velocity / self.spring.omega.max(1e-3)).abs()).max(1.0);
        let eps = (0.0005 / span).max(1e-7);
        self.spring.settle(eps)
    }
    pub fn at(&self, now: Instant) -> (f32, f32) {
        if self.instant {
            return (self.target, 0.0);
        }
        let t = now.saturating_duration_since(self.start).as_secs_f32();
        if t > self.settle_time() {
            return (self.target, 0.0);
        }
        self.spring.sample(self.from, self.velocity, self.target, t)
    }
    pub fn value(&self, now: Instant) -> f32 {
        self.at(now).0
    }
    /// How long until it is within `eps` of its target and stays there.
    pub fn left(&self, now: Instant, eps: f32) -> Duration {
        if self.settled(now) {
            return Duration::ZERO;
        }
        let eps = if eps.is_finite() { eps.max(0.0) } else { 0.0 };
        let gone = now.saturating_duration_since(self.start).as_secs_f32();
        const STEP: f32 = 0.004;
        let steps = ((self.settle_time() - gone) / STEP).clamp(0.0, 25_000.0) as u32;
        let far = |i: &u32| (self.spring.sample(self.from, self.velocity, self.target, gone + *i as f32 * STEP).0 - self.target).abs() > eps;
        (0..=steps).rev().find(far).map_or(Duration::ZERO, |i| Duration::from_secs_f32((i + 1) as f32 * STEP))
    }
    pub fn settled(&self, now: Instant) -> bool {
        self.instant || now.saturating_duration_since(self.start).as_secs_f32() > self.settle_time()
    }
    pub fn set(&mut self, value: f32) {
        *self = Self { target: value, from: value, velocity: 0.0, instant: true, ..*self };
    }
    /// Head for `target`, keeping position and velocity. Returns the starting velocity.
    pub fn go(&mut self, now: Instant, target: f32, spring: Option<Spring>) -> f32 {
        let Some(spring) = spring else {
            self.set(target);
            return 0.0;
        };
        let (x, v) = self.at(now);
        *self = Self { spring, from: x, velocity: v, target, start: now, instant: (x - target).abs() < 1e-4 && v.abs() < 1e-3 };
        v
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Style {
    #[default]
    Springy,
    Calm,
    Crisp,
    Expressive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Speed {
    Relaxed,
    #[default]
    Normal,
    Snappy,
}

/// Every duration and spring in the shell comes from here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Motion {
    pub style: Style,
    pub speed: Speed,
    /// Windows' "Animation effects" is off: spatial springs and decorative motion are disabled,
    /// while pure opacity crossfades stay gentle unless `instant_reduced` is also set.
    pub reduced: bool,
    /// When `reduced` is true, skip pure opacity crossfades as well (0 ms jump-cuts).
    pub instant_reduced: bool,
    /// Motion Lab QA mode: dilates all motion to 0.25x speed.
    pub slow_mo: bool,
}

impl Motion {
    fn k(&self) -> f32 {
        let base = match self.speed {
            Speed::Relaxed => 0.72,
            Speed::Normal => 1.0,
            Speed::Snappy => 1.4,
        };
        if self.slow_mo {
            base * 0.25
        } else {
            base
        }
    }
    fn spring(&self, omega: f32, zeta: f32) -> Option<Spring> {
        if self.reduced {
            return None;
        }
        let (omega_scale, zeta) = match self.style {
            Style::Springy => (1.0, zeta),
            Style::Calm => (1.0, 1.0),
            Style::Crisp => (1.35, zeta.max(0.95)),
            Style::Expressive => (0.94, if zeta < 1.0 { (zeta * 0.78).clamp(0.42, 0.80) } else { 1.0 }),
        };
        Some(Spring::new(omega * omega_scale * self.k(), zeta))
    }
    fn time(&self, ms: f32) -> Duration {
        if self.reduced || !ms.is_finite() || ms <= 0.0 {
            Duration::ZERO
        } else {
            Duration::from_secs_f64(ms as f64 / 1000.0 / self.k() as f64)
        }
    }
    fn fade_time(&self, ms: f32, reduced_ms: u64) -> Duration {
        if self.reduced {
            if self.instant_reduced {
                Duration::ZERO
            } else if self.slow_mo {
                Duration::from_millis(reduced_ms.saturating_mul(4))
            } else {
                Duration::from_millis(reduced_ms)
            }
        } else {
            self.time(ms)
        }
    }
    /// Pure non-spatial effects (opacity, colour, glow): always critically damped (`zeta = 1.0`),
    /// never overshoots regardless of motion style.
    pub fn effects(&self) -> Option<Spring> {
        if self.reduced {
            return None;
        }
        Some(Spring::new(32.0 * self.k(), 1.0))
    }
    /// High-frequency reflex tier for 100x/day surfaces (Start, Switcher, Menu):
    /// rapid arrival with minimal or zero overshoot across every motion style.
    pub fn reflex(&self) -> Option<Spring> {
        if self.reduced {
            return None;
        }
        let (omega, zeta) = match self.style {
            Style::Calm => (40.0, 1.0),
            Style::Crisp => (44.0, 1.0),
            Style::Springy => (40.0, 0.98),
            Style::Expressive => (38.0, 0.96),
        };
        Some(Spring::new(omega * self.k(), zeta))
    }
    /// High-frequency reflex transition duration (~75 ms / k; 90 ms crossfade under WCAG reduced motion).
    pub fn reflex_time(&self) -> Duration {
        self.fade_time(75.0, 90)
    }
    /// Gentle opacity crossfade duration for WCAG 2.3.3 reduced motion
    /// (120 ms when `!instant_reduced`, `Duration::ZERO` when `instant_reduced`).
    pub fn reduced_fade(&self) -> Duration {
        if self.instant_reduced {
            Duration::ZERO
        } else if self.slow_mo {
            Duration::from_millis(480)
        } else {
            Duration::from_millis(120)
        }
    }
    /// The pill growing into a panel, an island opening.
    pub fn panel(&self) -> Option<Spring> {
        self.spring(18.0, 0.72)
    }
    /// Shrinking back never overshoots: a bounce on the way out reads as a glitch.
    pub fn retreat(&self) -> Option<Spring> {
        self.spring(21.0, 1.0)
    }
    /// The frame around what is chosen: there at once, without a swing, so fast keys are never ahead of it.
    pub fn ring(&self) -> Option<Spring> {
        self.spring(46.0, 1.0)
    }
    /// Dragged things finding their place, icon magnification, gliding pills & toggles.
    pub fn follow(&self) -> Option<Spring> {
        self.spring(25.0, 0.76)
    }
    pub fn content_in(&self) -> Duration {
        self.fade_time(150.0, 120)
    }
    pub fn content_out(&self) -> Duration {
        self.fade_time(80.0, 90)
    }
    pub fn popover(&self) -> Duration {
        self.fade_time(140.0, 120)
    }
    /// Light running over glass that opens.
    pub fn gleam(&self) -> Duration {
        self.time(950.0)
    }
    /// Coming over the edge of the screen. `near` is 1 at the pointer and falls to 0 far from it:
    /// what is close swings the most, so the bar looks fullest where the pointer is.
    pub fn emerge(&self, near: f32) -> Option<Spring> {
        let near = if near.is_finite() { near.clamp(0.0, 1.0) } else { 0.0 };
        self.spring(23.0 + 4.0 * near, 0.78 - 0.24 * near)
    }
    /// Going back over it, slowly enough to be followed.
    pub fn sink(&self) -> Option<Spring> {
        self.spring(13.0, 1.0)
    }
    /// How long that can be seen.
    pub fn depart(&self) -> Duration {
        self.time(320.0)
    }
    /// When the wave that starts at the pointer gets `far` away from it.
    pub fn wave(&self, far: f32) -> Duration {
        let far = if far.is_finite() { far } else { 0.0 };
        self.time((far / 8.0).clamp(0.0, 120.0))
    }
    /// Something small that was let go, or has just appeared.
    pub fn bounce(&self) -> Option<Spring> {
        self.spring(25.0, 0.42)
    }
    /// What hangs on the pointer swings back.
    pub fn swing(&self) -> Option<Spring> {
        self.spring(13.0, 0.5)
    }
    /// One hop of an icon, from the ground to the ground.
    pub fn hop(&self) -> Duration {
        match self.style {
            Style::Calm => Duration::ZERO,
            Style::Crisp => self.time(360.0),
            Style::Springy | Style::Expressive => self.time(520.0),
        }
    }
    /// Light spreading from a click.
    pub fn bloom(&self) -> Duration {
        self.time(420.0)
    }
    /// A picture on its way across the screen; not at all for those who like it calm.
    pub fn flight(&self) -> Duration {
        match self.style {
            Style::Calm => Duration::ZERO,
            Style::Crisp => self.time(380.0),
            Style::Springy | Style::Expressive => self.time(560.0),
        }
    }
    /// Hover and press feedback drawn by the app itself.
    pub fn feedback(&self) -> Option<Spring> {
        self.spring(32.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrives_and_overshoots_as_configured() {
        let s = Spring::new(15.0, 0.7);
        let peak = (0..2000).map(|i| s.sample(0.0, 0.0, 1.0, i as f32 / 1000.0).0).fold(0.0, f32::max);
        assert!((peak - 1.0 - s.overshoot()).abs() < 1e-3);
        assert!((s.sample(0.0, 0.0, 1.0, 3.0).0 - 1.0).abs() < 1e-4);
    }

    #[test]
    fn it_is_there_when_it_says_so() {
        let t0 = Instant::now();
        for z in [0.5, 0.78, 1.0, 1.6] {
            let mut a = Animated::new(0.0);
            assert_eq!(a.left(t0, 1.0), Duration::ZERO);
            a.go(t0, 300.0, Some(Spring::new(21.0, z)));
            let there = a.left(t0, 1.0);
            assert!((a.value(t0 + there - Duration::from_millis(4)) - 300.0).abs() > 1.0, "{z}: not sooner");
            for ms in (0..1000).step_by(5) {
                assert!((a.value(t0 + there + Duration::from_millis(ms)) - 300.0).abs() <= 1.0, "{z}: and it stays");
            }
            let later = a.left(t0 + there / 2, 1.0);
            assert!(later.abs_diff(there / 2) <= Duration::from_millis(5), "{z}: {later:?} of {there:?}");
        }
    }
    #[test]
    fn velocity_is_the_derivative() {
        for z in [0.5, 0.8, 1.0, 1.6] {
            let s = Spring::new(12.0, z);
            let h = 1e-3;
            for t in [0.05f32, 0.2, 0.5] {
                let d = (s.sample(3.0, -4.0, 8.0, t + h).0 - s.sample(3.0, -4.0, 8.0, t - h).0) / (2.0 * h);
                assert!((d - s.sample(3.0, -4.0, 8.0, t).1).abs() < 0.05, "zeta {z} t {t}");
            }
        }
    }

    #[test]
    fn interrupting_does_not_jump() {
        let t0 = Instant::now();
        let mut a = Animated::new(0.0);
        a.go(t0, 100.0, Some(Spring::new(15.0, 0.75)));
        let mid = t0 + Duration::from_millis(90);
        let (x, v) = a.at(mid);
        a.go(mid, 20.0, Some(Spring::new(19.0, 1.0)));
        let (x2, v2) = a.at(mid);
        assert!((x - x2).abs() < 1e-3 && (v - v2).abs() < 1e-2 && v > 0.0);
    }

    #[test]
    fn reduced_motion_crossfade_and_instant_modes() {
        // Default WCAG 2.3.3 reduced motion: zero spatial motion, gentle opacity crossfades.
        let m = Motion { reduced: true, ..Default::default() };
        assert!(!m.instant_reduced);
        assert!(m.panel().is_none() && m.retreat().is_none() && m.ring().is_none());
        assert!(m.follow().is_none() && m.emerge(0.5).is_none() && m.sink().is_none());
        assert!(m.bounce().is_none() && m.swing().is_none() && m.feedback().is_none());
        assert!(m.effects().is_none() && m.reflex().is_none());
        assert!(m.wave(200.0).is_zero() && m.hop().is_zero() && m.bloom().is_zero());
        assert!(m.flight().is_zero() && m.gleam().is_zero() && m.depart().is_zero());
        assert_eq!(m.content_in(), Duration::from_millis(120));
        assert_eq!(m.content_out(), Duration::from_millis(90));
        assert_eq!(m.popover(), Duration::from_millis(120));
        assert_eq!(m.reflex_time(), Duration::from_millis(90));
        assert_eq!(m.reduced_fade(), Duration::from_millis(120));

        let mut a = Animated::new(0.0);
        a.go(Instant::now(), 5.0, m.panel());
        assert_eq!(a.value(Instant::now()), 5.0);

        // Instant reduced motion: every spring is None and every duration is ZERO.
        let inst = Motion { reduced: true, instant_reduced: true, ..Default::default() };
        assert!(inst.panel().is_none() && inst.effects().is_none() && inst.reflex().is_none());
        assert!(inst.content_in().is_zero() && inst.content_out().is_zero());
        assert!(inst.popover().is_zero() && inst.reflex_time().is_zero() && inst.reduced_fade().is_zero());
        assert!(inst.wave(200.0).is_zero() && inst.hop().is_zero() && inst.bloom().is_zero());
        assert!(inst.flight().is_zero() && inst.gleam().is_zero() && inst.depart().is_zero());
    }

    #[test]
    fn dual_track_effects_four_styles_reflex_and_slow_mo() {
        assert_eq!(Style::default(), Style::Springy);
        let springy = Motion { style: Style::Springy, ..Default::default() };
        let calm = Motion { style: Style::Calm, ..Default::default() };
        let crisp = Motion { style: Style::Crisp, ..Default::default() };
        let expressive = Motion { style: Style::Expressive, ..Default::default() };

        // Effects track is ALWAYS critically damped (zeta == 1.0, zero overshoot).
        for m in [springy, calm, crisp, expressive] {
            let eff = m.effects().unwrap();
            assert_eq!(eff.zeta, 1.0);
            assert_eq!(eff.overshoot(), 0.0);
            assert!((eff.omega - 32.0).abs() < 1e-4);

            // Reflex tier stays fast and tightly damped across every style.
            let rx = m.reflex().unwrap();
            assert!(rx.omega >= 35.0 && rx.omega > m.panel().unwrap().omega);
            assert!((0.96..=1.0).contains(&rx.zeta), "{:?} reflex zeta {}", m.style, rx.zeta);
            assert!(m.reflex_time().abs_diff(Duration::from_millis(75)) <= Duration::from_micros(10));

            // Retreat, sink, ring, and feedback NEVER overshoot in any style.
            for s in [m.retreat().unwrap(), m.sink().unwrap(), m.ring().unwrap(), m.feedback().unwrap()] {
                assert_eq!(s.zeta, 1.0, "{:?} utility spring must stay critically damped", m.style);
                assert_eq!(s.overshoot(), 0.0);
            }
        }

        // Crisp: faster omega (* 1.35), magnetic damping (>= 0.95), shorter hop & flight.
        assert!((crisp.panel().unwrap().omega - springy.panel().unwrap().omega * 1.35).abs() < 1e-3);
        assert!(crisp.panel().unwrap().zeta >= 0.95);
        assert!(crisp.bounce().unwrap().zeta >= 0.95);
        assert!(!crisp.hop().is_zero() && crisp.hop() < springy.hop());
        assert!(!crisp.flight().is_zero() && crisp.flight() < springy.flight());

        // Expressive: lush elasticity (lower omega * 0.94, higher overshoot on panel/follow, clamped bounce).
        assert!((expressive.panel().unwrap().omega - springy.panel().unwrap().omega * 0.94).abs() < 1e-3);
        assert!(expressive.panel().unwrap().overshoot() > springy.panel().unwrap().overshoot());
        assert!(expressive.follow().unwrap().overshoot() > springy.follow().unwrap().overshoot());
        assert!((0.42..=0.80).contains(&expressive.bounce().unwrap().zeta));
        assert!((0.42..=0.80).contains(&expressive.swing().unwrap().zeta));

        // Slow-mo dilates speed to 0.25x (4x longer durations, 0.25x omega).
        let slow = Motion { slow_mo: true, ..springy };
        assert!((slow.panel().unwrap().omega - springy.panel().unwrap().omega * 0.25).abs() < 1e-4);
        assert!((slow.effects().unwrap().omega - springy.effects().unwrap().omega * 0.25).abs() < 1e-4);
        assert!((slow.reflex().unwrap().omega - springy.reflex().unwrap().omega * 0.25).abs() < 1e-4);
        assert!(slow.content_in().abs_diff(Duration::from_millis(600)) <= Duration::from_micros(10));
        assert!(slow.reflex_time().abs_diff(Duration::from_millis(300)) <= Duration::from_micros(10));
        assert_eq!(slow.reduced_fade(), Duration::from_millis(480));
        assert!(Motion { reduced: true, instant_reduced: true, slow_mo: true, ..Default::default() }.reduced_fade().is_zero());
    }

    #[test]
    fn the_wave_starts_at_the_pointer() {
        let m = Motion::default();
        assert!(m.wave(0.0).is_zero() && m.wave(-5.0).is_zero());
        assert!(m.wave(100.0) < m.wave(300.0) && m.wave(1e6) <= Duration::from_millis(121));
        assert!(m.emerge(1.0).unwrap().overshoot() > m.emerge(0.0).unwrap().overshoot());
    }

    #[test]
    fn leaving_can_be_seen() {
        for speed in [Speed::Relaxed, Speed::Normal, Speed::Snappy] {
            let m = Motion { speed, ..Default::default() };
            // Most of the way is behind it when it is gone, and not before a good part of the time has passed.
            let gone = |k: f32| m.sink().unwrap().sample(0.0, 0.0, 1.0, m.depart().as_secs_f32() * k).0;
            assert!(gone(1.0) > 0.9 && gone(0.2) < 0.3, "{speed:?}");
        }
        assert!(Motion { reduced: true, ..Default::default() }.depart().is_zero());
    }

    #[test]
    fn calm_never_overshoots() {
        let m = Motion { style: Style::Calm, ..Default::default() };
        assert_eq!(m.panel().unwrap().overshoot(), 0.0);
        assert_eq!(m.emerge(1.0).unwrap().overshoot(), 0.0);
        assert!(m.hop().is_zero());
    }

    #[test]
    fn guards_nan_zero_and_large_displacement() {
        let m = Motion::default();
        assert_eq!(m.wave(f32::NAN), Duration::ZERO);
        assert!(m.emerge(5.0).unwrap().zeta > 0.0);
        assert!(Spring::new(0.0, 1.0).period() > Duration::ZERO);
        assert!(Spring::new(f32::NAN, 1.0).period() > Duration::ZERO);

        let t0 = Instant::now();
        let spring = Spring::new(20.0, 1.0);
        let mut a = Animated::new(0.0);
        a.go(t0, 3000.0, Some(spring));
        let unit_settle = Duration::from_secs_f32(spring.settle(0.0005));
        assert!(!a.settled(t0 + unit_settle));
        assert!((a.value(t0 + unit_settle) - 3000.0).abs() > 1.0);
        assert!(a.left(t0, 1.0) > unit_settle);

        // Large overdamped zeta must not cancel r1/decay to zero in f32.
        let stiff = Spring::new(2000.0, 5000.0);
        let settle_t = stiff.settle(1e-4);
        assert!(settle_t > 0.0);
        let (x_mid, _) = stiff.sample(0.0, 0.0, 100.0, 10.0);
        assert!((x_mid - 86.4665).abs() < 0.05, "expected ~86.4665 at t=10, got {x_mid}");
        let (x_far, v_far) = stiff.sample(0.0, 0.0, 100.0, settle_t);
        assert!((x_far - 100.0).abs() < 0.05 && v_far.is_finite(), "overdamped cancellation: x={x_far}");

        // NaN/negative zeta and NaN eps stay finite and safe.
        assert_eq!(Spring::new(15.0, f32::NAN).sample(1.0, 2.0, 5.0, 0.5), (1.0, 2.0));
        assert!(Spring::new(15.0, -0.5).sample(0.0, 0.0, 10.0, 2.0).0.abs() <= 20.0);
        assert!(a.left(t0, f32::NAN) > Duration::ZERO);
    }
}
