//! Canonical Slide Renderer Interface (T0.4 PRs 3-5).
//!
//! The single seam every later T0.4 PR builds on: resolved semantic content, a
//! Theme, and a target density go in, and either one complete frame plus
//! diagnostics or one structured failure comes out. A partial frame is
//! unrepresentable: [`Frame`] fields are private, so only [`render`] can build
//! one, and the success value always carries the whole composition.
//!
//! The content inputs are already resolved. Response and psalm headers arrive
//! as authored strings or not at all; the renderer never supplies header text
//! and performs no per-language branching to find it. There is deliberately no
//! language type anywhere in this module.
//!
//! Composition happens in explicit 1920x1080 logical coordinates with the
//! minimum 120x80 safe-area inset. The signature takes no container size,
//! operator text scale, or OS scale, so there is no parameter through which
//! one could arrive. Zones are renderer-owned: header, body, and footer stack
//! top to bottom inside the safe area, an absent zone collapses so the body
//! receives its space, and there is no free-placement parameter, now or
//! behind a flag. A kind may instead stack its zones as one block in the
//! block region, which ends above the bottom of the canvas (Decision 317).
//!
//! Zone heights are measured, not proportional: each present zone occupies its
//! wrapped lines at its own size, and the body may use whatever height
//! remains. Body and line overflow keeps every line and
//! reports a warning beside the complete frame; chrome taller than the safe
//! area is a structured failure instead, because no pagination can split
//! header and footer content and anything else would misbound the frame.

use domain::themes::{LetterCase, Rgb, ThemeFinding};

use crate::background::BackgroundPaint;
use crate::fonts::CanonicalFont;
use crate::shaping::{self, Alignment, Fit, PaginationInputs, ShapedLine, VAlign};
use crate::theme_resolution::ResolvedTheme;

/// Logical canvas width every slide composes in.
pub const LOGICAL_WIDTH: u32 = 1920;
/// Logical canvas height every slide composes in.
pub const LOGICAL_HEIGHT: u32 = 1080;
/// Minimum horizontal safe-area inset (left and right).
pub const MIN_SAFE_INSET_X: u32 = 120;
/// Minimum vertical safe-area inset (top and bottom).
pub const MIN_SAFE_INSET_Y: u32 = 80;

/// Space between the parts of a stacked block.
const BLOCK_GAP: u32 = 28;
/// The block region ends this far above the bottom of the canvas, so a block
/// sits a little above the middle. A larger safe-area inset wins.
const BLOCK_BOTTOM_MARGIN: u32 = 200;

/// A rectangle in logical coordinates.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Resolved congregation content for one slide.
///
/// `body` carries the resolved text with authored line breaks preserved: a
/// plain newline continues the slide, while a blank source line marks a hard
/// slide boundary that overrides any automatic proposal. `response_header`
/// and `psalm_header` each carry an already-resolved authored header string
/// or nothing; `Some` reserves the header zone even when the string is empty,
/// while `None` collapses it so the body receives the space. At most one of
/// the two headers may be present. `footer` works the same way for the footer
/// zone (for example a reference or caption). No field here names a language,
/// and no constructor derives text from one.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SemanticContent {
    pub body: String,
    pub response_header: Option<String>,
    pub psalm_header: Option<String>,
    pub footer: Option<String>,
}

/// Target output density for rasterization (PR 7).
///
/// Density changes raster dimensions and sampling sharpness only. It is
/// accepted here so the seam is stable, but [`render`] must not let it alter
/// the logical composition.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TargetDensity {
    scale_percent: u16,
}

impl TargetDensity {
    /// 100%: one raster pixel per logical unit.
    pub const SCALE_100: Self = Self { scale_percent: 100 };

    /// A density from a percentage (100, 150, 200, ...). Zero is rejected.
    pub fn from_percent(scale_percent: u16) -> Option<Self> {
        (scale_percent > 0).then_some(Self { scale_percent })
    }

    pub fn scale_percent(self) -> u16 {
        self.scale_percent
    }
}

