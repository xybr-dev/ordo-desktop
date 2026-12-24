//! The pagination Module Interface: metrics, measurement, and slide results.
//!
//! The Module owns every geometry rule and asks the caller's [`SlideMeasure`]
//! for canonical geometry at one size. Domain code stays free of rendering
//! types; the renderer supplies the measurements through this trait.

use std::fmt;

use crate::themes::Lettering;

/// Lowest projected body size the automatic ladder may choose; Decision 18
/// stops reduction at 64 canonical units.
pub const MINIMUM_SIZE: u32 = 64;
/// Largest projected body size a Theme ladder may choose: the 1080 unit
/// logical canvas height, so no rung can exceed the slide it composes on.
pub const MAXIMUM_SIZE: u32 = 1080;
/// Most rendered lines one Lyrics slide may hold; Decision 18 caps it at four.
pub const MAX_LYRIC_LINES: usize = 4;
/// Logical lyric phrases a proposed slide aims to hold; Decision 18 targets two.
pub const TARGET_PHRASES: usize = 2;

/// The canonical minimum horizontal safe inset; Decision 255 keeps 120 units.
const MINIMUM_SAFE_INSET_X: u32 = 120;
/// The canonical minimum vertical safe inset; Decision 255 keeps 80 units.
const MINIMUM_SAFE_INSET_Y: u32 = 80;
/// Width of the 1920x1080 logical slide canvas in canonical units; an inset
/// of half this width or more leaves no body width.
const CANVAS_WIDTH: u32 = 1920;
/// Height of the 1920x1080 logical slide canvas in canonical units; an inset
/// of half this height or more leaves no body height.
const CANVAS_HEIGHT: u32 = 1080;

/// Which canonical slide template the text is composed for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SlideKind {
    /// Lyrics, targeting two phrases and at most four rendered lines.
    Lyrics,
    /// A congregation response at its content-sized ladder.
    Response,
    /// A reading passage at its passage size.
    ReadingPassage,
    /// A responsorial psalm body at its content-sized ladder.
    Psalm,
    /// General presentation text at its display size.
    GeneralText,
}

/// The lettering of the three text roles that share a paginated slide.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SlideLettering {
    pub body: Lettering,
    pub label: Lettering,
    pub meta: Lettering,
}

impl Default for SlideLettering {
    /// Regular Atkinson Hyperlegible Next throughout.
    fn default() -> Self {
        let regular = Lettering::atkinson(400);
        Self {
            body: regular,
            label: regular,
            meta: regular,
        }
    }
}

/// Safe-area insets and the descending body size ladder a Theme allows, with
/// the lettering that decides where its lines break.
///
/// The fields stay private so every value validated by [`ThemeMetrics::new`]
/// keeps the minimum safe area, a body with positive width and height, a
/// non-empty ladder, strictly descending sizes, and every size between
/// [`MINIMUM_SIZE`] and [`MAXIMUM_SIZE`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ThemeMetrics {
    safe_inset_x: u32,
    safe_inset_y: u32,
    sizes: Vec<u32>,
    lettering: SlideLettering,
}

/// Why a [`ThemeMetrics`] value is not a valid Theme metric set.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ThemeMetricsError {
    /// The horizontal safe inset is below the 120 unit minimum.
    SafeInsetXBelowMinimum { inset: u32 },
    /// The vertical safe inset is below the 80 unit minimum.
    SafeInsetYBelowMinimum { inset: u32 },
    /// The horizontal safe inset leaves no body width.
    SafeInsetXLeavesNoBody { inset: u32 },
    /// The vertical safe inset leaves no body height.
    SafeInsetYLeavesNoBody { inset: u32 },
    /// The size ladder has no rung.
    EmptySizes,
    /// The size ladder is not strictly descending.
    SizesNotDescending { earlier: u32, later: u32 },
    /// A ladder rung is below [`MINIMUM_SIZE`].
    SizeBelowMinimum { size: u32 },
    /// A ladder rung is above [`MAXIMUM_SIZE`].
    SizeAboveMaximum { size: u32 },
}

