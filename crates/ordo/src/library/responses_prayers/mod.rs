//! Library → Responses & Prayers: what an entry shows and where it is kept.
//!
//! Every text here is what the congregation or the priest says, so it is drawn
//! as stored, whole.

pub(crate) mod editor;
mod slides;
#[cfg(test)]
mod tests;

use domain::{
    identity::{ExchangeId, HistorySessionId, ResponseEntryId, RevisionId},
    projected_header::HeaderChoice,
    reusable_content::{
        Exchange, LiturgicalRole, PromptSpeaker, ReferenceKind, Response, ResponseContent,
        ResponseSpeaker,
    },
    song_library::{ArchiveState, languages},
};
use gpui::{
    AnyElement, App, AppContext as _, Div, Entity, FontWeight, IntoElement as _, ParentElement,
    Role, SharedString, Styled, Window, div, prelude::*, px, rgb,
};
use storage::{ResponseEntryContent, ResponseEntryRecord, Storage, StorageError};
use ui::{environment::UiEnvironment, overlay::OverlayHost, tokens};

pub(crate) use editor::ResponseEditor;

use super::{
    browser::{Browser, Damaged, Entry, EntryKind, Filter, Listing, Source},
    saving::{Head, Saving},
};
use crate::{
    edit_session::Edited,
    performance::hot_path::{self, HotPathKind},
    songs::{StorageSlot, store::fresh_entity},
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

fn prompt_speaker(speaker: PromptSpeaker) -> &'static str {
    match speaker {
        PromptSpeaker::Priest => "Priest",
        PromptSpeaker::Deacon => "Deacon",
        PromptSpeaker::Lector => "Lector",
        PromptSpeaker::Cantor => "Cantor",
        PromptSpeaker::Commentator => "Commentator",
    }
}

fn response_speaker(speaker: ResponseSpeaker) -> &'static str {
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

    fn page(content: &ResponseContent, environment: UiEnvironment) -> AnyElement {
        page(content, environment).into_any_element()
    }

    fn edited(id: ResponseEntryId) -> Edited {
        Edited::ResponseEntry(id)
    }

    fn editor(
        saving: Saving<ResponseContent>,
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

fn page(content: &ResponseContent, environment: UiEnvironment) -> Div {
    let palette = tokens::palette(environment.appearance());
    let scale = environment.preferences().scale;
    let text = |value: &str| div().w_full().child(SharedString::from(value.to_owned()));
    let header = match &content.header {
        HeaderChoice::Inherit => "Mass plan default",
        HeaderChoice::Hide => "Hidden",
        HeaderChoice::Own(own) => own,
    };
    let exchanges = content.exchanges.iter().enumerate().map(|(at, exchange)| {
        let number = at + 1;
        let prompt = exchange.prompt.as_ref().map(|prompt| {
            (
                format!("{} \u{b7} operator only", prompt_speaker(prompt.speaker)),
                prompt.text.for_operator(),
            )
        });
        let speaker = response_speaker(exchange.response.speaker);
        let response = (
            format!("{speaker} \u{b7} projected"),
            if exchange.response.text.trim().is_empty() {
                "No response yet."
            } else {
                exchange.response.text.as_str()
            },
        );
        let name = std::iter::once(format!("Exchange {number}"))
            .chain(
                prompt
                    .iter()
                    .map(|(label, words)| format!("{label}: {words}")),
            )
            .chain([format!("{}: {}", response.0, response.1)])
            .collect::<Vec<_>>()
            .join(". ");
        div()
            .id(("reusable-exchange", at))
            .debug_selector(move || format!("reusable-exchange-{number}"))
            .role(Role::Group)
            .aria_label(SharedString::from(name))
            .flex()
            .flex_col()
            .w_full()
            .gap(px(scale.apply(tokens::spacing::RELATED)))
            .p(px(scale.apply(tokens::spacing::CONTROL_INSET)))
            .rounded(px(scale.apply(tokens::radius::CONTROL)))
            .border(px(tokens::border::SEPARATOR))
            .border_color(rgb(palette.border))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("Exchange {number}")),
            )
            .children(prompt.map(|(label, words)| field(label, text(words), environment)))
            .child(field(response.0, text(response.1), environment))
    });
    div()
        .flex()
        .flex_col()
        .w_full()
        .gap(px(scale.apply(tokens::spacing::GROUP)))
        .child(field(
            "Liturgical role",
            text(role_name(content.role)),
            environment,
        ))
        .child(field("Language", text(&content.language), environment))
        .child(field("Response header", text(header), environment))
        .child(div().font_weight(FontWeight::SEMIBOLD).child("Exchanges"))
        .children(exchanges)
}

/// Asks the open database, or answers that there is none.
fn ask<T: 'static, F>(slot: &StorageSlot, ask: impl FnOnce(&Storage) -> F) -> StoreFuture<T>
where
    F: Future<Output = Result<T, StorageError>> + 'static,
{
    hot_path::note(HotPathKind::WorkerSend);
    match slot.with(ask) {
        Some(answer) => Box::pin(answer),
        None => Box::pin(async { Err(StorageError::WorkerUnavailable) }),
    }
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
