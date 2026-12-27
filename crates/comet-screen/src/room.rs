//! Fits a window into the room it has on the phone, and moves it there.

use crate::Place;

type Point = (f32, f32);

/// What there is to see: usually from 0, 0 to the size of the screen, more
/// when something sticks out of a window. In the screen's pixels.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Extent {
    pub x: f32,
    pub y: f32,
    pub wide: f32,
    pub high: f32,
}

impl Extent {
    /// Both, and what is between them.
    pub fn with(self, other: Self) -> Self {
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        let (right, low) = ((self.x + self.wide).max(other.x + other.wide), (self.y + self.high).max(other.y + other.high));
        Self { x, y, wide: right - x, high: low - y }
    }
}

/// Where a window may show, in points of the view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Room {
    pub x: f32,
    pub y: f32,
    pub wide: f32,
    pub high: f32,
    /// So much of its lower part is behind the keyboard. The window keeps its
    /// size, and shows as much as there is room for.
    pub low: f32,
    /// How many times larger it is than it would fit.
    pub zoom: f32,
    /// What of the window is to be in the middle, as far as its edges allow.
    pub mid: Option<Point>,
    /// What is lower than the room is at the top of it, not in its middle.
    pub hangs: bool,
}

pub const NEAREST: f32 = 3.0;

impl Room {
    pub fn new(x: f32, y: f32, wide: f32, high: f32) -> Self {
        Self { x, y, wide: wide.max(1.0), high: high.max(1.0), low: 0.0, zoom: 1.0, mid: None, hangs: false }
    }

    /// The middle of what is not covered.
    fn center(&self) -> Point {
        (self.x + self.wide / 2.0, self.y + (self.high - self.low) / 2.0)
    }

    pub fn place(&self, seen: Extent) -> Place {
        let scale = (self.wide / seen.wide.max(1.0)).min(self.high / seen.high.max(1.0)) * self.zoom;
        let over = if self.hangs { 0.0 } else { 0.5 };
        let axis = |start: f32, room: f32, low: f32, over: f32, from: f32, size: f32, mid: Option<f32>| {
            let (free, long) = (room - low, size * scale);
            let rest = start + (room - long) * over;
            let at = if long <= free {
                rest.min(start + free - long)
            } else {
                mid.map_or(rest, |mid| start + free / 2.0 - (mid - from) * scale).clamp(start + free - long, start)
            };
            at - from * scale
        };
        Place {
            x: axis(self.x, self.wide, 0.0, 0.5, seen.x, seen.wide, self.mid.map(|m| m.0)),
            y: axis(self.y, self.high, self.low, over, seen.y, seen.high, self.mid.map(|m| m.1)),
            scale,
        }
    }

    /// What is in the middle now, with no regard to what was wished for.
    fn middle(&self, place: Place) -> Point {
        let (x, y) = self.center();
        ((x - place.x) / place.scale, (y - place.y) / place.scale)
    }

    /// Moves it, and says how much of that its edges did not allow.
    pub fn push(&mut self, by: Point, seen: Extent) -> Point {
        let before = self.place(seen);
        let (x, y) = self.middle(before);
        self.mid = Some((x - by.0 / before.scale, y - by.1 / before.scale));
        let after = self.place(seen);
        self.mid = Some(self.middle(after));
        (by.0 - (after.x - before.x), by.1 - (after.y - before.y))
    }

    /// Makes it larger or smaller around a point of the view.
    pub fn spread(&mut self, by: f32, at: Point, seen: Extent) {
        let before = self.place(seen);
        let held = ((at.0 - before.x) / before.scale, (at.1 - before.y) / before.scale);
        self.zoom = (self.zoom * by).clamp(1.0, NEAREST);
        let scale = self.place(seen).scale;
        let (x, y) = self.center();
        self.mid = Some((held.0 + (x - at.0) / scale, held.1 + (y - at.1) / scale));
        self.mid = Some(self.middle(self.place(seen)));
    }

