//! What is painted behind a slide's text (Decision 100).

use crate::identity::ManagedAssetId;
use crate::themes::interface::PercentError;
use crate::themes::model::Rgb;

/// The region of an image that survives Cover cropping, in percent from the
/// left and top.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FocalPoint {
    x: u8,
    y: u8,
}

impl FocalPoint {
    pub fn new(x: u8, y: u8) -> Result<Self, PercentError> {
        Ok(Self {
            x: percent(x)?,
            y: percent(y)?,
        })
    }

    pub fn x(self) -> u8 {
        self.x
    }

    pub fn y(self) -> u8 {
        self.y
    }
}

/// One color laid over an image, with its opacity in percent.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Overlay {
    color: Rgb,
    opacity: u8,
}

impl Overlay {
    pub fn new(color: Rgb, opacity: u8) -> Result<Self, PercentError> {
        Ok(Self {
            color,
            opacity: percent(opacity)?,
        })
    }

    pub fn color(self) -> Rgb {
        self.color
    }

    pub fn opacity(self) -> u8 {
        self.opacity
    }
}

/// A solid color, or one image with the color that stands in for it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Background {
    Solid(Rgb),
    Image {
        asset: ManagedAssetId,
        focal: FocalPoint,
        overlay: Option<Overlay>,
        /// Painted when the image is missing or corrupt.
        fallback: Rgb,
    },
}

impl Background {
    /// The color this background can always be painted with.
    pub fn fallback_color(&self) -> Rgb {
        match self {
            Self::Solid(color) => *color,
            Self::Image { fallback, .. } => *fallback,
        }
    }
}

fn percent(value: u8) -> Result<u8, PercentError> {
    if value > 100 {
        return Err(PercentError { value });
    }
    Ok(value)
}
