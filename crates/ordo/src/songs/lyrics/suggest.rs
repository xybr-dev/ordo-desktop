//! **Suggest breaks**: writes automatic pagination's proposed slide breaks
//! into the selected section's lyrics.
//!
//! The proposal is measured off the GPUI thread. It is applied as one
//! structural edit, and only to the section name and lyrics it was made for.

use domain::{
    identity::SectionId,
    pagination::{
        Boundary, PaginationInput, SlideFit, SlideKind, SuggestedBreaks, propose, suggested_breaks,
    },
};
use gpui::{App, Context};
use rendering::{CanonicalMeasure, ResolvedTheme, canonical_metrics};
use ui::{overlay::Toast, primitives::Availability};

use super::{
    editor::{ArrangementEditor, STILL_SAVING, TaskTab},
    editor_pane::{NO_SLIDE, RETRY_TO_KEEP_EDITING},
    sections::GENERIC_REFUSAL,
};
use crate::{edit_session::SaveState, themes::parish_theme};

/// The button's label.
pub const SUGGEST_BREAKS: &str = "Suggest breaks";

/// The toast when the proposal adds nothing and a slide still does not fit.
pub const NO_BREAKS: &str = "No more breaks to suggest.";

/// The toast when the proposal adds nothing because nothing needs it.
pub const ALL_FIT: &str = "Every slide already fits.";

/// The toast when the section changed while the proposal was being measured.
pub const LYRICS_CHANGED: &str = "The lyrics changed, so no breaks were added.";

/// The toast after `count` breaks were added.
pub fn breaks_message(count: usize) -> String {
    if count == 1 {
        "Added 1 slide break.".to_owned()
    } else {
        format!("Added {count} slide breaks.")
    }
}

/// The toast when the section was renamed or deleted meanwhile.
pub const SECTION_CHANGED: &str = "The section changed, so no breaks were added.";

/// The toast when the parish Theme changed while the proposal was being
/// measured: its breaks were measured for slides that are no longer drawn.
pub const THEME_CHANGED: &str = "The Theme changed, so no breaks were added.";

/// Why the button cannot be pressed while a proposal runs.
const CHECKING: &str = "Checking the slides.";

/// What a proposal is made from: the section's name, which takes room on each
/// slide, and its lyrics.
#[derive(Clone, PartialEq)]
pub(super) struct Words {
    pub(super) name: Option<String>,
    pub(super) lyrics: String,
}

/// The breaks for `words`, or the words for why there are none, measured as the
/// fit check measures them.
pub(super) fn measure(
    words: &Words,
    theme: &ResolvedTheme,
) -> Result<Result<SuggestedBreaks, &'static str>, String> {
    let metrics = canonical_metrics(SlideKind::Lyrics, theme).map_err(|e| format!("{e:?}"))?;
    let input = PaginationInput {
        kind: SlideKind::Lyrics,
        text: &words.lyrics,
        header: words.name.as_deref(),
        footer: None,
        metrics: &metrics,
    };
    let proposal = propose(&input, &CanonicalMeasure::new(theme));
    // Breaks that leave every slide unfit mend nothing.
    let none_fits = proposal
        .slides
        .iter()
        .all(|slide| matches!(slide.fit, SlideFit::DoesNotFit(_)));
    // With no break proposed, the proposal's slides are the lyrics' own.
    let all_fit = proposal.slides.iter().all(|slide| {
        slide.boundary != Boundary::Proposed && matches!(slide.fit, SlideFit::Fits { .. })
    });
    let breaks = (!none_fits)
        .then(|| suggested_breaks(&words.lyrics, &proposal))
        .flatten();
    Ok(breaks.ok_or(if all_fit { ALL_FIT } else { NO_BREAKS }))
}

impl ArrangementEditor {
    /// Whether a proposal is being measured. Only one runs at a time.
    pub fn suggesting_breaks(&self) -> bool {
        self.lyrics.suggesting.is_some()
    }

    /// Whether **Suggest breaks** can be pressed for the shown section.
    pub(super) fn suggest_availability(&self, has_slides: bool) -> Availability {
        if !has_slides {
            Availability::unavailable(NO_SLIDE)
        } else if self.suggesting_breaks() {
            Availability::unavailable(CHECKING)
        } else {
            Availability::Available
        }
    }

