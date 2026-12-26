//! **Return to library arrangement**: one slideover with the item's copy beside
//! what the Library has now. Returning drops the copy and keeps the title and
//! credits typed for this Mass.

use std::{
    cell::Cell,
    collections::{BTreeSet, HashMap},
    rc::Rc,
};

use domain::{
    identity::{ArrangementId, ChoirId, MassItemId},
    mass_planning::{ItemContent, OnLocalContent},
    song_library::{
        ArrangementComparison, ArrangementLyrics, ArrangementState, SectionDraft,
        compare_arrangements,
    },
};
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, ParentElement, Window, div, prelude::*, rgb,
};
use ui::{environment::UiEnvironment, overlay::Overlay, primitives::Availability};

use super::{Planner, song_words::section_names};
use crate::{
    history::{
        compare::{ArrangementSide, ColumnTitles, CompareView, Reads, Sides},
        slides::SlideFrames,
    },
    masses::editing::{RETRY_BEFORE_CHOICE, StructureEditor as _},
    three_panes::{Look, PaneOwner as _},
};

const TITLE: &str = "Return to library arrangement?";
pub(super) const RETURN: &str = "Return to library arrangement";
const GONE: &str = "The Library no longer has this arrangement, or it can\u{2019}t be read, so \
                    this Mass keeps its own copy.";

/// The comparison that is up.
pub(super) struct Returning {
    item: MassItemId,
    arrangement: ArrangementId,
    surface: usize,
    view: Entity<CompareView>,
    /// What differs, in words.
    differs: &'static str,
}

/// What the congregation gets of a section: its label and its words. An
/// occurrence given words of its own has a new section, so sections are
/// compared by this and not by identity.
type Said<'a> = (Option<&'a str>, &'a str);

fn said(section: &SectionDraft) -> Said<'_> {
    (section.label.as_deref(), section.lyrics.as_str())
}

fn all_said(lyrics: &ArrangementLyrics) -> BTreeSet<Said<'_>> {
    lyrics.sections.iter().map(said).collect()
}

/// What each occurrence sings, in order.
fn sung_order(lyrics: &ArrangementLyrics) -> Vec<Option<Said<'_>>> {
    let sung = lyrics.sequence.iter().map(|occurrence| {
        let mut sections = lyrics.sections.iter();
        sections
            .find(|section| section.id == occurrence.section)
            .map(said)
    });
    sung.collect()
}

/// The section of `library` that `section` of `mine`, which it lacks, stands
/// for: the one that says the same, else the one its occurrence sang, else one
/// with its label.
fn stands_for<'a>(
    section: &SectionDraft,
    mine: &ArrangementLyrics,
    library: &'a ArrangementLyrics,
) -> Option<&'a SectionDraft> {
    let sections = library.sections.iter();
    let alike: Vec<_> = sections
        .filter(|held| held.label == section.label)
        .collect();
    let sang = |of: &SectionDraft| {
        library.sequence.iter().any(|then| {
            let mut now = mine.sequence.iter();
            then.section == of.id && now.any(|now| now.id == then.id && now.section == section.id)
        })
    };
    let same = alike.iter().find(|held| held.lyrics == section.lyrics);
    let own = same.or_else(|| alike.iter().find(|held| sang(held)));
    own.or(alike.first()).copied()
}

/// Marks what `this` sings otherwise than `other`.
fn marks(this: &ArrangementSide, other: &ArrangementSide) -> ArrangementComparison {
    let mut matched = other.lyrics.clone();
    for section in &this.lyrics.sections {
        let mut known = other.lyrics.sections.iter();
        if known.any(|held| held.id == section.id) {
            continue;
        }
        if let Some(held) = stands_for(section, &this.lyrics, &other.lyrics) {
            matched.sections.push(SectionDraft {
                id: section.id,
                ..held.clone()
            });
        }
    }
    let other_state = ArrangementState {
        details: &other.details,
        lyrics: &matched,
    };
    let mut marks = compare_arrangements(&this.state(), &other_state);
    marks.overview.sections = this.lyrics.sections.len() != other.lyrics.sections.len();
    let theirs = sung_order(&other.lyrics);
    let mine = sung_order(&this.lyrics).into_iter().enumerate();
    marks.sequence = mine
        .map(|(at, sung)| theirs.get(at) != Some(&sung))
        .collect();
    marks
}

