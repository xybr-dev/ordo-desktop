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
    themes::ThemeFinding,
};
use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Styled, Task,
    div, px, rgb, svg,
};
use rendering::{
    CanonicalMeasure, ResolvedTheme, TargetDensity, TemplateContent, TemplateKind,
    canonical_metrics, render_template,
};
use ui::{assets::icon, environment::UiEnvironment, tokens};

use super::{editor::ArrangementEditor, navigator::FrameKey};
use crate::songs::sequence::slide_keys;

/// The status of a section or slide that does not fit.
pub const DOES_NOT_FIT: &str = "Doesn\u{2019}t fit";

/// The heading for a slide with a character that would draw as a box.
pub const CANNOT_SHOW: &str = "Can\u{2019}t be shown";

/// What follows the count in the notice above the lyric editor.
pub const NOTICE_BODY: &str =
    "A slide holds at most four lines. Split it at a phrase before Ordo would reduce the size.";

/// What the notice says instead when a word of the section name is too long.
pub const NAME_NOTICE_BODY: &str =
    "A word in the section name is too long for one line. Shorten the section name.";

/// One slide's check: running, or done.
pub(crate) enum FitCheck {
    /// Held so that dropping the entry cancels the check.
    Checking(#[allow(dead_code)] Task<()>),
    Done(Verdict),
}

/// What checking one slide found.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Verdict {
    /// The domain's answer for the slide under its section name.
    pub fit: SlideFit,
    /// The word that does not fit is in the section name, not the lyrics, so
    /// splitting the slide cannot mend it.
    pub in_name: bool,
    /// The size and line count of the slide as drawn, which may be larger than
    /// the size the fit was judged at.
    pub drawn: Option<(u32, usize)>,
    /// Characters no slide face can draw.
    pub missing: String,
}

/// The size and line count of the composed slide, and the characters it cannot
/// draw.
fn composed(header: Option<&str>, body: &str) -> (Option<(u32, usize)>, String) {
    let content = TemplateContent {
        kind: TemplateKind::Lyrics,
        header: header.map(str::to_owned),
        body: body.to_owned(),
        footer: None,
        image: None,
    };
    let Ok((frame, diagnostics)) = render_template(
        &content,
        &ResolvedTheme::default(),
        TargetDensity::SCALE_100,
    ) else {
        return (None, String::new());
    };
    let drawn = frame
        .body_lines()
        .first()
        .map(|line| (line.size, frame.body_lines().len()));
    let missing = diagnostics
        .findings
        .into_iter()
        .find_map(|finding| match finding {
            ThemeFinding::MissingCharacters { characters } => Some(characters),
            _ => None,
        })
        .unwrap_or_default();
    (drawn, missing)
}

/// The problems that make a slide not fit. A slide that could not be measured
/// is not one: it counts as unrenderable instead, since no frame may ever be
/// composed for it.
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

fn broken_word(fit: &SlideFit) -> bool {
    problems(fit).is_some_and(|problems| {
        problems
            .iter()
            .any(|problem| matches!(problem, FitProblem::BrokenWord { .. }))
    })
}

fn not_measured(fit: &SlideFit) -> bool {
    matches!(fit, SlideFit::DoesNotFit(problems)
        if problems.iter().any(|problem| matches!(problem, FitProblem::NotMeasured { .. })))
}

fn check_body(header: Option<&str>, body: &str) -> SlideFit {
    let unmeasured =
        |reason: String| SlideFit::DoesNotFit(vec![FitProblem::NotMeasured { reason }]);
    let theme = ResolvedTheme::default();
    let metrics = match canonical_metrics(SlideKind::Lyrics, &theme) {
        Ok(metrics) => metrics,
        Err(error) => return unmeasured(format!("{error:?}")),
    };
    let input = PaginationInput {
        kind: SlideKind::Lyrics,
        text: body,
        header,
        footer: None,
        metrics: &metrics,
    };
    check(&input, &CanonicalMeasure::new(&theme))
        .slides
        .into_iter()
        .next()
        .map_or_else(|| unmeasured("no slide".to_owned()), |slide| slide.fit)
}

