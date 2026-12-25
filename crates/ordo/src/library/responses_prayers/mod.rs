//! Library → Responses & Prayers: what an entry shows and where it is kept.
//!
//! Every text here is what the congregation or the priest says, so it is drawn
//! as stored, whole.

mod changes;
pub(crate) mod editor;
#[cfg(test)]
mod tests;

use std::rc::Rc;

use domain::{
    identity::{ExchangeId, HistorySessionId, ResponseEntryId, RevisionId},
    private_text::PrivateText,
    projected_header::HeaderChoice,
    reusable_content::{
        Exchange, LiturgicalRole, Prompt, PromptSpeaker, ReferenceKind, Response, ResponseContent,
        ResponseSpeaker,
    },
    song_library::{ArchiveState, languages},
};
use gpui::{
    App, AppContext as _, Div, Entity, ParentElement, SharedString, Styled, Window, div, px, rgb,
};
use storage::{NamedContent, ResponseEntryContent, ResponseEntryRecord};
use ui::{environment::UiEnvironment, overlay::OverlayHost, tokens};

pub(crate) use editor::ResponseEditor;

use super::{
    ask,
    browser::{Browser, Damaged, Entry, EntryKind, Filter, Listing, Revisions, Source},
    saving::{Head, Saving},
};
use crate::{
    edit_session::Edited,
    songs::{StorageSlot, import_review::FilePicker, store::fresh_entity},
    themes::runtime::StoreFuture,
};

/// The view's local tab name.
pub(crate) const VIEW: &str = "Responses & Prayers";

/// The browser of this view.
pub(crate) type ResponsesBrowser = Browser<Responses>;

/// The Response or prayer kind.
pub(crate) struct Responses;

fn role_name(role: LiturgicalRole) -> &'static str {
    match role {
        LiturgicalRole::Greeting => "Greeting",
        LiturgicalRole::PenitentialAct => "Penitential Act",
        LiturgicalRole::MemorialAcclamation => "Memorial Acclamation",
        LiturgicalRole::LordsPrayer => "Lord\u{2019}s Prayer",
        LiturgicalRole::LambOfGod => "Lamb of God",
        LiturgicalRole::Dismissal => "Dismissal",
        LiturgicalRole::Other => "Other",
    }
}

/// Stores what was typed as the prompt of `held`. Blank is no prompt; a new one
/// is said by `speaker`.
pub(crate) fn set_prompt(held: &mut Exchange, typed: &str, speaker: PromptSpeaker) {
    held.prompt = (!typed.trim().is_empty()).then(|| Prompt {
        speaker: held
            .prompt
            .as_ref()
            .map_or(speaker, |prompt| prompt.speaker),
        text: PrivateText::from(typed),
    });
}

pub(crate) fn prompt_speaker(speaker: PromptSpeaker) -> &'static str {
    match speaker {
        PromptSpeaker::Priest => "Priest",
        PromptSpeaker::Deacon => "Deacon",
        PromptSpeaker::Lector => "Lector",
        PromptSpeaker::Cantor => "Cantor",
        PromptSpeaker::Commentator => "Commentator",
    }
}

pub(crate) fn response_speaker(speaker: ResponseSpeaker) -> &'static str {
    match speaker {
        ResponseSpeaker::All => "All",
        ResponseSpeaker::Choir => "Choir",
        ResponseSpeaker::Cantor => "Cantor",
    }
}

/// The language filter's and then the role filter's position.
const LANGUAGE: usize = 0;
const ROLE: usize = 1;

impl EntryKind for Responses {
    type Desk = ();
    type Id = ResponseEntryId;
    type Content = ResponseContent;
    type Editor = ResponseEditor;

    const TITLE: &'static str = VIEW;
    const NOUN: &'static str = "Response or Prayer";
    const EMPTY_TITLE: &'static str = "No responses or prayers yet";
    const SEARCH_HINT: &'static str = "Search names, roles, words";

    fn filters() -> Vec<Filter> {
        vec![
            Filter {
                label: "Language",
                all: "All languages",
                options: languages().iter().map(|language| language.name()).collect(),
            },
            Filter {
                label: "Liturgical role",
                all: "All roles",
                options: LiturgicalRole::ALL.map(role_name).to_vec(),
            },
        ]
    }

    fn passes(content: &ResponseContent, filter: usize, option: usize) -> bool {
        match filter {
            LANGUAGE => languages()
                .get(option)
                .is_some_and(|language| language.name() == content.language),
            ROLE => LiturgicalRole::ALL.get(option) == Some(&content.role),
            _ => true,
        }
    }

    fn meta(content: &ResponseContent) -> String {
        format!("{} \u{b7} {}", role_name(content.role), content.language)
    }

    fn words(content: &ResponseContent) -> Vec<&str> {
        let exchanges = content.exchanges.iter().flat_map(|exchange| {
            let prompt = exchange.prompt.as_ref();
            prompt
                .map(|prompt| prompt.text.for_operator())
                .into_iter()
                .chain([exchange.response.text.as_str()])
        });
        std::iter::once(role_name(content.role))
            .chain(exchanges)
            .collect()
    }

    fn is_incomplete(content: &ResponseContent) -> bool {
        !content.findings().is_empty()
    }