/// Per-zone composition style: the size the zone measures at, its line
/// advance, the alignment its lines take inside the zone width, the face,
/// case and variable-font `wght` its advances are shaped with, the extra
/// space between glyphs, and the ink.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ZoneStyle {
    pub(crate) size: u32,
    pub(crate) line_height: u32,
    pub(crate) align: Alignment,
    pub(crate) weight: u16,
    pub(crate) face: CanonicalFont,
    pub(crate) letter_case: LetterCase,
    pub(crate) tracking: u32,
    pub(crate) ink: Rgb,
}

impl ZoneStyle {
    /// The neutral style: the candidate 90px baseline, left-origin lines in
    /// Atkinson at the regular (default-instance) weight.
    pub(crate) const fn neutral(ink: Rgb) -> Self {
        Self {
            size: shaping::BODY_FONT_SIZE,
            line_height: shaping::BODY_LINE_HEIGHT,
            align: Alignment::Left,
            weight: shaping::REGULAR_WEIGHT,
            face: CanonicalFont::Primary,
            letter_case: LetterCase::AsTyped,
            tracking: 0,
            ink,
        }
    }
}

/// Per-composition zone plan: per-zone styles, the body's vertical placement,
/// and the slide background the raster pass paints.
///
/// `block_width` stacks the zones as one block no wider than it, which
/// `body_valign` places in the block region. Without it the header and footer
/// hold the safe area's top and bottom edges and `body_valign` places the body
/// between them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct CompositionPlan {
    pub(crate) header: ZoneStyle,
    pub(crate) body: ZoneStyle,
    pub(crate) footer: ZoneStyle,
    pub(crate) block_width: Option<u32>,
    pub(crate) body_valign: VAlign,
    pub(crate) background: SlideBackground,
    /// Chrome taller than the block region runs past it beside a warning,
    /// instead of failing the composition. Only a block can.
    pub(crate) keep_tall_chrome: bool,
}

impl CompositionPlan {
    /// The PR 4 neutral plan: the baseline size, left-origin lines starting
    /// at the top of each zone, on the theme background.
    pub(crate) const fn neutral(ink: Rgb) -> Self {
        Self {
            header: ZoneStyle::neutral(ink),
            body: ZoneStyle::neutral(ink),
            footer: ZoneStyle::neutral(ink),
            block_width: None,
            body_valign: VAlign::Top,
            background: SlideBackground::Theme,
            keep_tall_chrome: false,
        }
    }
}

/// Diagnostics riding beside a complete frame.
///
/// Diagnostics never stand in for missing content: they accompany [`Frame`],
/// which is always whole. PR 4 adds the overflow warning emitted when body
/// content cannot fit the zone at the approved minimum.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Diagnostics {
    pub warnings: Vec<String>,
    /// The same overflow as structured Theme findings, each role at most once.
    pub findings: Vec<ThemeFinding>,
}

/// Slide background intent, as the completed frame carries it: the theme
/// background or the required black slide. An empty text slide and a black slide serialize differently because only
/// one carries the black intent.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SlideBackground {
    Theme,
    Black,
}

/// One complete logical composition.
///
/// Fields are private so a partially composed frame cannot be named: the
/// only way to obtain one is [`render`], which returns every zone at once.
/// `header` and `footer` are `None` exactly when the corresponding input was
/// absent; the body then covers their share. The shaped lines carry every
/// glyph position, `image` carries the resolved foreground element with its
/// contained bounds, and [`Frame::serialize`] pins the whole composition in
/// a form stable enough to compare byte-for-byte.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Frame {
    safe_area: Rect,
    header: Option<Rect>,
    body: Rect,
    footer: Option<Rect>,
    header_lines: Vec<ShapedLine>,
    body_lines: Vec<ShapedLine>,
    footer_lines: Vec<ShapedLine>,
    pagination: PaginationInputs,
    image: Option<PlacedImage>,
    background: SlideBackground,
    text_color: Rgb,
    paint: BackgroundPaint,
}

