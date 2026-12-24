//! The stored form of what one Mass item holds.
//!
//! Part of the plan document of `plan_content`, whose searched keys apply here:
//! a Song names its Arrangement as `"arrangement":"…"` whether or not it has a
//! copy, and a linked response or General Presentation keeps `entry` as its
//! first key.

use domain::identity::RevisionId;
use domain::mass_planning::{
    ChosenSong, EntrySource, Identification, ItemContent, PsalmContent, ReadingContent,
    ReadingExchanges, SequenceCue, SongContent, SongCopy,
};
use domain::private_text::PrivateText;
use domain::song_library::{ArrangementLyrics, OccurrenceDraft, SectionDraft};
use serde::{Deserialize, Serialize};

use crate::mass_templates::content::{ReadingName, reading_name, reading_role};
use crate::reusable_content::presentation_content::{self, Shown, shown, shown_of};
use crate::reusable_content::response_content::{
    self, Header, StoredExchange, StoredPrompt, StoredResponse, exchange_of, exchanges, header,
    header_of, prompt, prompt_of, response, response_of,
};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Content {
    Song {
        moment: Option<String>,
        arrangement: Option<String>,
        identification: StoredIdentification,
        copy: Option<StoredCopy>,
    },
    Reading {
        role: Option<ReadingName>,
        title: Option<String>,
        reference: Option<String>,
        text: Option<String>,
        projected: bool,
        acclamation: Option<StoredResponse>,
        opening: Vec<StoredExchange>,
        closing: Vec<StoredExchange>,
    },
    Psalm {
        header: Header,
        reference: Option<String>,
        refrain: Option<String>,
        verses: Vec<String>,
        projected: bool,
    },
    ResponsePrayer {
        entry: Option<String>,
        header: Header,
        local: Option<Local<response_content::Body>>,
    },
    GeneralPresentation {
        entry: Option<String>,
        context: Option<String>,
        local: Option<Local<presentation_content::Body>>,
    },
    Hold,
    Blackout,
    CustomSequence(Vec<StoredCue>),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct StoredIdentification {
    shown: bool,
    title: Option<String>,
    credits: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct StoredCopy {
    base: String,
    sections: Vec<StoredSection>,
    sequence: Vec<StoredOccurrence>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredSection {
    id: String,
    label: Option<String>,
    lyrics: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredOccurrence {
    id: String,
    section: String,
}

/// Content the item holds itself. It has a base exactly when an entry is
/// linked.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Local<B> {
    base: Option<String>,
    content: B,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum StoredCue {
    Response {
        header: Header,
        response: StoredResponse,
    },
    Slide(Shown),
    Prompt(StoredPrompt),
    Wait {
        label: Option<String>,
    },
    Hold {
        label: Option<String>,
    },
    Blackout {
        label: Option<String>,
    },
}

/// The words of a private text, for the store.
fn words(text: &PrivateText) -> String {
    text.for_operator().to_owned()
}

fn maybe_words(text: &Option<PrivateText>) -> Option<String> {
    text.as_ref().map(words)
}

pub(super) fn content_of(content: &ItemContent) -> Content {
    match content {
        ItemContent::Song(song) => Content::Song {
            moment: song.moment.clone(),
            arrangement: song.song.as_ref().map(|song| song.arrangement.to_string()),
            identification: StoredIdentification {
                shown: song.identification.shown,
                title: song.identification.title.clone(),
                credits: song.identification.credits.clone(),
            },
            copy: song
                .song
                .as_ref()
                .and_then(|song| song.copy.as_ref())
                .map(copy_of),
        },
        ItemContent::Reading { role, reading } => Content::Reading {
            role: role.map(reading_name),
            title: reading.title.clone(),
            reference: reading.reference.clone(),
            text: maybe_words(&reading.text),
            projected: reading.projected,
            acclamation: reading.acclamation.as_ref().map(response_of),
            opening: reading.exchanges.opening.iter().map(exchange_of).collect(),
            closing: reading.exchanges.closing.iter().map(exchange_of).collect(),
        },
        ItemContent::Psalm { header, psalm } => Content::Psalm {
            header: header_of(header),
            reference: psalm.reference.clone(),
            refrain: psalm.refrain.clone(),
            verses: psalm.verses.iter().map(words).collect(),
            projected: psalm.projected,
        },
        ItemContent::Response { header, source } => Content::ResponsePrayer {
            entry: source.entry().map(|entry| entry.to_string()),
            header: header_of(header),
            local: local_of(source, response_content::body_of),
        },
        ItemContent::GeneralPresentation { context, source } => Content::GeneralPresentation {
            entry: source.entry().map(|entry| entry.to_string()),
            context: maybe_words(context),
            local: local_of(source, presentation_content::body_of),
        },
        ItemContent::Hold => Content::Hold,
        ItemContent::Blackout => Content::Blackout,
        ItemContent::CustomSequence(cues) => {
            Content::CustomSequence(cues.iter().map(cue_of).collect())
        }
    }
}

/// The content of an item, or `None` when it is damaged. The domain's own rules
/// are the caller's to check.
pub(super) fn content(stored: Content) -> Option<ItemContent> {
    Some(match stored {
        Content::Song {
            moment,
            arrangement,
            identification,
            copy,
        } => ItemContent::Song(SongContent {
            moment,
            identification: Identification {
                shown: identification.shown,
                title: identification.title,
                credits: identification.credits,
            },
            song: match (arrangement, copy) {
                (Some(arrangement), stored) => Some(ChosenSong {
                    arrangement: arrangement.parse().ok()?,
                    copy: match stored {
                        Some(stored) => Some(copy_from(stored)?),
                        None => None,
                    },
                }),
                (None, None) => None,
                (None, Some(_)) => return None,
            },
        }),
        Content::Reading {
            role,
            title,
            reference,
            text,
            projected,
            acclamation,
            opening,
            closing,
        } => ItemContent::Reading {
            role: role.map(reading_role),
            reading: ReadingContent {
                title,
                reference,
                text: text.map(PrivateText::from),
                projected,
                acclamation: acclamation.map(response),
                exchanges: ReadingExchanges {
                    opening: exchanges(opening)?,
                    closing: exchanges(closing)?,
                },
            },
        },
        Content::Psalm {
            header: choice,
            reference,
            refrain,
            verses,
            projected,
        } => ItemContent::Psalm {
            header: header(choice),
            psalm: PsalmContent {
                reference,
                refrain,
                verses: verses.into_iter().map(PrivateText::from).collect(),
                projected,
            },
        },
        Content::ResponsePrayer {
            entry,
            header: choice,
            local,
        } => ItemContent::Response {
            header: header(choice),
            source: source(entry, local, response_content::content_of)?,
        },
        Content::GeneralPresentation {
            entry,
            context,
            local,
        } => ItemContent::GeneralPresentation {
            context: context.map(PrivateText::from),
            source: source(entry, local, presentation_content::content_of)?,
        },
        Content::Hold => ItemContent::Hold,
        Content::Blackout => ItemContent::Blackout,
        Content::CustomSequence(cues) => {
            ItemContent::CustomSequence(cues.into_iter().map(cue).collect::<Option<_>>()?)
        }
    })
}

fn copy_of(copy: &SongCopy) -> StoredCopy {
    StoredCopy {
        base: copy.base.to_string(),
        sections: copy
            .lyrics
            .sections
            .iter()
            .map(|section| StoredSection {
                id: section.id.to_string(),
                label: section.label.clone(),
                lyrics: section.lyrics.clone(),
            })
            .collect(),
        sequence: copy
            .lyrics
            .sequence
            .iter()
            .map(|occurrence| StoredOccurrence {
                id: occurrence.id.to_string(),
                section: occurrence.section.to_string(),
            })
            .collect(),
    }
}

fn copy_from(stored: StoredCopy) -> Option<SongCopy> {
    let section = |section: StoredSection| {
        Some(SectionDraft {
            id: section.id.parse().ok()?,
            label: section.label,
            lyrics: section.lyrics,
        })
    };
    let occurrence = |occurrence: StoredOccurrence| {
        Some(OccurrenceDraft::new(
            occurrence.id.parse().ok()?,
            occurrence.section.parse().ok()?,
        ))
    };
    Some(SongCopy {
        base: stored.base.parse().ok()?,
        lyrics: ArrangementLyrics {
            sections: stored
                .sections
                .into_iter()
                .map(section)
                .collect::<Option<_>>()?,
            sequence: stored
                .sequence
                .into_iter()
                .map(occurrence)
                .collect::<Option<_>>()?,
        },
    })
}

fn local_of<E, C, B>(source: &EntrySource<E, C>, body_of: fn(&C) -> B) -> Option<Local<B>> {
    match source {
        EntrySource::Unset | EntrySource::Linked(_) => None,
        EntrySource::Changed { base, content, .. } => Some(Local {
            base: Some(base.to_string()),
            content: body_of(content),
        }),
        EntrySource::Own(content) => Some(Local {
            base: None,
            content: body_of(content),
        }),
    }
}

fn source<E: std::str::FromStr, C, B>(
    entry: Option<String>,
    local: Option<Local<B>>,
    content_of: fn(B) -> Option<C>,
) -> Option<EntrySource<E, C>> {
    let entry = match entry {
        Some(entry) => Some(entry.parse().ok()?),
        None => None,
    };
    Some(match (entry, local) {
        (None, None) => EntrySource::Unset,
        (Some(entry), None) => EntrySource::Linked(entry),
        (
            Some(entry),
            Some(Local {
                base: Some(base),
                content,
            }),
        ) => EntrySource::Changed {
            entry,
            base: base.parse::<RevisionId>().ok()?,
            content: content_of(content)?,
        },
        (
            None,
            Some(Local {
                base: None,
                content,
            }),
        ) => EntrySource::Own(content_of(content)?),
        _ => return None,
    })
}

fn cue_of(cue: &SequenceCue) -> StoredCue {
    match cue {
        SequenceCue::Response { header, response } => StoredCue::Response {
            header: header_of(header),
            response: response_of(response),
        },
        SequenceCue::Slide(slide) => StoredCue::Slide(shown_of(slide)),
        SequenceCue::Prompt(prompt) => StoredCue::Prompt(prompt_of(prompt)),
        SequenceCue::Wait { label } => StoredCue::Wait {
            label: maybe_words(label),
        },
        SequenceCue::Hold { label } => StoredCue::Hold {
            label: maybe_words(label),
        },
        SequenceCue::Blackout { label } => StoredCue::Blackout {
            label: maybe_words(label),
        },
    }
}

fn cue(stored: StoredCue) -> Option<SequenceCue> {
    Some(match stored {
        StoredCue::Response {
            header: choice,
            response: said,
        } => SequenceCue::Response {
            header: header(choice),
            response: response(said),
        },
        StoredCue::Slide(slide) => SequenceCue::Slide(shown(slide)?),
        StoredCue::Prompt(said) => SequenceCue::Prompt(prompt(said)),
        StoredCue::Wait { label } => SequenceCue::Wait {
            label: label.map(PrivateText::from),
        },
        StoredCue::Hold { label } => SequenceCue::Hold {
            label: label.map(PrivateText::from),
        },
        StoredCue::Blackout { label } => SequenceCue::Blackout {
            label: label.map(PrivateText::from),
        },
    })
}
