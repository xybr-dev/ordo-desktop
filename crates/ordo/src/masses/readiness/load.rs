//! Reading what readiness is worked out from.
//!
//! A record that is damaged is listed as unreadable, so that the domain gives
//! it a finding. A busy or closed store fails the whole read, which is made
//! again: nothing is called missing only because it could not be asked for.

use std::{
    collections::{BTreeMap, BTreeSet},
    future::Future,
    pin::Pin,
};

use domain::{
    identity::{
        ArrangementId, GeneralPresentationId, ManagedAssetId, MassPlanId, ResponseEntryId,
        RevisionId, ThemeId,
    },
    mass_planning::{
        ChosenSong, HydrateCelebration, HydratePlan, HydrateTemplate, ItemContent, LibraryContent,
        LibrarySong, LibrarySource, LinkedEntry, Loaded, MassPlans, MassTemplates, ThemeState,
    },
    reusable_content::{PresentationContent, ResponseContent},
    song_library::{ArrangementLyrics, OccurrenceDraft, SectionDraft},
    themes::{Theme, ordo_black},
};
use storage::{ArrangementRecord, AssetReport, MassPlanningList, StorageError, ThemeList};

use super::super::shared::ask;
use crate::{songs::StorageSlot, themes::runtime::StoreFuture};

/// Why the records could not be read.
pub(crate) struct Failure {
    pub(super) message: String,
    /// Trying again may succeed.
    pub(super) passing: bool,
}

impl From<StorageError> for Failure {
    fn from(error: StorageError) -> Self {
        Self {
            message: error.to_string(),
            passing: passing(&error),
        }
    }
}

/// The records of one read, as storage gives them.
pub(crate) type Loading = Pin<Box<dyn Future<Output = Result<Records, Failure>>>>;

/// Where readiness reads from. Asking must not block.
pub(crate) trait ReadinessSource {
    fn load(&self) -> Loading;
    /// The stored bytes of a picture.
    fn picture(&self, asset: ManagedAssetId) -> StoreFuture<Vec<u8>>;
    /// Checks every stored file.
    fn verify(&self) -> StoreFuture<AssetReport>;
}

impl ReadinessSource for StorageSlot {
    fn load(&self) -> Loading {
        Box::pin(read(self.clone()))
    }

    fn picture(&self, asset: ManagedAssetId) -> StoreFuture<Vec<u8>> {
        ask(self, move |storage| storage.read_asset(asset))
    }

    fn verify(&self) -> StoreFuture<AssetReport> {
        ask(self, |storage| storage.verify_assets())
    }
}

/// What a Song item takes from the Library.
pub(super) struct Song {
    title: String,
    credits: Option<String>,
    lyrics: ArrangementLyrics,
}

/// What was read, before the rules are applied to it.
pub(crate) struct Records {
    pub(super) planning: MassPlanningList,
    pub(super) templates: MassTemplates,
    pub(super) damaged_templates: bool,
    pub(super) themes: ThemeList,
    songs: BTreeMap<ArrangementId, Loaded<Song>>,
    responses: BTreeMap<(ResponseEntryId, RevisionId), Loaded<ResponseContent>>,
    presentations: BTreeMap<(GeneralPresentationId, RevisionId), Loaded<PresentationContent>>,
    archived: BTreeSet<LibrarySource>,
}

/// Whether the error says nothing about the record asked for. A database error
/// may be a passing fault of the disk.
pub(in crate::masses) fn passing(error: &StorageError) -> bool {
    matches!(
        error,
        StorageError::Busy
            | StorageError::NotReady
            | StorageError::WorkerUnavailable
            | StorageError::WorkerPanicked(_)
            | StorageError::Sqlite(_)
    )
}

/// One record that a plan names: `None` when the Parish does not have it.
fn found<T>(read: Result<T, StorageError>) -> Result<Option<Loaded<T>>, Failure> {
    match read {
        Ok(record) => Ok(Some(Loaded::Found(record))),
        Err(StorageError::NotFound { .. }) => Ok(None),
        Err(error) if passing(&error) => Err(error.into()),
        Err(error) => {
            eprintln!("readiness found a record it cannot read: {error}");
            Ok(Some(Loaded::Unreadable))
        }
    }
}