/// A resolved foreground image, as the template corpus accepts it: the
/// single-line asset identity the raster pass resolves, with the natural
/// dimensions the logical bounds contain. No bytes travel here and nothing
/// is fetched. PR 7 rasterizes the completed frame with a separate
/// raster-time image source that maps this identity to encoded bytes and
/// paints them into the frame's contained bounds; the logical frame carries
/// geometry only, so no decode pipeline or pixel store enters this crate.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ForegroundImage {
    pub id: String,
    pub natural_width: u32,
    pub natural_height: u32,
}

/// One foreground image placed in the completed frame: the resolved identity
/// with aspect-ratio-contained logical bounds inside the body zone.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlacedImage {
    pub id: String,
    pub bounds: Rect,
}

impl Frame {
    pub fn safe_area(&self) -> Rect {
        self.safe_area
    }

    pub fn header(&self) -> Option<Rect> {
        self.header
    }

    pub fn body(&self) -> Rect {
        self.body
    }

    pub fn footer(&self) -> Option<Rect> {
        self.footer
    }

    pub fn header_lines(&self) -> &[ShapedLine] {
        &self.header_lines
    }

    pub fn body_lines(&self) -> &[ShapedLine] {
        &self.body_lines
    }

    pub fn footer_lines(&self) -> &[ShapedLine] {
        &self.footer_lines
    }

    pub fn pagination(&self) -> &PaginationInputs {
        &self.pagination
    }

    pub fn image(&self) -> Option<&PlacedImage> {
        self.image.as_ref()
    }

    pub fn background(&self) -> SlideBackground {
        self.background
    }

    /// The Theme's text color. A line is drawn in its own `ink`.
    pub fn text_color(&self) -> Rgb {
        self.text_color
    }

    /// What is painted behind the image and text. A black slide is always
    /// solid black, whatever the Theme.
    pub fn paint(&self) -> &BackgroundPaint {
        &self.paint
    }

    /// The logical canvas size this frame was composed for.
    pub fn logical_size(&self) -> (u32, u32) {
        (LOGICAL_WIDTH, LOGICAL_HEIGHT)
    }

