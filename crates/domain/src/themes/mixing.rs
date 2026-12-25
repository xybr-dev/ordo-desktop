//! The mixing model behind a color picker: a hue, how much of it, and how
//! bright. It is all in whole numbers, so every machine mixes the same color.

use crate::themes::model::Rgb;

/// Degrees in a whole turn of hue.
const TURN: u32 = 360;
/// Saturation and brightness are percentages.
const WHOLE: u32 = 100;

/// A color as a hue of 0 to 359 degrees, and a saturation and brightness of 0
/// to 100.
///
/// Fewer colors can be named this way than as [`Rgb`], so a color keeps its
/// own value until one of these is moved.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Hsv {
    hue: u16,
    saturation: u8,
    brightness: u8,
}

impl Hsv {
    /// The hue furthest along; the next degree is the first one again.
    pub const MAXIMUM_HUE: u16 = 359;

    /// Each value is held to its own end.
    pub fn new(hue: u16, saturation: u8, brightness: u8) -> Self {
        Self {
            hue: hue.min(Self::MAXIMUM_HUE),
            saturation: saturation.min(100),
            brightness: brightness.min(100),
        }
    }

    /// The nearest values to `color`. A gray has no hue of its own and keeps
    /// `gray_hue`.
    pub fn from_rgb(color: Rgb, gray_hue: u16) -> Self {
        let [r, g, b] = [color.r, color.g, color.b].map(i32::from);
        let most = r.max(g).max(b);
        let spread = most - r.min(g).min(b);
        let hue = if spread == 0 {
            i32::from(gray_hue)
        } else {
            let (from, along) = if most == r {
                (0, g - b)
            } else if most == g {
                (120, b - r)
            } else {
                (240, r - g)
            };
            let degrees = from * spread + 60 * along;
            (degrees + spread / 2).div_euclid(spread).rem_euclid(360)
        };
        let percent = |part: i32, of: i32| {
            let rounded = (part * 100 + of / 2).checked_div(of).unwrap_or(0);
            u8::try_from(rounded).unwrap_or(u8::MAX)
        };
        Self::new(
            u16::try_from(hue).unwrap_or_default(),
            percent(spread, most),
            percent(most, 255),
        )
    }

    /// The color these values mix, each channel rounded to the nearest step.
    pub fn to_rgb(self) -> Rgb {
        let hue = u32::from(self.hue) % TURN;
        let saturation = u32::from(self.saturation);
        // The channels in units of 1 / (WHOLE * WHOLE * 60).
        let unit = WHOLE * WHOLE * 60;
        let most = u32::from(self.brightness) * 255 * WHOLE * 60;
        let spread = u32::from(self.brightness) * 255 * saturation;
        let least = most - spread * 60;
        // Rises over one sixth of the turn and falls over the next.
        let rising = 60 - (hue % 120).abs_diff(60);
        let middle = least + spread * rising;
        let (r, g, b) = match hue / 60 {
            0 => (most, middle, least),
            1 => (middle, most, least),
            2 => (least, most, middle),
            3 => (least, middle, most),
            4 => (middle, least, most),
            _ => (most, least, middle),
        };
        let channel = |value: u32| u8::try_from((value + unit / 2) / unit).unwrap_or(u8::MAX);
        Rgb {
            r: channel(r),
            g: channel(g),
            b: channel(b),
        }
    }

    pub fn hue(self) -> u16 {
        self.hue
    }

    pub fn saturation(self) -> u8 {
        self.saturation
    }

    pub fn brightness(self) -> u8 {
        self.brightness
    }

    pub fn with_hue(self, hue: u16) -> Self {
        Self::new(hue, self.saturation, self.brightness)
    }

    /// The same hue with another saturation and brightness.
    pub fn shaded(self, saturation: u8, brightness: u8) -> Self {
        Self::new(self.hue, saturation, brightness)
    }
}
