//! Fit validation, `check`, and review-basis comparison.
//!
//! Every fit decision goes through one measurement cache so a candidate is
//! measured at most once per size and every error is a failing slide.

use std::collections::HashMap;
use std::ops::Range;

use crate::song_library::PaginationState;

use super::SlideSource;
use super::interface::{
    Axis, FitProblem, MAX_LYRIC_LINES, MeasureError, MeasureRequest, Measurement, PaginatedSlide,
    Pagination, PaginationInput, SlideFit, SlideKind, SlideLettering, SlideMeasure,
};

/// Cache key for one source line list at one size.
type CacheKey = (Vec<Range<usize>>, u32);
/// Cached measurement result for one candidate.
type Cache = HashMap<CacheKey, Result<Measurement, MeasureError>>;

/// Measurement cache for one `propose` or `check` call.
pub(crate) struct Meter<'a, 'm> {
    kind: SlideKind,
    header: Option<&'a str>,
    footer: Option<&'a str>,
    metrics: &'a super::interface::ThemeMetrics,
    text: &'a str,
    measure: &'m dyn SlideMeasure,
    sizes: Vec<u32>,
    cache: Cache,
}

impl<'a, 'm> Meter<'a, 'm> {
    /// Prepare cached measurement against one validated input.
    pub(crate) fn new(input: &'a PaginationInput<'a>, measure: &'m dyn SlideMeasure) -> Self {
        Self {
            kind: input.kind,
            header: input.header,
            footer: input.footer,
            metrics: input.metrics,
            text: input.text,
            measure,
            sizes: input.metrics.sizes().to_vec(),
            cache: HashMap::new(),
        }
    }

    /// The largest allowed size, if a ladder exists.
    pub(crate) fn largest_size(&self) -> Option<u32> {
        self.sizes.first().copied()
    }

    /// The smallest allowed size, if a ladder exists.
    pub(crate) fn smallest_size(&self) -> Option<u32> {
        self.sizes.last().copied()
    }

    /// Measure one source at one size, reusing an earlier result.
    pub(crate) fn measure_source(
        &mut self,
        source: &SlideSource,
        size: u32,
    ) -> Result<Measurement, MeasureError> {
        let key = (source.lines.clone(), size);
        if let Some(cached) = self.cache.get(&key) {
            return cached.clone();
        }
        let body = super::slide_body(self.text, source);
        let request = MeasureRequest {
            kind: self.kind,
            header: self.header,
            footer: self.footer,
            metrics: self.metrics,
            body: &body,
            size,
        };
        let result = self.measure.measure(&request);
        self.cache.insert(key, result.clone());
        result
    }

    /// Whether one source fits at a particular size.
    pub(crate) fn fit_at(&mut self, source: &SlideSource, size: u32) -> SlideFit {
        let result = self.measure_source(source, size);
        fit_result(self.kind, size, result)
    }

    /// Whether one source fits at the largest size.
    pub(crate) fn fits_at_largest(&mut self, source: &SlideSource) -> bool {
        match self.largest_size() {
            Some(size) => matches!(self.fit_at(source, size), SlideFit::Fits { .. }),
            None => false,
        }
    }

    /// Whether one source fits at the smallest size.
    pub(crate) fn fits_at_smallest(&mut self, source: &SlideSource) -> bool {
        match self.smallest_size() {
            Some(size) => matches!(self.fit_at(source, size), SlideFit::Fits { .. }),
            None => false,
        }
    }

    /// The largest size that fits, or problems found at the smallest size.
    pub(crate) fn best_fit(&mut self, source: &SlideSource) -> SlideFit {
        let mut last = None;
        for index in 0..self.sizes.len() {
            let size = self.sizes[index];
            let fit = self.fit_at(source, size);
            if matches!(fit, SlideFit::Fits { .. }) {
                return fit;
            }
            last = Some(fit);
        }
        match last {
            Some(fit) => fit,
            None => SlideFit::DoesNotFit(Vec::new()),
        }
    }
}

/// Turn one measurement result into a fit or its structured problems.
pub(crate) fn fit_result(
    kind: SlideKind,
    size: u32,
    result: Result<Measurement, MeasureError>,
) -> SlideFit {
    match result {
        Err(error) => SlideFit::DoesNotFit(vec![FitProblem::NotMeasured { reason: error.0 }]),
        Ok(measurement) => {
            let mut problems = Vec::new();
            if kind == SlideKind::Lyrics && measurement.lines > MAX_LYRIC_LINES {
                problems.push(FitProblem::TooManyLines {
                    lines: measurement.lines,
                });
            }
            if measurement.content_height > measurement.available_height {
                problems.push(FitProblem::ExceedsSafeArea {
                    axis: Axis::Height,
                    content: measurement.content_height,
                    available: measurement.available_height,
                });
            }
            if measurement.widest_line > measurement.available_width {
                problems.push(FitProblem::ExceedsSafeArea {
                    axis: Axis::Width,
                    content: measurement.widest_line,
                    available: measurement.available_width,
                });
            }
            if let Some(word) = measurement.broken_word {
                problems.push(FitProblem::BrokenWord { word });
            }
            if problems.is_empty() {
                SlideFit::Fits { size }
            } else {
                SlideFit::DoesNotFit(problems)
            }
        }
    }
}

/// Check the authored slide groups without dividing any of them.
pub fn check(input: &PaginationInput<'_>, measure: &dyn SlideMeasure) -> Pagination {
    let mut meter = Meter::new(input, measure);
    let mut slides = Vec::new();
    for (index, source) in super::slides(input.text).into_iter().enumerate() {
        let boundary = if index == 0 {
            super::Boundary::First
        } else {
            super::Boundary::Authored
        };
        let fit = meter.best_fit(&source);
        slides.push(PaginatedSlide {
            source,
            boundary,
            fit,
        });
    }
    Pagination { slides }
}

/// The owned inputs that bind a pagination approval.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReviewBasis {
    kind: SlideKind,
    text: String,
    header_present: bool,
    footer_present: bool,
    safe_inset_x: u32,
    safe_inset_y: u32,
    sizes: Vec<u32>,
    lettering: SlideLettering,
}

impl ReviewBasis {
    /// Capture the relevant inputs; wording of present header or footer is not
    /// part of the basis.
    pub fn of(input: &PaginationInput<'_>) -> Self {
        Self {
            kind: input.kind,
            text: without_crlf(input.text),
            header_present: input.header.is_some(),
            footer_present: input.footer.is_some(),
            safe_inset_x: input.metrics.safe_inset_x(),
            safe_inset_y: input.metrics.safe_inset_y(),
            sizes: input.metrics.sizes().to_vec(),
            lettering: input.metrics.lettering(),
        }
    }
}

/// The review state for `now` against an optional approved basis.
pub fn review_state(approved: Option<&ReviewBasis>, now: &PaginationInput<'_>) -> PaginationState {
    match approved {
        None => PaginationState::Draft,
        Some(basis) if *basis == ReviewBasis::of(now) => PaginationState::Approved,
        Some(_) => PaginationState::NeedsReview,
    }
}

/// Copy text, dropping the `\r` of a CRLF sequence.
fn without_crlf(text: &str) -> String {
    let mut normalized = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(character) = chars.next() {
        if character == '\r' && chars.peek() == Some(&'\n') {
            continue;
        }
        normalized.push(character);
    }
    normalized
}
