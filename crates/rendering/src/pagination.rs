//! Canonical measurement adapter and per-kind size ladders.
//!
//! [`CanonicalMeasure`] answers the domain's [`SlideMeasure`] questions
//! through the same canonical composition the congregation sees, and
//! [`canonical_metrics`] supplies each template kind's allowed ladder.

use domain::pagination::ThemeMetricsError;
use domain::pagination::{
    MeasureError, MeasureRequest, Measurement, PaginationInput, SlideKind, SlideLettering,
    SlideMeasure, ThemeMetrics, propose, slide_body,
};
use domain::themes::TextRole;

use crate::interface::TargetDensity;
use crate::templates::{
    TemplateContent, TemplateKind, body_role, broken_word, frame_fit, render_sized,
};
use crate::theme_resolution::ResolvedTheme;

/// Measures canonical slide bodies at a requested size under one Theme.
///
/// Build the request's metrics with [`canonical_metrics`] from the same Theme.
/// Metrics with other insets, lettering or ladder, or a size outside it, are refused:
/// their verdict would not describe the drawn frame.
pub struct CanonicalMeasure<'a> {
    theme: &'a ResolvedTheme,
}

impl<'a> CanonicalMeasure<'a> {
    pub fn new(theme: &'a ResolvedTheme) -> Self {
        Self { theme }
    }
}

impl SlideMeasure for CanonicalMeasure<'_> {
    fn measure(&self, request: &MeasureRequest<'_>) -> Result<Measurement, MeasureError> {
        let kind = template_kind(request.kind);
        let metrics = request.metrics;
        let insets = (self.theme.safe_inset_x(), self.theme.safe_inset_y());
        if (metrics.safe_inset_x(), metrics.safe_inset_y()) != insets {
            return Err(MeasureError(
                "the metrics' safe area is not the Theme's".to_owned(),
            ));
        }
        let ladder = body_role(kind).map_or(&[][..], |role| self.theme.ladder(role));
        if metrics.sizes() != ladder {
            return Err(MeasureError(
                "the metrics' size ladder is not the Theme's".to_owned(),
            ));
        }
        if metrics.lettering() != slide_lettering(kind, self.theme) {
            return Err(MeasureError(
                "the metrics' lettering is not the Theme's".to_owned(),
            ));
        }
        if !ladder.contains(&request.size) {
            return Err(MeasureError(format!(
                "size {} is not in the Theme's ladder",
                request.size
            )));
        }
        let content = TemplateContent {
            kind,
            header: request.header.map(str::to_owned),
            body: request.body.to_owned(),
            footer: request.footer.map(str::to_owned),
            image: None,
        };
        let (frame, _) = render_sized(
            &content,
            self.theme,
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

/// The Slides one authored content is shown as under a Theme.
///
/// Reading passages, responses, Psalms and announcements too long for one
/// Slide are divided. Everything else is one Slide: lyrics are divided only by
/// their author.
pub fn divide(content: &TemplateContent, theme: &ResolvedTheme) -> Vec<TemplateContent> {
    let whole = || vec![content.clone()];
    let kind = match content.kind {
        TemplateKind::Response => SlideKind::Response,
        TemplateKind::ReadingPassage => SlideKind::ReadingPassage,
        TemplateKind::Psalm => SlideKind::Psalm,
        TemplateKind::GeneralText => SlideKind::GeneralText,
        _ => return whole(),
    };
    let Ok(metrics) = canonical_metrics(kind, theme) else {
        return whole();
    };
    let input = PaginationInput {
        kind,
        text: &content.body,
        header: content.header.as_deref(),
        footer: content.footer.as_deref(),
        metrics: &metrics,
    };
    let slides = propose(&input, &CanonicalMeasure::new(theme)).slides;
    if slides.is_empty() {
        return whole();
    }
    slides
        .iter()
        .map(|slide| TemplateContent {
            body: slide_body(&content.body, &slide.source),
            ..content.clone()
        })
        .collect()
}

/// Build the validated size ladder for one slide kind from a Theme's safe
/// area and the ladder of that kind's role.
pub fn canonical_metrics(
    kind: SlideKind,
    theme: &ResolvedTheme,
) -> Result<ThemeMetrics, ThemeMetricsError> {
    let sizes =
        body_role(template_kind(kind)).map_or_else(Vec::new, |role| theme.ladder(role).to_vec());
    let lettering = slide_lettering(template_kind(kind), theme);
    ThemeMetrics::new(theme.safe_inset_x(), theme.safe_inset_y(), sizes)
        .map(|metrics| metrics.with_lettering(lettering))
}

fn slide_lettering(kind: TemplateKind, theme: &ResolvedTheme) -> SlideLettering {
    SlideLettering {
        body: body_role(kind).map_or(SlideLettering::default().body, |role| theme.lettering(role)),
        label: theme.lettering(TextRole::Label),
        meta: theme.lettering(TextRole::Meta),
    }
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

#[cfg(test)]
mod divide_tests {
    use domain::themes::ordo_black;

    use super::*;
    use crate::{background::NoBackgrounds, theme_resolution::resolve_theme};

    #[test]
    fn a_long_passage_is_divided_and_long_lyrics_are_not() {
        let theme = resolve_theme(&ordo_black(), &NoBackgrounds).theme;
        let of = |kind| {
            let content = TemplateContent {
                kind,
                header: None,
                body: "Alleluia sa Dios. ".repeat(60),
                footer: None,
                image: None,
            };
            divide(&content, &theme).len()
        };

        assert!(of(TemplateKind::ReadingPassage) > 1);
        assert_eq!(of(TemplateKind::Lyrics), 1);
    }
}
