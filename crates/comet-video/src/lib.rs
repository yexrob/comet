//! Pictures of a screen, encoded and decoded by the chip.
//!
//! The encoder runs in its low-latency mode with long-term references: when
//! pictures are lost, the next one builds on one the phone said it has, at a
//! fraction of what a picture from nothing costs.
#![cfg(target_vendor = "apple")]

mod decode;
mod encode;

use bytes::{BufMut, Bytes, BytesMut};
use objc2_core_foundation::{CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType, Type};
use objc2_core_video::CVPixelBuffer;

pub use decode::Decoder;
pub use encode::{Encoder, Need};

/// What went wrong, as the system numbers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trouble(pub &'static str, pub i32);

impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} failed with {}", self.0, self.1)
    }
}

impl std::error::Error for Trouble {}

type Result<T> = std::result::Result<T, Trouble>;

fn check(what: &'static str, status: i32) -> Result<()> {
    if status == 0 { Ok(()) } else { Err(Trouble(what, status)) }
}

/// A picture as it leaves the encoder.
#[derive(Debug, Clone)]
pub struct Encoded {
    pub data: Bytes,
    pub key: bool,
    /// It builds only on what the phone has.
    pub fresh: bool,
    /// Given back to the encoder once the phone has this one.
    pub token: Option<i64>,
    /// Whatever came with the picture.
    pub at: u32,
}

/// A picture in the chip's memory. It is only read, and any thread may.
#[derive(Clone)]
pub struct Image(pub CFRetained<CVPixelBuffer>);

// SAFETY: Core Video's reference counts are atomic, and nobody writes to one
// that was decoded or captured.
unsafe impl Send for Image {}
unsafe impl Sync for Image {}

/// The parameter sets, then the picture: a start needs nothing from before.
fn pack(sets: &[&[u8]], body: &[u8]) -> Bytes {
    let mut out = BytesMut::with_capacity(body.len() + 256);
    out.put_u8(sets.len() as u8);
    for set in sets {
        out.put_u16(set.len() as u16);
        out.put_slice(set);
    }
    out.put_slice(body);
    out.freeze()
}

fn unpack(data: &Bytes) -> Option<(Vec<Bytes>, Bytes)> {
    let count = usize::from(*data.first()?);
    let mut at = 1;
    let mut sets = Vec::new();
    for _ in 0..count {
        let size = usize::from(u16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?));
        data.get(at + 2..at + 2 + size)?;
        sets.push(data.slice(at + 2..at + 2 + size));
        at += 2 + size;
    }
    (at < data.len()).then(|| (sets, data.slice(at..)))
}

fn number(n: i64) -> CFRetained<CFType> {
    CFNumber::new_i64(n).into()
}

fn yes(on: bool) -> CFRetained<CFType> {
    CFBoolean::new(on).retain().into()
}

fn table(pairs: &[(&CFString, CFRetained<CFType>)]) -> CFRetained<CFDictionary> {
    let keys: Vec<&CFString> = pairs.iter().map(|(k, _)| *k).collect();
    let values: Vec<&CFType> = pairs.iter().map(|(_, v)| &**v).collect();
    CFDictionary::<CFString, CFType>::from_slices(&keys, &values).as_opaque().retain()
}

#[cfg(test)]
mod tests {
    use std::{
        sync::mpsc::{Receiver, channel},
        time::{Duration, Instant},
    };

    use objc2_core_video::{
        CVPixelBufferCreate, CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferGetBytesPerRowOfPlane, CVPixelBufferGetWidth,
        CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress, kCVPixelBufferIOSurfacePropertiesKey,
        kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
    };

    use super::*;

    const SIZE: (u32, u32) = (1280, 800);

    /// Stripes that move with `n`, and a band whose brightness tells `n`.
    fn drawn(n: u32) -> Image {
        let mut made = std::ptr::null_mut();
        // SAFETY: the buffer is new and locked while it is written to.
        unsafe {
            let empty = CFDictionary::<CFString, CFType>::from_slices(&[], &[]);
            let look = table(&[(kCVPixelBufferIOSurfacePropertiesKey, empty.as_opaque().retain().into())]);
            let format = kCVPixelFormatType_420YpCbCr8BiPlanarFullRange;
            let status =
                CVPixelBufferCreate(None, SIZE.0 as usize, SIZE.1 as usize, format, Some(&look), std::ptr::NonNull::from(&mut made));
            assert_eq!(status, 0);
            let image = CFRetained::from_raw(std::ptr::NonNull::new(made).unwrap());
            CVPixelBufferLockBaseAddress(&image, CVPixelBufferLockFlags(0));
            for plane in 0..2 {
                let to = CVPixelBufferGetBaseAddressOfPlane(&image, plane).cast::<u8>();
                let stride = CVPixelBufferGetBytesPerRowOfPlane(&image, plane);
                for y in 0..SIZE.1 as usize / (plane + 1) {
                    let row = std::slice::from_raw_parts_mut(to.add(y * stride), SIZE.0 as usize);
                    match plane {
                        0 if y < 64 => row.fill(level(n)),
                        0 => row.iter_mut().enumerate().for_each(|(x, p)| *p = if (x + y + n as usize * 5) % 40 < 20 { 30 } else { 220 }),
                        _ => row.fill(128),
                    }
                }
            }
            CVPixelBufferUnlockBaseAddress(&image, CVPixelBufferLockFlags(0));
            Image(image)
        }
    }