/// An Arrangement with its Song's title, and whether either is archived.
async fn read_song(slot: &StorageSlot, id: ArrangementId) -> Result<(Song, bool), StorageError> {
    let record: ArrangementRecord = ask(slot, move |storage| storage.arrangement(id)).await?;
    let of = record.song;
    let song = ask(slot, move |storage| storage.song(of)).await?;
    let archived = record.archived_at.is_some() || song.archived_at.is_some();
    let lyrics = ArrangementLyrics {
        sections: record
            .sections
            .into_iter()
            .map(|section| SectionDraft {
                id: section.id,
                label: section.label,
                lyrics: section.lyrics,
            })
            .collect(),
        sequence: record
            .sequence
            .iter()
            .map(|occurrence| OccurrenceDraft::new(occurrence.id, occurrence.section))
            .collect(),
    };
    let song = Song {
        title: song.title,
        credits: record.rendition_attribution.or(song.original_attribution),
        lyrics,
    };
    Ok((song, archived))
}

async fn read(slot: StorageSlot) -> Result<Records, Failure> {
    if !slot.is_open() {
        return Err(StorageError::NotReady.into());
    }
    let planning = ask(&slot, |storage| storage.mass_planning()).await?;
    let listed = ask(&slot, |storage| storage.mass_templates()).await?;
    let reserved = ask(&slot, |storage| storage.mass_template_identities()).await?;
    let stored = listed
        .templates
        .iter()
        .map(|record| HydrateTemplate::from(&record.template))
        .collect();
    let templates = MassTemplates::hydrate(stored, reserved).map_err(|error| Failure {
        message: error.to_string(),
        passing: false,
    })?;
    let themes = ask(&slot, |storage| storage.themes()).await?;
    let responses_list = ask(&slot, |storage| storage.response_entries()).await?;
    let presentations_list = ask(&slot, |storage| storage.general_presentations()).await?;

    let mut archived = BTreeSet::new();
    for record in &responses_list.entries {
        if record.archived_at.is_some() {
            let entry = LinkedEntry::Response(record.entry.id());
            archived.insert(LibrarySource::Entry(entry));
        }
    }
    for record in &presentations_list.entries {
        if record.archived_at.is_some() {
            let entry = LinkedEntry::Presentation(record.entry.id());
            archived.insert(LibrarySource::Entry(entry));
        }
    }
    for damaged in responses_list.damaged.iter().filter(|d| d.is_archived) {
        let entry = LinkedEntry::Response(damaged.id);
        archived.insert(LibrarySource::Entry(entry));
    }
    for damaged in presentations_list.damaged.iter().filter(|d| d.is_archived) {
        let entry = LinkedEntry::Presentation(damaged.id);
        archived.insert(LibrarySource::Entry(entry));
    }

    let mut arrangements = BTreeSet::new();
    let mut bound = BTreeSet::new();
    for record in &planning.plans.plans {
        bound.extend(
            record
                .plan
                .bindings()
                .iter()
                .map(|(&entry, &at)| (entry, at)),
        );
        for section in record.plan.sections().sections() {
            for item in section.items() {
                if let ItemContent::Song(content) = item.content() {
                    arrangements.extend(content.song.as_ref().and_then(ChosenSong::arrangement));
                }
            }
        }
    }

    let mut songs = BTreeMap::new();
    for id in arrangements {
        match found(read_song(&slot, id).await)? {
            Some(Loaded::Found((song, is_archived))) => {
                if is_archived {
                    archived.insert(LibrarySource::Arrangement(id));
                }
                songs.insert(id, Loaded::Found(song));
            }
            Some(Loaded::Unreadable) => {
                songs.insert(id, Loaded::Unreadable);
            }
            None => {}
        }
    }

    let mut responses = BTreeMap::new();
    let mut presentations = BTreeMap::new();
    for (entry, at) in bound {
        match entry {
            LinkedEntry::Response(id) => {
                let read = ask(&slot, move |storage| storage.response_entry_revision(at)).await;
                let read = read.map(|(_, revision)| revision.content.content);
                if let Some(content) = found(read)? {
                    responses.insert((id, at), content);
                }
            }
            LinkedEntry::Presentation(id) => {
                let read = ask(&slot, move |storage| {
                    storage.general_presentation_revision(at)
                })
                .await;
                let read = read.map(|(_, revision)| revision.content.content);
                if let Some(content) = found(read)? {
                    presentations.insert((id, at), content);
                }
            }
        }
    }

    Ok(Records {
        planning,
        templates,
        damaged_templates: !listed.damaged.is_empty(),
        themes,
        songs,
        responses,
        presentations,
        archived,
    })
}