    /// Starts proposing breaks for the selected section. Does nothing while a
    /// proposal is running.
    pub fn suggest_breaks(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        if self.suggesting_breaks() {
            return Ok(());
        }
        if self.save_state(cx) == Some(SaveState::CouldntSave) {
            return Err(RETRY_TO_KEEP_EDITING.to_owned());
        }
        self.sync_text(cx);
        let Some((id, words)) = self
            .lyrics
            .shown
            .and_then(|id| Some((id, self.section_words(id, cx)?)))
            .filter(|(_, words)| !words.lyrics.trim().is_empty())
        else {
            return Err(NO_SLIDE.to_owned());
        };
        let measured = words.clone();
        let parish = parish_theme(cx);
        let (theme, generation) = (parish.theme().clone(), parish.generation());
        self.lyrics.suggesting = Some(cx.spawn(async move |editor, cx| {
            let breaks = cx
                .background_executor()
                .spawn(async move { measure(&measured, &theme) })
                .await;
            let _ = editor.update(cx, |editor, cx| {
                editor.lyrics.suggesting = None;
                editor.breaks_measured(id, &words, generation, breaks, cx);
                cx.notify();
            });
        }));
        cx.notify();
        Ok(())
    }

    fn section_words(&self, id: SectionId, cx: &App) -> Option<Words> {
        self.content(cx)?
            .sections
            .into_iter()
            .find(|section| section.id == id)
            .map(|section| Words {
                name: section.label,
                lyrics: section.lyrics,
            })
    }

    /// Applies a finished proposal, or says why nothing changed. A section the
    /// operator has moved away from is left alone without a word.
    pub(super) fn breaks_measured(
        &mut self,
        id: SectionId,
        words: &Words,
        generation: u64,
        breaks: Result<Result<SuggestedBreaks, &'static str>, String>,
        cx: &mut Context<Self>,
    ) {
        self.sync_text(cx);
        let shown = self.lyrics.selected == Some(id) && self.tab(cx) == TaskTab::Lyrics;
        let toast = match self.section_words(id, cx) {
            None => Toast::failure(SECTION_CHANGED),
            // Text never changes out of the operator's view.
            Some(_) if !shown => return,
            Some(now) if now.name != words.name => Toast::failure(SECTION_CHANGED),
            Some(now) if now.lyrics != words.lyrics => Toast::failure(LYRICS_CHANGED),
            Some(_) if generation != parish_theme(cx).generation() => Toast::failure(THEME_CHANGED),
            Some(_) => match breaks {
                Ok(Ok(breaks)) => {
                    let result = self.apply_breaks(id, breaks, cx);
                    self.notify_refusal(result, cx);
                    return;
                }
                Ok(Err(why)) => Toast::confirmation(why),
                Err(error) => {
                    eprintln!("slide breaks could not be proposed: {error}");
                    Toast::failure(GENERIC_REFUSAL)
                }
            },
        };
        // Not tracked as the last toast: nothing was edited, so an earlier
        // Undo toast stays the one the next edit takes back.
        if let Some(overlays) = self.lyrics.overlays.clone() {
            overlays.notify(toast, cx);
        }
    }

    /// One structural edit that keeps the caret with its text.
    pub(super) fn apply_breaks(
        &mut self,
        id: SectionId,
        breaks: SuggestedBreaks,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let selection = self
            .lyrics
            .area
            .as_ref()
            .filter(|_| self.lyrics.shown == Some(id))
            .map(|area| area.selected_range(cx));
        let caret =
            selection.map(|range| breaks.offset_after(range.start)..breaks.offset_after(range.end));
        let message = breaks_message(breaks.count());
        let text = breaks.text().to_owned();
        self.structural_lyrics(
            move |content| content.set_section_lyrics(id, text).is_ok(),
            message,
            None,
            cx,
        )
        .map_err(|refusal| match self.save_state(cx) {
            Some(SaveState::Saving) => STILL_SAVING.to_owned(),
            _ => refusal,
        })?;
        self.lyrics.reload_caret = caret.map(|range| (id, range));
        Ok(())
    }
}
