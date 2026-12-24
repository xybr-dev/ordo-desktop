//! The named operations that change what one item holds.

use crate::identity::{ArrangementId, MassItemId, MassPlanId, RevisionId};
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

/// What choosing an Arrangement does to an item's own copy of the Song.
/// Nothing is ever merged.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OnSongCopy {
    /// Refuse the change while there is a copy.
    Refuse,
    /// The operator agreed to lose the copy.
    Discard,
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
    /// Another Arrangement drops the title and credits written for the one
    /// before it.
    pub fn choose_arrangement(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        item: MassItemId,
        arrangement: Option<ArrangementId>,
        copy: OnSongCopy,
    ) -> Result<(), MassPlanError> {
        self.change_item(id, revision, item, |item| {
            let mut content = song_of(item)?;
            if content.copy().is_some() && copy == OnSongCopy::Refuse {
                return Err(MassPlanError::ChangedForThisMass(item.id()));
            }
            if item.arrangement().is_some() && item.arrangement() != arrangement {
                content.identification = Identification {
                    shown: content.identification.shown,
                    title: None,
                    credits: None,
                };
            }
            content.song = arrangement.map(|arrangement| ChosenSong {
                arrangement,
                copy: None,
            });
            item.set_content(ItemContent::Song(content))
        })
    }

    /// Gives a Song item its own copy of its Arrangement for this Mass.
    pub fn customize_song(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        item: MassItemId,
        copy: SongCopy,
    ) -> Result<(), MassPlanError> {
        self.change_item(id, revision, item, |item| {
            let mut content = song_of(item)?;
            let song = content
                .song
                .as_mut()
                .ok_or(MassPlanError::NoArrangement(item.id()))?;
            if song.copy.is_some() {
                return Err(MassPlanError::ChangedForThisMass(item.id()));
            }
            song.copy = Some(copy);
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
            content
                .song
                .as_mut()
                .and_then(|song| song.copy.as_mut())
                .ok_or(MassPlanError::NotChanged(item.id()))?
                .lyrics = lyrics;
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

    /// Replaces what a Reading holds. A changed Reading no longer needs review
    /// (Decision 259).
    pub fn set_reading(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        item: MassItemId,
        reading: ReadingContent,
    ) -> Result<(), MassPlanError> {
        self.change_item(id, revision, item, |item| {
            let ItemContent::Reading { role, .. } = item.content() else {
                return Err(MassPlanError::ContentNotAllowed(item.id()));
            };
            let role = *role;
            set_reviewed(item, ItemContent::Reading { role, reading })
        })
    }

    /// Replaces what the Responsorial Psalm holds. A changed Psalm no longer
    /// needs review (Decision 259).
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

    /// Links a response or General Presentation to an entry of its kind. The
    /// item's copy, or its content for this Mass only, is dropped. An entry the
    /// plan does not follow yet is bound to its revision in `latest`.
    pub fn link_entry(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        item: MassItemId,
        entry: LinkedEntry,
        latest: &EntryRevisions,
    ) -> Result<(), MassPlanError> {
        self.change(id, revision, |plan| {
            update_item(plan, item, |item| {
                let content = match (item.content(), entry) {
                    (ItemContent::Response { header, .. }, LinkedEntry::Response(entry)) => {
                        ItemContent::Response {
                            header: header.clone(),
                            source: EntrySource::Linked(entry),
                        }
                    }
                    (
                        ItemContent::GeneralPresentation { context, .. },
                        LinkedEntry::Presentation(entry),
                    ) => ItemContent::GeneralPresentation {
                        context: context.clone(),
                        source: EntrySource::Linked(entry),
                    },
                    _ => return Err(MassPlanError::ContentNotAllowed(item.id())),
                };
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

/// Replaces the content, and clears the review mark when it is different.
fn set_reviewed(item: &mut PlanItem, content: ItemContent) -> Result<(), MassPlanError> {
    let before = item.content().clone();
    item.set_content(content)?;
    if *item.content() != before {
        item.set_needs_review(false);
    }
    Ok(())
}
