//! History rows: the sessions and revisions of one entity in the operator's
//! words. Pure functions of the stored revisions, the current moment and the
//! local offset, so they run on a background task and test against a fixed
//! clock.

use std::collections::HashMap;

use domain::{
    identity::{RevisionId, SectionId, Timestamp},
    revisions::{HistoryEntry, RevisionKind, RevisionSummary, group_history},
    song_library::{
        ArrangementChange, ArrangementDetails, ArrangementLyrics, ArrangementState, SessionTopic,
        SongField, arrangement_change, position_label, session_topic, song_changed_fields,
    },
};
use storage::{HistoryRevision, RevisionContent};
use time::{OffsetDateTime, UtcOffset};

use super::time::{clock, session_when, when};

/// One History row: a session of edits, or a standalone event.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SessionRow {
    /// What happened, in bold: `Edited lyrics \u{b7} 3 changes`, `Created arrangement`.
    pub what: String,
    /// When: `Today \u{b7} 10:37\u{2013}10:44`.
    pub when: String,
    /// How: `Manual edit`, `Creation`, `Import \u{b7} whole-Arrangement replacement`
    /// (a Song's import reads `Import`), `Restore`.
    pub how: String,
    /// The session's revisions, newest first.
    pub revisions: Vec<RevisionRow>,
}

/// One revision inside a [`SessionRow`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RevisionRow {
    /// The revision this row opens.
    pub id: RevisionId,
    /// Its time of day: `10:44`.
    pub at: String,
    /// What it changed: `Corrected Chorus wording`.
    pub what: String,
    /// Whether this is the entity's head, which is not a revision to restore.
    pub current: bool,
    /// Whether the stored revision cannot be read, so it opens nothing.
    pub unreadable: bool,
}

/// One History entry before it has words: positions in the stored chain, which
/// is oldest first.
pub(crate) enum Group {
    Session(Vec<usize>),
    Event(usize),
}

/// What an entity's History says of its stored revisions, named by position.
pub(crate) trait Words {
    fn id(&self, at: usize) -> RevisionId;
    /// `None` when the stored time cannot be read.
    fn created_at(&self, at: usize) -> Option<Timestamp>;
    fn unreadable(&self, _at: usize) -> bool {
        false
    }
    /// What a session of edits is of, such as `lyrics`, and each revision's
    /// line.
    fn session(&self, ats: &[usize]) -> (&'static str, Vec<String>);
    /// A standalone event: its bold line, how it happened and its revision's
    /// line.
    fn event(&self, at: usize) -> (String, String, String);
}

/// The rows of `groups`, newest first, over a chain of `len` revisions.
pub(crate) fn rows_of(
    groups: Vec<Group>,
    len: usize,
    words: &dyn Words,
    now: OffsetDateTime,
    offset: UtcOffset,
) -> Vec<SessionRow> {
    let revision_row = |at: usize, what: String| RevisionRow {
        id: words.id(at),
        at: words
            .created_at(at)
            .map_or_else(|| "\u{2014}".to_owned(), |when| clock(when, offset)),
        what,
        current: at + 1 == len,
        unreadable: words.unreadable(at),
    };
    let span = |first: usize, last: usize| {
        words
            .created_at(first)
            .zip(words.created_at(last))
            .map_or_else(
                || "Time unknown".to_owned(),
                |(first, last)| session_when(first, last, now, offset),
            )
    };
    let mut rows: Vec<SessionRow> = groups
        .into_iter()
        .filter_map(|group| match group {
            Group::Session(ats) => {
                let (first, last) = (*ats.first()?, *ats.last()?);
                let (topic, lines) = words.session(&ats);
                let count = ats.len();
                let what = format!(
                    "Edited {topic} \u{b7} {count} {}",
                    if count == 1 { "change" } else { "changes" }
                );
                Some(SessionRow {
                    what,
                    when: span(first, last),
                    how: "Manual edit".to_owned(),
                    revisions: ats
                        .into_iter()
                        .zip(lines)
                        .rev()
                        .map(|(at, line)| revision_row(at, line))
                        .collect(),
                })
            }
            Group::Event(at) => {
                let (what, how, line) = words.event(at);
                Some(SessionRow {
                    what,
                    when: span(at, at),
                    how,
                    revisions: vec![revision_row(at, line)],
                })
            }
        })
        .collect();
    rows.reverse();
    rows
}

/// Every row of `history` (oldest first, as storage returns it), newest first.
pub fn rows(
    history: &[HistoryRevision],
    now: OffsetDateTime,
    offset: UtcOffset,
) -> Vec<SessionRow> {
    let by_id: HashMap<RevisionId, usize> = history
        .iter()
        .enumerate()
        .map(|(at, revision)| (revision.record.id, at))
        .collect();
    let summaries: Vec<RevisionSummary> = history
        .iter()
        .map(|revision| RevisionSummary {
            id: revision.record.id,
            entity: revision.record.entity,
            kind: revision.record.kind,
            session: revision.record.session,
            created_at: revision.record.created_at,
        })
        .collect();
    let groups = group_history(&summaries)
        .into_iter()
        .map(|entry| match entry {
            HistoryEntry::Session { revisions, .. } => Group::Session(
                revisions
                    .iter()
                    .filter_map(|summary| by_id.get(&summary.id).copied())
                    .collect(),
            ),
            HistoryEntry::Event(summary) => {
                Group::Event(by_id.get(&summary.id).copied().unwrap_or(0))
            }
        })
        .collect();
    let words = Stored {
        history,
        by_id: &by_id,
        now,
        offset,
    };
    rows_of(groups, history.len(), &words, now, offset)
}

/// The words for a Song's or an Arrangement's revisions.
struct Stored<'a> {
    history: &'a [HistoryRevision],
    by_id: &'a HashMap<RevisionId, usize>,
    now: OffsetDateTime,
    offset: UtcOffset,
}

