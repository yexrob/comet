//! What fingers on a flat glass mean: one moves, a tap clicks, two scroll or
//! spread, a finger that rests takes hold.

type Point = (f32, f32);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Act {
    /// One finger went this far; `at` is where it is now.
    Move { by: Point, at: Point },
    /// A short touch with so many fingers.
    Tap { fingers: usize, at: Point },
    /// Two fingers went this far together, or one that scrolls.
    Scroll { by: Point },
    /// They left while they went this fast, in points per ms.
    Fling { speed: Point },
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
    /// How fast two fingers scroll, and when they moved last.
    speed: Point,
    last: f64,
    /// It came down to stop something.
    caught: bool,
    /// One finger scrolls, as on a page.
    pages: bool,
}

const SLACK: f32 = 6.0;
const SHORT: f64 = 300.0;
/// Fingers that rested this long before they left did not throw anything.
const REST: f64 = 50.0;
/// Nor did any slower than this.
const SLOW: f32 = 0.08;

fn far(a: Point, b: Point) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

impl Fingers {
    /// One finger scrolls, rather than move something.
    pub fn on_page() -> Self {
        Self { pages: true, ..Self::default() }
    }

    /// Fingers came: `down` are all on the glass. `time` is in milliseconds.
    pub fn touch(&mut self, down: &[Point], time: f64) -> Option<Act> {
        let (at, span) = match *down {
            [] => return self.lift(&[], time),
            [a] => (a, 0.0),
            [a, b, ..] => (((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0), far(a, b)),
        };
        if self.mode == Mode::Idle {
            let most = down.len();
            *self = Self { mode: Mode::Still, since: time, first: at, at, span, most, pages: self.pages, ..Self::default() };
        }
        // A second finger starts anew, unless something is held.
        let alone = self.most == 1;
        if down.len() > self.most {
            self.most = down.len();
            (self.first, self.at, self.span) = (at, at, span);
        }
        if down.len() >= 2 && (matches!(self.mode, Mode::Still | Mode::Moving) || alone && self.mode == Mode::Scrolling) {
            self.mode = Mode::Two;
            (self.first, self.at, self.span) = (at, at, span);
            return None;
        }
        if down.len() == 1 && self.most > 1 && matches!(self.mode, Mode::Two | Mode::Scrolling | Mode::Zooming) {
            return None;
        }
        let by = (at.0 - self.at.0, at.1 - self.at.1);
        match self.mode {
            Mode::Still if far(at, self.first) > SLACK => {
                self.mode = if self.pages { Mode::Scrolling } else { Mode::Moving };
                (self.at, self.last) = (at, time);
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
                    (self.at, self.speed, self.last) = (at, (0.0, 0.0), time);
                }
                None
            }
            Mode::Scrolling => {
                // Two fingers may be told of one after the other.
                let took = (time - self.last).max(4.0) as f32;
                let share = if took > 80.0 { 1.0 } else { 0.5 };
                self.speed.0 += (by.0 / took - self.speed.0) * share;
                self.speed.1 += (by.1 / took - self.speed.1) * share;
                (self.at, self.last) = (at, time);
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
        let quick = self.speed.0.hypot(self.speed.1) >= SLOW;
        let act = match self.mode {
            Mode::Still | Mode::Two if time - self.since < SHORT && !self.caught => {
                Some(Act::Tap { fingers: self.most, at: self.first })
            }
            Mode::Scrolling if time - self.last < REST && quick => Some(Act::Fling { speed: self.speed }),
            Mode::Holding => Some(Act::Release),
            _ => None,
        };
        // Two fingers never leave at the same moment: the tap is told once.
        self.mode = if down.is_empty() { Mode::Idle } else { Mode::Over };
        act
    }

    /// The finger that just came down stopped something that moved: that is
    /// all it does, unless it moves itself.
    pub fn caught(&mut self) {
        self.caught = true;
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
        (self.mode == Mode::Still && self.since == since && self.most == 1 && !self.caught).then(|| {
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

    /// Two fingers, `high` up, at `ms`.
    fn two(f: &mut Fingers, high: f32, ms: f64) -> Option<Act> {
        f.touch(&[(0.0, high), (40.0, high)], ms)
    }

    #[test]
    fn fingers_that_leave_while_they_scroll_throw_it() {
        let mut f = Fingers::default();
        for step in 0..8_u8 {
            two(&mut f, f32::from(step) * 8.0, f64::from(step) * 8.0);
        }
        let Some(Act::Fling { speed: (x, y) }) = f.lift(&[(0.0, 56.0)], 60.0) else { panic!() };
        assert!(x == 0.0 && (0.9..=1.0).contains(&y), "{y}");
        // The other one leaves a little later, and does nothing.
        assert_eq!(f.lift(&[], 70.0), None);
        // They came to rest first.
        for step in 0..8_u8 {
            two(&mut f, f32::from(step) * 8.0, 100.0 + f64::from(step) * 8.0);
        }
        assert_eq!(f.lift(&[], 220.0), None);
        // They were slow.
        for step in 0..40_u8 {
            two(&mut f, f32::from(step) * 0.5, 300.0 + f64::from(step) * 8.0);
        }
        assert_eq!(f.lift(&[], 620.0), None);
    }

    #[test]
    fn one_finger_scrolls_a_page() {
        let mut f = Fingers::on_page();
        for step in 0..8_u8 {
            let act = f.touch(&[(0.0, f32::from(step) * 8.0)], f64::from(step) * 8.0);
            assert_eq!(act, (step > 1).then_some(Act::Scroll { by: (0.0, 8.0) }));
        }
        assert!(matches!(f.lift(&[], 60.0), Some(Act::Fling { speed: (0.0, y) }) if y > 0.9));
        // The next touch as well. Another finger comes to it: they spread.
        f.touch(&[(0.0, 0.0)], 100.0);
        f.touch(&[(0.0, 8.0)], 110.0);
        assert_eq!(f.touch(&[(0.0, 9.0)], 120.0), Some(Act::Scroll { by: (0.0, 1.0) }));
        assert_eq!(f.touch(&[(0.0, 9.0), (40.0, 9.0)], 130.0), None);
        assert_eq!(f.touch(&[(-10.0, 9.0), (50.0, 9.0)], 140.0), None);
        assert!(matches!(f.touch(&[(-20.0, 9.0), (60.0, 9.0)], 150.0), Some(Act::Zoom { .. })));
        assert_eq!(f.lift(&[(60.0, 9.0)], 160.0), None);
        assert_eq!(f.touch(&[(60.0, 90.0)], 170.0), None);
        // It rests, and holds.
        f.lift(&[], 180.0);
        f.touch(&[(5.0, 5.0)], 200.0);
        assert_eq!(f.hold(200.0), Some((5.0, 5.0)));
        assert_eq!(f.touch(&[(9.0, 5.0)], 700.0), Some(Act::Move { by: (4.0, 0.0), at: (9.0, 5.0) }));
        assert_eq!(f.lift(&[], 800.0), Some(Act::Release));
    }

    #[test]
    fn a_finger_that_stops_something_is_no_tap() {
        let mut f = Fingers::default();
        f.touch(&[(5.0, 5.0)], 0.0);
        f.caught();
        assert_eq!(f.lift(&[], 80.0), None);
        f.touch(&[(5.0, 5.0)], 100.0);
        f.caught();
        assert_eq!(f.hold(100.0), None);
        // It may go on to do something else.
        f.touch(&[(5.0, 15.0)], 700.0);
        assert_eq!(f.touch(&[(5.0, 16.0)], 708.0), Some(Act::Move { by: (0.0, 1.0), at: (5.0, 16.0) }));
        f.lift(&[], 720.0);
        // The next one is a tap again.
        f.touch(&[(5.0, 5.0)], 800.0);
        assert_eq!(f.lift(&[], 880.0), Some(Act::Tap { fingers: 1, at: (5.0, 5.0) }));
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
