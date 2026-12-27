//! How much of a picture is another than the one before. The system says so
//! too, but of a window that stands still it sends the same picture sixty
//! times a second, and says each time that all of it changed.

use comet_video::Image;
use objc2_core_video::{
    CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferGetBytesPerRowOfPlane, CVPixelBufferGetHeight, CVPixelBufferGetWidth,
    CVPixelBufferGetHeightOfPlane, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
};

/// It is enough to look here and there: so many places,
const ACROSS: usize = 48;
const DOWN: usize = 27;
/// in each so many short pieces of a row, one below the other. Text that
/// scrolls has a line under one of them.
const ROWS: usize = 3;
const LONG: usize = 32;

#[derive(Default)]
pub(super) struct Change {
    size: (usize, usize),
    /// What was in each place.
    seen: Vec<u64>,
    last: Option<Image>,
}

impl Change {
    /// From 0 to 1, or nothing if it is the same to the last point.
    pub fn of(&mut self, image: &Image) -> Option<f32> {
        let size = (CVPixelBufferGetWidth(&image.0), CVPixelBufferGetHeight(&image.0));
        let last = self.last.replace(image.clone());
        planes(image, |now, step| {
            let first = self.size != size;
            let share = self.look(now[0], step[0], size);
            // Something small may be where nobody looked.
            let same = !first && share == 0.0 && last.is_some_and(|last| planes(&last, |then, was| step == was && now == then) == Some(true));
            (!same).then_some(share)
        })
        .unwrap_or(Some(0.0))
    }

    fn look(&mut self, light: &[u8], step: usize, (wide, high): (usize, usize)) -> f32 {
        let first = self.size != (wide, high);
        (self.size, self.seen) = ((wide, high), std::mem::take(&mut self.seen));
        self.seen.resize(ACROSS * DOWN, 0);
        if wide < LONG {
            return 1.0;
        }
        let mut changed = 0;
        for (n, seen) in self.seen.iter_mut().enumerate() {
            let left = ((wide * (n % ACROSS)) / ACROSS).min(wide - LONG);
            let mut now = 0_u64;
            for row in 0..ROWS {
                let at = high * (n / ACROSS * ROWS + row) / (DOWN * ROWS) * step + left;
                for eight in light[at..at + LONG].as_chunks().0 {
                    now = (now ^ u64::from_ne_bytes(*eight)).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29);
                }
            }
            changed += u32::from(std::mem::replace(seen, now) != now);
        }
        if first { 1.0 } else { changed as f32 / (ACROSS * DOWN) as f32 }
    }
}

/// Reads light and color of a picture, each with how far its rows are apart.
fn planes<T>(image: &Image, f: impl FnOnce([&[u8]; 2], [usize; 2]) -> T) -> Option<T> {
    let image = &image.0;
    // SAFETY: it is locked for as long as it is read, and a plane has that
    // many rows.
    unsafe {
        if CVPixelBufferLockBaseAddress(image, CVPixelBufferLockFlags::ReadOnly) != 0 {
            return None;
        }
        let step = [0, 1].map(|n| CVPixelBufferGetBytesPerRowOfPlane(image, n));
        let from = [0, 1].map(|n| CVPixelBufferGetBaseAddressOfPlane(image, n).cast::<u8>());
        let there = from.iter().all(|from| !from.is_null());
        let done = there.then(|| f([0, 1].map(|n| std::slice::from_raw_parts(from[n], step[n] * CVPixelBufferGetHeightOfPlane(image, n))), step));
        CVPixelBufferUnlockBaseAddress(image, CVPixelBufferLockFlags::ReadOnly);
        done
    }
}

#[cfg(test)]
mod tests {
    use super::{super::size::MUCH, *};

    const SIZE: (usize, usize) = (1600, 1000);

    /// Lines of text on an empty page, moved up by so many rows.
    fn page(up: usize) -> Vec<u8> {
        let dark = |x: usize, y: usize| y % 36 < 18 && x < 900 && (x / 5 * 7919 + y / 36 * 104_729) % 11 < 5;
        (0..SIZE.0 * SIZE.1).map(|n| if dark(n % SIZE.0, n / SIZE.0 + up) { 20 } else { 240 }).collect()
    }

    #[test]
    fn it_tells_a_page_that_scrolls_from_a_line_that_is_typed() {
        let mut change = Change::default();
        let mut look = |page: &[u8]| change.look(page, SIZE.0, SIZE);
        assert_eq!(look(&page(0)), 1.0, "nothing came before");
        assert_eq!(look(&page(0)), 0.0);
        for up in [2, 40, 77, 300] {
            let share = look(&page(up));
            assert!(share > MUCH, "{share} at {up}");
        }
        let mut typed = page(300);
        typed[SIZE.0 * 500..SIZE.0 * 540].fill(0);
        let share = look(&typed);
        assert!(share > 0.0 && share < MUCH, "{share}");
    }
}
