//! Structured Theme findings. The operator wording belongs to the UI.

use crate::identity::{ManagedAssetId, ThemeId};
use crate::themes::interface::EmptyImageError;
use crate::themes::model::{Rgb, TextRole, Typeface};

/// Contrast at or above this reads as good (Decision 284).
const GOOD_CONTRAST: f64 = 7.0;
/// Contrast below this is too low (Decision 284).
const WARNING_CONTRAST: f64 = 4.5;
/// How far, in thousandths, an image ratio may stray from 16:9 and still count
/// as 16:9 (Decision 55's 0.1%).
const ASPECT_TOLERANCE_PER_MILLE: u64 = 1;
/// The recommended image width (Decision 225).
const RECOMMENDED_WIDTH: u32 = 1920;
/// The recommended image height (Decision 225).
const RECOMMENDED_HEIGHT: u32 = 1080;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ContrastLevel {
    Good,
    Warning,
    TooLow,
}

impl ContrastLevel {
    /// Classify an unrounded contrast ratio.
    pub fn of(ratio: f64) -> Self {
        if ratio >= GOOD_CONTRAST {
            Self::Good
        } else if ratio >= WARNING_CONTRAST {
            Self::Warning
        } else {
            Self::TooLow
        }
    }
}

/// The WCAG 2 contrast ratio of two colors, from 1 to 21 in either order.
pub fn contrast_ratio(a: Rgb, b: Rgb) -> f64 {
    ratio_of(luminance(a, linear), luminance(b, linear))
}

/// One text color prepared for judging many colors behind it, which a picture
/// background needs for every pixel under the text.
#[derive(Clone, Debug)]
pub struct TextContrast {
    text: f64,
    /// `linear` of every channel value.
    table: [f64; 256],
}

impl TextContrast {
    pub fn new(text: Rgb) -> Self {
        Self {
            text: luminance(text, linear),
            table: std::array::from_fn(|channel| linear(channel as u8)),
        }
    }

    /// The same value as [`contrast_ratio`] of the text and `behind`.
    pub fn ratio(&self, behind: Rgb) -> f64 {
        let behind = luminance(behind, |channel| self.table[usize::from(channel)]);
        ratio_of(self.text, behind)
    }
}

fn ratio_of(a: f64, b: f64) -> f64 {
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn luminance(color: Rgb, linear: impl Fn(u8) -> f64) -> f64 {
    0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
}

fn linear(channel: u8) -> f64 {
    let value = f64::from(channel) / 255.0;
    if value <= 0.039_28 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

/// The advisories for a background image of this size (Decision 225).
pub fn image_findings(width: u32, height: u32) -> Result<Vec<ThemeFinding>, EmptyImageError> {
    if width == 0 || height == 0 {
        return Err(EmptyImageError);
    }
    let mut findings = Vec::new();
    // u32 dimensions times 16 and 1000 stay far inside u64.
    let actual = u64::from(width) * 9;
    let ideal = u64::from(height) * 16;
    if actual.abs_diff(ideal) * 1000 > ideal * ASPECT_TOLERANCE_PER_MILLE {
        findings.push(ThemeFinding::NotSixteenByNine { width, height });
    }
    if width < RECOMMENDED_WIDTH || height < RECOMMENDED_HEIGHT {
        findings.push(ThemeFinding::LowSourceResolution { width, height });
    }
    Ok(findings)
}

/// Why a background image could not be used.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DegradedCause {
    Missing,
    Corrupt,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Severity {
    Advisory,
    Warning,
}

/// One thing the operator should know about a Theme.
#[derive(Clone, Debug, PartialEq)]
pub enum ThemeFinding {
    LowContrast {
        ratio: f64,
        level: ContrastLevel,
    },
    NotSixteenByNine {
        width: u32,
        height: u32,
    },
    LowSourceResolution {
        width: u32,
        height: u32,
    },
    Overflow {
        role: TextRole,
    },
    Degraded {
        theme: ThemeId,
        asset: ManagedAssetId,
        cause: DegradedCause,
    },
    /// The PC lacks a typeface the Theme asks for, so another stands in.
    TypefaceUnavailable {
        typeface: Typeface,
    },
}

impl ThemeFinding {
    pub fn severity(&self) -> Severity {
        match self {
            Self::NotSixteenByNine { .. }
            | Self::LowSourceResolution { .. }
            | Self::TypefaceUnavailable { .. } => Severity::Advisory,
            Self::LowContrast { .. } | Self::Overflow { .. } | Self::Degraded { .. } => {
                Severity::Warning
            }
        }
    }

    /// Whether two findings tell the operator the same thing. A damaged image
    /// is one finding per Theme and asset, whatever the cause.
    fn repeats(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Degraded { theme, asset, .. },
                Self::Degraded {
                    theme: other_theme,
                    asset: other_asset,
                    ..
                },
            ) => theme == other_theme && asset == other_asset,
            _ => self == other,
        }
    }
}

/// Each distinct finding once, in the order first seen.
pub fn distinct_findings(findings: impl IntoIterator<Item = ThemeFinding>) -> Vec<ThemeFinding> {
    let mut distinct: Vec<ThemeFinding> = Vec::new();
    for finding in findings {
        if !distinct.iter().any(|seen| seen.repeats(&finding)) {
            distinct.push(finding);
        }
    }
    distinct
}
