//! Whether each slide fits the screen, and what the operator is told when it
//! does not.
//!
//! Every slide of every section is checked off the GPUI thread and kept by its
//! frame key, so a verdict can only ever belong to the text it was measured
//! from. A slide still being checked has no verdict and says nothing.

use std::collections::{BTreeSet, HashSet};

use domain::{
    identity::SectionId,
    pagination::{FitProblem, MINIMUM_SIZE, PaginationInput, SlideFit, SlideKind, check},
    song_library::{ArrangementLyrics, SectionDraft},
};
use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Styled, Task,
    div, px, rgb, svg,
};
use rendering::{CanonicalMeasure, Theme, canonical_metrics};
use ui::{assets::icon, environment::UiEnvironment, tokens};

use super::{editor::ArrangementEditor, navigator::FrameKey};
use crate::songs::sequence::slide_keys;

/// The status of a section or slide that does not fit.
pub const DOES_NOT_FIT: &str = "Doesn\u{2019}t fit";

/// What follows the count in the notice above the lyric editor.
pub const NOTICE_BODY: &str =
    "A slide holds at most four lines. Split it at a phrase before Ordo would reduce the size.";

/// One slide's check: running, or done.
pub(crate) enum FitCheck {
    /// Held so that dropping the entry cancels the check.
    Checking(#[allow(dead_code)] Task<()>),
    Done(SlideFit),
}

/// The problems that make a slide not fit. A slide that could not be measured
/// is not one: the compose failure already reports it.
fn problems(fit: &SlideFit) -> Option<&[FitProblem]> {
    match fit {
        SlideFit::DoesNotFit(problems)
            if problems
                .iter()
                .any(|problem| !matches!(problem, FitProblem::NotMeasured { .. })) =>
        {
            Some(problems)
        }
        _ => None,
    }
}

fn measure((header, body): &FrameKey) -> SlideFit {
    let unmeasured =
        |reason: String| SlideFit::DoesNotFit(vec![FitProblem::NotMeasured { reason }]);
    let metrics = match canonical_metrics(SlideKind::Lyrics, &Theme::default()) {
        Ok(metrics) => metrics,
        Err(error) => return unmeasured(format!("{error:?}")),
    };
    let input = PaginationInput {
        kind: SlideKind::Lyrics,
        text: body,
        header: header.as_deref(),
        footer: None,
        metrics: &metrics,
    };
    check(&input, &CanonicalMeasure)
        .slides
        .into_iter()
        .next()
        .map_or_else(|| unmeasured("no slide".to_owned()), |slide| slide.fit)
}

impl ArrangementEditor {
    /// Starts checking every section's slides that have no verdict yet and
    /// drops the verdicts of slides no section has any more.
    pub(super) fn request_fits(&mut self, content: &ArrangementLyrics, cx: &mut Context<Self>) {
        let wanted: HashSet<FrameKey> = content.sections.iter().flat_map(slide_keys).collect();
        self.lyrics.fits.retain(|key, _| wanted.contains(key));
        for key in wanted {
            if self.lyrics.fits.contains_key(&key) {
                continue;
            }
            let (measured, stored) = (key.clone(), key.clone());
            let task = cx.spawn(async move |editor, cx| {
                let fit = cx
                    .background_executor()
                    .spawn(async move { measure(&measured) })
                    .await;
                let _ = editor.update(cx, |editor, cx| {
                    editor.lyrics.fits.insert(stored, FitCheck::Done(fit));
                    cx.notify();
                });
            });
            self.lyrics.fits.insert(key, FitCheck::Checking(task));
        }
    }

    /// The verdict on the slide with this key, once it has been checked.
    pub(crate) fn slide_fit(&self, key: &FrameKey) -> Option<&SlideFit> {
        match self.lyrics.fits.get(key) {
            Some(FitCheck::Done(fit)) => Some(fit),
            _ => None,
        }
    }

    /// Whether the slide with this key is known not to fit.
    pub(crate) fn slide_does_not_fit(&self, key: &FrameKey) -> bool {
        self.slide_fit(key).and_then(problems).is_some()
    }

    /// The sections with at least one slide known not to fit.
    pub(crate) fn does_not_fit(&self, content: &ArrangementLyrics) -> BTreeSet<SectionId> {
        content
            .sections
            .iter()
            .filter(|section| {
                slide_keys(section)
                    .iter()
                    .any(|key| self.slide_does_not_fit(key))
            })
            .map(|section| section.id)
            .collect()
    }