    /// Serialize the completed logical frame: safe area, element bounds,
    /// glyph positions, wrapping, pagination inputs, and the foreground
    /// image. The output uses only integers and `'\n'` separators with glyphs
    /// in visual order, so the same content, Theme, and density produce
    /// byte-identical output in every process on both packaged targets.
    /// Density never appears here: it must not alter the logical composition.
    pub fn serialize(&self) -> String {
        use std::fmt::Write as _;
        let mut out = String::new();
        let _ = writeln!(out, "ordo-canonical-frame/2");
        let _ = writeln!(out, "logical {LOGICAL_WIDTH} {LOGICAL_HEIGHT}");
        let safe = self.safe_area;
        let _ = writeln!(
            out,
            "safe-area {} {} {} {}",
            safe.x, safe.y, safe.width, safe.height
        );
        match self.header {
            Some(rect) => {
                let _ = writeln!(
                    out,
                    "header-rect {} {} {} {}",
                    rect.x, rect.y, rect.width, rect.height
                );
            }
            None => {
                let _ = writeln!(out, "header-absent");
            }
        }
        let body = self.body;
        let _ = writeln!(
            out,
            "body-rect {} {} {} {}",
            body.x, body.y, body.width, body.height
        );
        match self.footer {
            Some(rect) => {
                let _ = writeln!(
                    out,
                    "footer-rect {} {} {} {}",
                    rect.x, rect.y, rect.width, rect.height
                );
            }
            None => {
                let _ = writeln!(out, "footer-absent");
            }
        }
        let pagination = &self.pagination;
        let fit = match pagination.fit {
            Fit::Fits => "fits",
            Fit::Overflows => "overflows",
        };
        let first_split = match pagination.first_hard_split {
            Some(index) => index.to_string(),
            None => "none".to_owned(),
        };
        let _ = writeln!(
            out,
            "pagination authored-body={} header-lines={} body-lines={} footer-lines={} content-height={} available-height={} fit={fit} hard-split={} first-hard-split={first_split}",
            pagination.authored_body_lines,
            pagination.header_lines,
            pagination.body_lines,
            pagination.footer_lines,
            pagination.body_content_height,
            pagination.body_available_height,
            pagination.hard_split,
        );
        match &self.image {
            Some(image) => {
                let bounds = image.bounds;
                let _ = writeln!(
                    out,
                    "image id={} {} {} {} {}",
                    image.id, bounds.x, bounds.y, bounds.width, bounds.height
                );
            }
            None => {
                let _ = writeln!(out, "image-absent");
            }
        }
        let background = match self.background {
            SlideBackground::Theme => "theme",
            SlideBackground::Black => "black",
        };
        let _ = writeln!(out, "background {background}");
        // Only a paint, face or ink other than Ordo Black's adds lines.
        if self.text_color != Rgb::WHITE {
            let _ = writeln!(out, "text-color {}", self.text_color);
        }
        match &self.paint {
            BackgroundPaint::Solid(Rgb::BLACK) => {}
            BackgroundPaint::Solid(color) => {
                let _ = writeln!(out, "paint solid {color}");
            }
            BackgroundPaint::Plate(plate) => {
                let _ = writeln!(out, "paint plate {:016x}", plate.digest());
            }
        }
        for (zone, lines) in [
            ("header", self.header_lines.as_slice()),
            ("body", self.body_lines.as_slice()),
            ("footer", self.footer_lines.as_slice()),
        ] {
            for (index, line) in lines.iter().enumerate() {
                let _ = writeln!(
                    out,
                    "line zone={zone} index={index} authored={} x={} y={} width={} height={} text={}",
                    line.authored_index, line.x, line.y, line.width, line.height, line.text
                );
                if line.face != CanonicalFont::Primary || line.ink != self.text_color {
                    let _ = writeln!(
                        out,
                        "line-style zone={zone} index={index} face={} weight={} ink={}",
                        font_name(line.face),
                        line.weight,
                        line.ink
                    );
                }
                for glyph in &line.glyphs {
                    let font = font_name(glyph.font);
                    let _ = writeln!(
                        out,
                        "glyph zone={zone} line={index} font={font} id={} x={} y={} x-advance={} y-advance={} x-offset={} y-offset={} cluster={}",
                        glyph.id,
                        glyph.x,
                        glyph.y,
                        glyph.x_advance,
                        glyph.y_advance,
                        glyph.x_offset,
                        glyph.y_offset,
                        glyph.cluster
                    );
                }
            }
        }
        out
    }
}

/// The name a face has in [`Frame::serialize`].
fn font_name(font: CanonicalFont) -> &'static str {
    match font {
        CanonicalFont::Primary => "primary",
        CanonicalFont::Fallback => "fallback",
        CanonicalFont::EbGaramond => "eb-garamond",
        CanonicalFont::EbGaramondItalic => "eb-garamond-italic",
    }
}

/// The structured ways rendering can fail.
///
/// A Theme that reduces the safe area is rejected here rather than clamped
/// silently, so the caller sees the requested and minimum values together.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RenderError {
    SafeAreaBelowMinimum {
        requested_x: u32,
        requested_y: u32,
        minimum_x: u32,
        minimum_y: u32,
    },
    SafeAreaExceedsCanvas {
        requested_x: u32,
        requested_y: u32,
    },
    ConflictingHeaders,
    FontUnavailable,
    ZonesExceedSafeArea {
        header_height: u32,
        footer_height: u32,
        safe_height: u32,
    },
    InvalidImageDimensions {
        natural_width: u32,
        natural_height: u32,
    },
    MissingForegroundImage,
    /// The header and caption leave the foreground image no area to paint.
    NoRoomForImage {
        body_width: u32,
        body_height: u32,
    },
    /// The text runs past the coordinates a frame can place it at.
    TextTooTall {
        lines: u64,
    },
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SafeAreaBelowMinimum {
                requested_x,
                requested_y,
                minimum_x,
                minimum_y,
            } => write!(
                f,
                "safe-area inset {requested_x}x{requested_y} is below the minimum {minimum_x}x{minimum_y}"
            ),
            Self::SafeAreaExceedsCanvas {
                requested_x,
                requested_y,
            } => write!(
                f,
                "safe-area inset {requested_x}x{requested_y} leaves no canvas"
            ),
            Self::ConflictingHeaders => {
                write!(f, "response and psalm headers must not both be present")
            }
            Self::FontUnavailable => write!(f, "bundled canonical font is unavailable"),
            Self::ZonesExceedSafeArea {
                header_height,
                footer_height,
                safe_height,
            } => write!(
                f,
                "header ({header_height}px) and footer ({footer_height}px) exceed the {safe_height}px safe area"
            ),
            Self::InvalidImageDimensions {
                natural_width,
                natural_height,
            } => write!(
                f,
                "foreground image has no extent to contain: {natural_width}x{natural_height}"
            ),
            Self::MissingForegroundImage => {
                write!(f, "general image slide is missing its foreground image")
            }
            Self::NoRoomForImage {
                body_width,
                body_height,
            } => write!(
                f,
                "the foreground image has no area in a {body_width}x{body_height} body"
            ),
            Self::TextTooTall { lines } => {
                write!(f, "{lines} lines of text are too tall to place")
            }
        }
    }
}

