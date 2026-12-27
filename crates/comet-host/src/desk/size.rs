//! How big the pictures are. A narrow way carries few big ones: while much
//! moves, smaller ones go out, and so more of them. Once it stands still it is
//! sent in full.

use std::time::Duration;

use tokio::time::Instant;

/// What pictures are like while much moves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Step {
    pub scale: f64,
    pub fps: u32,
}

/// From a wide way to a narrow one: what it has to carry, in bits a second,
/// and what goes over it.
const STEPS: [(u32, Step); 4] = [
    (8_000_000, Step { scale: 1.0, fps: 120 }),
    (3_000_000, Step { scale: 0.75, fps: 60 }),
    (1_000_000, Step { scale: 0.5, fps: 30 }),
    (0, Step { scale: 0.5, fps: 15 }),
];
/// So much of the picture has to change at once. A line that is typed, or
/// something small that turns, does not blur all the rest.
pub(super) const MUCH: f32 = 0.08;
/// Nothing moved for so long: it stands still.
const CALM: Duration = Duration::from_millis(300);
/// A way that got wider is trusted after this.
const STAYS: Duration = Duration::from_secs(2);

#[derive(Debug)]
pub(super) struct Sizes {
    at: usize,
    bits: u32,
    /// Since when the way carries more than what goes over it now.
    wider: Option<Instant>,
    moved: Option<Instant>,
}

impl Sizes {
    pub fn new(bits: u32) -> Self {
        Self { at: fits(bits), bits, wider: None, moved: None }
    }

    /// So many bits a second is the way good for now.
    pub fn carries(&mut self, bits: u32, now: Instant) {
        self.bits = bits;
        // Too much makes a queue: that cannot wait.
        self.at = self.at.max(fits(bits));
        self.look(now);
    }

    fn look(&mut self, now: Instant) {
        // Right at the border it would go to and fro.
        let more = self.at > 0 && self.bits / 5 * 4 >= STEPS[self.at - 1].0;
        self.wider = more.then(|| self.wider.unwrap_or(now));
    }

    /// `share` of the picture is another than before.
    pub fn changed(&mut self, share: f32, now: Instant) {
        if share >= MUCH {
            self.moved = Some(now);
        }
    }

    /// What a picture that goes out now is like.
    pub fn step(&mut self, now: Instant) -> Step {
        while self.wider.is_some_and(|since| now - since >= STAYS) {
            (self.at, self.wider) = (self.at - 1, None);
            self.look(now);
        }
        let moves = self.moved.is_some_and(|at| now - at < CALM);
        STEPS[if moves { self.at } else { 0 }].1
    }

    /// When small pictures are over, if nothing moves until then.
    pub fn calm(&self) -> Option<Instant> {
        self.moved.map(|at| at + CALM)
    }
}

fn fits(bits: u32) -> usize {
    STEPS.iter().position(|(least, _)| bits >= *least).unwrap_or(STEPS.len() - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_ones_go_out_only_while_much_moves() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut sizes = Sizes::new(2_000_000);
        assert_eq!(sizes.step(at(0)).scale, 1.0, "nothing moved yet");
        sizes.changed(0.02, at(10));
        assert_eq!(sizes.step(at(10)).scale, 1.0, "a line was typed");
        sizes.changed(0.6, at(20));
        assert_eq!(sizes.step(at(20)), Step { scale: 0.5, fps: 30 });
        sizes.changed(0.02, at(310));
        assert_eq!(sizes.step(at(310)).scale, 0.5);
        assert_eq!(sizes.calm(), Some(at(320)));
        assert_eq!(sizes.step(at(320)).scale, 1.0, "it stands still");
    }

    #[test]
    fn a_narrower_way_counts_at_once_and_a_wider_one_after_a_while() {
        let start = Instant::now();
        let mut sizes = Sizes::new(10_000_000);
        let mut scale = |ms, bits| {
            let now = start + Duration::from_millis(ms);
            sizes.changed(1.0, now);
            sizes.carries(bits, now);
            sizes.step(now)
        };
        assert_eq!(scale(0, 10_000_000).scale, 1.0);
        assert_eq!(scale(10, 5_000_000).scale, 0.75);
        assert_eq!(scale(20, 700_000), Step { scale: 0.5, fps: 15 });
        assert_eq!(scale(30, 20_000_000).fps, 15, "it may be a slip");
        assert_eq!(scale(1_000, 3_100_000).fps, 15);
        assert_eq!(scale(2_030, 3_100_000).fps, 30, "one after the other");
        assert_eq!(scale(4_100, 3_100_000).fps, 30, "too close to the border");
        assert_eq!(scale(4_200, 20_000_000).fps, 30);
        assert_eq!(scale(6_200, 20_000_000).scale, 0.75);
        assert_eq!(scale(8_200, 20_000_000).scale, 1.0);
    }
}