impl Words for Stored<'_> {
    fn id(&self, at: usize) -> RevisionId {
        self.history[at].record.id
    }

    fn created_at(&self, at: usize) -> Option<Timestamp> {
        Some(self.history[at].record.created_at)
    }

    fn session(&self, ats: &[usize]) -> (&'static str, Vec<String>) {
        let described: Vec<_> = ats
            .iter()
            .map(|&at| describe(self.history, self.by_id, at))
            .collect();
        let song = matches!(
            ats.first().and_then(|&at| self.history.get(at)),
            Some(HistoryRevision {
                content: RevisionContent::Song(_),
                ..
            })
        );
        let changes: Vec<ArrangementChange> = described
            .iter()
            .filter_map(|(_, change)| change.clone())
            .collect();
        let topic = if song {
            SessionTopic::Details
        } else {
            session_topic(&changes)
        };
        let topic = match topic {
            SessionTopic::Lyrics => "lyrics",
            SessionTopic::Details => "details",
        };
        (topic, described.into_iter().map(|(what, _)| what).collect())
    }

    fn event(&self, at: usize) -> (String, String, String) {
        let (what, how, line) = event(self.history, self.by_id, at, self.now, self.offset);
        (what, how.to_owned(), line)
    }
}

/// The row of a standalone event: its bold line, its `how`, and its one
/// revision's line.
fn event(
    history: &[HistoryRevision],
    by_id: &HashMap<RevisionId, usize>,
    at: usize,
    now: OffsetDateTime,
    offset: UtcOffset,
) -> (String, &'static str, String) {
    let revision = &history[at];
    match revision.record.kind {
        RevisionKind::Creation => match &revision.content {
            RevisionContent::Arrangement(content) => (
                "Created arrangement".to_owned(),
                "Creation",
                format!("Created with {}", content.details().languages.join(", ")),
            ),
            RevisionContent::Song(content) => (
                "Created song".to_owned(),
                "Creation",
                format!("Created {}", content.draft().title),
            ),
        },
        RevisionKind::Import => (
            "Imported".to_owned(),
            match revision.content {
                RevisionContent::Arrangement(_) => "Import \u{b7} whole-Arrangement replacement",
                RevisionContent::Song(_) => "Import",
            },
            "Imported".to_owned(),
        ),
        // Only an import's Update existing Arrangement writes one (Decision 8).
        RevisionKind::Replacement => (
            "Updated from import".to_owned(),
            "Import \u{b7} whole-Arrangement replacement",
            "Replaced from an import".to_owned(),
        ),
        RevisionKind::Restoration => {
            let from = revision
                .record
                .restored_from
                .and_then(|id| by_id.get(&id))
                .map(|&from| when(history[from].record.created_at, now, offset));
            (
                "Restored a revision".to_owned(),
                "Restore",
                from.map_or_else(
                    || "Restored an earlier revision".to_owned(),
                    |when| format!("Restored the revision from {when}"),
                ),
            )
        }
        // An Edit with no session is its own row.
        RevisionKind::Edit => {
            let (what, _) = describe(history, by_id, at);
            (what.clone(), "Manual edit", what)
        }
    }
}

