//! Library → General Presentations: what an entry shows and where it is kept.
//!
//! An entry is announcements, thanks and appeals made of text or image Slides.
//! What the congregation reads is drawn as stored, whole.

mod changes;
pub(crate) mod editor;
#[cfg(test)]
mod tests;

use domain::{
    identity::{GeneralPresentationId, HistorySessionId, PresentationSlideId, RevisionId},
    reusable_content::{PresentationContent, PresentationSlide, ReferenceKind, SlideContent},
    song_library::ArchiveState,
};
use gpui::{App, AppContext as _, Entity, Window};
use storage::{GeneralPresentationContent, GeneralPresentationRecord, NamedContent};
use ui::overlay::OverlayHost;

pub(crate) use editor::PresentationEditor;

use super::{
    ask,
    browser::{Browser, Damaged, Entry, EntryKind, Filter, Listing, Revisions, Source},
    saving::{Head, Saving},
};
use crate::{
    edit_session::Edited,
    songs::{StorageSlot, store::fresh_entity},
    themes::runtime::StoreFuture,
};

/// The view's local tab name.
pub(crate) const VIEW: &str = "General Presentations";

/// The browser of this view.
pub(crate) type PresentationsBrowser = Browser<Presentations>;

/// The General Presentation kind.
pub(crate) struct Presentations;

fn count(slides: usize) -> String {
    match slides {
        0 => "No Slides".to_owned(),
        1 => "1 Slide".to_owned(),
        n => format!("{n} Slides"),
    }
}

fn seconds(time: u32) -> String {
    if time == 1 {
        "1 second".to_owned()
    } else {
        format!("{time} seconds")
    }
}

/// An empty text Slide that takes the entry's auto-play time.
fn text_slide() -> PresentationSlide {
    PresentationSlide {
        id: PresentationSlideId::from_entity(fresh_entity()),
        auto_play_seconds: None,
        content: SlideContent::Text {
            header: None,
            body: String::new(),
            footer: None,
        },
    }
}

impl EntryKind for Presentations {
    type Id = GeneralPresentationId;
    type Content = PresentationContent;
    type Editor = PresentationEditor;

    const TITLE: &'static str = VIEW;
    const NOUN: &'static str = "General Presentation";
    const EMPTY_TITLE: &'static str = "No presentations yet";
    const SEARCH_HINT: &'static str = "Search names, purposes, words";

    fn filters() -> Vec<Filter> {
        Vec::new()
    }

    fn passes(_: &PresentationContent, _: usize, _: usize) -> bool {
        true
    }

    fn meta(content: &PresentationContent) -> String {
        let slides = count(content.slides.len());
        match &content.purpose {
            Some(purpose) => format!("{purpose} \u{b7} {slides}"),
            None => slides,
        }
    }

    fn words(content: &PresentationContent) -> Vec<&str> {
        let slides = content
            .slides
            .iter()
            .flat_map(|slide| match &slide.content {
                SlideContent::Text {
                    header,
                    body,
                    footer,
                } => [header.as_deref(), Some(body.as_str()), footer.as_deref()],
                SlideContent::Image {
                    header,
                    caption,
                    description,
                    ..
                } => [
                    header.as_deref(),
                    caption.as_deref(),
                    description.as_deref(),
                ],
            });
        content
            .purpose
            .as_deref()
            .into_iter()
            .chain(slides.flatten())
            .collect()
    }

    fn is_incomplete(content: &PresentationContent) -> bool {
        !content.findings().is_empty()
    }

    fn summary(
        before: &NamedContent<PresentationContent>,
        after: &NamedContent<PresentationContent>,
    ) -> &'static str {
        changes::summary(before, after)
    }

    fn differences(
        version: &NamedContent<PresentationContent>,
        current: &NamedContent<PresentationContent>,
    ) -> Vec<String> {
        changes::differences(version, current)
    }

    fn blank(_: &[Option<usize>]) -> PresentationContent {
        PresentationContent {
            slides: vec![text_slide()],
            ..PresentationContent::default()
        }
    }

    fn copy_of(content: &PresentationContent) -> PresentationContent {
        let mut copy = content.clone();
        for slide in &mut copy.slides {
            slide.id = PresentationSlideId::from_entity(fresh_entity());
        }
        copy
    }

    fn edited(id: GeneralPresentationId) -> Edited {
        Edited::GeneralPresentation(id)
    }

    fn editor(
        saving: Saving<PresentationContent>,
        locked: bool,
        overlays: OverlayHost,
        _: &mut Window,
        cx: &mut App,
    ) -> Entity<PresentationEditor> {
        cx.new(|cx| PresentationEditor::new(saving, locked, overlays, cx))
    }
}

