//! Lines, blocks and braille, drawn to fill their cell exactly. A font's own
//! leave gaps between rows.

/// One character's coverage, a byte a pixel, or `None` for a character that
/// a font should draw.
pub fn sprite(c: char, w: usize, h: usize, thin: usize) -> Option<Vec<u8>> {
    let mut mask = Mask {
        w,
        h,
        thin: thin.max(1),
        bytes: vec![0; w * h],
    };
    let code = u32::from(c);
    match code {
        0x2500..=0x257f => mask.line(code),
        0x2580..=0x259f => mask.block(code),
        0x2800..=0x28ff => mask.braille(code - 0x2800),
        // ⏺ and ⎿ are how Claude Code marks its steps. Fonts make the first
        // an emoji and leave the second floating.
        0x23fa => mask.disc(),
        0x23bf => {
            let (x, y, t) = (w / 2, h / 2, mask.thin);
            mask.fill(x - t / 2, 0, t, y + t.div_ceil(2), 255);
            mask.fill(x - t / 2, y - t / 2, w, t, 255);
        }
        0xe0b0 | 0xe0b2 => mask.wedge(code == 0xe0b2),
        _ => return None,
    }
    Some(mask.bytes)
}

struct Mask {
    w: usize,
    h: usize,
    thin: usize,
    bytes: Vec<u8>,
}

/// The arms of U+2500 to U+257F, up, right, down and left: 1 light, 2 heavy,
/// 3 double. `.` marks one that is not made of arms.
const ARMS: &str = "0101 0202 1010 2020 . . . . . . . . 0110 0210 0120 0220 \
0011 0012 0021 0022 1100 1200 2100 2200 1001 1002 2001 2002 1110 1210 2110 1120 \
2120 2210 1220 2220 1011 1012 2011 1021 2021 2012 1022 2022 0111 0112 0211 0212 \
0121 0122 0221 0222 1101 1102 1201 1202 2101 2102 2201 2202 1111 1112 1211 1212 \
2111 1121 2121 2112 2211 1122 1221 2212 1222 2122 2221 2222 . . . . \
0303 3030 0310 0130 0330 0013 0031 0033 1300 3100 3300 1003 3001 3003 1310 3130 \
3330 1013 3031 3033 0313 0131 0333 1303 3101 3303 1313 3131 3333 . . . \
. . . . 0001 1000 0100 0010 0002 2000 0200 0020 0201 1020 0102 2010";

impl Mask {
    fn fill(&mut self, x: usize, y: usize, w: usize, h: usize, value: u8) {
        for row in y.min(self.h)..(y + h).min(self.h) {
            let from = row * self.w + x.min(self.w);
            let to = row * self.w + (x + w).min(self.w);
            self.bytes[from..to].fill(value);
        }
    }

    /// Fills by distance to a shape: inside is negative.
    fn shape(&mut self, distance: impl Fn(f32, f32) -> f32) {
        for y in 0..self.h {
            for x in 0..self.w {
                let d = distance(x as f32 + 0.5, y as f32 + 0.5);
                let value = ((0.5 - d).clamp(0.0, 1.0) * 255.0) as u8;
                let at = &mut self.bytes[y * self.w + x];
                *at = value.max(*at);
            }
        }
    }

    fn line(&mut self, code: u32) {
        let (w, h, t) = (self.w, self.h, self.thin);
        let (cx, cy) = (w / 2, h / 2);
        match code {
            0x2504..=0x250b | 0x254c..=0x254f => {
                let heavy = code % 2 == 1;
                let t = if heavy { t * 2 } else { t };
                let vertical = matches!(code, 0x2506 | 0x2507 | 0x250a | 0x250b | 0x254e | 0x254f);
                let count = match code {
                    0x2504..=0x2507 => 3,
                    0x2508..=0x250b => 4,
                    _ => 2,
                };
                let whole = if vertical { h } else { w };
                for i in 0..count {
                    let (from, to) = (whole * i / count, whole * (i + 1) / count);
                    let gap = (to - from) / 3;
                    let (at, length) = (from + gap / 2, to - from - gap);
                    if vertical {
                        self.fill(cx - t / 2, at, t, length, 255);
                    } else {
                        self.fill(at, cy - t / 2, length, t, 255);
                    }
                }
            }
            0x256d..=0x2570 => self.corner(code),
            0x2571..=0x2573 => {
                let (wf, hf) = (w as f32, h as f32);
                let length = wf.hypot(hf);
                let half = t as f32 / 2.0;
                if code != 0x2572 {
                    self.shape(|x, y| ((x * hf + y * wf - wf * hf) / length).abs() - half);
                }
                if code != 0x2571 {
                    self.shape(|x, y| ((x * hf - y * wf) / length).abs() - half);
                }
            }
            _ => {
                let arms = ARMS.split(' ').nth(code as usize - 0x2500).unwrap_or("0000");
                let arm = |i: usize| arms.as_bytes()[i] - b'0';
                self.arms([arm(0), arm(1), arm(2), arm(3)]);
            }
        }
    }

