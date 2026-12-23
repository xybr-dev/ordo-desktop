//! Canonical measurement adapter and per-kind size ladders.
//!
//! [`CanonicalMeasure`] answers the domain's [`SlideMeasure`] questions
//! through the same canonical composition the congregation sees, and
//! [`canonical_metrics`] supplies each template kind's allowed ladder.

use domain::pagination::ThemeMetricsError;
use domain::pagination::{
    MeasureError, MeasureRequest, Measurement, SlideKind, SlideMeasure, ThemeMetrics,
};

use crate::interface::{TargetDensity, Theme};
use crate::templates::{
    LYRIC_SIZES, PROVISIONAL_PASSAGE_SIZE, PSALM_SIZES, READING_PASSAGE_SIZE, RESPONSE_SIZES,
    TemplateContent, TemplateKind, broken_word, frame_fit, render_sized,
};

/// Measures canonical slide bodies at a requested size.
pub struct CanonicalMeasure;

impl SlideMeasure for CanonicalMeasure {
    fn measure(&self, request: &MeasureRequest<'_>) -> Result<Measurement, MeasureError> {
        let content = TemplateContent {
            kind: template_kind(request.kind),
            header: request.header.map(str::to_owned),
            body: request.body.to_owned(),
            footer: request.footer.map(str::to_owned),
            image: None,
        };
        let theme = Theme {
            safe_inset_x: request.metrics.safe_inset_x(),
            safe_inset_y: request.metrics.safe_inset_y(),
        };
        let (frame, _) = render_sized(
            &content,
            &theme,
            TargetDensity::SCALE_100,
            Some(request.size),
        )
        .map_err(|error| MeasureError(error.to_string()))?;
        let fit = frame_fit(request.body, &frame);
        let broken = fit
            .broken_word
            .or_else(|| {
                request
                    .header
                    .and_then(|header| broken_word(header, frame.header_lines()))
            })
            .or_else(|| {
                request
                    .footer
                    .and_then(|footer| broken_word(footer, frame.footer_lines()))
            });
        let pagination = frame.pagination();
        let widest_line = frame
            .header_lines()
            .iter()
            .chain(frame.body_lines())
            .chain(frame.footer_lines())
            .map(|line| u32::try_from(line.width.max(0)).unwrap_or(u32::MAX))
            .max()
            .unwrap_or(0);
        Ok(Measurement {
            lines: pagination.body_lines as usize,
            content_height: pagination.body_content_height,
            available_height: pagination.body_available_height,
            widest_line,
            available_width: frame.body().width,
            broken_word: broken,
        })
    }
}

/// Build the validated size ladder for one slide kind from a Theme's safe
/// area.
pub fn canonical_metrics(
    kind: SlideKind,
    theme: &Theme,
) -> Result<ThemeMetrics, ThemeMetricsError> {
    let sizes = match kind {
        SlideKind::Lyrics => LYRIC_SIZES.to_vec(),
        SlideKind::Response => RESPONSE_SIZES.to_vec(),
        SlideKind::Psalm => PSALM_SIZES.to_vec(),
        SlideKind::ReadingPassage => vec![READING_PASSAGE_SIZE],
        SlideKind::GeneralText => vec![PROVISIONAL_PASSAGE_SIZE],
    };
    ThemeMetrics::new(theme.safe_inset_x, theme.safe_inset_y, sizes)
}

fn template_kind(kind: SlideKind) -> TemplateKind {
    match kind {
        SlideKind::Lyrics => TemplateKind::Lyrics,
        SlideKind::Response => TemplateKind::Response,
        SlideKind::ReadingPassage => TemplateKind::ReadingPassage,
        SlideKind::Psalm => TemplateKind::Psalm,
        SlideKind::GeneralText => TemplateKind::GeneralText,
    }
}