    fn summary(
        before: &NamedContent<ResponseContent>,
        after: &NamedContent<ResponseContent>,
    ) -> &'static str {
        changes::summary(before, after)
    }

    fn differences(
        version: &NamedContent<ResponseContent>,
        current: &NamedContent<ResponseContent>,
    ) -> Vec<String> {
        changes::differences(version, current)
    }

    fn blank(chosen: &[Option<usize>]) -> ResponseContent {
        let option = |filter: usize| chosen.get(filter).copied().flatten();
        let language = option(LANGUAGE)
            .and_then(|at| languages().get(at))
            .or_else(|| languages().first());
        ResponseContent {
            role: option(ROLE)
                .and_then(|at| LiturgicalRole::ALL.get(at).copied())
                .unwrap_or(LiturgicalRole::Other),
            language: language.map_or_else(String::new, |language| language.name().to_owned()),
            header: HeaderChoice::Inherit,
            exchanges: vec![Exchange {
                id: ExchangeId::from_entity(fresh_entity()),
                prompt: None,
                response: Response::default(),
            }],
        }
    }

    fn copy_of(content: &ResponseContent) -> ResponseContent {
        let mut copy = content.clone();
        for exchange in &mut copy.exchanges {
            exchange.id = ExchangeId::from_entity(fresh_entity());
        }
        copy
    }

    fn edited(id: ResponseEntryId) -> Edited {
        Edited::ResponseEntry(id)
    }

    fn desk(_: Rc<dyn Source<Self>>, _: Rc<dyn FilePicker>) {}

    fn editor(
        saving: Saving<ResponseContent>,
        (): (),
        locked: bool,
        overlays: OverlayHost,
        _: &mut Window,
        cx: &mut App,
    ) -> Entity<ResponseEditor> {
        cx.new(|cx| ResponseEditor::new(saving, locked, overlays, cx))
    }
}

/// The entry as a write left it.
fn head(record: ResponseEntryRecord) -> Head<ResponseContent> {
    let entry = record.entry;
    Head {
        state: ResponseEntryContent {
            name: entry.name().to_owned(),
            content: entry.content().clone(),
        },
        revision: entry.revision(),
        edited_at: record.edited_at,
    }
}

/// A printed label over its value.
fn field(label: impl Into<SharedString>, value: Div, environment: UiEnvironment) -> Div {
    let palette = tokens::palette(environment.appearance());
    let scale = environment.preferences().scale;
    div()
        .flex()
        .flex_col()
        .w_full()
        .gap(px(scale.apply(tokens::spacing::RELATED_TIGHT)))
        .child(
            div()
                .text_size(px(scale.apply(tokens::typography::META.size)))
                .text_color(rgb(palette.text_muted))
                .child(label.into()),
        )
        .child(value)
}

/// A closed or never opened database lists no entry and takes no write.
impl Source<Responses> for StorageSlot {
    fn list(&self) -> StoreFuture<Listing<Responses>> {
        if !self.is_open() {
            return Box::pin(async { Ok(Listing::default()) });
        }
        let slot = self.clone();
        Box::pin(async move {
            let stored = ask(&slot, |storage| storage.response_entries()).await?;
            let mut listing = Listing::<Responses>::default();
            let ids: Vec<_> = stored
                .entries
                .iter()
                .map(|record| record.entry.id())
                .collect();
            // A count that fails leaves the list readable.
            let linked = ask(&slot, |storage| storage.response_entries_linked(ids))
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

    fn create(&self, name: String, content: ResponseContent) -> StoreFuture<ResponseEntryId> {
        let created = ask(self, |storage| {
            storage.create_response_entry(ResponseEntryContent { name, content })
        });
        Box::pin(async move { created.await.map(|record| record.entry.id()) })
    }

    fn rename(
        &self,
        id: ResponseEntryId,
        name: String,
        session: HistorySessionId,
        expected: RevisionId,
    ) -> StoreFuture<Head<ResponseContent>> {
        let written = ask(self, |storage| {
            storage.rename_response_entry(id, name, session, expected)
        });
        Box::pin(async move { written.await.map(head) })
    }

    fn save(
        &self,
        id: ResponseEntryId,
        content: ResponseContent,
        session: HistorySessionId,
        expected: RevisionId,
    ) -> StoreFuture<Head<ResponseContent>> {
        let written = ask(self, |storage| {
            storage.save_response_entry(id, content, session, expected)
        });
        Box::pin(async move { written.await.map(head) })
    }

    fn history(&self, id: ResponseEntryId) -> StoreFuture<Revisions<ResponseContent>> {
        ask(self, |storage| storage.response_entry_history(id))
    }

    fn restore(
        &self,
        revision: RevisionId,
        expected: RevisionId,
    ) -> StoreFuture<Head<ResponseContent>> {
        let written = ask(self, |storage| {
            storage.restore_response_entry_revision(revision, expected)
        });
        Box::pin(async move { written.await.map(head) })
    }

    fn archive(&self, id: ResponseEntryId) -> StoreFuture<()> {
        ask(self, |storage| storage.archive_response_entry(id))
    }

    fn unarchive(&self, id: ResponseEntryId) -> StoreFuture<()> {
        ask(self, |storage| storage.unarchive_response_entry(id))
    }

    fn delete(&self, id: ResponseEntryId) -> StoreFuture<()> {
        ask(self, |storage| storage.delete_response_entry(id))
    }

    fn references(&self, id: ResponseEntryId) -> StoreFuture<Vec<ReferenceKind>> {
        ask(self, |storage| storage.response_entry_references(id))
    }
}