    fn corner(&mut self, code: u32) {
        let t = self.thin as f32;
        // The same middle as a straight line's, so that they meet.
        let middle = |whole: usize| (whole / 2 - self.thin / 2) as f32 + t / 2.0;
        let (cx, cy) = (middle(self.w), middle(self.h));
        let (right, down) = (matches!(code, 0x256d | 0x2570), matches!(code, 0x256d | 0x256e));
        let radius = if right { self.w as f32 - cx } else { cx };
        let (dx, dy) = (if right { 1.0 } else { -1.0 }, if down { 1.0 } else { -1.0 });
        self.shape(|x, y| {
            // Measured from the middle, toward the open sides.
            let (x, y) = ((x - cx) * dx, (y - cy) * dy);
            if y > radius {
                x.abs() - t / 2.0
            } else {
                ((x - radius).hypot(y - radius) - radius).abs() - t / 2.0
            }
        });
    }

    fn arms(&mut self, [up, right, down, left]: [u8; 4]) {
        let (cx, cy) = ((self.w / 2) as i32, (self.h / 2) as i32);
        self.arm(right, up, down, left, cx, self.w as i32 - cx, |m, along, across, l, t| {
            m.fill((cx + along) as usize, (cy + across) as usize, l, t, 255);
        });
        self.arm(left, up, down, right, cx, cx, |m, along, across, l, t| {
            m.fill((cx - along - l as i32).max(0) as usize, (cy + across) as usize, l, t, 255);
        });
        self.arm(down, left, right, up, cy, self.h as i32 - cy, |m, along, across, l, t| {
            m.fill((cx + across) as usize, (cy + along) as usize, t, l, 255);
        });
        self.arm(up, left, right, down, cy, cy, |m, along, across, l, t| {
            m.fill((cx + across) as usize, (cy - along - l as i32).max(0) as usize, t, l, 255);
        });
    }

    /// Draws one arm from the middle to the edge. `before` and `after` are
    /// the arms across it (above and below for a horizontal one).
    #[allow(clippy::too_many_arguments)]
    fn arm(
        &mut self,
        kind: u8,
        before: u8,
        after: u8,
        opposite: u8,
        middle: i32,
        reach: i32,
        put: impl Fn(&mut Self, i32, i32, usize, usize),
    ) {
        let t = self.thin as i32;
        // Half the way between the two strokes of a double line.
        let gap = t + t / 2;
        let half = |kind: u8| match kind {
            0 => 0,
            2 => t,
            3 => gap + t / 2,
            _ => t / 2 + t % 2,
        };
        let mut stroke = |across: i32, thickness: i32, from: i32| {
            let from = from.max(-middle);
            put(self, from, across - thickness / 2, (reach - from).max(0) as usize, thickness as usize);
        };
        match kind {
            0 => {}
            3 => {
                // Each stroke turns into the arm on its own side; without
                // one, it reaches around to the far stroke of the other.
                let from = |near: u8, far: u8| match (near, far) {
                    (3, _) => gap - t / 2,
                    (0, 3) => -half(3),
                    _ => -(t / 2),
                };
                stroke(-gap, t, from(before, after));
                stroke(gap, t, from(after, before));
            }
            _ => {
                let from = match (before, after) {
                    (3, 3) if opposite == 0 => gap - t / 2,
                    _ => -half(before.max(after)),
                };
                stroke(0, if kind == 2 { t * 2 } else { t }, from);
            }
        }
    }