/// The entry as a write left it.
fn head(record: GeneralPresentationRecord) -> Head<PresentationContent> {
    let entry = record.entry;
    Head {
        state: GeneralPresentationContent {
            name: entry.name().to_owned(),
            content: entry.content().clone(),
        },
        revision: entry.revision(),
        edited_at: record.edited_at,
    }
}

/// A closed or never opened database lists no entry and takes no write.
impl Source<Presentations> for StorageSlot {
    fn list(&self) -> StoreFuture<Listing<Presentations>> {
        if !self.is_open() {
            return Box::pin(async { Ok(Listing::default()) });
        }
        let slot = self.clone();
        Box::pin(async move {
            let stored = ask(&slot, |storage| storage.general_presentations()).await?;
            let mut listing = Listing::<Presentations>::default();
            let ids: Vec<_> = stored
                .entries
                .iter()
                .map(|record| record.entry.id())
                .collect();
            // A count that fails leaves the list readable.
            let linked = ask(&slot, |storage| storage.general_presentations_linked(ids))
                .await
                .inspect_err(|error| eprintln!("what links the {VIEW} was not counted: {error}"))
                .ok();
            for (at, record) in stored.entries.into_iter().enumerate() {
                let entry = record.entry;
                listing.entries.push(Entry {
                    id: entry.id(),
                    name: entry.name().to_owned(),
                    content: entry.content().clone(),
                    archived: matches!(entry.archive_state(), ArchiveState::Archived(_)),
                    revision: entry.revision(),
                    edited_at: record.edited_at,
                    uses: linked.as_ref().and_then(|all| all.get(at).copied()),
                });
            }
            listing.damaged = stored
                .damaged
                .into_iter()
                .map(|entry| Damaged {
                    id: entry.id,
                    archived: entry.is_archived,
                })
                .collect();
            Ok(listing)
        })
    }

    fn create(
        &self,
        name: String,
        content: PresentationContent,
    ) -> StoreFuture<GeneralPresentationId> {
        let created = ask(self, |storage| {
            storage.create_general_presentation(GeneralPresentationContent { name, content })
        });
        Box::pin(async move { created.await.map(|record| record.entry.id()) })
    }

    fn rename(
        &self,
        id: GeneralPresentationId,
        name: String,
        session: HistorySessionId,
        expected: RevisionId,
    ) -> StoreFuture<Head<PresentationContent>> {
        let written = ask(self, |storage| {
            storage.rename_general_presentation(id, name, session, expected)
        });
        Box::pin(async move { written.await.map(head) })
    }

    fn save(
        &self,
        id: GeneralPresentationId,
        content: PresentationContent,
        session: HistorySessionId,
        expected: RevisionId,
    ) -> StoreFuture<Head<PresentationContent>> {
        let written = ask(self, |storage| {
            storage.save_general_presentation(id, content, session, expected)
        });
        Box::pin(async move { written.await.map(head) })
    }

    fn history(&self, id: GeneralPresentationId) -> StoreFuture<Revisions<PresentationContent>> {
        ask(self, |storage| storage.general_presentation_history(id))
    }

    fn restore(
        &self,
        revision: RevisionId,
        expected: RevisionId,
    ) -> StoreFuture<Head<PresentationContent>> {
        let written = ask(self, |storage| {
            storage.restore_general_presentation_revision(revision, expected)
        });
        Box::pin(async move { written.await.map(head) })
    }

    fn archive(&self, id: GeneralPresentationId) -> StoreFuture<()> {
        ask(self, |storage| storage.archive_general_presentation(id))
    }

    fn unarchive(&self, id: GeneralPresentationId) -> StoreFuture<()> {
        ask(self, |storage| storage.unarchive_general_presentation(id))
    }

    fn delete(&self, id: GeneralPresentationId) -> StoreFuture<()> {
        ask(self, |storage| storage.delete_general_presentation(id))
    }

    fn references(&self, id: GeneralPresentationId) -> StoreFuture<Vec<ReferenceKind>> {
        ask(self, |storage| storage.general_presentation_references(id))
    }
}