/// Everything one answer is worked out from, at one moment.
pub(in crate::masses) struct Snapshot {
    pub(in crate::masses) plans: MassPlans,
    /// Plans that are stored but cannot be read.
    pub(super) damaged: BTreeSet<MassPlanId>,
    pub(super) templates: MassTemplates,
    pub(super) damaged_templates: bool,
    songs: BTreeMap<ArrangementId, Loaded<Song>>,
    responses: BTreeMap<(ResponseEntryId, RevisionId), Loaded<ResponseContent>>,
    presentations: BTreeMap<(GeneralPresentationId, RevisionId), Loaded<PresentationContent>>,
    pub(super) archived: BTreeSet<LibrarySource>,
    themes: BTreeMap<ThemeId, Theme>,
    /// What the Parish has of each Theme. One that is not listed is missing.
    pub(super) states: BTreeMap<ThemeId, ThemeState>,
    pub(in crate::masses) parish_default: ThemeId,
    /// Ordo Black, which is also drawn for a Theme that cannot be.
    black: Theme,
}

impl Snapshot {
    pub(super) fn build(records: Records) -> Result<Self, Failure> {
        let list = records.planning;
        let plans = MassPlans::hydrate(
            list.celebrations
                .celebrations
                .iter()
                .map(|record| HydrateCelebration::from(&record.celebration))
                .collect(),
            list.plans
                .plans
                .iter()
                .map(|record| HydratePlan::from(&record.plan))
                .collect(),
            list.plans.reserved,
        )
        .map_err(|error| Failure {
            message: error.to_string(),
            passing: false,
        })?;
        let black = ordo_black();
        let mut parish_default = black.id();
        let mut themes = BTreeMap::new();
        let mut states = BTreeMap::new();
        for record in records.themes.themes {
            let id = record.theme.id();
            if record.is_parish_default {
                parish_default = id;
            }
            let state = match record.archived_at {
                Some(_) => ThemeState::Archived,
                None => ThemeState::Available,
            };
            states.insert(id, state);
            themes.insert(id, record.theme);
        }
        for damaged in records.themes.damaged {
            if damaged.is_parish_default {
                parish_default = damaged.id;
            }
            states.insert(damaged.id, ThemeState::Unreadable);
        }
        Ok(Self {
            plans,
            damaged: list.plans.damaged.iter().map(|plan| plan.id).collect(),
            templates: records.templates,
            damaged_templates: records.damaged_templates,
            songs: records.songs,
            responses: records.responses,
            presentations: records.presentations,
            archived: records.archived,
            themes,
            states,
            parish_default,
            black,
        })
    }

    /// Every plan there is an answer for, the damaged ones included.
    pub(super) fn plan_ids(&self) -> impl Iterator<Item = MassPlanId> + '_ {
        let readable = self.plans.plans().map(|plan| plan.id());
        readable.chain(self.damaged.iter().copied())
    }

    /// The Theme that is drawn where `id` is named.
    pub(in crate::masses) fn drawn_theme(&self, id: ThemeId) -> &Theme {
        self.themes.get(&id).unwrap_or(&self.black)
    }

    /// The stored Themes a Mass can be given: readable and not archived.
    pub(in crate::masses) fn offered_themes(&self) -> impl Iterator<Item = &Theme> {
        let offered = move |theme: &&Theme| self.theme_state(theme.id()) == ThemeState::Available;
        self.themes.values().filter(offered)
    }

    /// What the Parish has of a Theme.
    pub(in crate::masses) fn theme_state(&self, id: ThemeId) -> ThemeState {
        self.states.get(&id).copied().unwrap_or(ThemeState::Missing)
    }

    pub(in crate::masses) fn library(&self) -> LibraryContent<'_> {
        LibraryContent {
            arrangements: self
                .songs
                .iter()
                .map(|(&id, song)| {
                    let song = match song {
                        Loaded::Found(song) => Loaded::Found(LibrarySong {
                            title: &song.title,
                            credits: song.credits.as_deref(),
                            lyrics: &song.lyrics,
                        }),
                        Loaded::Unreadable => Loaded::Unreadable,
                    };
                    (id, song)
                })
                .collect(),
            responses: borrowed(&self.responses),
            presentations: borrowed(&self.presentations),
        }
    }
}

fn borrowed<K: Copy + Ord, C>(listed: &BTreeMap<K, Loaded<C>>) -> BTreeMap<K, Loaded<&C>> {
    listed
        .iter()
        .map(|(&key, content)| {
            let content = match content {
                Loaded::Found(content) => Loaded::Found(content),
                Loaded::Unreadable => Loaded::Unreadable,
            };
            (key, content)
        })
        .collect()
}
