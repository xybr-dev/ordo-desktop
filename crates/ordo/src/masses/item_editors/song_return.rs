//! **Return to library arrangement**: one slideover with the item's copy beside
//! what the Library has now. Returning drops the copy and keeps the title and
//! credits typed for this Mass.

use std::{cell::Cell, collections::HashMap, rc::Rc};

use domain::{
    identity::{ArrangementId, ChoirId, MassItemId},
    mass_planning::OnLocalContent,
    song_library::ArrangementLyrics,
};
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, ParentElement, Window, div, prelude::*, rgb,
};
use ui::{environment::UiEnvironment, overlay::Overlay, primitives::Availability};

use super::Planner;
use crate::{
    history::{
        compare::{ArrangementSide, ColumnTitles, CompareView, Sides},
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

/// What of `mine` the Library's lyrics have otherwise.
fn differs(mine: &ArrangementLyrics, library: &ArrangementLyrics) -> &'static str {
    let order = |lyrics: &ArrangementLyrics| -> Vec<_> {
        lyrics.sequence.iter().map(|held| held.section).collect()
    };
    match (
        mine.sections != library.sections,
        order(mine) != order(library),
    ) {
        (true, true) => "The sections and the order they are sung in differ.",
        (true, false) => "The sections differ. They are sung in the same order.",
        (false, true) => {
            "The order the sections are sung in differs, as Sequence shows. Their words are the \
             same."
        }
        (false, false) => {
            "Nothing differs: this Mass\u{2019}s copy is the same as the Library\u{2019}s."
        }
    }
}

impl Planner {
    /// The item's copy and what the Library has now, with the Library's label.
    /// Both sides have the Library's details, as a copy has none.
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
        let side = |lyrics| ArrangementSide {
            details: found.details(),
            lyrics,
        };
        let title = format!("Library \u{b7} {label}");
        Some((side(mine), side(found.lyrics()), title))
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
        let frames = cx.new(SlideFrames::new);
        let view = CompareView::new(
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
        let (view, differs) = (returning.view.clone(), returning.differs);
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
