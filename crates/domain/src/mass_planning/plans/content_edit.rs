//! The named operations that change what one item holds.

use std::collections::BTreeMap;

use crate::identity::{
    ArrangementId, ExchangeId, MassItemId, MassPlanId, PsalmVerseId, RevisionId,
};
use crate::mass_planning::items::{
    ChosenSong, EntrySource, Identification, ItemContent, PlanItem, PsalmContent, ReadingContent,
    SequenceCue, SongContent, SongCopy,
};
use crate::mass_planning::plans::edit::update_item;
use crate::mass_planning::plans::error::MassPlanError;
use crate::mass_planning::plans::library::MassPlans;
use crate::mass_planning::plans::links::{EntryRevisions, LinkedEntry, LocalContent, bind};
use crate::private_text::PrivateText;
use crate::song_library::ArrangementLyrics;

/// What choosing an Arrangement or a Library entry does to an item's own copy
/// or its content for this Mass only. Nothing is ever merged.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OnLocalContent {
    /// Refuse the change while there is any.
    Refuse,
    /// The operator agreed to lose it.
    Discard,
}

/// An Arrangement as the operator was shown it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ShownArrangement {
    /// The Arrangement.
    pub arrangement: ArrangementId,
    /// The revision the lyrics were read from.
    pub revision: RevisionId,
    /// Its sections and Sequence at that revision.
    pub lyrics: ArrangementLyrics,
}

impl MassPlans {
    /// Renames an item. This is the label of a Hold or Blackout.
    pub fn set_item_title(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        item: MassItemId,
        title: PrivateText,
    ) -> Result<(), MassPlanError> {
        self.change_item(id, revision, item, |item| item.set_title(title))
    }

    /// Chooses the Song of an item, or none. Choosing the same Arrangement
    /// again returns a changed item to the Library's version.
    ///
    /// Another Song drops the title and credits written for the one before it.
    pub fn choose_arrangement(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        item: MassItemId,
        arrangement: Option<ArrangementId>,
        local: OnLocalContent,
    ) -> Result<(), MassPlanError> {
        self.change_item(id, revision, item, |item| {
            let mut content = song_of(item)?;
            if content.lyrics().is_some() && local == OnLocalContent::Refuse {
                return Err(MassPlanError::ChangedForThisMass(item.id()));
            }
            let next = arrangement.map(ChosenSong::library);
            let before = content.song.as_ref();
            if before.is_some_and(|song| {
                song.arrangement().is_none() || song.arrangement() != arrangement
            }) {
                content.identification = Identification {
                    shown: content.identification.shown,
                    title: None,
                    credits: None,
                };
            }
            content.song = next;
            item.set_content(ItemContent::Song(content))
        })
    }

    /// Gives a Song item its own copy of the Arrangement it shows, for this
    /// Mass. `shown` is what the operator starts from.
    pub fn customize_song(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        item: MassItemId,
        shown: ShownArrangement,
    ) -> Result<(), MassPlanError> {
        self.change_item(id, revision, item, |item| {
            let mut content = song_of(item)?;
            let Some(ChosenSong::Library { arrangement, copy }) = &mut content.song else {
                return Err(MassPlanError::NoArrangement(item.id()));
            };
            if copy.is_some() {
                return Err(MassPlanError::ChangedForThisMass(item.id()));
            }
            if *arrangement != shown.arrangement {
                return Err(MassPlanError::StaleContent(item.id()));
            }
            *copy = Some(SongCopy {
                base: shown.revision,
                lyrics: shown.lyrics,
            });
            item.set_content(ItemContent::Song(content))
        })
    }

    /// Replaces the sections and Sequence of an item's own copy. The
    /// Arrangement is not touched.
    pub fn edit_song_copy(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        item: MassItemId,
        lyrics: ArrangementLyrics,
    ) -> Result<(), MassPlanError> {
        self.change_item(id, revision, item, |item| {
            let mut content = song_of(item)?;
            let Some(ChosenSong::Library {
                copy: Some(copy), ..
            }) = &mut content.song
            else {
                return Err(MassPlanError::NotChanged(item.id()));
            };
            copy.lyrics = lyrics;
            item.set_content(ItemContent::Song(content))
        })
    }