/// What of `mine` the Library's lyrics have otherwise.
fn differs(mine: &ArrangementLyrics, library: &ArrangementLyrics) -> &'static str {
    let same_words = all_said(mine) == all_said(library);
    let (mine, theirs) = (sung_order(mine), sung_order(library));
    let same_order = if same_words {
        mine == theirs
    } else {
        // Changed words are not a change of order.
        let mut pairs = mine.iter().zip(&theirs);
        mine.len() == theirs.len()
            && pairs.all(|(mine, theirs)| mine.map(|sung| sung.0) == theirs.map(|sung| sung.0))
    };
    match (!same_words, !same_order) {
        (true, true) => "The sections and the order they are sung in differ.",
        (true, false) => "The sections differ. They are sung in the same order.",
        (false, true) => {
            "The order the sections are sung in differs, as Sequence shows. Their words are the \
             same."
        }
        (false, false) => "Nothing differs: this Mass sings what the Library has.",
    }
}

impl Planner {
    /// The item's copy and what the Library has now, with the Library's label.
    /// A copy has no details of its own, so its side has the Library's, with the
    /// title and credits typed for this Mass.
    fn return_sides(
        &self,
        id: MassItemId,
        arrangement: ArrangementId,
        cx: &App,
    ) -> Option<(ArrangementSide, ArrangementSide, String)> {
        let (mine, _) = self.held_lyrics(id, cx)?;
        let library = self.library().read(cx).library();
        let found = library.arrangement(arrangement).ok()?;
        let label = library.arrangement_label(arrangement).ok()?;
        let content = self.draft().session.read(cx).content();
        let ItemContent::Song(song) = content.sections.item(id)?.content() else {
            return None;
        };
        let typed = song.identification.clone();
        let mut details = found.details();
        details.title = typed.title.or(details.title);
        details.rendition_attribution = typed.credits.or(details.rendition_attribution);
        let mine = ArrangementSide {
            details,
            lyrics: mine,
        };
        let library = ArrangementSide {
            details: found.details(),
            lyrics: found.lyrics(),
        };
        Some((mine, library, format!("Library \u{b7} {label}")))
    }

    pub(super) fn open_return(
        &mut self,
        id: MassItemId,
        arrangement: ArrangementId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((mine, library, right)) = self.return_sides(id, arrangement, cx) else {
            return;
        };
        let content = self.draft().session.read(cx).content();
        let named = content.sections.item(id).map(|item| item.title());
        let named = named.map_or("this item", |title| title.for_operator());
        let described = format!("For {named}. The Library doesn\u{2019}t change.");
        let choirs = self.library().read(cx).library().choirs();
        let choirs: HashMap<ChoirId, String> = choirs
            .map(|choir| (choir.id(), choir.name().to_owned()))
            .collect();
        let differs = differs(&mine.lyrics, &library.lyrics);
        let frames = cx.new(SlideFrames::waiting);
        let view = CompareView::read_as(
            Reads {
                names: section_names,
                marks,
            },
            Sides::Arrangement {
                current: mine,
                revision: library,
            },
            choirs,
            ColumnTitles {
                left: "This Mass".to_owned(),
                right,
            },
            (String::new(), String::new()),
            frames,
            cx,
        );
        let opened = Rc::new(Cell::new(0));
        let overlay = self.return_overlay(described, opened.clone(), cx);
        let surface = self.overlays().clone().open(overlay, window, cx);
        opened.set(surface);
        self.editors.song.returning = Some(Returning {
            item: id,
            arrangement,
            surface,
            view,
            differs,
        });
        cx.notify();
    }

    /// Compares again after the Library changed under the slideover.
    pub(super) fn compare_again(&mut self, cx: &mut Context<Self>) {
        let Some(returning) = &self.editors.song.returning else {
            return;
        };
        let (id, arrangement) = (returning.item, returning.arrangement);
        let view = returning.view.clone();
        let Some((mine, library, right)) = self.return_sides(id, arrangement, cx) else {
            return;
        };
        let differs = differs(&mine.lyrics, &library.lyrics);
        view.update(cx, |view, cx| {
            view.replace_sides(mine, Some(library), right, cx);
        });
        if let Some(returning) = &mut self.editors.song.returning {
            returning.differs = differs;
        }
    }

    /// What the open comparison draws its Slides with.
    #[cfg(test)]
    pub(in crate::masses) fn compared_frames(&self, cx: &App) -> Option<Entity<SlideFrames>> {
        let returning = self.editors.song.returning.as_ref()?;
        Some(returning.view.read(cx).frames().clone())
    }