impl std::error::Error for RenderError {}

/// Compose one complete logical frame from resolved content.
///
/// `plan` carries the per-zone size and alignment the template corpus assigns;
/// [`render`] passes the neutral plan. A stacked block that cannot fit starts
/// at the top of its region and keeps the footer at its end, so the body runs
/// past its rect and no chrome leaves the canvas. `image` carries the
/// resolved foreground element, if any, whose contained bounds join the frame.
/// Density is accepted and ignored for composition: the same content and Theme
/// always yield the same frame regardless of density.
pub(crate) fn compose_zoned(
    content: &SemanticContent,
    plan: &CompositionPlan,
    image: Option<&ForegroundImage>,
    theme: &ResolvedTheme,
    density: TargetDensity,
) -> Result<(Frame, Diagnostics), RenderError> {
    let _ = density;
    let header = plan.header;
    let body = plan.body;
    let footer = plan.footer;
    if theme.safe_inset_x() < MIN_SAFE_INSET_X || theme.safe_inset_y() < MIN_SAFE_INSET_Y {
        return Err(RenderError::SafeAreaBelowMinimum {
            requested_x: theme.safe_inset_x(),
            requested_y: theme.safe_inset_y(),
            minimum_x: MIN_SAFE_INSET_X,
            minimum_y: MIN_SAFE_INSET_Y,
        });
    }
    let inset_x = u64::from(theme.safe_inset_x());
    let inset_y = u64::from(theme.safe_inset_y());
    let safe_width = u64::from(LOGICAL_WIDTH)
        .checked_sub(inset_x.saturating_mul(2))
        .and_then(|width| u32::try_from(width).ok());
    let safe_height = u64::from(LOGICAL_HEIGHT)
        .checked_sub(inset_y.saturating_mul(2))
        .and_then(|height| u32::try_from(height).ok());
    let (Some(safe_width), Some(safe_height)) = (safe_width, safe_height) else {
        return Err(RenderError::SafeAreaExceedsCanvas {
            requested_x: theme.safe_inset_x(),
            requested_y: theme.safe_inset_y(),
        });
    };
    if safe_width == 0 || safe_height == 0 {
        return Err(RenderError::SafeAreaExceedsCanvas {
            requested_x: theme.safe_inset_x(),
            requested_y: theme.safe_inset_y(),
        });
    }
    if content.response_header.is_some() && content.psalm_header.is_some() {
        return Err(RenderError::ConflictingHeaders);
    }

    // Each face and weight in use is loaded once, so shaping advances match
    // the raster masks per line.
    let mut loaded: Vec<(FaceKey, shaping::Faces)> = Vec::new();
    for style in [header, body, footer] {
        let key = (style.face, style.weight);
        if !loaded.iter().any(|(known, _)| *known == key) {
            let faces = shaping::load_faces_for(style.face, style.weight)
                .ok_or(RenderError::FontUnavailable)?;
            loaded.push((key, faces));
        }
    }
    let header_faces = faces_for(&loaded, header)?;
    let body_faces = faces_for(&loaded, body)?;
    let footer_faces = faces_for(&loaded, footer)?;
    let column = plan
        .block_width
        .map_or(safe_width, |width| width.min(safe_width));
    let max_width = i32::try_from(column).map_err(|_| RenderError::SafeAreaExceedsCanvas {
        requested_x: theme.safe_inset_x(),
        requested_y: theme.safe_inset_y(),
    })?;
    let safe_x =
        i32::try_from(theme.safe_inset_x()).map_err(|_| RenderError::SafeAreaExceedsCanvas {
            requested_x: theme.safe_inset_x(),
            requested_y: theme.safe_inset_y(),
        })?;
    let safe_y =
        i32::try_from(theme.safe_inset_y()).map_err(|_| RenderError::SafeAreaExceedsCanvas {
            requested_x: theme.safe_inset_x(),
            requested_y: theme.safe_inset_y(),
        })?;

    let safe_area = Rect {
        x: theme.safe_inset_x(),
        y: theme.safe_inset_y(),
        width: safe_width,
        height: safe_height,
    };
    let header_text = content
        .response_header
        .as_deref()
        .or(content.psalm_header.as_deref());
    let mut header_lines = header_text
        .map(|text| shaping::layout_zone(text, &header, max_width, (safe_x, safe_y), header_faces))
        .transpose()?
        .unwrap_or_default();
    let mut footer_lines = content
        .footer
        .as_deref()
        .map(|text| shaping::layout_zone(text, &footer, max_width, (safe_x, safe_y), footer_faces))
        .transpose()?
        .unwrap_or_default();
    let stacked = plan.block_width.is_some();
    // Outside a block a present zone reserves at least one line even when its
    // string is empty. Inside one, blank text takes no room and no gap.
    let zone_height = |present: bool, lines: usize, style: ZoneStyle| {
        let lines = if stacked { lines } else { lines.max(1) };
        if present {
            (lines as u32).saturating_mul(style.line_height)
        } else {
            0
        }
    };
    let header_height = zone_height(header_text.is_some(), header_lines.len(), header);
    let footer_height = zone_height(content.footer.is_some(), footer_lines.len(), footer);
    let region_height = if stacked {
        let bottom = LOGICAL_HEIGHT - theme.safe_inset_y().max(BLOCK_BOTTOM_MARGIN);
        bottom.saturating_sub(theme.safe_inset_y())
    } else {
        safe_height
    };
    let gap = if stacked { BLOCK_GAP } else { 0 };
    let mut laid_out = shaping::layout_body(
        &content.body,
        &body,
        max_width,
        (safe_x, safe_y),
        body_faces,
    )?;
    let with_gap = |height: u32| {
        if height > 0 {
            height.saturating_add(gap)
        } else {
            0
        }
    };
    // Chrome taller than its region cannot be paginated away, so it fails
    // structurally instead of warning beside misbounded zones.
    let between = if header_height > 0 && footer_height > 0 {
        gap
    } else {
        0
    };
    let chrome_height = header_height
        .saturating_add(footer_height)
        .saturating_add(between);
    let tall_chrome = chrome_height > region_height;
    let spills = stacked && plan.keep_tall_chrome;
    if tall_chrome && !spills {
        return Err(RenderError::ZonesExceedSafeArea {
            header_height,
            footer_height,
            safe_height: region_height,
        });
    }
    let body_available = region_height
        .saturating_sub(with_gap(header_height))
        .saturating_sub(with_gap(footer_height));
    let body_content_height = laid_out
        .lines
        .iter()
        .try_fold(0_u32, |sum, line| sum.checked_add(line.height))
        .ok_or(RenderError::TextTooTall {
            lines: laid_out.lines.len() as u64,
        })?;
    // Beside chrome that already runs past the region, the body keeps all its
    // lines, so the footer stays below them.
    let body_height = if tall_chrome {
        body_content_height
    } else if stacked {
        body_content_height.min(body_available)
    } else {
        body_available
    };
    // Centering offsets come from measured heights and truncate, so they are
    // deterministic, and an overflowing block or body stays top-anchored.
    let centered = plan.body_valign == VAlign::Center;
    let block_offset = if stacked && centered {
        let parts = [header_height, body_height, footer_height];
        let present = parts.iter().filter(|&&height| height > 0).count() as u32;
        let total = parts
            .iter()
            .fold(0_u32, |sum, &height| sum.saturating_add(height))
            .saturating_add(present.saturating_sub(1) * gap);
        region_height.saturating_sub(total) / 2
    } else {
        0
    };
    let body_offset = block_offset.saturating_add(with_gap(header_height).min(safe_height));
    let footer_offset = if stacked {
        body_offset.saturating_add(with_gap(body_height))
    } else {
        safe_height.saturating_sub(footer_height)
    };
    let body_shift = if !stacked && centered {
        body_available.saturating_sub(body_content_height) / 2
    } else {
        0
    };
    shift_down(&mut header_lines, block_offset as i32);
    shift_down(&mut laid_out.lines, (body_offset + body_shift) as i32);
    shift_down(&mut footer_lines, footer_offset as i32);
    // Only a footer, or a block without one, is anchored low enough for its
    // descenders to cross the safe area.
    let safe_bottom = i64::from(safe_area.y) + i64::from(safe_area.height);
    if !footer_lines.is_empty() {
        lift_descenders(&mut footer_lines, footer_faces, safe_bottom);
    } else if stacked && body_content_height <= body_available {
        lift_descenders(&mut laid_out.lines, body_faces, safe_bottom);
    }
    // Horizontal overflow is possible only when a single glyph exceeds the
    // safe width; like every other overflow it is reported, never dropped.
    let widest = header_lines
        .iter()
        .chain(laid_out.lines.iter())
        .chain(footer_lines.iter())
        .map(|line| line.width)
        .max()
        .unwrap_or(0);

    // Offsets stay inside the safe area once chrome fits, so large-but-possible
    // totals never wrap; every line stays present while the warnings below
    // name the overflow.
    let zone = |offset: u32, height: u32| Rect {
        x: safe_area.x,
        y: safe_area.y + offset,
        width: column,
        height,
    };
    let header = header_text.map(|_| zone(block_offset, header_height));
    let footer = content
        .footer
        .as_deref()
        .map(|_| zone(footer_offset, footer_height));
    let body = zone(body_offset, body_height);

    let mut diagnostics = Diagnostics::default();
    if widest > max_width {
        diagnostics.warnings.push(format!(
            "a line needs {widest}px but the safe area offers {max_width}px at the approved minimum; split before shrinking"
        ));
    }
    if body_content_height > body_available {
        diagnostics.warnings.push(format!(
            "body content needs {body_content_height}px but the body zone offers {body_available}px at the approved minimum; split before shrinking"
        ));
    }
    if tall_chrome {
        diagnostics.warnings.push(format!(
            "the label and footer need {chrome_height}px but the block offers {region_height}px at the approved minimum; shorten them"
        ));
    }
    let fit = if diagnostics.warnings.is_empty() {
        Fit::Fits
    } else {
        Fit::Overflows
    };

    let pagination = PaginationInputs {
        authored_body_lines: laid_out.authored_line_count,
        header_lines: header_lines.len() as u32,
        body_lines: laid_out.lines.len() as u32,
        footer_lines: footer_lines.len() as u32,
        body_content_height,
        body_available_height: body_available,
        fit,
        hard_split: laid_out.hard_split,
        first_hard_split: laid_out.first_hard_split,
    };
    // The foreground element joins the completed frame with contained bounds,
    // so the raster pass never recovers semantics the logical frame dropped.
    // Zero natural extent cannot contain and fails structurally, like chrome
    // that cannot paginate.
    let image = match image {
        None => None,
        Some(requested) => {
            if requested.natural_width == 0 || requested.natural_height == 0 {
                return Err(RenderError::InvalidImageDimensions {
                    natural_width: requested.natural_width,
                    natural_height: requested.natural_height,
                });
            }
            let bounds = contain(requested.natural_width, requested.natural_height, body);
            if bounds.width == 0 || bounds.height == 0 {
                return Err(RenderError::NoRoomForImage {
                    body_width: body.width,
                    body_height: body.height,
                });
            }
            Some(PlacedImage {
                id: requested.id.clone(),
                bounds,
            })
        }
    };
    // A black slide has no text, so it also takes the fixed text color and
    // stays identical under every Theme.
    let (text_color, paint) = match plan.background {
        SlideBackground::Theme => (theme.text_color(), theme.paint().clone()),
        SlideBackground::Black => (Rgb::WHITE, BackgroundPaint::Solid(Rgb::BLACK)),
    };
    Ok((
        Frame {
            safe_area,
            header,
            body,
            footer,
            header_lines,
            body_lines: laid_out.lines,
            footer_lines,
            pagination,
            image,
            background: plan.background,
            text_color,
            paint,
        },
        diagnostics,
    ))
}