fn measure((header, body): &FrameKey) -> Verdict {
    let fit = check_body(header.as_deref(), body);
    // The measurer reports the lyrics' broken word before the name's, so one
    // that goes away without the name was the name's.
    let in_name = broken_word(&fit) && !broken_word(&check_body(None, body));
    let (drawn, missing) = composed(header.as_deref(), body);
    Verdict {
        fit,
        in_name,
        drawn,
        missing,
    }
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
                let verdict = cx
                    .background_executor()
                    .spawn(async move { measure(&measured) })
                    .await;
                let _ = editor.update(cx, |editor, cx| {
                    editor.lyrics.fits.insert(stored, FitCheck::Done(verdict));
                    cx.notify();
                });
            });
            self.lyrics.fits.insert(key, FitCheck::Checking(task));
        }
    }

    /// The verdict on the slide with this key, once it has been checked.
    pub(crate) fn slide_verdict(&self, key: &FrameKey) -> Option<&Verdict> {
        match self.lyrics.fits.get(key) {
            Some(FitCheck::Done(verdict)) => Some(verdict),
            _ => None,
        }
    }

    /// Whether the slide with this key is known not to fit.
    pub(crate) fn slide_does_not_fit(&self, key: &FrameKey) -> bool {
        self.slide_verdict(key)
            .is_some_and(|verdict| problems(&verdict.fit).is_some())
    }

    /// The sections with at least one slide whose verdict passes `test`.
    fn sections_where(
        &self,
        content: &ArrangementLyrics,
        test: impl Fn(Option<&Verdict>) -> bool,
    ) -> BTreeSet<SectionId> {
        content
            .sections
            .iter()
            .filter(|section| {
                slide_keys(section)
                    .iter()
                    .any(|key| test(self.slide_verdict(key)))
            })
            .map(|section| section.id)
            .collect()
    }

    /// The sections with at least one slide known not to fit.
    pub(crate) fn does_not_fit(&self, content: &ArrangementLyrics) -> BTreeSet<SectionId> {
        self.sections_where(content, |verdict| {
            verdict.is_some_and(|verdict| problems(&verdict.fit).is_some())
        })
    }

    /// The sections with at least one slide that could not be measured.
    pub(super) fn unmeasurable(&self, content: &ArrangementLyrics) -> BTreeSet<SectionId> {
        self.sections_where(content, |verdict| {
            verdict.is_some_and(|verdict| not_measured(&verdict.fit))
        })
    }

    /// Whether a slide the Sequence sings is still being checked.
    pub(super) fn checking_sung(&self, content: &ArrangementLyrics) -> bool {
        let checking = self.sections_where(content, |verdict| verdict.is_none());
        checking.iter().any(|id| content.occurrences_of(*id) > 0)
    }

    /// Whether a slide of the section is still being checked.
    pub(super) fn checking(&self, section: &SectionDraft) -> bool {
        slide_keys(section)
            .iter()
            .any(|key| self.slide_verdict(key).is_none())
    }

    /// Whether every slide of the section is known to fit: what Approve needs.
    pub(super) fn may_approve(&self, section: &SectionDraft) -> bool {
        slide_keys(section).iter().all(|key| {
            self.slide_verdict(key)
                .is_some_and(|verdict| matches!(verdict.fit, SlideFit::Fits { .. }))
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

/// A thumbnail's accessible name; `name` says which slide it is.
pub fn slide_label(name: String, does_not_fit: bool) -> String {
    if does_not_fit {
        format!("{name}, doesn\u{2019}t fit")
    } else {
        name
    }
}

/// What the Inspector says about one slide's fit.
#[derive(Debug, Eq, PartialEq)]
pub struct InspectorFit {
    /// Replaces the review state under "Pagination".
    pub pagination: Option<String>,
    /// The value of "Lyric size", when the lyrics decide it.
    pub size: Option<String>,
    /// The warning block's heading.
    pub lead: &'static str,
    /// What is wrong, for the warning block.
    pub warning: Option<String>,
    /// Whether what is wrong is the section name.
    pub in_name: bool,
}

/// The Inspector's words for a verdict; `None` when there is nothing to say.
pub fn inspector_words(verdict: &Verdict) -> Option<InspectorFit> {
    let missing = (!verdict.missing.is_empty()).then(|| {
        format!(
            "Ordo\u{2019}s slide fonts have no \u{201c}{}\u{201d}. Remove or replace it.",
            verdict.missing
        )
    });
    if let SlideFit::Fits { size } = verdict.fit {
        return Some(InspectorFit {
            pagination: None,
            size: Some(format!("{size} \u{b7} fits safely")),
            lead: CANNOT_SHOW,
            warning: missing,
            in_name: false,
        });
    }
    let problems = problems(&verdict.fit)?;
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
        (Some(word), _) if verdict.in_name => (
            DOES_NOT_FIT.to_owned(),
            format!(
                "\u{201c}{word}\u{201d} in the section name is too long for one line. Shorten the section name."
            ),
        ),
        (Some(word), _) => (
            DOES_NOT_FIT.to_owned(),
            format!("\u{201c}{word}\u{201d} is too long for one line."),
        ),
        (None, Some(lines)) => {
            let (size, lines) = verdict.drawn.unwrap_or((MINIMUM_SIZE, lines));
            (
                format!("{DOES_NOT_FIT} \u{b7} {lines} lines at {size}"),
                "Split the slide at a phrase.".to_owned(),
            )
        }
        (None, None) => (
            DOES_NOT_FIT.to_owned(),
            "The text is taller than the safe area. Split the slide at a phrase.".to_owned(),
        ),
    };
    Some(InspectorFit {
        pagination: Some(pagination),
        size: (!verdict.in_name).then(|| format!("Would need below {MINIMUM_SIZE}")),
        lead: DOES_NOT_FIT,
        warning: Some(match missing {
            Some(missing) => format!("{warning} {missing}"),
            None => warning,
        }),
        in_name: verdict.in_name,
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
/// `in_name` says the section name is what does not fit.
pub(super) fn fit_notice(count: usize, in_name: bool, environment: UiEnvironment) -> AnyElement {
    let (body, kind) = if in_name {
        (NAME_NOTICE_BODY, "name-")
    } else {
        (NOTICE_BODY, "")
    };
    warning_block(notice_lead(count), body.to_owned(), environment)
        .debug_selector(move || format!("arrangement-fit-notice-{kind}{count}"))
        .into_any_element()
}

/// The Inspector's warning block for a slide that does not fit.
pub(crate) fn inspector_warning(
    words: &InspectorFit,
    environment: UiEnvironment,
) -> Option<AnyElement> {
    let kind = if words.in_name { "-name" } else { "" };
    words.warning.clone().map(|warning| {
        warning_block(words.lead.to_owned(), warning, environment)
            .debug_selector(move || format!("inspector-fit-warning{kind}"))
            .into_any_element()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_inspector_says_what_is_wrong_with_a_slide() {
        let words = |problems: Vec<FitProblem>| {
            inspector_words(&Verdict {
                fit: SlideFit::DoesNotFit(problems),
                in_name: false,
                drawn: None,
                missing: String::new(),
            })
            .expect("words")
        };
        let lines = words(vec![FitProblem::TooManyLines { lines: 5 }]);
        assert_eq!(
            lines.pagination.as_deref(),
            Some("Doesn\u{2019}t fit \u{b7} 5 lines at 64")
        );
        assert_eq!(lines.size.as_deref(), Some("Would need below 64"));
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
        let fits = inspector_words(&Verdict {
            fit: SlideFit::Fits { size: 72 },
            in_name: false,
            drawn: None,
            missing: String::new(),
        })
        .expect("words");
        assert_eq!(fits.size.as_deref(), Some("72 \u{b7} fits safely"));
    }

    #[test]
    fn the_inspector_names_a_character_no_slide_face_has() {
        let verdict = measure(&(None, "\u{271D} Amen".to_owned()));
        let words = inspector_words(&verdict).expect("words");
        assert_eq!(words.lead, CANNOT_SHOW);
        assert_eq!(
            words.warning.as_deref(),
            Some(
                "Ordo\u{2019}s slide fonts have no \u{201c}\u{271D}\u{201d}. Remove or replace it."
            )
        );
    }

    #[test]
    fn the_inspector_counts_lines_at_the_size_that_is_drawn() {
        // Five lines are tall enough for the largest size, which is drawn.
        let verdict = measure(&(None, ["Amen"; 5].join("\n")));
        let words = inspector_words(&verdict).expect("words");
        assert_eq!(
            words.pagination.as_deref(),
            Some("Doesn\u{2019}t fit \u{b7} 5 lines at 96")
        );
    }

    #[test]
    fn a_slide_that_could_not_be_measured_is_not_called_too_big() {
        let unmeasured = SlideFit::DoesNotFit(vec![FitProblem::NotMeasured {
            reason: "no font".to_owned(),
        }]);
        let verdict = Verdict {
            fit: unmeasured,
            in_name: false,
            drawn: None,
            missing: String::new(),
        };
        assert_eq!(inspector_words(&verdict), None);
    }

    #[test]
    fn the_notice_and_thumbnail_words_count_slides() {
        assert_eq!(notice_lead(1), "1 slide doesn\u{2019}t fit.");
        assert_eq!(notice_lead(2), "2 slides don\u{2019}t fit.");
        assert_eq!(
            slide_label("Slide 2".to_owned(), true),
            "Slide 2, doesn\u{2019}t fit"
        );
        assert_eq!(slide_label("Slide 2".to_owned(), false), "Slide 2");
    }
}
