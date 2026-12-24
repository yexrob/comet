//! What belongs to the screen but is not in its pictures: the pointer and
//! the clipboard.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use comet_link::wire::DeskSays;
use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSBitmapImageRep, NSCursor, NSPasteboard, NSPasteboardTypeString};
use objc2_core_graphics::CGEvent;
use objc2_foundation::NSString;
use tokio::sync::mpsc;

pub enum Glance {
    Cursor(DeskSays),
    /// On the whole desktop.
    Pointer(f64, f64),
    Clipboard(String),
}

/// More than this is no text to paste on a phone.
const MOST: usize = 1 << 20;

/// The clipboard, and what was last put there for a phone: that need not go
/// back to it.
#[derive(Default)]
pub struct Pasteboard {
    own: Mutex<Option<isize>>,
}

impl Pasteboard {
    pub fn put(&self, text: String) {
        if text.len() > MOST {
            return;
        }
        autoreleasepool(|_| {
            let board = NSPasteboard::generalPasteboard();
            board.clearContents();
            // SAFETY: the system's own name of a type.
            board.setString_forType(&NSString::from_str(&text), unsafe { NSPasteboardTypeString });
            *self.own.lock().unwrap() = Some(board.changeCount());
        });
    }

    /// The text, if it is new and nobody's secret.
    fn news(&self, seen: &mut isize) -> Option<String> {
        autoreleasepool(|_| {
            let board = NSPasteboard::generalPasteboard();
            let count = board.changeCount();
            if count == *seen || Some(count) == *self.own.lock().unwrap() {
                *seen = count;
                return None;
            }
            *seen = count;
            let types = board.types()?;
            // Password managers mark what nobody is to keep.
            let hidden = ["org.nspasteboard.ConcealedType", "org.nspasteboard.TransientType"];
            if types.iter().any(|t| hidden.contains(&&*t.to_string())) {
                return None;
            }
            // SAFETY: as above.
            let text = board.stringForType(unsafe { NSPasteboardTypeString })?.to_string();
            (!text.is_empty() && text.len() <= MOST).then_some(text)
        })
    }
}

/// A look at a display that begins anew wants the pointer too.
static AGAIN: AtomicBool = AtomicBool::new(false);

pub fn again() {
    AGAIN.store(true, Ordering::Relaxed);
}

/// Ends with what it gives back.
pub struct Watching(Arc<AtomicBool>);

impl Drop for Watching {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

pub fn watch(tell: mpsc::UnboundedSender<Glance>, paste: Arc<Pasteboard>) -> Watching {
    let over = Arc::new(AtomicBool::new(false));
    let ends = over.clone();
    std::thread::spawn(move || {
        let (mut at, mut look, mut round) = ((f64::NAN, f64::NAN), 0, 0_u32);
        // What was there before is not for the phone.
        let mut seen = NSPasteboard::generalPasteboard().changeCount();
        while !ends.load(Ordering::Relaxed) {
            if AGAIN.swap(false, Ordering::Relaxed) {
                (at, look) = ((f64::NAN, f64::NAN), 0);
            }
            let event = CGEvent::new(None);
            let now = CGEvent::location(event.as_deref());
            if (now.x, now.y) != at {
                at = (now.x, now.y);
                if tell.send(Glance::Pointer(now.x, now.y)).is_err() {
                    return;
                }
            }
            if round % 8 == 0
                && let Some((print, cursor)) = cursor()
                && print != look
            {
                look = print;
                let _ = tell.send(Glance::Cursor(cursor));
            }
            if round % 64 == 0
                && let Some(text) = paste.news(&mut seen)
            {
                let _ = tell.send(Glance::Clipboard(text));
            }
            round = round.wrapping_add(1);
            std::thread::sleep(Duration::from_millis(8));
        }
    });
    Watching(over)
}

/// The pointer's look, with a number that tells it from others.
fn cursor() -> Option<(u64, DeskSays)> {
    autoreleasepool(|_| {
        #[expect(deprecated, reason = "nothing else gives the look of another app's pointer")]
        let cursor = NSCursor::currentSystemCursor()?;
        let (image, hot) = (cursor.image(), cursor.hotSpot());
        let size = image.size();
        let data = image.TIFFRepresentation()?;
        let print = data.to_vec().chunks(8).fold(size.width.to_bits() ^ 7, |sum, part| {
            part.iter().fold(sum, |sum, b| (sum ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3))
        });
        // The sharpest there is, up to three pixels a point.
        let pictures = NSBitmapImageRep::imageRepsWithData(&data);
        let picture = pictures
            .iter()
            .filter_map(|rep| rep.downcast::<NSBitmapImageRep>().ok())
            .filter(|rep| rep.pixelsWide() as f64 <= size.width * 3.0 + 1.0)
            .max_by_key(|rep| rep.pixelsWide())?;
        let (width, height) = (picture.pixelsWide() as usize, picture.pixelsHigh() as usize);
        if width == 0 || height == 0 || width > 512 || height > 512 {
            return None;
        }
        let mut pixels = Vec::with_capacity(width * height * 4);
        for y in 0..height {
            for x in 0..width {
                let color = picture.colorAtX_y(x as isize, y as isize)?;
                let color = color.colorUsingColorSpace(&objc2_app_kit::NSColorSpace::sRGBColorSpace())?;
                for part in [color.redComponent(), color.greenComponent(), color.blueComponent(), color.alphaComponent()] {
                    pixels.push((part * 255.0).round() as u8);
                }
            }
        }
        let cursor = DeskSays::Cursor {
            width: width as u32,
            height: height as u32,
            size: (size.width, size.height),
            hot: (hot.x, hot.y),
            pixels,
        };
        Some((print, cursor))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pointer_has_a_look() {
        let Some((_, DeskSays::Cursor { width, height, pixels, size, .. })) = cursor() else {
            // Without a desktop session there is none.
            return;
        };
        assert_eq!(pixels.len(), (width * height * 4) as usize);
        assert!(size.0 > 1.0 && pixels.chunks(4).any(|p| p[3] > 200));
    }
}
