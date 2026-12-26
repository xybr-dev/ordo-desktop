//! **Fix pagination** of the Inspector's Cue (Decision 168): the way from a
//! Slide that doesn't fit to the words it shows, wherever those are kept.
//! Nothing is corrected here.

use domain::{
    identity::{ExchangeId, MassItemId, OccurrenceId, PresentationSlideId, RevisionId},
    mass_planning::{CuePart, CuePlace, ItemContent, LinkedEntry, LocalContent},
    projected_header::HeaderChoice,
    reusable_content::PresentationSlide,
};
use gpui::{AnyElement, App, Context, ParentElement, Window, div, prelude::*, rgb};
use ui::primitives::button::Button;

use super::{OpenInLibrary, Part, Planner, PsalmText, ReadingText, Slot};
use crate::{
    library::{
        general_presentations::editor::{Slot as SlideText, words_of},
        responses_prayers::editor::Slot as EntryText,
    },
    masses::{editing::StructureEditor as _, index::LibraryPlace, inspector::TooLong},
    songs::LibraryState,
    three_panes::{Look, PaneOwner, Side},
};

const READ_ONLY: &str = "This Mass is read-only, so its words can\u{2019}t be changed here.";
const UNREAD: &str = "The Library couldn\u{2019}t be read, so its words can\u{2019}t be opened.";
const GONE: &str = "Its words are no longer in the Library.";
const DAMAGED: &str = "Its words in the Library can\u{2019}t be read.";
const ARCHIVED: &str = "Its words are archived in the Library. Restore them there, or customize \
                        this item for this Mass.";
const NEWER: &str = "The Library has a newer version. Use it under Source, then check this slide \
                     again.";
const NO_EDITOR: &str = "The words of a Custom sequence can\u{2019}t be edited yet.";

/// Where the words of a Cue are edited.
enum Owner {
    /// A text of the selected item's pane.
    Pane(Slot),
    /// The title Cue's own title.
    Title,
    Library(LibraryPlace),
}

/// The text of `slide` that is too long.
fn text_of(slide: &PresentationSlide, too_long: TooLong) -> SlideText {
    match (too_long, words_of(slide)) {
        (TooLong::Header, _) => SlideText::Header(slide.id),
        // A caption stands where a text Slide has its footer.
        (TooLong::Footer, SlideText::Body(id)) => SlideText::Footer(id),
        (_, words) => words,
    }
}