    /// Whether a finger can move the window itself.
    pub fn is_loose(&self, seen: Extent) -> bool {
        let scale = self.place(seen).scale;
        seen.wide * scale > self.wide + 0.5 || seen.high * scale > self.high - self.low + 0.5
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Extent = Extent { x: 0.0, y: 0.0, wide: 500.0, high: 800.0 };

    /// Where the corners of what is seen lie.
    fn lies(room: &Room, seen: Extent) -> [f32; 4] {
        let Place { x, y, scale } = room.place(seen);
        let (left, top) = (x + seen.x * scale, y + seen.y * scale);
        [left, top, left + seen.wide * scale, top + seen.high * scale].map(|n| (n * 10.0).round() / 10.0)
    }

    #[test]
    fn it_fits_and_makes_way() {
        let mut room = Room::new(10.0, 100.0, 250.0, 500.0);
        assert_eq!(lies(&room, WINDOW), [10.0, 150.0, 260.0, 550.0]);
        // A menu that sticks out at the left: all of it is a little smaller.
        let menu = WINDOW.with(Extent { x: -125.0, y: 100.0, wide: 200.0, high: 300.0 });
        assert_eq!(lies(&room, menu), [10.0, 190.0, 260.0, 510.0]);
        // The keyboard comes: there is just enough room left over it.
        room.low = 60.0;
        assert_eq!(lies(&room, WINDOW), [10.0, 140.0, 260.0, 540.0]);
        // Now there is not. What is written shows, as far as the edges allow.
        room.low = 300.0;
        assert_eq!(room.place(WINDOW).scale, 0.5);
        room.mid = Some((0.0, 0.0));
        assert_eq!(lies(&room, WINDOW), [10.0, 100.0, 260.0, 500.0]);
        room.mid = Some((0.0, 500.0));
        assert_eq!(lies(&room, WINDOW), [10.0, -50.0, 260.0, 350.0]);
        room.mid = Some((0.0, 790.0));
        assert_eq!(lies(&room, WINDOW), [10.0, -100.0, 260.0, 300.0]);
    }

    #[test]
    fn what_hangs_is_at_the_top() {
        let mut room = Room { hangs: true, ..Room::new(10.0, 100.0, 250.0, 500.0) };
        assert_eq!(lies(&room, WINDOW), [10.0, 100.0, 260.0, 500.0]);
        room.low = 60.0;
        assert_eq!(lies(&room, WINDOW), [10.0, 100.0, 260.0, 500.0]);
        // A narrow one is in the middle all the same.
        let narrow = Extent { wide: 250.0, ..WINDOW };
        room.low = 0.0;
        assert_eq!(lies(&room, narrow), [56.9, 100.0, 213.1, 600.0]);
    }

    #[test]
    fn a_finger_moves_it_until_its_edge() {
        let mut room = Room::new(10.0, 100.0, 250.0, 400.0);
        assert!(!room.is_loose(WINDOW));
        assert_eq!(room.push((5.0, 7.0), WINDOW), (5.0, 7.0));
        // Two times larger, around its upper left corner.
        room.spread(2.0, (10.0, 100.0), WINDOW);
        assert_eq!(lies(&room, WINDOW), [10.0, 100.0, 510.0, 900.0]);
        assert!(room.is_loose(WINDOW));
        assert_eq!(room.push((-30.0, 20.0), WINDOW), (0.0, 20.0));
        assert_eq!(lies(&room, WINDOW), [-20.0, 100.0, 480.0, 900.0]);
        assert_eq!(room.push((-300.0, -900.0), WINDOW), (-80.0, -500.0));
        // What is under the fingers stays there.
        let at = (100.0, 300.0);
        let under = |room: &Room| {
            let place = room.place(WINDOW);
            ((at.0 - place.x) / place.scale, (at.1 - place.y) / place.scale)
        };
        room.push((100.0, 200.0), WINDOW);
        let before = under(&room);
        room.spread(1.2, at, WINDOW);
        let after = under(&room);
        assert!((before.0 - after.0).abs() < 0.01 && (before.1 - after.1).abs() < 0.01, "{before:?} {after:?}");
        room.spread(9.0, at, WINDOW);
        assert_eq!(room.zoom, NEAREST);
        room.spread(0.01, at, WINDOW);
        assert_eq!((room.zoom, lies(&room, WINDOW)), (1.0, [10.0, 100.0, 260.0, 500.0]));
    }
}
