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
    /// The middle of the image, where a new picture starts.
    pub const CENTER: Self = Self { x: 50, y: 50 };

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

    /// The same background with another color to paint without a picture:
    /// the color itself when there is none.
    pub fn with_fallback(&self, color: Rgb) -> Self {
        let mut background = self.clone();
        match &mut background {
            Self::Solid(solid) => *solid = color,
            Self::Image { fallback, .. } => *fallback = color,
        }
        background
    }

    /// The same picture cropped around another point. A color has no crop.
    pub fn with_focal(&self, point: FocalPoint) -> Self {
        let mut background = self.clone();
        if let Self::Image { focal, .. } = &mut background {
            *focal = point;
        }
        background
    }

    /// How strongly the picture is covered, in percent; 0 without a picture or
    /// an overlay.
    pub fn darkening(&self) -> u8 {
        match self {
            Self::Image { overlay, .. } => overlay.map_or(0, Overlay::opacity),
            Self::Solid(_) => 0,
        }
    }

    /// The same picture covered this strongly, at most 100. The overlay keeps
    /// the color it had, or is black. At 0 a black one is dropped; one with a
    /// color of its own stays, so that darkening again brings the color back.
    pub fn with_darkening(&self, percent: u8) -> Self {
        let mut background = self.clone();
        if let Self::Image { overlay, .. } = &mut background {
            let color = overlay.map_or(Rgb::BLACK, Overlay::color);
            let opacity = percent.min(100);
            *overlay = (opacity > 0 || color != Rgb::BLACK).then_some(Overlay { color, opacity });
        }
        background
    }
}

fn percent(value: u8) -> Result<u8, PercentError> {
    if value > 100 {
        return Err(PercentError { value });
    }
    Ok(value)
}
