//! A small picture of a window, for as long as there is no better one.

use std::ffi::c_void;

use objc2_core_foundation::{CFData, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGBitmapContextCreate, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo};
use objc2_image_io::CGImageSource;

/// No side of one is longer.
const MOST: usize = 2048;

/// RGBA.
#[derive(Debug, Clone, PartialEq)]
pub struct Still {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Still {
    /// Reads a JPEG, or anything else this system can.
    pub fn read(bytes: &[u8]) -> Option<Self> {
        // SAFETY: there are no options whose types could be wrong.
        let image = unsafe { CGImageSource::with_data(&CFData::from_bytes(bytes), None)?.image_at_index(0, None)? };
        let (width, height) = (CGImage::width(Some(&image)), CGImage::height(Some(&image)));
        if width == 0 || height == 0 || width.max(height) > MOST {
            return None;
        }
        let mut pixels = vec![0_u8; width * height * 4];
        // SAFETY: the buffer holds `height` rows of `width` pixels of four
        // bytes, and outlives the context.
        let context = unsafe {
            CGBitmapContextCreate(
                pixels.as_mut_ptr().cast::<c_void>(),
                width,
                height,
                8,
                width * 4,
                CGColorSpace::new_device_rgb().as_deref(),
                CGImageAlphaInfo::PremultipliedLast.0,
            )?
        };
        let all = CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size: CGSize { width: width as f64, height: height as f64 } };
        CGContext::draw_image(Some(&context), all, Some(&image));
        drop(context);
        Some(Self { width: width as u32, height: height as u32, pixels })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_reads_a_picture() {
        // Two pixels, red over blue: a BMP needs no packing.
        let mut bytes = b"BM\x3e\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0\x01\0\0\0\x02\0\0\0\x01\0\x18\0".to_vec();
        bytes.extend([0; 24]);
        bytes.extend([255, 0, 0, 0, 0, 0, 255, 0]);
        let still = Still::read(&bytes).unwrap();
        assert_eq!((still.width, still.height, still.pixels), (1, 2, vec![255, 0, 0, 255, 0, 0, 255, 255]));
        assert_eq!(Still::read(b"nothing"), None);
    }
}
