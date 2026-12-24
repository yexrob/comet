//! Comet's terminal: Ghostty's emulator, drawn with the GPU.
//!
//! [`Term`] is the terminal and can be used from any thread. A
//! [`Painter`](render::Painter) draws it in a `gpu_view`, and only does work
//! for the rows that changed.

mod font;
mod guess;
mod picture;
pub mod render;
mod sprite;
mod term;
mod theme;

pub use ghostty_vt::key::{Key, Mods};
pub use term::{Shape, Style, Grid, Out, Term, TermOptions, Touched};
pub use theme::{Rgb, Theme};

/// The bundled monospace fonts (SIL OFL 1.1), for the interface too.
pub const FONTS: [&[u8]; 4] = [
    include_bytes!("../fonts/JetBrainsMono-Regular.ttf"),
    include_bytes!("../fonts/JetBrainsMono-Bold.ttf"),
    include_bytes!("../fonts/JetBrainsMono-Italic.ttf"),
    include_bytes!("../fonts/JetBrainsMono-BoldItalic.ttf"),
];
/// Icons that shell prompts use (MIT).
pub(crate) const SYMBOLS: &[u8] = include_bytes!("../fonts/SymbolsNerdFontMono-Regular.ttf");
