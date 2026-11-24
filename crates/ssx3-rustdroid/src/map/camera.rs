//! The follow view's zoom: it reaches further ahead of the player the faster
//! they go, eased so that it never pumps.
//!
//! - The target is a few seconds of travel ahead ([`LOOK_AHEAD`] at the
//!   player's speed over the snow, height left out: a long drop is not a
//!   reason to zoom out), between [`MIN_AHEAD`] and [`MAX_AHEAD`].
//! - The speed is smoothed first ([`SPEED_LAG`]): landings, tricks and
//!   bumps change it for a moment only.
//! - The view follows the target as a critically damped spring (no
//!   overshoot, no sudden start): most of the way out in about two seconds
//!   when the player speeds up, back in more slowly (about four) when they
//!   slow down, so a wobble in speed hardly moves it.
//!
//! The player stays at a fixed point below the view's centre (`draw.rs`), so
//! what the zoom adds is all ahead.

/// The nearest the view reaches ahead of the player (cm): standing still.
pub const MIN_AHEAD: f32 = 15_000.0;
/// The furthest (cm).
pub const MAX_AHEAD: f32 = 34_000.0;
/// Seconds of travel ahead the view reaches (plus [`BASE_AHEAD`]).
pub const LOOK_AHEAD: f32 = 4.0;
/// What the view reaches at any speed (cm).
pub const BASE_AHEAD: f32 = 11_000.0;
/// Speed smoothing time constant (s).
pub const SPEED_LAG: f32 = 0.5;
/// Spring rates (1/s): zooming out, zooming back in.
pub const RATE_OUT: f32 = 2.5;
pub const RATE_IN: f32 = 1.0;

/// How far ahead the view reaches for a steady `speed` (cm/s).
pub fn target(speed: f32) -> f32 {
    (BASE_AHEAD + LOOK_AHEAD * speed.max(0.0)).clamp(MIN_AHEAD, MAX_AHEAD)
}

/// The zoom's state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Zoom {
    /// How far ahead the view reaches now (cm).
    pub ahead: f32,
    /// Its rate of change (cm/s).
    rate: f32,
    /// The smoothed speed (cm/s).
    speed: f32,
}

impl Zoom {
    /// At rest for `speed`.
    pub fn new(speed: f32) -> Self {
        Self {
            ahead: target(speed),
            rate: 0.0,
            speed,
        }
    }

    /// `dt` seconds later, the player going at `speed` (cm/s over the snow).
    pub fn update(&mut self, speed: f32, dt: f32) -> f32 {
        if dt.is_nan() || dt <= 0.0 || !speed.is_finite() {
            return self.ahead;
        }
        self.speed += (speed - self.speed) * (1.0 - (-dt / SPEED_LAG).exp());
        let goal = target(self.speed);
        let w = if goal > self.ahead { RATE_OUT } else { RATE_IN };
        // The critically damped spring's exact step towards a fixed goal.
        let y = self.ahead - goal;
        let k = self.rate + w * y;
        let e = (-w * dt).exp();
        self.ahead = goal + (y + k * dt) * e;
        self.rate = (self.rate - w * k * dt) * e;
        self.ahead = self.ahead.clamp(MIN_AHEAD * 0.9, MAX_AHEAD * 1.1);
        self.ahead
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Run at 30 Hz for `secs`, the speed given by `f(t)`; every `ahead`.
    fn run(z: &mut Zoom, secs: f32, f: impl Fn(f32) -> f32) -> Vec<f32> {
        let dt = 1.0 / 30.0;
        (0..(secs / dt) as usize)
            .map(|i| z.update(f(i as f32 * dt), dt))
            .collect()
    }

    #[test]
    fn the_target_follows_speed_within_bounds() {
        assert_eq!(target(0.0), MIN_AHEAD);
        assert_eq!(target(10_000.0), MAX_AHEAD);
        // 100 km/h (2,778 cm/s): about 220 m.
        let t = target(2_778.0);
        assert!((21_000.0..23_000.0).contains(&t), "{t}");
        assert!(target(2_000.0) < target(3_000.0));
    }

    #[test]
    fn speeding_up_zooms_out_smoothly_without_overshoot() {
        let mut z = Zoom::new(500.0);
        let start = z.ahead;
        let goal = target(4_000.0);
        let a = run(&mut z, 6.0, |_| 4_000.0);
        // Monotonic, never past the goal.
        assert!(a.windows(2).all(|w| w[1] >= w[0] - 0.01), "not monotonic");
        assert!(a.iter().all(|x| *x <= goal + 1.0));
        // No jump at the start: the first frame moves under 1 % of the way.
        assert!(a[0] - start < 0.01 * (goal - start), "{}", a[0] - start);
        // Most of the way in two seconds, there by six.
        assert!(a[59] - start > 0.75 * (goal - start), "{}", a[59]);
        assert!((a.last().unwrap() - goal).abs() < 0.01 * goal);
    }

    #[test]
    fn slowing_down_zooms_back_in_more_slowly() {
        let time_to_90 = |from: f32, to: f32| {
            let mut z = Zoom::new(from);
            let (a, b) = (target(from), target(to));
            let out = run(&mut z, 10.0, |_| to);
            out.iter()
                .position(|x| (x - a).abs() >= 0.9 * (b - a).abs())
                .unwrap() as f32
                / 30.0
        };
        let out = time_to_90(500.0, 4_000.0);
        let back = time_to_90(4_000.0, 500.0);
        assert!(out < 2.6 && back > out * 1.4, "out {out} s, back {back} s");
    }

    #[test]
    fn a_wobbling_speed_does_not_pump() {
        // 90 to 110 km/h and back, twice a second (bumps, tricks).
        let mut z = Zoom::new(2_778.0);
        let a = run(&mut z, 8.0, |t| {
            2_778.0 + 280.0 * (t * std::f32::consts::TAU * 2.0).sin()
        });
        let tail = &a[120..];
        let (lo, hi) = tail
            .iter()
            .fold((f32::MAX, f32::MIN), |(l, h), x| (l.min(*x), h.max(*x)));
        // The raw target swings by about 22 m (10 %); the view by under 1 %.
        let swing = target(3_058.0) - target(2_498.0);
        assert!(swing > 2_000.0);
        assert!(hi - lo < 0.01 * hi, "{lo} .. {hi}");
    }

    #[test]
    fn a_brief_spike_barely_moves_it() {
        // A landing: twice the speed for a fifth of a second.
        let mut z = Zoom::new(1_500.0);
        let base = z.ahead;
        let a = run(&mut z, 3.0, |t| if t < 0.2 { 3_000.0 } else { 1_500.0 });
        let peak = a.iter().cloned().fold(0.0, f32::max);
        // Under a fifth of the way to what it would be if it lasted (a few
        // metres on 170).
        assert!(
            peak - base < 0.2 * (target(3_000.0) - base),
            "{}",
            peak - base
        );
    }

    #[test]
    fn odd_steps_are_safe() {
        let mut z = Zoom::new(1_000.0);
        let a = z.ahead;
        assert_eq!(z.update(5_000.0, 0.0), a);
        assert_eq!(z.update(f32::NAN, 0.1), a);
        // A long stall (the app was paused): no overshoot, no NaN.
        let x = z.update(5_000.0, 5.0);
        assert!(x.is_finite() && x <= MAX_AHEAD * 1.1, "{x}");
    }
}
