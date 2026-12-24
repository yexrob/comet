use ghostty_vt::style::RgbColor;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub const fn hex(value: u32) -> Self {
        Self((value >> 16) as u8, (value >> 8) as u8, value as u8)
    }

    pub(crate) fn pack(self) -> [u8; 4] {
        [self.0, self.1, self.2, 255]
    }

    /// How bright it looks, 0 to 1.
    fn light(self) -> f32 {
        let part = |v: u8| {
            let v = f32::from(v) / 255.0;
            if v <= 0.04 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * part(self.0) + 0.7152 * part(self.1) + 0.0722 * part(self.2)
    }

    pub(crate) fn contrast(self, other: Self) -> f32 {
        let (a, b) = (self.light(), other.light());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// The same color, as far from `back` as it takes to read it.
    pub(crate) fn readable(self, back: Self) -> Self {
        const LEAST: f32 = 3.0;
        if self.contrast(back) >= LEAST {
            return self;
        }
        let (white, black) = (Self(255, 255, 255), Self(0, 0, 0));
        let end = if white.contrast(back) > black.contrast(back) { white } else { black };
        (1..=10).map(|step| self.mix(end, step as f32 / 10.0)).find(|c| c.contrast(back) >= LEAST).unwrap_or(end)
    }

    /// `amount` of the way to `other`.
    pub(crate) fn mix(self, other: Self, amount: f32) -> Self {
        let mix = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * amount) as u8;
        Self(mix(self.0, other.0), mix(self.1, other.1), mix(self.2, other.2))
    }
}

impl From<RgbColor> for Rgb {
    fn from(c: RgbColor) -> Self {
        Self(c.r, c.g, c.b)
    }
}

impl From<Rgb> for RgbColor {
    fn from(c: Rgb) -> Self {
        Self {
            r: c.0,
            g: c.1,
            b: c.2,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Theme {
    pub name: &'static str,
    pub dark: bool,
    pub background: Rgb,
    pub foreground: Rgb,
    /// Faint text in the default color.
    pub faint: Rgb,
    pub selection: Rgb,
    pub cursor: Rgb,
    pub ansi: [Rgb; 16],
}

const fn colors(hex: [u32; 16]) -> [Rgb; 16] {
    let mut out = [Rgb(0, 0, 0); 16];
    let mut i = 0;
    while i < 16 {
        out[i] = Rgb::hex(hex[i]);
        i += 1;
    }
    out
}

impl Theme {
    /// 石墨: the app's own dark theme.
    pub const GRAPHITE: Self = Self {
        name: "石墨",
        dark: true,
        background: Rgb::hex(0x0B0E14),
        foreground: Rgb::hex(0xD9DCE3),
        faint: Rgb::hex(0x828896),
        selection: Rgb::hex(0x2A3140),
        cursor: Rgb::hex(0xD9DCE3),
        ansi: colors([
            0x2A2C27, 0xF0796B, 0x93C47D, 0xE5C15C, 0x7FB0E0, 0xCF9AC4, 0x7CC5BD, 0xC9CBC1,
            0x7D7F75, 0xFF9A8C, 0xB0DB9B, 0xF5D77E, 0xA3C9F0, 0xE3B5DA, 0x9FDDD6, 0xF4F5EE,
        ]),
    };
    /// 纸面: the app's own light theme.
    pub const PAPER: Self = Self {
        name: "纸面",
        dark: false,
        background: Rgb::hex(0xFCFCFD),
        foreground: Rgb::hex(0x1D1D20),
        faint: Rgb::hex(0x74767C),
        selection: Rgb::hex(0xD3DEF5),
        cursor: Rgb::hex(0x0A5CFF),
        ansi: colors([
            0x262822, 0xB3362A, 0x36732A, 0x8A6100, 0x2C66A3, 0x93448A, 0x1F7370, 0x6F7267,
            0x5D6056, 0xC9402F, 0x387F27, 0x946500, 0x2A6FB8, 0xA44B9A, 0x177A76, 0x11120F,
        ]),
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_moved_only_when_it_cannot_be_read() {
        let (paper, night) = (Theme::PAPER.background, Theme::GRAPHITE.background);
        let red = Theme::PAPER.ansi[1];
        assert_eq!(red.readable(paper), red);
        let pale = Rgb(230, 230, 120);
        assert!(pale.readable(paper).contrast(paper) >= 3.0);
        assert_eq!(pale.readable(night), pale);
        assert!(Rgb(30, 30, 60).readable(night).contrast(night) >= 3.0);
    }
}