type FaceKey = (CanonicalFont, u16);

fn faces_for<'a>(
    loaded: &'a [(FaceKey, shaping::Faces<'static>)],
    style: ZoneStyle,
) -> Result<&'a shaping::Faces<'static>, RenderError> {
    loaded
        .iter()
        .find(|(known, _)| *known == (style.face, style.weight))
        .map(|(_, faces)| faces)
        .ok_or(RenderError::FontUnavailable)
}

/// Raise a zone's baselines by however far its last line's ink crosses the
/// safe area's bottom edge. Line boxes stay put, so a zone without such a
/// letter does not move. A line box already past the edge is an overflow, which
/// is reported instead.
fn lift_descenders(lines: &mut [ShapedLine], faces: &shaping::Faces, safe_bottom: i64) {
    let lift = lines.last().map_or(0, |line| {
        if i64::from(line.y) + i64::from(line.height) > safe_bottom {
            return 0;
        }
        shaping::ink_bounds(line, faces).map_or(0, |ink| (ink.bottom - safe_bottom).max(0))
    });
    let lift = i32::try_from(lift).unwrap_or(0);
    for glyph in lines.iter_mut().flat_map(|line| &mut line.glyphs) {
        glyph.y -= lift;
    }
}

/// Move lines down, glyphs with them.
fn shift_down(lines: &mut [ShapedLine], by: i32) {
    for line in lines {
        line.y += by;
        for glyph in &mut line.glyphs {
            glyph.y += by;
        }
    }
}

