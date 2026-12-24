//! What fingers on a flat glass mean: one moves, a tap clicks, two scroll or
//! spread, a finger that rests takes hold.

type Point = (f32, f32);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Act {
    /// One finger went this far; `at` is where it is now.
    Move { by: Point, at: Point },
    /// A short touch with so many fingers.
    Tap { fingers: usize, at: Point },
    /// Two fingers went this far together.
    Scroll { by: Point },
    /// Two fingers spread around a point.
    Zoom { by: f32, at: Point },
    /// The finger that took hold has left.
    Release,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Mode {
    #[default]
    Idle,
    /// Down and not moved yet.
    Still,
    Moving,
    Holding,
    /// Two fingers whose intent is not clear.
    Two,
    Scrolling,
    Zooming,
    /// What is left of a gesture that ended.
    Over,
}

#[derive(Debug, Default)]
pub struct Fingers {
    mode: Mode,
    since: f64,
    first: Point,
    /// The finger, or the middle of two.
    at: Point,
    span: f32,
    most: usize,
}

const SLACK: f32 = 6.0;
const SHORT: f64 = 300.0;

fn far(a: Point, b: Point) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

impl Fingers {
    /// Fingers came: `down` are all on the glass. `time` is in milliseconds.
    pub fn touch(&mut self, down: &[Point], time: f64) -> Option<Act> {
        let (at, span) = match *down {
            [] => return self.lift(&[], time),
            [a] => (a, 0.0),
            [a, b, ..] => (((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0), far(a, b)),
        };
        if self.mode == Mode::Idle {
            *self = Self { mode: Mode::Still, since: time, first: at, at, span, most: down.len() };
        }
        // A second finger starts anew, unless something is held.
        if down.len() > self.most {
            self.most = down.len();
            (self.first, self.at, self.span) = (at, at, span);
        }
        if down.len() >= 2 && matches!(self.mode, Mode::Still | Mode::Moving) {
            self.mode = Mode::Two;
            (self.first, self.at, self.span) = (at, at, span);
            return None;
        }
        if down.len() == 1 && matches!(self.mode, Mode::Two | Mode::Scrolling | Mode::Zooming) {
            return None;
        }
        let by = (at.0 - self.at.0, at.1 - self.at.1);
        match self.mode {
            Mode::Still if far(at, self.first) > SLACK => {
                self.mode = Mode::Moving;
                self.at = at;
                None
            }
            Mode::Moving | Mode::Holding if by != (0.0, 0.0) => {
                self.at = at;
                Some(Act::Move { by, at })
            }
            Mode::Two => {
                if (span - self.span).abs() > 16.0 {
                    self.mode = Mode::Zooming;
                    (self.at, self.span) = (at, span);
                } else if far(at, self.first) > SLACK {
                    self.mode = Mode::Scrolling;
                    self.at = at;
                }
                None
            }
            Mode::Scrolling => {
                self.at = at;
                Some(Act::Scroll { by })
            }
            Mode::Zooming => {
                let by = span / self.span.max(1.0);
                (self.at, self.span) = (at, span);
                Some(Act::Zoom { by, at })
            }
            _ => None,
        }
    }

    /// Fingers left; `down` are those that stay.
    pub fn lift(&mut self, down: &[Point], time: f64) -> Option<Act> {
        let act = match self.mode {
            Mode::Still | Mode::Two if time - self.since < SHORT => Some(Act::Tap { fingers: self.most, at: self.first }),
            Mode::Holding => Some(Act::Release),
            _ => None,
        };
        // Two fingers never leave at the same moment: the tap is told once.
        self.mode = if down.is_empty() { Mode::Idle } else { Mode::Over };
        act
    }

    /// The system took the touch away.
    pub fn cancel(&mut self) -> Option<Act> {
        let held = self.mode == Mode::Holding;
        self.mode = Mode::Idle;
        held.then_some(Act::Release)
    }

    /// The finger has rested for a while: whether it takes hold now, and
    /// where. `since` names the touch this was asked for.
    pub fn hold(&mut self, since: f64) -> Option<Point> {
        (self.mode == Mode::Still && self.since == since && self.most == 1).then(|| {
            self.mode = Mode::Holding;
            self.at
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tap_and_a_tap_with_two() {
        let mut f = Fingers::default();
        assert_eq!(f.touch(&[(10.0, 10.0)], 0.0), None);
        assert_eq!(f.touch(&[(12.0, 11.0)], 20.0), None);
        assert_eq!(f.lift(&[], 90.0), Some(Act::Tap { fingers: 1, at: (10.0, 10.0) }));
        f.touch(&[(10.0, 10.0)], 200.0);
        f.touch(&[(10.0, 10.0), (50.0, 10.0)], 210.0);
        assert_eq!(f.lift(&[(10.0, 10.0)], 260.0), Some(Act::Tap { fingers: 2, at: (30.0, 10.0) }));
        assert_eq!(f.lift(&[], 270.0), None);
        // A long one is no tap.
        f.touch(&[(10.0, 10.0)], 1000.0);
        assert_eq!(f.lift(&[], 1500.0), None);
    }

    #[test]
    fn one_moves_and_two_scroll_or_spread() {
        let mut f = Fingers::default();
        f.touch(&[(0.0, 0.0)], 0.0);
        f.touch(&[(8.0, 0.0)], 10.0);
        assert_eq!(f.touch(&[(10.0, 1.0)], 20.0), Some(Act::Move { by: (2.0, 1.0), at: (10.0, 1.0) }));
        assert_eq!(f.lift(&[], 30.0), None);
        f.touch(&[(0.0, 0.0), (40.0, 0.0)], 0.0);
        f.touch(&[(0.0, 10.0), (40.0, 10.0)], 10.0);
        assert_eq!(f.touch(&[(0.0, 15.0), (40.0, 15.0)], 20.0), Some(Act::Scroll { by: (0.0, 5.0) }));
        f.lift(&[], 30.0);
        f.touch(&[(0.0, 0.0), (40.0, 0.0)], 0.0);
        f.touch(&[(-10.0, 0.0), (50.0, 0.0)], 10.0);
        assert_eq!(f.touch(&[(-40.0, 0.0), (80.0, 0.0)], 20.0), Some(Act::Zoom { by: 2.0, at: (20.0, 0.0) }));
        // The finger that stays does not move the pointer.
        assert_eq!(f.lift(&[(80.0, 0.0)], 30.0), None);
        assert_eq!(f.touch(&[(90.0, 0.0)], 40.0), None);
        f.lift(&[], 50.0);
        assert_eq!(f.mode, Mode::Idle);
    }

    #[test]
    fn a_resting_finger_takes_hold() {
        let mut f = Fingers::default();
        f.touch(&[(5.0, 5.0)], 100.0);
        assert_eq!(f.hold(99.0), None);
        assert_eq!(f.hold(100.0), Some((5.0, 5.0)));
        assert_eq!(f.touch(&[(6.0, 5.0)], 500.0), Some(Act::Move { by: (1.0, 0.0), at: (6.0, 5.0) }));
        assert_eq!(f.lift(&[], 600.0), Some(Act::Release));
        f.touch(&[(5.0, 5.0)], 700.0);
        f.hold(700.0);
        assert_eq!(f.cancel(), Some(Act::Release));
    }
}