impl Planner {
    /// Who owns the text of the Cue at `place` that is `too_long`, or why they can't be edited.
    /// `None` while the Library is read, and when the item no longer has them.
    fn owner_of(
        &self,
        (place, too_long): (CuePlace, TooLong),
        cx: &App,
    ) -> Option<Result<Owner, &'static str>> {
        if !self.editable() {
            return Some(Err(READ_ONLY));
        }
        let CuePlace::Item {
            item: id,
            part,
            slide,
        } = place
        else {
            return Some(Ok(Owner::Title));
        };
        let pane = |slot| Some(Ok(Owner::Pane(slot)));
        let footer = too_long == TooLong::Footer;
        match part {
            CuePart::SongIdentification if footer => pane(Slot::SongCredits(id)),
            CuePart::SongIdentification => pane(Slot::SongTitle(id)),
            CuePart::Occurrence(occurrence) => self.lyrics_owner(id, occurrence, slide.slide, cx),
            CuePart::OpeningRefrain | CuePart::RefrainAfter(_) | CuePart::Verse(_) if footer => {
                pane(Slot::Psalm(id, PsalmText::Reference))
            }
            CuePart::OpeningRefrain | CuePart::RefrainAfter(_) | CuePart::Verse(_)
                if too_long == TooLong::Header && self.has_own_header(id, cx) =>
            {
                pane(Slot::Header(id))
            }
            CuePart::OpeningRefrain | CuePart::RefrainAfter(_) => {
                pane(Slot::Psalm(id, PsalmText::Refrain))
            }
            CuePart::Verse(verse) => pane(Slot::Psalm(id, PsalmText::Verse(verse))),
            CuePart::ReadingIdentification | CuePart::Passage if footer => {
                pane(Slot::Reading(id, ReadingText::Reference))
            }
            CuePart::ReadingIdentification => pane(Slot::Reading(id, ReadingText::Title)),
            CuePart::Acclamation => pane(Slot::Reading(id, ReadingText::Acclamation)),
            CuePart::Passage => pane(Slot::Reading(id, ReadingText::Passage)),
            CuePart::Response(exchange) => self.response_owner(id, exchange, too_long, cx),
            CuePart::Slide(slide) => self.slide_owner(id, slide, too_long, cx),
            CuePart::SequenceCue(_) => Some(Err(NO_EDITOR)),
            // Neither is projected.
            CuePart::Whole | CuePart::Prompt(_) => None,
        }
    }

    /// Whether the item shows a header typed for it.
    fn has_own_header(&self, id: MassItemId, cx: &App) -> bool {
        let content = self.draft().session.read(cx).content();
        let header = content.sections.item(id).and_then(|item| item.header());
        matches!(header, Some(HeaderChoice::Own(_)))
    }

    fn lyrics_owner(
        &self,
        id: MassItemId,
        occurrence: OccurrenceId,
        slide: usize,
        cx: &App,
    ) -> Option<Result<Owner, &'static str>> {
        if let Some((lyrics, _)) = self.held_lyrics(id, cx) {
            let mut sung = lyrics.sequence.iter();
            let section = sung.find(|held| held.id == occurrence)?.section;
            return Some(Ok(Owner::Pane(Slot::Words(id, section))));
        }
        let content = self.draft().session.read(cx).content();
        let of = content.sections.item(id)?.arrangement()?;
        let store = self.library().read(cx);
        match store.state() {
            LibraryState::Loading => return None,
            LibraryState::Unavailable(_) => return Some(Err(UNREAD)),
            LibraryState::Ready => {}
        }
        let library = store.library();
        let Ok(arrangement) = library.arrangement(of) else {
            return Some(Err(GONE));
        };
        let song = library.song(arrangement.song());
        if arrangement.is_archived() || song.is_ok_and(|song| song.is_archived()) {
            return Some(Err(ARCHIVED));
        }
        let lyrics = arrangement.lyrics();
        let mut sung = lyrics.sequence.iter();
        let section = sung.find(|held| held.id == occurrence)?.section;
        Some(Ok(Owner::Library(LibraryPlace::Lyrics(of, section, slide))))
    }

    fn response_owner(
        &self,
        id: MassItemId,
        exchange: ExchangeId,
        too_long: TooLong,
        cx: &App,
    ) -> Option<Result<Owner, &'static str>> {
        let content = self.draft().session.read(cx).content();
        let item = content.sections.item(id)?;
        let header = too_long == TooLong::Header;
        if header && self.has_own_header(id, cx) {
            return Some(Ok(Owner::Pane(Slot::Header(id))));
        }
        match item.linked_entry() {
            Some(entry @ LinkedEntry::Response(of)) if item.local().is_none() => {
                let titled = matches!(self.editors.shelf.current(entry),
                    Some(LocalContent::Response(held))
                        if matches!(held.header, HeaderChoice::Own(_)));
                let text = match header && titled {
                    true => EntryText::Header,
                    false => EntryText::Response(exchange),
                };
                let owner = Owner::Library(LibraryPlace::Response(of, text));
                self.entry_owner(entry, owner, cx)
            }
            _ => Some(Ok(Owner::Pane(Slot::Exchange(
                id,
                exchange,
                Part::Response,
            )))),
        }
    }

    fn slide_owner(
        &self,
        id: MassItemId,
        slide: PresentationSlideId,
        too_long: TooLong,
        cx: &App,
    ) -> Option<Result<Owner, &'static str>> {
        let content = self.draft().session.read(cx).content();
        let ItemContent::GeneralPresentation { source, .. } = content.sections.item(id)?.content()
        else {
            return None;
        };
        if let Some(held) = source.content() {
            let held = held.slides.iter().find(|held| held.id == slide)?;
            return Some(Ok(Owner::Pane(Slot::Slide(id, text_of(held, too_long)))));
        }
        let entry = content.sections.item(id)?.linked_entry()?;
        let LinkedEntry::Presentation(of) = entry else {
            return None;
        };
        let text = match self.editors.shelf.current(entry) {
            Some(LocalContent::Presentation(held)) => {
                let held = held.slides.iter().find(|held| held.id == slide);
                held.map(|held| text_of(held, too_long))
            }
            _ => None,
        };
        // A Slide the current version lacks is in an older one.
        let text = text.unwrap_or(SlideText::Body(slide));
        let owner = Owner::Library(LibraryPlace::Slide(of, text));
        self.entry_owner(entry, owner, cx)
    }

    /// `owner`, when the Library's `entry` can be edited and holds what this
    /// Mass shows. The Mass never takes a newer version by itself (Decision
    /// 257).
    fn entry_owner(
        &self,
        entry: LinkedEntry,
        owner: Owner,
        cx: &App,
    ) -> Option<Result<Owner, &'static str>> {
        let bound = self.bound(entry, cx);
        let standing = self.editors.shelf.standing(entry)?;
        Some(standing.and_then(|current| match bound {
            Some(bound) if bound != current => Err(NEWER),
            _ => Ok(owner),
        }))
    }

    /// **Fix pagination**, or why there is no way to the words, for a Cue
    /// whose Slide doesn't fit.
    pub(in crate::masses) fn fix_part(
        &mut self,
        look: Look,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let unfit = self.inspector.read(cx).unfit()?;
        if let Err(why) = self.owner_of(unfit, cx)? {
            let line = look
                .meta(why)
                .debug_selector(move || format!("inspector-fix-none-{why}"))
                .text_color(rgb(look.palette.warning));
            return Some(line.into_any_element());
        }
        let planner = cx.weak_entity();
        let button = Button::new("inspector-fix", "Fix pagination", look.environment)
            .on_surface(look.surface())
            .on_activate(move |window, cx| {
                let _ = planner.update(cx, |planner, cx| planner.fix_pagination(window, cx));
            });
        Some(self.part("inspector-fix", look, div().flex().child(button), cx))
    }

    /// Takes the keyboard to the words of the selected Cue.
    fn fix_pagination(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(unfit) = self.inspector.read(cx).unfit() else {
            return;
        };
        let Some(Ok(owner)) = self.owner_of(unfit, cx) else {
            return;
        };
        // The Inspector may stand over the words.
        if !self.is_fixed(Side::Details) {
            self.close_side(window, cx);
        }
        match owner {
            Owner::Pane(slot) => self.editors.focus_next = Some(slot),
            Owner::Title => self.focus_title(),
            Owner::Library(to) => {
                if let CuePlace::Item { item, .. } = unfit.0 {
                    cx.emit(OpenInLibrary { place: to, item });
                }
            }
        }
        cx.notify();
    }
}

impl super::source::Shelf {
    /// The current revision of `entry` when it can be edited in the Library, or
    /// why it can't. `None` until the Library is read.
    fn standing(&self, entry: LinkedEntry) -> Option<Result<RevisionId, &'static str>> {
        Some(match self.state_of(entry)? {
            Err(()) => Err(UNREAD),
            Ok(None) => Err(GONE),
            Ok(Some((None, _))) => Err(DAMAGED),
            Ok(Some((_, true))) => Err(ARCHIVED),
            Ok(Some((Some(current), false))) => Ok(current),
        })
    }
}
