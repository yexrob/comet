//! Turns text into pictures, with CoreText.

use std::{ffi::c_void, ptr::null};

use objc2_core_foundation::{
    CFAttributedString, CFData, CFDictionary, CFRetained, CFString, CFType, CGFloat, CGRect,
    kCFBooleanTrue,
};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGDataProvider, CGFont, CGImageAlphaInfo,
};
use objc2_core_text::{
    CTFont, CTFontSymbolicTraits, CTLine, CTLineBoundsOptions, kCTFontAttributeName,
    kCTForegroundColorFromContextAttributeName,
};

use crate::{FONTS, SYMBOLS, sprite::sprite};

/// A cell's size, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub w: u32,
    pub h: u32,
    pub baseline: u32,
    /// How thick a thin line is.
    pub line: u32,
}

impl Cell {
    pub fn of(size: f32, spacing: f32) -> Self {
        // JetBrains Mono: 0.6 em wide, 1.02 up and 0.3 down.
        let h = (size * 17.0 / 12.0 * (1.0 + spacing)).round().max(4.0);
        Self {
            w: (size * 0.6).round().max(2.0) as u32,
            h: h as u32,
            baseline: ((h - size * 1.32) / 2.0 + size * 1.02).round() as u32,
            line: (size * 0.07).round().max(1.0) as u32,
        }
    }
}

/// A picture of some text, as premultiplied RGBA, with where it goes in its
/// cell.
pub struct Picture {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub pixels: Vec<u8>,
    /// Has colors of its own.
    pub colored: bool,
}

pub struct Fonts {
    faces: [CFRetained<CTFont>; 4],
    symbols: CFRetained<CTFont>,
    pub cell: Cell,
    size: f32,
}

// SAFETY: Apple documents that CTFont can be used by several threads at once.
unsafe impl Send for Fonts {}

fn load(bytes: &'static [u8], size: f32) -> CFRetained<CTFont> {
    let data = CFData::from_static_bytes(bytes);
    let provider = CGDataProvider::with_cf_data(Some(&data)).expect("a provider of bytes");
    let font = CGFont::with_data_provider(&provider).expect("a bundled font");
    // SAFETY: a null matrix means none.
    unsafe { CTFont::with_graphics_font(&font, CGFloat::from(size), null(), None) }
}

impl Fonts {
    /// Fonts of `size` pixels an em.
    pub fn new(size: f32, menlo: bool, spacing: f32) -> Self {
        let faces = if menlo {
            // In the order of the bundled ones.
            ["Menlo-Regular", "Menlo-Bold", "Menlo-Italic", "Menlo-BoldItalic"].map(|name| {
                // SAFETY: a null matrix means none.
                unsafe { CTFont::with_name(&CFString::from_str(name), CGFloat::from(size), null()) }
            })
        } else {
            FONTS.map(|bytes| load(bytes, size))
        };
        Self {
            faces,
            symbols: load(SYMBOLS, size),
            cell: Cell::of(size, spacing),
            size,
        }
    }

