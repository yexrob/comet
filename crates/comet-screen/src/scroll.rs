//! Scrolling that goes on after the fingers have left, slower and slower, as
//! it does on the phone itself.

use std::time::Instant;

/// After so many ms, e^(-DRAG * ms) of the speed is left.
const DRAG: f64 = 0.0022;
/// Slower than this, in points per ms, nobody sees it move.
const STILL: f64 = 0.014;
/// A finger that stops anything quicker only stops it: it is no tap.
const QUICK: f64 = 0.06;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fling {
    /// At first, in points per ms.
    speed: (f64, f64),
    at: Instant,
}

impl Fling {
    pub fn new(speed: (f64, f64), at: Instant) -> Self {
        Self { speed, at }
    }

    /// How much of the speed is left.
    fn left(&self, now: Instant) -> f64 {
        (-DRAG * now.saturating_duration_since(self.at).as_secs_f64() * 1000.0).exp()
    }

    fn quick(&self, now: Instant) -> f64 {
        self.speed.0.hypot(self.speed.1) * self.left(now)
    }

    /// How far it has gone, in points.
    pub fn far(&self, now: Instant) -> (f64, f64) {
        let ms = (1.0 - self.left(now)) / DRAG;
        (self.speed.0 * ms, self.speed.1 * ms)
    }

    pub fn over(&self, now: Instant) -> bool {
        self.quick(now) < STILL
    }

    /// Whether a finger that comes down now is meant to stop it.
    pub fn catches(&self, now: Instant) -> bool {
        self.quick(now) > QUICK
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn it_slows_down_and_ends() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let fling = Fling::new((0.0, -2.0), start);
        assert_eq!(fling.far(start), (0.0, 0.0));
        // Hardly slower at first: the content goes on as the finger left it.
        let (x, y) = fling.far(at(10));
        assert!(x == 0.0 && (-20.0..-19.5).contains(&y), "{y}");
        let (first, second) = (fling.far(at(300)).1, fling.far(at(600)).1 - fling.far(at(300)).1);
        assert!(first < second && second < 0.0, "{first} {second}");
        assert!(fling.catches(at(1000)) && !fling.over(at(1000)));
        assert!(!fling.catches(at(1700)) && !fling.over(at(1700)));
        assert!(fling.over(at(2400)));
        // It never gets farther than this.
        assert!(fling.far(at(60_000)).1 > -2.0 / DRAG - 1.0);
    }
}