impl fmt::Display for ThemeMetricsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SafeInsetXBelowMinimum { inset } => write!(
                f,
                "safe horizontal inset {inset} is below the {MINIMUM_SAFE_INSET_X} unit minimum"
            ),
            Self::SafeInsetYBelowMinimum { inset } => write!(
                f,
                "safe vertical inset {inset} is below the {MINIMUM_SAFE_INSET_Y} unit minimum"
            ),
            Self::SafeInsetXLeavesNoBody { inset } => write!(
                f,
                "safe horizontal inset {inset} leaves no body inside the {CANVAS_WIDTH} unit canvas"
            ),
            Self::SafeInsetYLeavesNoBody { inset } => write!(
                f,
                "safe vertical inset {inset} leaves no body inside the {CANVAS_HEIGHT} unit canvas"
            ),
            Self::EmptySizes => f.write_str("the size ladder is empty"),
            Self::SizesNotDescending { earlier, later } => {
                write!(
                    f,
                    "size {later} does not follow {earlier} in descending order"
                )
            }
            Self::SizeBelowMinimum { size } => {
                write!(f, "size {size} is below the minimum size {MINIMUM_SIZE}")
            }
            Self::SizeAboveMaximum { size } => {
                write!(f, "size {size} is above the maximum size {MAXIMUM_SIZE}")
            }
        }
    }
}

impl std::error::Error for ThemeMetricsError {}

impl ThemeMetrics {
    /// Build validated metrics from insets and a descending size ladder.
    pub fn new(
        safe_inset_x: u32,
        safe_inset_y: u32,
        sizes: Vec<u32>,
    ) -> Result<Self, ThemeMetricsError> {
        if safe_inset_x < MINIMUM_SAFE_INSET_X {
            return Err(ThemeMetricsError::SafeInsetXBelowMinimum {
                inset: safe_inset_x,
            });
        }
        if safe_inset_y < MINIMUM_SAFE_INSET_Y {
            return Err(ThemeMetricsError::SafeInsetYBelowMinimum {
                inset: safe_inset_y,
            });
        }
        if safe_inset_x >= CANVAS_WIDTH / 2 {
            return Err(ThemeMetricsError::SafeInsetXLeavesNoBody {
                inset: safe_inset_x,
            });
        }
        if safe_inset_y >= CANVAS_HEIGHT / 2 {
            return Err(ThemeMetricsError::SafeInsetYLeavesNoBody {
                inset: safe_inset_y,
            });
        }
        if sizes.is_empty() {
            return Err(ThemeMetricsError::EmptySizes);
        }
        if let Some(&size) = sizes.iter().find(|&&size| size < MINIMUM_SIZE) {
            return Err(ThemeMetricsError::SizeBelowMinimum { size });
        }
        if let Some(&size) = sizes.iter().find(|&&size| size > MAXIMUM_SIZE) {
            return Err(ThemeMetricsError::SizeAboveMaximum { size });
        }
        for pair in sizes.windows(2) {
            if pair[1] >= pair[0] {
                return Err(ThemeMetricsError::SizesNotDescending {
                    earlier: pair[0],
                    later: pair[1],
                });
            }
        }
        Ok(Self {
            safe_inset_x,
            safe_inset_y,
            sizes,
            lettering: SlideLettering::default(),
        })
    }

    /// The same metrics for a Theme that letters its slides this way.
    pub fn with_lettering(mut self, lettering: SlideLettering) -> Self {
        self.lettering = lettering;
        self
    }

    pub fn lettering(&self) -> SlideLettering {
        self.lettering
    }

    /// The horizontal safe inset in canonical units.
    pub fn safe_inset_x(&self) -> u32 {
        self.safe_inset_x
    }

    /// The vertical safe inset in canonical units.
    pub fn safe_inset_y(&self) -> u32 {
        self.safe_inset_y
    }

    /// The allowed body sizes from largest to smallest.
    pub fn sizes(&self) -> &[u32] {
        &self.sizes
    }
}

/// One section's authored text and the metrics to paginate it against.
#[derive(Clone, Copy, Debug)]
pub struct PaginationInput<'a> {
    /// The canonical template kind.
    pub kind: SlideKind,
    /// Authored text exactly as stored, including blank lines and CRLF.
    pub text: &'a str,
    /// Optional header text; presence affects available height and review.
    pub header: Option<&'a str>,
    /// Optional footer text; presence affects available height and review.
    pub footer: Option<&'a str>,
    /// The validated safe-area and size ladder.
    pub metrics: &'a ThemeMetrics,
}

