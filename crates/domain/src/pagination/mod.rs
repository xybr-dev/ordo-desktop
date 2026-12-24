//! Slide boundaries, automatic pagination proposals, and fit checks.
//!
//! T2.7 makes the blank source line the manual slide boundary (Decision 116).
//! [`manual_boundaries`] parses authored text into groups and applies Split and
//! Join without normalizing it. This Module proposes automatic slide divisions
//! and checks authored or proposed slides through [`SlideMeasure`], keeping
//! every slide a byte-range view of the authored text.

pub mod interface;
pub mod manual_boundaries;
mod marks;
pub mod proposal;
pub mod suggested_breaks;
pub mod validation;

pub use interface::{
    Axis, Boundary, FitProblem, MAX_LYRIC_LINES, MAXIMUM_SIZE, MINIMUM_SIZE, MeasureError,
    MeasureRequest, Measurement, PaginatedSlide, Pagination, PaginationInput, SlideFit, SlideKind,
    SlideLettering, SlideMeasure, TARGET_PHRASES, ThemeMetrics, ThemeMetricsError,
};
pub use manual_boundaries::{
    SlideSource, join_with_previous, slide_at, slide_body, slides, split_after, split_point,
};
pub use marks::is_combining_mark;
pub use proposal::propose;
pub use suggested_breaks::{SuggestedBreaks, suggested_breaks};
pub use validation::{ReviewBasis, check, review_state};

#[cfg(test)]
mod tests;