/// What one revision changed against its parent, in words, and the
/// Arrangement change behind it (for the session's topic).
fn describe(
    history: &[HistoryRevision],
    by_id: &HashMap<RevisionId, usize>,
    at: usize,
) -> (String, Option<ArrangementChange>) {
    let revision = &history[at];
    let parent = revision
        .record
        .parent
        .and_then(|id| by_id.get(&id))
        .map(|&parent| &history[parent]);
    match (&revision.content, parent.map(|parent| &parent.content)) {
        (RevisionContent::Arrangement(after), Some(RevisionContent::Arrangement(before))) => {
            let (before_details, before_lyrics) = (before.details(), before.lyrics());
            let (after_details, after_lyrics) = (after.details(), after.lyrics());
            let change = arrangement_change(
                &state(&before_details, &before_lyrics),
                &state(&after_details, &after_lyrics),
            );
            let what = arrangement_words(&change, &before_lyrics, &after_lyrics);
            (what, Some(change))
        }
        (RevisionContent::Song(after), Some(RevisionContent::Song(before))) => {
            let fields = song_changed_fields(&before.draft(), &after.draft());
            let what = match fields.as_slice() {
                [] => "Saved without changes".to_owned(),
                [field] => format!("Edited {}", field_words(*field)),
                _ => "Edited details".to_owned(),
            };
            (what, None)
        }
        _ => (
            "Several changes".to_owned(),
            Some(ArrangementChange::Several),
        ),
    }
}

fn state<'a>(
    details: &'a ArrangementDetails,
    lyrics: &'a ArrangementLyrics,
) -> ArrangementState<'a> {
    ArrangementState { details, lyrics }
}

fn field_words(field: SongField) -> &'static str {
    match field {
        SongField::Title => "title",
        SongField::Aliases => "alternate titles",
        SongField::Attribution => "attribution",
        SongField::Provenance => "provenance",
        SongField::RightsNotes => "rights notes",
        SongField::Moments => "liturgical moments",
        SongField::Occasions => "occasions",
    }
}

/// A section's name in whichever side has it.
fn name_of(id: SectionId, first: &ArrangementLyrics, second: &ArrangementLyrics) -> String {
    [first, second]
        .into_iter()
        .find_map(|lyrics| lyrics.sections.iter().find(|section| section.id == id))
        .and_then(|section| section.label.clone())
        .unwrap_or_else(|| "Unnamed section".to_owned())
}

/// The one line for one change (the WP2 table).
fn arrangement_words(
    change: &ArrangementChange,
    before: &ArrangementLyrics,
    after: &ArrangementLyrics,
) -> String {
    match change {
        ArrangementChange::Details => "Edited details".to_owned(),
        ArrangementChange::Wording { section } => {
            format!("Corrected {} wording", name_of(*section, after, before))
        }
        ArrangementChange::SlideBoundary { .. } => "Adjusted a slide boundary".to_owned(),
        ArrangementChange::SectionAdded { section } => {
            format!("Added {}", name_of(*section, after, before))
        }
        ArrangementChange::SectionRemoved { section } => {
            format!("Removed {}", name_of(*section, before, after))
        }
        ArrangementChange::SectionRenamed { section } => {
            format!("Renamed {}", name_of(*section, after, before))
        }
        ArrangementChange::SectionsReordered => "Reordered sections".to_owned(),
        ArrangementChange::Repeated { section, at_end } => {
            let name = name_of(*section, after, before);
            if *at_end {
                format!("Repeated {name} at the end")
            } else {
                format!("Repeated {name}")
            }
        }
        ArrangementChange::OccurrenceAdded { section, position } => format!(
            "Added {} at {}",
            name_of(*section, after, before),
            position_label(*position)
        ),
        ArrangementChange::OccurrenceMoved { section, to } => format!(
            "Moved {} to {}",
            name_of(*section, after, before),
            position_label(*to)
        ),
        ArrangementChange::OccurrenceRemoved { section, position } => format!(
            "Removed {} {} from the Sequence",
            position_label(*position),
            name_of(*section, before, after)
        ),
        ArrangementChange::Several => "Several changes".to_owned(),
        ArrangementChange::Unchanged => "Saved without changes".to_owned(),
    }
}