    /// Writes or replaces the lyrics of a Song for this Mass only. Its title
    /// and credits are those of the identification Cue. An item with an
    /// Arrangement is refused; it is customized instead.
    pub fn set_own_lyrics(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        item: MassItemId,
        lyrics: ArrangementLyrics,
    ) -> Result<(), MassPlanError> {
        self.change_item(id, revision, item, |item| {
            let mut content = song_of(item)?;
            if item.arrangement().is_some() {
                return Err(MassPlanError::LinksEntry(item.id()));
            }
            content.song = Some(ChosenSong::Own(lyrics));
            item.set_content(ItemContent::Song(content))
        })
    }

    /// Changes the identification Cue of a Song item.
    pub fn set_identification(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        item: MassItemId,
        identification: Identification,
    ) -> Result<(), MassPlanError> {
        self.change_item(id, revision, item, |item| {
            let mut content = song_of(item)?;
            content.identification = identification;
            item.set_content(ItemContent::Song(content))
        })
    }

    /// Replaces what a Reading holds. A Reading whose words changed no longer
    /// needs review (Decision 259).
    pub fn set_reading(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        item: MassItemId,
        reading: ReadingContent,
    ) -> Result<(), MassPlanError> {
        self.change_item(id, revision, item, |item| {
            let ItemContent::Reading {
                role,
                own_exchanges,
                reading: before,
            } = item.content()
            else {
                return Err(MassPlanError::ContentNotAllowed(item.id()));
            };
            let content = ItemContent::Reading {
                role: *role,
                own_exchanges: *own_exchanges || before.exchanges != reading.exchanges,
                reading,
            };
            set_reviewed(item, content)
        })
    }

    /// Replaces what the Responsorial Psalm holds. A Psalm whose words changed
    /// no longer needs review (Decision 259).
    pub fn set_psalm(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        item: MassItemId,
        psalm: PsalmContent,
    ) -> Result<(), MassPlanError> {
        self.change_item(id, revision, item, |item| {
            let ItemContent::Psalm { header, .. } = item.content() else {
                return Err(MassPlanError::ContentNotAllowed(item.id()));
            };
            let header = header.clone();
            set_reviewed(item, ItemContent::Psalm { header, psalm })
        })
    }

    /// Replaces the Cues of a Custom sequence.
    pub fn set_sequence(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        item: MassItemId,
        cues: Vec<SequenceCue>,
    ) -> Result<(), MassPlanError> {
        self.change_item(id, revision, item, |item| {
            item.set_content(ItemContent::CustomSequence(cues))
        })
    }

    /// Changes how a General Presentation is delivered.
    pub fn set_delivery_context(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        item: MassItemId,
        context: Option<PrivateText>,
    ) -> Result<(), MassPlanError> {
        self.change_item(id, revision, item, |item| {
            let ItemContent::GeneralPresentation { source, .. } = item.content() else {
                return Err(MassPlanError::ContentNotAllowed(item.id()));
            };
            let source = source.clone();
            item.set_content(ItemContent::GeneralPresentation { context, source })
        })
    }

    /// Links a response or General Presentation to an entry of its kind. An
    /// entry the plan does not follow yet is bound to its revision in `latest`.
    pub fn link_entry(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        item: MassItemId,
        entry: LinkedEntry,
        local: OnLocalContent,
        latest: &EntryRevisions,
    ) -> Result<(), MassPlanError> {
        self.change(id, revision, |plan| {
            update_item(plan, item, |item| {
                let (content, held) = match (item.content(), entry) {
                    (
                        ItemContent::Response {
                            header,
                            chosen,
                            source,
                        },
                        LinkedEntry::Response(entry),
                    ) => {
                        let content = ItemContent::Response {
                            header: header.clone(),
                            chosen: *chosen || source.entry() != Some(entry),
                            source: EntrySource::Linked(entry),
                        };
                        (content, source.content().is_some())
                    }
                    (
                        ItemContent::GeneralPresentation { context, source },
                        LinkedEntry::Presentation(entry),
                    ) => {
                        let content = ItemContent::GeneralPresentation {
                            context: context.clone(),
                            source: EntrySource::Linked(entry),
                        };
                        (content, source.content().is_some())
                    }
                    _ => return Err(MassPlanError::ContentNotAllowed(item.id())),
                };
                if held && local == OnLocalContent::Refuse {
                    return Err(MassPlanError::ChangedForThisMass(item.id()));
                }
                item.set_content(content)
            })?;
            plan.bindings = bind(&plan.bindings, &plan.sections, latest)?;
            Ok(())
        })
    }