/// One geometry question about a slide body at a chosen size.
#[derive(Clone, Copy, Debug)]
pub struct MeasureRequest<'a> {
    /// The canonical template kind.
    pub kind: SlideKind,
    /// Optional header text.
    pub header: Option<&'a str>,
    /// Optional footer text.
    pub footer: Option<&'a str>,
    /// The validated safe-area and size ladder.
    pub metrics: &'a ThemeMetrics,
    /// The slide body from [`crate::pagination::slide_body`].
    pub body: &'a str,
    /// The body size being measured.
    pub size: u32,
}

/// Canonical geometry reported for one slide body at one size.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Measurement {
    /// Rendered line count; compared with the Lyrics line ceiling.
    pub lines: usize,
    /// Measured height of the body block in canonical units.
    pub content_height: u32,
    /// Height of the body zone in canonical units.
    pub available_height: u32,
    /// Width of the widest rendered line in canonical units.
    pub widest_line: u32,
    /// Width of the body zone in canonical units.
    pub available_width: u32,
    /// The overlong word shaping broke, if any.
    pub broken_word: Option<String>,
}

/// Why canonical geometry could not be measured.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MeasureError(pub String);

impl fmt::Display for MeasureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for MeasureError {}

/// The renderer's canonical measurement entry point.
pub trait SlideMeasure {
    /// Measure one slide body at the requested size.
    fn measure(&self, request: &MeasureRequest<'_>) -> Result<Measurement, MeasureError>;
}

/// Why a slide starts where it does.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Boundary {
    /// The first slide of the section.
    First,
    /// An authored blank-line boundary.
    Authored,
    /// A boundary proposed by automatic pagination.
    Proposed,
}

/// Which measured axis overflowed the safe body zone.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Axis {
    /// A line is wider than the body zone.
    Width,
    /// The body block is taller than the body zone.
    Height,
}

/// One reason a slide does not fit at a size.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FitProblem {
    /// Lyrics exceeded the four rendered line ceiling.
    TooManyLines { lines: usize },
    /// Measured content on this axis is larger than the available body zone.
    ExceedsSafeArea {
        axis: Axis,
        content: u32,
        available: u32,
    },
    /// Shaping had to break this word between characters.
    BrokenWord { word: String },
    /// The measurer could not report geometry for this slide.
    NotMeasured { reason: String },
}

impl fmt::Display for FitProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooManyLines { lines } => write!(
                f,
                "lyrics render {lines} lines against the {MAX_LYRIC_LINES} line ceiling"
            ),
            Self::ExceedsSafeArea {
                axis: Axis::Height,
                content,
                available,
            } => write!(
                f,
                "content height {content} exceeds available height {available}"
            ),
            Self::ExceedsSafeArea {
                axis: Axis::Width,
                content,
                available,
            } => write!(
                f,
                "widest line {content} exceeds available width {available}"
            ),
            Self::BrokenWord { word } => write!(f, "word {word:?} breaks between characters"),
            Self::NotMeasured { reason } => write!(f, "slide was not measured: {reason}"),
        }
    }
}

/// Whether a slide fits, and at which size, or every problem found.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SlideFit {
    /// The slide fits at this size.
    Fits { size: u32 },
    /// The slide does not fit; the problems are from the smallest size tried.
    DoesNotFit(Vec<FitProblem>),
}

/// One proposed or checked slide with its source and fit result.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PaginatedSlide {
    /// Byte ranges into the authored text, ordered as rendered.
    pub source: crate::pagination::SlideSource,
    /// Whether the slide starts first, at an authored blank line, or at a
    /// proposed split.
    pub boundary: Boundary,
    /// The chosen size, or every problem found at the smallest size tried.
    pub fit: SlideFit,
}

/// The ordered slides for one section.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Pagination {
    /// Slides in rendering order.
    pub slides: Vec<PaginatedSlide>,
}

impl Pagination {
    /// Every slide that does not fit, in slide order.
    pub fn findings(&self) -> Vec<&PaginatedSlide> {
        self.slides
            .iter()
            .filter(|slide| matches!(slide.fit, SlideFit::DoesNotFit(_)))
            .collect()
    }
}
