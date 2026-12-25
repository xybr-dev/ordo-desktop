//! The canonical slides of an entry's responses, composed off the GPUI thread.
//! Only what was asked for last is held, so an older text is never shown.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use domain::pagination::{FitProblem, PaginationInput, SlideFit, SlideKind, check};
use domain::themes::ThemeFinding;
use gpui::{Context, Task};
use rendering::{
    CanonicalMeasure, Frame, ResolvedTheme, TargetDensity, TemplateContent, TemplateKind,
    canonical_metrics, render_template,
};

use super::ResponseEditor;
use crate::themes::parish_theme;

/// The header and body of one slide.
pub(super) type SlideKey = (Option<String>, String);

/// One composed slide: its frame, and what is wrong with it in words.
#[derive(Clone)]
pub(super) struct Drawn {
    pub frame: Option<Arc<Frame>>,
    pub trouble: Option<String>,
}

#[derive(Default)]
pub(super) struct Slides {
    drawn: HashMap<SlideKey, Drawn>,
    pending: HashMap<SlideKey, Task<()>>,
    /// The parish Theme generation the frames belong to.
    generation: u64,
}

impl Slides {
    /// The slide of `key`, once composed.
    pub(super) fn get(&self, key: &SlideKey) -> Option<&Drawn> {
        self.drawn.get(key)
    }

    /// Composes what is wanted and drops the rest, work in flight included.
    pub(super) fn request(&mut self, wanted: &HashSet<SlideKey>, cx: &mut Context<ResponseEditor>) {
        let parish = parish_theme(cx);
        let (generation, theme) = (parish.generation(), parish.theme().clone());
        if generation != self.generation {
            self.generation = generation;
            self.drawn.clear();
            self.pending.clear();
        }
        self.drawn.retain(|key, _| wanted.contains(key));
        self.pending.retain(|key, _| wanted.contains(key));
        for key in wanted {
            if self.drawn.contains_key(key) || self.pending.contains_key(key) {
                continue;
            }
            let (composed, stored, theme) = (key.clone(), key.clone(), theme.clone());
            let task = cx.spawn(async move |editor, cx| {
                let drawn = cx
                    .background_executor()
                    .spawn(async move { draw(composed, &theme) })
                    .await;
                let _ = editor.update(cx, |editor, cx| {
                    let slides = &mut editor.slides;
                    slides.pending.remove(&stored);
                    slides.drawn.insert(stored, drawn);
                    cx.notify();
                });
            });
            self.pending.insert(key.clone(), task);
        }
    }
}

fn draw((header, body): SlideKey, theme: &ResolvedTheme) -> Drawn {
    let problem = fit(header.as_deref(), &body, theme);
    let content = TemplateContent {
        kind: TemplateKind::Response,
        header,
        body,
        footer: None,
        image: None,
    };
    let Ok((frame, diagnostics)) = render_template(&content, theme, TargetDensity::SCALE_100)
    else {
        return Drawn {
            frame: None,
            trouble: Some("Can\u{2019}t draw this slide.".to_owned()),
        };
    };
    let missing = diagnostics
        .findings
        .iter()
        .find_map(|finding| match finding {
            ThemeFinding::MissingCharacters { characters } => Some(format!(
                "Ordo\u{2019}s slide fonts have no \u{201c}{characters}\u{201d}. Remove or \
                 replace it."
            )),
            _ => None,
        });
    let trouble = [problem, missing]
        .into_iter()
        .flatten()
        .reduce(|first, second| format!("{first} {second}"));
    Drawn {
        frame: Some(Arc::new(frame)),
        trouble,
    }
}

/// Said of a slide whose fit is unknown.
const UNMEASURED: &str = "Can\u{2019}t check whether this slide fits.";

/// Why the response does not fit or could not be measured, or `None` when it
/// fits.
fn fit(header: Option<&str>, body: &str, theme: &ResolvedTheme) -> Option<String> {
    let Ok(metrics) = canonical_metrics(SlideKind::Response, theme) else {
        return Some(UNMEASURED.to_owned());
    };
    let input = PaginationInput {
        kind: SlideKind::Response,
        text: body,
        header,
        footer: None,
        metrics: &metrics,
    };
    let slides = check(&input, &CanonicalMeasure::new(theme)).slides;
    let problems = slides.into_iter().find_map(|slide| match slide.fit {
        SlideFit::DoesNotFit(problems) => Some(problems),
        SlideFit::Fits { .. } => None,
    })?;
    let word = problems.iter().find_map(|problem| match problem {
        FitProblem::BrokenWord { word } => Some(word),
        _ => None,
    });
    let measured = problems
        .iter()
        .any(|problem| !matches!(problem, FitProblem::NotMeasured { .. }));
    match word {
        Some(word) => Some(format!(
            "Doesn\u{2019}t fit: \u{201c}{word}\u{201d} is too long for one line."
        )),
        None if measured => {
            Some("Doesn\u{2019}t fit the screen. Split it with a blank line.".to_owned())
        }
        None => Some(UNMEASURED.to_owned()),
    }
}