    /// Writes the content of an item that links no entry, for this Mass only.
    pub fn set_own_content(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        item: MassItemId,
        content: LocalContent,
    ) -> Result<(), MassPlanError> {
        self.change_item(id, revision, item, |item| {
            if item.linked_entry().is_some() {
                return Err(MassPlanError::LinksEntry(item.id()));
            }
            let content = match (item.content(), content) {
                (ItemContent::Response { header, .. }, LocalContent::Response(content)) => {
                    ItemContent::Response {
                        header: header.clone(),
                        chosen: false,
                        source: EntrySource::Own(content),
                    }
                }
                (
                    ItemContent::GeneralPresentation { context, .. },
                    LocalContent::Presentation(content),
                ) => ItemContent::GeneralPresentation {
                    context: context.clone(),
                    source: EntrySource::Own(content),
                },
                _ => return Err(MassPlanError::ContentNotAllowed(item.id())),
            };
            item.set_content(content)
        })
    }
}

fn song_of(item: &PlanItem) -> Result<SongContent, MassPlanError> {
    match item.content() {
        ItemContent::Song(content) => Ok(content.clone()),
        _ => Err(MassPlanError::ContentNotAllowed(item.id())),
    }
}

/// Replaces the content, and clears the review mark when its words differ.
fn set_reviewed(item: &mut PlanItem, content: ItemContent) -> Result<(), MassPlanError> {
    let before = item.content().clone();
    item.set_content(content)?;
    if words(item.content()) != words(&before) {
        item.set_needs_review(false);
    }
    Ok(())
}

/// Where the words of a Reading or Psalm stand.
#[derive(Eq, Ord, PartialEq, PartialOrd)]
enum Place {
    Title,
    Reference,
    Acclamation,
    Passage,
    Refrain,
    Prompt(ExchangeId),
    Response(ExchangeId),
    Verse(PsalmVerseId),
}

/// What a Reading or Psalm says, however it is shown and in whatever order.
/// A blank says nothing.
fn words(content: &ItemContent) -> BTreeMap<Place, &str> {
    let mut said: Vec<(Place, Option<&str>)> = Vec::new();
    match content {
        ItemContent::Reading { reading, .. } => {
            let acclamation = reading.acclamation.as_ref();
            said.extend([
                (Place::Title, reading.title.as_deref()),
                (Place::Reference, reading.reference.as_deref()),
                (
                    Place::Acclamation,
                    acclamation.map(|said| said.text.as_str()),
                ),
                (
                    Place::Passage,
                    reading.text.as_ref().map(PrivateText::for_operator),
                ),
            ]);
            for exchange in reading.exchanges.iter() {
                let prompt = exchange.prompt.as_ref();
                let prompt = prompt.map(|prompt| prompt.text.for_operator());
                said.push((Place::Prompt(exchange.id), prompt));
                said.push((
                    Place::Response(exchange.id),
                    Some(exchange.response.text.as_str()),
                ));
            }
        }
        ItemContent::Psalm { psalm, .. } => {
            said.push((Place::Reference, psalm.reference.as_deref()));
            said.push((Place::Refrain, psalm.refrain.as_deref()));
            let verses = psalm.verses.iter();
            said.extend(
                verses.map(|verse| (Place::Verse(verse.id), Some(verse.text.for_operator()))),
            );
        }
        _ => {}
    }
    said.into_iter()
        .filter_map(|(place, text)| Some((place, text.filter(|text| !text.trim().is_empty())?)))
        .collect()
}