/// Fit natural dimensions inside `bounds` preserving aspect ratio, centered.
/// The narrower fit wins; u64 intermediates with truncating division keep the
/// result deterministic on both packaged targets.
fn contain(natural_width: u32, natural_height: u32, bounds: Rect) -> Rect {
    let (avail_w, avail_h) = (u64::from(bounds.width), u64::from(bounds.height));
    let (nat_w, nat_h) = (u64::from(natural_width), u64::from(natural_height));
    // Natural dimensions are nonzero here, so both divisors are nonzero.
    let (contained_w, contained_h) = if nat_w * avail_h <= avail_w * nat_h {
        (avail_h * nat_w / nat_h, avail_h)
    } else {
        (avail_w, avail_w * nat_h / nat_w)
    };
    let (contained_w, contained_h) = (contained_w as u32, contained_h as u32);
    Rect {
        x: bounds.x + bounds.width.saturating_sub(contained_w) / 2,
        y: bounds.y + bounds.height.saturating_sub(contained_h) / 2,
        width: contained_w,
        height: contained_h,
    }
}

/// Compose one complete logical frame from resolved content.
///
/// Every zone measures at the candidate 90px baseline with left-origin lines starting
/// at the top of each zone; the template corpus (see `templates`) varies
/// size, alignment, and vertical placement per zone through the same
/// composition core.
pub fn render(
    content: &SemanticContent,
    theme: &ResolvedTheme,
    density: TargetDensity,
) -> Result<(Frame, Diagnostics), RenderError> {
    let plan = CompositionPlan::neutral(theme.text_color());
    compose_zoned(content, &plan, None, theme, density)
}
