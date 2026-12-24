//! A Theme resolved once into what the canonical path draws with.
//!
//! Composition, pagination metrics, and measurement read the same
//! [`ResolvedTheme`], so the size pagination approves is the size drawn.

use domain::themes::{
    Alignment, Background, Lettering, LineSpacing, MAXIMUM_WEIGHT, Rgb, TextRole, Theme,
    ThemeFinding, ThemeSettings, Typeface, VerticalPlacement, image_findings, ordo_black,
};

use crate::background::{BackgroundPaint, BackgroundPlate, BackgroundSource, NoBackgrounds};
use crate::fonts::{CanonicalFont, InstalledFaces};
use crate::interface::ZoneStyle;
use crate::shaping::{self, VAlign, line_height_for};

/// Tight line advance in percent of the size; wide enough that a descender
/// clears the accented capital below it.
const TIGHT_LINE_PERCENT: u32 = 110;
/// Extra space between a label's glyphs, which opens up its small capitals
/// (Decision 317).
const LABEL_TRACKING: u32 = 8;
/// Loose line advance in percent of the size: open enough to read apart from
/// Normal's 115.
const LOOSE_LINE_PERCENT: u32 = 130;

/// Everything the canonical path takes from a Theme.
///
/// The default is Ordo Black.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedTheme {
    settings: ThemeSettings,
    paint: BackgroundPaint,
    safe_inset_x: u32,
    safe_inset_y: u32,
    installed: InstalledFaces,
}

/// A resolved Theme and what the operator should know about it.
#[derive(Clone, Debug, PartialEq)]
pub struct ThemeResolution {
    pub theme: ResolvedTheme,
    pub findings: Vec<ThemeFinding>,
}

/// Resolve a Theme for the canonical path. An unusable background image
/// leaves the saved fallback color and one `Degraded` finding. A Theme that
/// asks for a face `installed` lacks gets Atkinson in its place and one
/// `TypefaceUnavailable` finding.
pub fn resolve_theme(
    theme: &Theme,
    backgrounds: &dyn BackgroundSource,
    installed: &InstalledFaces,
) -> ThemeResolution {
    let settings = theme.settings().clone();
    let mut findings = Vec::new();
    let paint = match *settings.background() {
        Background::Solid(color) => BackgroundPaint::Solid(color),
        Background::Image {
            asset,
            focal,
            overlay,
            fallback,
        } => match backgrounds.load(asset) {
            Ok(image) => {
                // A decoded image is never empty, so its size is accepted.
                findings = image_findings(image.width(), image.height()).unwrap_or_default();
                BackgroundPaint::Plate(
                    BackgroundPlate::compose(&image, focal, overlay, fallback).intern(),
                )
            }
            Err(cause) => {
                findings.push(ThemeFinding::Degraded {
                    theme: theme.id(),
                    asset,
                    cause,
                });
                BackgroundPaint::Solid(fallback)
            }
        },
    };
    let wants_arial_black = TextRole::ALL
        .into_iter()
        .any(|role| settings.style(role).typeface() == Typeface::ArialBlack);
    if wants_arial_black && !installed.has_arial_black() {
        findings.push(ThemeFinding::TypefaceUnavailable {
            typeface: Typeface::ArialBlack,
        });
    }
    let safe_area = settings.safe_area();
    ThemeResolution {
        theme: ResolvedTheme {
            settings,
            paint,
            safe_inset_x: safe_area.x(),
            safe_inset_y: safe_area.y(),
            installed: installed.clone(),
        },
        findings,
    }
}

impl ResolvedTheme {
    /// Replace the safe-area insets without validating them, so tests can
    /// reach what composition refuses. A Theme's own safe area is a
    /// [`domain::themes::SafeArea`].
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_safe_insets(mut self, x: u32, y: u32) -> Self {
        self.safe_inset_x = x;
        self.safe_inset_y = y;
        self
    }

    pub fn safe_inset_x(&self) -> u32 {
        self.safe_inset_x
    }

    pub fn safe_inset_y(&self) -> u32 {
        self.safe_inset_y
    }

    pub(crate) fn text_color(&self) -> Rgb {
        self.settings.text()
    }

    /// The Theme's accent, for a zone that takes it in place of its role's ink.
    pub(crate) fn accent(&self) -> Rgb {
        self.settings.colors().accent
    }

    pub(crate) fn installed(&self) -> &InstalledFaces {
        &self.installed
    }

    /// The role's lettering as it will be drawn: a missing installed face is
    /// already replaced by its stand-in.
    pub(crate) fn lettering(&self, role: TextRole) -> Lettering {
        let lettering = self.settings.style(role).lettering();
        if lettering.typeface == Typeface::ArialBlack && !self.installed.has_arial_black() {
            return Lettering {
                typeface: Typeface::AtkinsonHyperlegibleNext,
                weight: MAXIMUM_WEIGHT,
                ..lettering
            };
        }
        lettering
    }

    pub(crate) fn paint(&self) -> &BackgroundPaint {
        &self.paint
    }

    /// The role's sizes, preferred first.
    pub(crate) fn ladder(&self, role: TextRole) -> &[u32] {
        self.settings.style(role).sizes()
    }

    /// The role's zone style at `size`, or at its preferred size.
    pub(crate) fn zone(
        &self,
        role: TextRole,
        size: Option<u32>,
        align: shaping::Alignment,
    ) -> ZoneStyle {
        let style = self.settings.style(role);
        let size = size
            .or_else(|| style.sizes().first().copied())
            .unwrap_or(shaping::BODY_FONT_SIZE);
        let lettering = self.lettering(role);
        ZoneStyle {
            size,
            line_height: line_height(lettering.spacing, size),
            align,
            weight: lettering.weight,
            face: face_of(lettering),
            letter_case: lettering.letter_case,
            tracking: if role == TextRole::Label {
                LABEL_TRACKING
            } else {
                0
            },
            ink: self.settings.colors().of(role.ink()),
        }
    }

    /// Horizontal alignment of the lyrics, response and psalm block.
    pub(crate) fn lyric_alignment(&self) -> shaping::Alignment {
        match self.settings.layout().alignment {
            Alignment::Centered => shaping::Alignment::Center,
            Alignment::Left => shaping::Alignment::Left,
        }
    }

    /// Vertical placement of the lyrics, response and psalm block.
    pub(crate) fn lyric_placement(&self) -> VAlign {
        match self.settings.layout().placement {
            VerticalPlacement::Middle => VAlign::Center,
            VerticalPlacement::Upper => VAlign::Top,
        }
    }
}

fn face_of(lettering: Lettering) -> CanonicalFont {
    match lettering.typeface {
        Typeface::AtkinsonHyperlegibleNext => CanonicalFont::Primary,
        Typeface::EbGaramond if lettering.italic => CanonicalFont::EbGaramondItalic,
        Typeface::EbGaramond => CanonicalFont::EbGaramond,
        Typeface::ArialBlack => CanonicalFont::ArialBlack,
    }
}

fn line_height(spacing: LineSpacing, size: u32) -> u32 {
    match spacing {
        LineSpacing::Tight => (size * TIGHT_LINE_PERCENT).div_ceil(100),
        LineSpacing::Normal => line_height_for(size),
        LineSpacing::Loose => (size * LOOSE_LINE_PERCENT).div_ceil(100),
    }
}

impl Default for ResolvedTheme {
    fn default() -> Self {
        resolve_theme(&ordo_black(), &NoBackgrounds, &InstalledFaces::default()).theme
    }
}
