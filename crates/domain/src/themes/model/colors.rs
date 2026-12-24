//! Opaque sRGB colors and their one text form.

use std::fmt;
use std::str::FromStr;

use crate::identity::hex_digit;
use crate::themes::interface::RgbError;

/// An opaque 8-bit sRGB color, written `#rrggbb`.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const BLACK: Self = Self { r: 0, g: 0, b: 0 };
    pub const WHITE: Self = Self {
        r: 255,
        g: 255,
        b: 255,
    };

    /// Parse `#rrggbb` in either case.
    pub fn parse(text: &str) -> Result<Self, RgbError> {
        let [b'#', digits @ ..] = text.as_bytes() else {
            return Err(RgbError);
        };
        let [r1, r0, g1, g0, b1, b0] = digits else {
            return Err(RgbError);
        };
        let channel = |high: u8, low: u8| {
            let high = hex_digit(high.to_ascii_lowercase()).ok_or(RgbError)?;
            let low = hex_digit(low.to_ascii_lowercase()).ok_or(RgbError)?;
            Ok((high << 4) | low)
        };
        Ok(Self {
            r: channel(*r1, *r0)?,
            g: channel(*g1, *g0)?,
            b: channel(*b1, *b0)?,
        })
    }
}

impl FromStr for Rgb {
    type Err = RgbError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse(text)
    }
}

impl fmt::Display for Rgb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }
}