    /// Whether the Library has what the open comparison returns to.
    fn can_return(&self, cx: &App) -> bool {
        let returning = self.editors.song.returning.as_ref();
        returning.is_some_and(|returning| {
            let library = self.library().read(cx).library();
            library.arrangement(returning.arrangement).is_ok()
        })
    }

    /// One step of Undo. The slideover stays when it can't be saved.
    fn return_song(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_return(cx) {
            return;
        }
        let Some(returning) = &self.editors.song.returning else {
            return;
        };
        let (id, arrangement, surface) = (returning.item, returning.arrangement, returning.surface);
        // The comparison is the question.
        let local = OnLocalContent::Discard;
        let next = self.after(
            move |plans, plan, next| {
                plans.choose_arrangement(plan, next, id, Some(arrangement), local)
            },
            cx,
        );
        let Some(next) = next else {
            return;
        };
        let done = "This Mass follows the Library\u{2019}s arrangement again.";
        if self.commit_undoably(next, done.into(), None, RETRY_BEFORE_CHOICE, cx) {
            let host = self.overlays().clone();
            let pane = self.panes().middle_focus().clone();
            window.defer(cx, move |window, cx| {
                host.close(surface, window, cx);
                // The button that opened it is gone.
                window.focus(&pane, cx);
            });
        }
    }

    fn return_body(
        &mut self,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = Look::overlay(environment);
        let Some(returning) = &self.editors.song.returning else {
            return div().into_any_element();
        };
        if !self.can_return(cx) {
            return look
                .meta(GONE)
                .debug_selector(|| "song-return-gone".into())
                .text_color(rgb(look.palette.warning))
                .into_any_element();
        }
        let (id, view, differs) = (returning.item, returning.view.clone(), returning.differs);
        let content = self.draft().session.read(cx).content();
        let item = content.sections.item(id).cloned();
        // While the Theme is read, what is on screen stays.
        if let Some(theme) = item.and_then(|item| self.drawn_theme(&item, cx)) {
            let frames = view.read(cx).frames().clone();
            frames.update(cx, |frames, cx| frames.draw_in(theme, cx));
        }
        let compared = view.update(cx, |view, cx| view.render_body(environment, window, cx));
        let selector = format!("song-return-{differs}");
        look.column()
            .child(div().child(differs).debug_selector(move || selector))
            .child(look.meta(
                "The words and order of this Mass\u{2019}s copy are dropped. A title or credits \
                 typed for this Mass stay. Undo brings the copy back.",
            ))
            .child(compared)
            .into_any_element()
    }

    /// The slideover, numbered `opened` once it is up. Its content is asked of
    /// the planner each frame.
    fn return_overlay(
        &self,
        described: String,
        opened: Rc<Cell<usize>>,
        cx: &mut Context<Self>,
    ) -> Overlay {
        let planner = cx.weak_entity();
        let host = self.overlays().clone();
        let (body, gate) = (planner.clone(), planner.clone());
        let (submit, closed) = (planner.clone(), planner);
        Overlay::slideover(TITLE)
            .wide()
            .description(described)
            .body(move |environment, window, cx| {
                let surface = opened.get();
                let stale = body.upgrade().is_some_and(|held| {
                    let returning = held.read(cx).editors.song.returning.as_ref();
                    returning.is_none_or(|returning| returning.surface != surface)
                });
                // The plan was replaced under it.
                if stale {
                    let host = host.clone();
                    window.defer(cx, move |window, cx| host.close(surface, window, cx));
                }
                body.update(cx, |planner, cx| {
                    planner.return_body(environment, window, cx)
                })
                .unwrap_or_else(|_| div().into_any_element())
            })
            .primary_gated(
                RETURN,
                move |cx| {
                    let ready = gate
                        .upgrade()
                        .is_some_and(|held| held.read(cx).can_return(cx));
                    match ready {
                        true => Availability::Available,
                        false => Availability::Disabled,
                    }
                },
                move |window, cx| {
                    let _ = submit.update(cx, |planner, cx| planner.return_song(window, cx));
                },
            )
            .secondary("Cancel", |_, _| {})
            .on_close(move |_, cx| {
                let _ = closed.update(cx, |planner, cx| {
                    planner.editors.song.returning = None;
                    cx.notify();
                });
            })
    }
}