    fn block(&mut self, code: u32) {
        let (w, h) = (self.w, self.h);
        let part = |whole: usize, eighths: usize| ((whole * eighths + 4) / 8).max(1);
        match code {
            0x2580 => self.fill(0, 0, w, part(h, 4), 255),
            0x2581..=0x2588 => {
                let tall = part(h, code as usize - 0x2580);
                self.fill(0, h - tall, w, tall, 255);
            }
            0x2589..=0x258f => self.fill(0, 0, part(w, 0x2590 - code as usize), h, 255),
            0x2590 => self.fill(part(w, 4), 0, w, h, 255),
            0x2591..=0x2593 => self.fill(0, 0, w, h, (code - 0x2590) as u8 * 64),
            0x2594 => self.fill(0, 0, w, part(h, 1), 255),
            0x2595 => self.fill(w - part(w, 1), 0, w, h, 255),
            _ => {
                // Upper left, upper right, lower left, lower right.
                let quarters = [0b0010, 0b0001, 0b1000, 0b1011, 0b1001, 0b1110, 0b1101, 0b0100, 0b0110, 0b0111];
                let quarters = quarters[code as usize - 0x2596];
                let (x, y) = (part(w, 4), part(h, 4));
                for (bit, at) in [(8, (0, 0, x, y)), (4, (x, 0, w, y)), (2, (0, y, x, h)), (1, (x, y, w, h))] {
                    if quarters & bit != 0 {
                        self.fill(at.0, at.1, at.2, at.3, 255);
                    }
                }
            }
        }
    }

    fn braille(&mut self, dots: u32) {
        let radius = (self.w as f32 / 8.0).max(0.8);
        let (w, h) = (self.w as f32, self.h as f32);
        for (bit, (x, y)) in [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2), (0, 3), (1, 3)]
            .into_iter()
            .enumerate()
        {
            if dots >> bit & 1 == 1 {
                let (cx, cy) = (w * (0.27 + 0.46 * x as f32), h * (0.17 + 0.22 * y as f32));
                self.shape(|x, y| (x - cx).hypot(y - cy) - radius);
            }
        }
    }

    fn disc(&mut self) {
        let (cx, cy) = (self.w as f32 / 2.0, self.h as f32 / 2.0);
        let radius = self.w as f32 * 0.42;
        self.shape(|x, y| (x - cx).hypot(y - cy) - radius);
    }

    fn wedge(&mut self, left: bool) {
        let (w, h) = (self.w as f32, self.h as f32);
        let length = w.hypot(h / 2.0);
        self.shape(|x, y| {
            let x = if left { w - x } else { x };
            (x * h / 2.0 + (y - h / 2.0).abs() * w - w * h / 2.0) / length
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(c: char) -> Vec<String> {
        let mask = sprite(c, 9, 9, 1).unwrap();
        mask.chunks(9)
            .map(|row| row.iter().map(|v| if *v > 127 { '#' } else { '.' }).collect())
            .collect()
    }

    #[test]
    fn every_line_and_block_is_drawn() {
        assert_eq!(ARMS.split(' ').count(), 128);
        for code in 0x2500..=0x259f {
            let c = char::from_u32(code).unwrap();
            for (w, h) in [(5, 9), (22, 51), (3, 5)] {
                let mask = sprite(c, w, h, 1 + w / 10).unwrap();
                assert!(mask.iter().any(|v| *v > 0), "{c} is empty at {w}x{h}");
            }
        }
    }

    #[test]
    fn neighbors_meet() {
        // A line leaves its cell exactly where the next one enters.
        for (a, b) in [('╭', '─'), ('┌', '─'), ('├', '╯'), ('╔', '═'), ('╠', '╗')] {
            let edge = |c, x: usize| -> Vec<bool> {
                let mask = sprite(c, 22, 51, 3).unwrap();
                (0..51).map(|y| mask[y * 22 + x] > 127).collect()
            };
            assert_eq!(edge(a, 21), edge(b, 0), "{a}{b}");
        }
    }

    #[test]
    fn a_double_corner_turns_both_strokes() {
        assert_eq!(
            picture('╔')[2..7],
            [".........", "...######", "...#.....", "...#.####", "...#.#..."]
        );
    }
}
