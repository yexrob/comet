//! Pictures in a terminal, by the Kitty graphics protocol.

use std::{borrow::Cow, cell::Cell, io::Cursor};

use ghostty_vt::{
    alloc::{Allocator, Bytes},
    kitty::graphics::{DecodePng, DecodedImage, Image, ImageFormat, set_png_decoder},
};

/// Bytes of pictures one terminal keeps.
pub const KEPT: u64 = 96 << 20;
/// The largest picture that is unpacked, in bytes of its pixels.
const LARGEST: usize = 80 << 20;

/// Takes off what programs in tmux wrap around words for the terminal
/// outside of it: `ESC P tmux; … ESC \`, with each ESC inside doubled. Its
/// control mode hands on what a program wrote as it was.
#[derive(Default)]
pub struct Unwrap {
    inside: bool,
    /// The start of something that may go on in the next piece.
    held: Vec<u8>,
}

const OPEN: &[u8] = b"\x1bPtmux;";

impl Unwrap {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn feed<'a>(&mut self, piece: &'a [u8]) -> Cow<'a, [u8]> {
        let plain = !self.inside && self.held.is_empty();
        if plain && !piece.contains(&0x1b) {
            return Cow::Borrowed(piece);
        }
        let mut all = std::mem::take(&mut self.held);
        all.extend_from_slice(piece);
        let mut out = Vec::with_capacity(all.len());
        let mut at = 0;
        while at < all.len() {
            let rest = &all[at..];
            if rest[0] != 0x1b {
                let next = rest.iter().position(|b| *b == 0x1b).unwrap_or(rest.len());
                out.extend_from_slice(&rest[..next]);
                at += next;
            } else if self.inside {
                match rest.get(1) {
                    None => break,
                    Some(b'\\') => self.inside = false,
                    Some(0x1b) => out.push(0x1b),
                    Some(other) => out.extend([0x1b, *other]),
                }
                at += 2;
            } else if rest.starts_with(OPEN) {
                self.inside = true;
                at += OPEN.len();
            } else if rest.len() > 1 && OPEN.starts_with(rest) {
                break;
            } else {
                // A lone ESC at the end is the terminal's to keep: it may be
                // all there is.
                if rest.len() == 1 {
                    break;
                }
                out.push(0x1b);
                at += 1;
            }
        }
        self.held = all[at..].to_vec();
        Cow::Owned(out)
    }
}

/// The library asks for a decoder on each thread that writes.
pub fn prepare_thread() {
    thread_local!(static READY: Cell<bool> = const { Cell::new(false) });
    READY.with(|ready| {
        if !ready.replace(true)
            && let Err(error) = set_png_decoder(Some(Box::new(Png)))
        {
            log::warn!("no pictures in the terminal: {error}");
        }
    });
}

struct Png;

impl DecodePng for Png {
    fn decode_png(&mut self, alloc: &Allocator, data: &[u8]) -> Option<DecodedImage> {
        use png::{ColorType, Decoder, Transformations};
        let mut decoder = Decoder::new(Cursor::new(data));
        decoder.set_transformations(Transformations::ALPHA | Transformations::STRIP_16);
        let mut reader = decoder.read_info().ok()?;
        let size = reader.output_buffer_size().filter(|size| *size <= LARGEST)?;
        let mut pixels = vec![0; size];
        let info = reader.next_frame(&mut pixels).ok()?;
        pixels.truncate(info.buffer_size());
        if info.color_type == ColorType::GrayscaleAlpha {
            pixels = pixels.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect();
        }
        let mut bytes = Bytes::new_with_alloc(alloc, pixels.len()).ok()?;
        bytes.copy_from_slice(&pixels);
        Some(DecodedImage { width: info.width, height: info.height, data: bytes })
    }
}

/// How many pixels of a picture go into one, each way, when it is drawn
/// `drawn` pixels wide.
pub fn factor(source: u32, drawn: u32) -> u32 {
    (source / drawn.max(1)).clamp(1, 16)
}

/// The pixels as RGBA with the color multiplied by alpha, `by` times smaller
/// each way.
pub fn pixels(image: &Image<'_>, by: u32) -> Option<(u32, u32, Vec<u8>)> {
    let (w, h, data) = (image.width().ok()?, image.height().ok()?, image.data().ok()?);
    let each = match image.format().ok()? {
        ImageFormat::Rgba | ImageFormat::Png => 4,
        ImageFormat::Rgb => 3,
        ImageFormat::GrayAlpha => 2,
        ImageFormat::Gray => 1,
        _ => return None,
    };
    shrink(w, h, data, each, by)
}

fn shrink(w: u32, h: u32, data: &[u8], each: usize, by: u32) -> Option<(u32, u32, Vec<u8>)> {
    if w == 0 || h == 0 || data.len() < w as usize * h as usize * each {
        return None;
    }
    let (to_w, to_h) = (w.div_ceil(by), h.div_ceil(by));
    let mut out = Vec::with_capacity(to_w as usize * to_h as usize * 4);
    for y in 0..to_h {
        for x in 0..to_w {
            let mut sum = [0_u32; 4];
            let mut count = 0;
            for from_y in y * by..((y + 1) * by).min(h) {
                for from_x in x * by..((x + 1) * by).min(w) {
                    let p = &data[(from_y as usize * w as usize + from_x as usize) * each..][..each];
                    let [r, g, b, a] = match *p {
                        [r, g, b, a] => [r, g, b, a],
                        [r, g, b] => [r, g, b, 255],
                        [l, a] => [l, l, l, a],
                        [l] => [l, l, l, 255],
                        _ => return None,
                    }
                    .map(u32::from);
                    for (sum, c) in sum.iter_mut().zip([r * a / 255, g * a / 255, b * a / 255, a]) {
                        *sum += c;
                    }
                    count += 1;
                }
            }
            out.extend(sum.map(|s| (s / count) as u8));
        }
    }
    Some((to_w, to_h, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tmux_wrapping_comes_off_wherever_it_is_cut() {
        let wrapped = b"a\x1b[1mb\x1bPtmux;\x1b\x1b_Ga=T;AAAA\x1b\x1b\\\x1b\\c\x1bPq\x1b\\";
        let plain = b"a\x1b[1mb\x1b_Ga=T;AAAA\x1b\\c\x1bPq\x1b\\";
        for size in 1..wrapped.len() + 1 {
            let mut unwrap = Unwrap::default();
            let out: Vec<u8> = wrapped.chunks(size).flat_map(|p| unwrap.feed(p).into_owned()).collect();
            assert_eq!(out, plain, "in pieces of {size}");
        }
    }

    #[test]
    fn a_smaller_picture_has_the_mean_of_its_pixels() {
        let (w, h, out) = shrink(2, 1, &[200, 0, 0, 255, 100, 0, 0, 0], 4, 2).unwrap();
        assert_eq!((w, h, out), (1, 1, vec![100, 0, 0, 127]));
        assert!(shrink(2, 2, &[0; 3], 3, 1).is_none());
    }
}