    /// Draws `text`, which fills `cells` cells. `None` for a blank.
    pub fn picture(&self, text: &str, bold: bool, italic: bool, cells: u32) -> Option<Picture> {
        let cell = self.cell;
        let mut chars = text.chars();
        let first = chars.next()?;
        let alone = chars.next().is_none();
        if alone && let Some(mask) = sprite(first, cell.w as usize, cell.h as usize, cell.line as usize) {
            return Some(Picture {
                x: 0,
                y: 0,
                w: cell.w,
                h: cell.h,
                pixels: mask.into_iter().flat_map(|a| [a; 4]).collect(),
                colored: false,
            });
        }

        let face = &self.faces[usize::from(bold) + 2 * usize::from(italic)];
        let icon = matches!(u32::from(first), 0xe000..=0xf8ff | 0xf0000..=0xffffd);
        let face = if icon { &self.symbols } else { face };
        // These have an emoji form too. In one cell, text is meant.
        let plain = alone && cells == 1 && matches!(u32::from(first), 0xa9 | 0xae | 0x203c..=0x2bff | 0x3030);
        let string = if plain {
            CFString::from_str(&format!("{text}\u{fe0e}"))
        } else {
            CFString::from_str(text)
        };

        let room = f64::from(cell.w * cells);
        let mut line = Line::new(&string, face);
        let mut bounds = line.bounds();
        if bounds.size.width <= 0.0 || bounds.size.height <= 0.0 {
            return None;
        }
        // An ideograph fills one em, and its two cells are 1.2: a little
        // larger, they do not look spread out. Others shrink when too wide.
        let ideograph = cells == 2 && !line.colored && matches!(u32::from(first), 0x2e80..=0xffef | 0x20000..=0x3ffff);
        // A cell is whole pixels, up to half of one narrower than a letter:
        // that makes no letter too wide.
        let wide = room.max(f64::from(self.size) * 0.6 * f64::from(cells));
        let scale = if ideograph {
            1.1
        } else if line.advance > wide * 1.02 || bounds.size.width > wide * 1.12 {
            room / line.advance.max(bounds.size.width)
        } else {
            1.0
        };
        if scale != 1.0 {
            // SAFETY: a null matrix means none.
            let face = unsafe {
                face.copy_with_attributes(CGFloat::from(self.size) * scale, null(), None)
            };
            line = Line::new(&string, &face);
            bounds = line.bounds();
        }
        let centered = cells == 2 || icon || scale < 1.0 || line.fallback;
        let left = if centered { (room - line.advance) / 2.0 } else { 0.0 };
        let up = if icon || line.colored || scale < 1.0 {
            // Centered in the cell, whatever the font's own baseline is.
            f64::from(cell.h) / 2.0 - (bounds.origin.y + bounds.size.height / 2.0)
        } else {
            f64::from(cell.h - cell.baseline)
        };

        // The picture is the ink and a pixel around it, on whole pixels.
        let x = (left + bounds.origin.x).floor() - 1.0;
        let y = (up + bounds.origin.y).floor() - 1.0;
        let right = (left + bounds.origin.x + bounds.size.width).ceil() + 1.0;
        let top = (up + bounds.origin.y + bounds.size.height).ceil() + 1.0;
        let limit = f64::from(cell.h * 4);
        let (w, h) = ((right - x).min(limit) as u32, (top - y).min(limit) as u32);
        let pixels = line.draw(w, h, left - x, up - y);
        Some(Picture {
            x: x as i32,
            y: cell.h as i32 - y as i32 - h as i32,
            w,
            h,
            pixels,
            colored: line.colored,
        })
    }
}

struct Line {
    line: CFRetained<CTLine>,
    advance: f64,
    colored: bool,
    /// Drawn by a font of the system's.
    fallback: bool,
}

impl Line {
    fn new(string: &CFString, face: &CTFont) -> Self {
        // SAFETY: the keys are CoreText's, with values of the types it
        // documents for them, and the range is within the string.
        unsafe {
            let attributes = CFDictionary::<CFString, CFType>::from_slices(
                &[kCTFontAttributeName, kCTForegroundColorFromContextAttributeName],
                &[face, kCFBooleanTrue.expect("a constant")],
            );
            let text = CFAttributedString::new(None, Some(string), Some(attributes.as_opaque()))
                .expect("an attributed string");
            let line = CTLine::with_attributed_string(&text);
            let used = face.for_string(string, objc2_core_foundation::CFRange { location: 0, length: 1 });
            let advance = line.typographic_bounds(std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
            Self {
                line,
                advance,
                colored: used
                    .symbolic_traits()
                    .contains(CTFontSymbolicTraits::TraitColorGlyphs),
                fallback: used.post_script_name() != face.post_script_name(),
            }
        }
    }

    fn bounds(&self) -> CGRect {
        // SAFETY: the line is valid.
        unsafe {
            self.line
                .bounds_with_options(CTLineBoundsOptions::UseGlyphPathBounds)
        }
    }

    /// Draws with the origin of the text at `x`, `y` from the lower left.
    fn draw(&self, w: u32, h: u32, x: f64, y: f64) -> Vec<u8> {
        let mut pixels = vec![0_u8; (w * h * 4) as usize];
        let space = CGColorSpace::new_device_rgb();
        // SAFETY: the buffer holds `h` rows of `w` pixels of four bytes, and
        // outlives the context.
        let context = unsafe {
            CGBitmapContextCreate(
                pixels.as_mut_ptr().cast::<c_void>(),
                w as usize,
                h as usize,
                8,
                w as usize * 4,
                space.as_deref(),
                CGImageAlphaInfo::PremultipliedLast.0,
            )
        };
        let Some(context) = context else {
            return pixels;
        };
        let c = Some(&*context);
        CGContext::set_should_smooth_fonts(c, false);
        CGContext::set_gray_fill_color(c, 1.0, 1.0);
        CGContext::set_text_position(c, x, y);
        // SAFETY: both are valid.
        unsafe { self.line.draw(&context) };
        drop(context);
        pixels
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_stand_on_one_line_at_every_size() {
        for size in 18..=60 {
            let fonts = Fonts::new(size as f32, false, 0.0);
            let end = |text: &str| {
                let picture = fonts.picture(text, false, false, 1).unwrap();
                picture.y + picture.h as i32
            };
            let (dot, x, p) = (end("."), end("x"), end("p"));
            assert!((dot - x).abs() <= 1 && p > x + 1, "{size}: {dot} {x} {p}");
        }
    }
}