    fn level(n: u32) -> u8 {
        (20 + n * 37 % 200) as u8
    }

    fn told(image: &Image) -> u8 {
        told_at(image, (600, 30))
    }

    fn told_at(image: &Image, (x, y): (usize, usize)) -> u8 {
        // SAFETY: locked for reading while it is read.
        unsafe {
            CVPixelBufferLockBaseAddress(&image.0, CVPixelBufferLockFlags::ReadOnly);
            let row = CVPixelBufferGetBytesPerRowOfPlane(&image.0, 0);
            let y = *CVPixelBufferGetBaseAddressOfPlane(&image.0, 0).cast::<u8>().add(y * row + x);
            CVPixelBufferUnlockBaseAddress(&image.0, CVPixelBufferLockFlags::ReadOnly);
            y
        }
    }

    fn next<T>(from: &Receiver<T>) -> T {
        from.recv_timeout(Duration::from_secs(3)).unwrap()
    }

    #[test]
    fn after_a_loss_it_goes_on_from_what_the_phone_has() {
        let (out, encoded) = channel();
        let mut encoder = Encoder::new(SIZE.0, SIZE.1, 60, move |e| drop(out.send(e.expect("none is left out")))).unwrap();
        encoder.set_rate(10_000_000);
        let (out, decoded) = channel();
        let mut decoder = Decoder::new(move |id, image| drop(out.send((id, image))));
        let (mut key, mut after, mut took) = (0, 0, Vec::new());
        for n in 0..60 {
            // 30 to 33 never arrive.
            let lost = (30..34).contains(&n);
            let start = Instant::now();
            encoder.encode(&drawn(n), if n == 34 { Need::Fresh } else { Need::Next }, n).unwrap();
            let picture = next(&encoded);
            assert_eq!((picture.at, picture.key), (n, n == 0), "one key picture is enough");
            if n == 0 {
                key = picture.data.len();
            }
            if lost {
                continue;
            }
            if n == 34 {
                assert!(picture.fresh);
                after = picture.data.len();
            }
            decoder.decode(&picture.data, n).unwrap();
            let (id, image) = next(&decoded);
            let image = image.expect("it decodes");
            took.push(start.elapsed());
            assert_eq!(id, n);
            assert!(told(&image).abs_diff(level(n)) < 12, "{n}: {} is not {}", told(&image), level(n));
            if let Some(token) = picture.token {
                encoder.has(token);
            }
        }
        took.sort();
        println!("a key picture has {key} bytes, the one after the loss {after}; there and back in {:?}", took[took.len() / 2]);
    }

    /// While much moves smaller pictures go out, and then whole ones again.
    #[test]
    fn two_sizes_take_turns_without_starting_over() {
        let mut layers = [SIZE, (SIZE.0 / 2, SIZE.1 / 2)].map(|(wide, high)| {
            let ((out, encoded), (done, decoded)) = (channel(), channel());
            let encoder = Encoder::new(wide, high, 60, move |e| drop(out.send(e.expect("none is left out")))).unwrap();
            encoder.set_rate(10_000_000);
            (wide, encoder, encoded, Decoder::new(move |id, image| drop(done.send((id, image)))), decoded)
        });
        let mut keys = 0;
        for n in 0..40 {
            let (wide, encoder, encoded, decoder, decoded) = &mut layers[n as usize / 5 % 2];
            encoder.encode(&drawn(n), if n % 5 == 0 { Need::Fresh } else { Need::Next }, n).unwrap();
            let picture = next(encoded);
            keys += u32::from(picture.key);
            decoder.decode(&picture.data, n).unwrap();
            let image = next(decoded).1.expect("it decodes");
            assert_eq!(CVPixelBufferGetWidth(&image.0) as u32, *wide);
            let light = told_at(&image, (*wide as usize / 2, 15));
            assert!(light.abs_diff(level(n)) < 12, "{n}: {light} is not {}", level(n));
            if let Some(token) = picture.token {
                encoder.has(token);
            }
        }
        assert_eq!(keys, 2, "one for each size");
    }

    #[test]
    fn a_picture_left_out_is_told() {
        let (out, encoded) = channel();
        let mut encoder = Encoder::new(SIZE.0, SIZE.1, 60, move |e| {
            let _ = out.send(e.is_some());
        }).unwrap();
        // Far too little for stripes that move.
        encoder.set_rate(100_000);
        let told: Vec<bool> = (0..40)
            .map(|n| {
                encoder.encode(&drawn(n), Need::Next, n).unwrap();
                next(&encoded)
            })
            .collect();
        assert!(told.contains(&false), "the encoder leaves some out");
        assert!(told.contains(&true));
    }

    #[test]
    fn nonsense_does_no_harm() {
        let mut decoder = Decoder::new(|_, _| {});
        for bad in [&b""[..], &[0], &[1, 0, 200, 3], &[0, 1, 2, 3, 4, 5], &[3, 0, 1, 7, 0, 1, 7, 0, 1, 7, 0, 0, 0, 1, 9]] {
            assert!(decoder.decode(&Bytes::copy_from_slice(bad), 0).is_err());
        }
    }
}