    /// Whether every slide of the section has a verdict and none is "does not
    /// fit": what Approve needs.
    pub(super) fn may_approve(&self, section: &SectionDraft) -> bool {
        slide_keys(section).iter().all(|key| {
            self.slide_fit(key)
                .is_some_and(|fit| problems(fit).is_none())
        })
    }
}

/// The notice's lead for `count` slides that do not fit.
pub fn notice_lead(count: usize) -> String {
    if count == 1 {
        "1 slide doesn\u{2019}t fit.".to_owned()
    } else {
        format!("{count} slides don\u{2019}t fit.")
    }
}

/// A thumbnail's accessible name; `number` counts from 1.
pub fn slide_label(number: usize, does_not_fit: bool) -> String {
    if does_not_fit {
        format!("Slide {number}, doesn\u{2019}t fit")
    } else {
        format!("Slide {number}")
    }
}

/// What the Inspector says about one slide's fit.
#[derive(Debug, Eq, PartialEq)]
pub struct InspectorFit {
    /// Replaces the review state under "Pagination".
    pub pagination: Option<String>,
    /// The value of "Lyric size".
    pub size: String,
    /// What is wrong, for the warning block.
    pub warning: Option<String>,
}

/// The Inspector's words for a verdict; `None` when there is nothing to say.
pub fn inspector_words(fit: &SlideFit) -> Option<InspectorFit> {
    if let SlideFit::Fits { size } = fit {
        return Some(InspectorFit {
            pagination: None,
            size: format!("{size} \u{b7} fits safely"),
            warning: None,
        });
    }
    let problems = problems(fit)?;
    let word = problems.iter().find_map(|problem| match problem {
        FitProblem::BrokenWord { word } => Some(word),
        _ => None,
    });
    let lines = problems.iter().find_map(|problem| match problem {
        FitProblem::TooManyLines { lines } => Some(*lines),
        _ => None,
    });
    // A broken word comes first: splitting the slide cannot mend it.
    let (pagination, warning) = match (word, lines) {
        (Some(word), _) => (
            DOES_NOT_FIT.to_owned(),
            format!("\u{201c}{word}\u{201d} is too long for one line."),
        ),
        (None, Some(lines)) => (
            format!("{DOES_NOT_FIT} \u{b7} {lines} lines"),
            "Split the slide at a phrase.".to_owned(),
        ),
        (None, None) => (
            DOES_NOT_FIT.to_owned(),
            "The text is taller than the safe area. Split the slide at a phrase.".to_owned(),
        ),
    };
    Some(InspectorFit {
        pagination: Some(pagination),
        size: format!("Would need below {MINIMUM_SIZE}"),
        warning: Some(warning),
    })
}

/// A warning triangle in the warning colour.
pub(super) fn warning_icon(environment: UiEnvironment) -> gpui::Svg {
    let palette = tokens::palette(environment.appearance());
    let scale = environment.preferences().scale;
    svg()
        .flex_none()
        .size(px(scale.apply(tokens::icon::CONTROL_SIZE)))
        .text_color(rgb(palette.warning))
        .data(icon::TRIANGLE_ALERT.as_bytes())
}

/// A bordered block with the warning triangle, a bold lead and what to do.
pub(super) fn warning_block(lead: String, body: String, environment: UiEnvironment) -> gpui::Div {
    let palette = tokens::palette(environment.appearance());
    let scale = environment.preferences().scale;
    div()
        .flex()
        .items_start()
        .gap(px(scale.apply(tokens::spacing::RELATED)))
        .w_full()
        .p(px(scale.apply(tokens::spacing::CONTROL_INSET)))
        .rounded(px(scale.apply(tokens::radius::CONTROL)))
        .border(px(tokens::border::SEPARATOR))
        .border_color(rgb(palette.warning))
        .bg(rgb(palette.surface_secondary))
        .text_color(rgb(palette.text))
        .child(warning_icon(environment))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(lead))
                .child(body),
        )
}

/// The notice above the lyric editor; it takes the review notice's place.
pub(super) fn fit_notice(count: usize, environment: UiEnvironment) -> AnyElement {
    warning_block(notice_lead(count), NOTICE_BODY.to_owned(), environment)
        .debug_selector(move || format!("arrangement-fit-notice-{count}"))
        .into_any_element()
}

/// The Inspector's warning block for a slide that does not fit.
pub(crate) fn inspector_warning(
    words: &InspectorFit,
    environment: UiEnvironment,
) -> Option<AnyElement> {
    words.warning.clone().map(|warning| {
        warning_block(DOES_NOT_FIT.to_owned(), warning, environment)
            .debug_selector(|| "inspector-fit-warning".into())
            .into_any_element()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_inspector_says_what_is_wrong_with_a_slide() {
        let words = |problems: Vec<FitProblem>| {
            inspector_words(&SlideFit::DoesNotFit(problems)).expect("words")
        };
        let lines = words(vec![FitProblem::TooManyLines { lines: 5 }]);
        assert_eq!(
            lines.pagination.as_deref(),
            Some("Doesn\u{2019}t fit \u{b7} 5 lines")
        );
        assert_eq!(lines.size, "Would need below 64");
        assert_eq!(
            lines.warning.as_deref(),
            Some("Split the slide at a phrase.")
        );
        let broken = words(vec![
            FitProblem::TooManyLines { lines: 6 },
            FitProblem::BrokenWord {
                word: "Aaaa".to_owned(),
            },
        ]);
        assert_eq!(broken.pagination.as_deref(), Some("Doesn\u{2019}t fit"));
        assert_eq!(
            broken.warning.as_deref(),
            Some("\u{201c}Aaaa\u{201d} is too long for one line.")
        );
        let tall = words(vec![FitProblem::ExceedsSafeArea {
            axis: domain::pagination::Axis::Height,
            content: 2,
            available: 1,
        }]);
        assert_eq!(
            tall.warning.as_deref(),
            Some("The text is taller than the safe area. Split the slide at a phrase.")
        );
        let fits = inspector_words(&SlideFit::Fits { size: 72 }).expect("words");
        assert_eq!(fits.size, "72 \u{b7} fits safely");
    }

    #[test]
    fn a_slide_that_could_not_be_measured_is_not_called_too_big() {
        let unmeasured = SlideFit::DoesNotFit(vec![FitProblem::NotMeasured {
            reason: "no font".to_owned(),
        }]);
        assert_eq!(inspector_words(&unmeasured), None);
    }

    #[test]
    fn the_notice_and_thumbnail_words_count_slides() {
        assert_eq!(notice_lead(1), "1 slide doesn\u{2019}t fit.");
        assert_eq!(notice_lead(2), "2 slides don\u{2019}t fit.");
        assert_eq!(slide_label(2, true), "Slide 2, doesn\u{2019}t fit");
        assert_eq!(slide_label(2, false), "Slide 2");
    }
}
