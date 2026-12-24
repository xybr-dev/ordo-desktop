//! T2.9a History classification and comparison acceptance tests.
//!
//! The tests call the pure domain rules directly: `arrangement_change`,
//! `session_topic`, `song_changed_fields` and `compare_arrangements`.

use domain::identity::{ChoirId, EntityId, OccurrenceId, SectionId};
use domain::song_library::{
    ArrangementChange, ArrangementDetails, ArrangementLyrics, ArrangementState, LineMark,
    OccurrenceDraft, SectionDraft, SessionTopic, SongDraft, SongField, arrangement_change,
    compare_arrangements, session_topic, song_changed_fields,
};

fn entity(n: u8) -> EntityId {
    EntityId::from_random_bytes([n; 16])
}

fn section_id(n: u8) -> SectionId {
    SectionId::from_entity(entity(n))
}

fn occurrence_id(n: u8) -> OccurrenceId {
    OccurrenceId::from_entity(entity(n))
}

fn choir_id(n: u8) -> ChoirId {
    ChoirId::from_entity(entity(n))
}

fn details() -> ArrangementDetails {
    ArrangementDetails {
        title: Some("Cebuano".to_owned()),
        languages: vec!["Cebuano".to_owned()],
        choirs: vec![choir_id(20)],
        rendition_attribution: Some("Youth".to_owned()),
        occasions: vec!["Ordinary Time".to_owned()],
        notes: Some("Hymnal".to_owned()),
    }
}

fn section(id: u8, text: &str) -> SectionDraft {
    SectionDraft {
        id: section_id(id),
        label: Some(format!("Section {id}")),
        lyrics: text.to_owned(),
    }
}

/// Sections from `(id, text)` and occurrences from `(id, section)`.
fn lyrics(sections: Vec<SectionDraft>, sequence: Vec<(u8, u8)>) -> ArrangementLyrics {
    ArrangementLyrics {
        sections,
        sequence: sequence
            .into_iter()
            .map(|(occurrence, section)| {
                OccurrenceDraft::new(occurrence_id(occurrence), section_id(section))
            })
            .collect(),
    }
}

fn state<'a>(
    details: &'a ArrangementDetails,
    lyrics: &'a ArrangementLyrics,
) -> ArrangementState<'a> {
    ArrangementState { details, lyrics }
}

#[test]
fn ac1_a_blank_line_only_change_is_a_slide_boundary() {
    let details = details();
    let before_lyrics = lyrics(vec![section(1, "Una\nIkaduha")], vec![(1, 1)]);
    let after_lyrics = lyrics(vec![section(1, "Una\n\nIkaduha")], vec![(1, 1)]);

    assert_eq!(
        arrangement_change(
            &state(&details, &before_lyrics),
            &state(&details, &after_lyrics),
        ),
        ArrangementChange::SlideBoundary {
            section: section_id(1)
        }
    );
}

#[test]
fn ac1_one_sections_words_is_wording() {
    let details = details();
    let before_lyrics = lyrics(
        vec![section(1, "Una"), section(2, "Koro")],
        vec![(1, 1), (2, 2)],
    );
    let after_lyrics = lyrics(
        vec![section(1, "Una kaayo"), section(2, "Koro")],
        vec![(1, 1), (2, 2)],
    );

    assert_eq!(
        arrangement_change(
            &state(&details, &before_lyrics),
            &state(&details, &after_lyrics),
        ),
        ArrangementChange::Wording {
            section: section_id(1)
        }
    );
}

#[test]
fn ac1_an_appended_repeat_is_repeated_at_the_end() {
    let details = details();
    let before_lyrics = lyrics(
        vec![section(1, "Una"), section(2, "Koro")],
        vec![(1, 1), (2, 2)],
    );
    let after_lyrics = lyrics(
        vec![section(1, "Una"), section(2, "Koro")],
        vec![(1, 1), (2, 2), (3, 2)],
    );

    assert_eq!(
        arrangement_change(
            &state(&details, &before_lyrics),
            &state(&details, &after_lyrics),
        ),
        ArrangementChange::Repeated {
            section: section_id(2),
            at_end: true,
        }
    );
}

#[test]
fn ac1_a_session_of_details_only_is_a_details_session() {
    assert_eq!(
        session_topic(&[ArrangementChange::Details, ArrangementChange::Details]),
        SessionTopic::Details
    );
    assert_eq!(
        session_topic(&[
            ArrangementChange::Details,
            ArrangementChange::Wording {
                section: section_id(1)
            },
        ]),
        SessionTopic::Lyrics
    );
    assert_eq!(session_topic(&[]), SessionTopic::Lyrics);

    // A real details-only revision is a Details change.
    let before_details = details();
    let mut after_details = before_details.clone();
    after_details.title = Some("English".to_owned());
    let content = lyrics(vec![section(1, "Una")], vec![(1, 1)]);
    let change = arrangement_change(
        &state(&before_details, &content),
        &state(&after_details, &content),
    );
    assert_eq!(change, ArrangementChange::Details);
    assert_eq!(session_topic(&[change]), SessionTopic::Details);
}

#[test]
fn ac2_compare_marks_changed_lines_by_position_within_a_section() {
    let details = details();
    let this_lyrics = lyrics(vec![section(1, "one\ntwo\n\nthree")], vec![(1, 1)]);
    let other_lyrics = lyrics(vec![section(1, "one\nTWO\n\nthree")], vec![(1, 1)]);

    let comparison = compare_arrangements(
        &state(&details, &this_lyrics),
        &state(&details, &other_lyrics),
    );
    let marks = &comparison.sections[0];
    assert_eq!(marks.section, section_id(1));
    assert_eq!(
        marks.lines,
        vec![
            LineMark::Same,
            LineMark::Changed,
            LineMark::Same,
            LineMark::Same
        ]
    );

    // A slide break the other side does not have at that position is marked.
    let no_break = lyrics(vec![section(1, "one\ntwo\nthree")], vec![(1, 1)]);
    let comparison =
        compare_arrangements(&state(&details, &this_lyrics), &state(&details, &no_break));
    assert_eq!(
        comparison.sections[0].lines,
        vec![
            LineMark::Same,
            LineMark::Same,
            LineMark::SlideBreak,
            LineMark::Same
        ]
    );

    // A section the other side no longer has is wholly Changed.
    let gone = lyrics(Vec::new(), Vec::new());
    let comparison = compare_arrangements(&state(&details, &this_lyrics), &state(&details, &gone));
    assert_eq!(
        comparison.sections[0].lines,
        vec![
            LineMark::Changed,
            LineMark::Changed,
            LineMark::Changed,
            LineMark::Changed
        ]
    );
}

#[test]
fn ac2_compare_marks_sequence_positions_whose_section_differs() {
    let details = details();
    let this_lyrics = lyrics(
        vec![section(1, "Una"), section(2, "Koro"), section(3, "Ending")],
        vec![(1, 1), (2, 2)],
    );
    let other_lyrics = lyrics(
        vec![section(1, "Una"), section(2, "Koro"), section(3, "Ending")],
        vec![(1, 1), (3, 3), (4, 1)],
    );

    assert_eq!(
        compare_arrangements(
            &state(&details, &this_lyrics),
            &state(&details, &other_lyrics),
        )
        .sequence,
        vec![false, true]
    );
    // Each side is marked against the other: the other side's third position
    // has no counterpart here, so it differs too.
    assert_eq!(
        compare_arrangements(
            &state(&details, &other_lyrics),
            &state(&details, &this_lyrics),
        )
        .sequence,
        vec![false, true, true]
    );
}

#[test]
fn ac2_overview_marks_each_differing_field() {
    let before_details = details();
    let after_details = ArrangementDetails {
        title: Some("English".to_owned()),
        languages: vec!["English".to_owned()],
        choirs: vec![choir_id(21)],
        rendition_attribution: Some("Adult".to_owned()),
        occasions: vec!["Advent".to_owned()],
        notes: None,
    };
    let content = lyrics(vec![section(1, "Una\n\nIkaduha")], vec![(1, 1)]);

    let comparison = compare_arrangements(
        &state(&before_details, &content),
        &state(&after_details, &content),
    );
    assert_eq!(
        comparison.overview,
        domain::song_library::OverviewMarks {
            languages: true,
            choirs: true,
            sections: false,
            sequence: false,
            title: true,
            attribution: true,
            occasions: true,
            notes: true,
        }
    );

    // A differing section count and a longer Sequence mark those rows too.
    let longer = lyrics(
        vec![section(1, "Una\n\nIkaduha"), section(2, "Koro")],
        vec![(1, 1), (2, 2)],
    );
    let comparison = compare_arrangements(
        &state(&before_details, &content),
        &state(&before_details, &longer),
    );
    assert!(comparison.overview.sections);
    assert!(comparison.overview.sequence);
    assert!(!comparison.overview.title);
}

#[test]
fn ac2_song_comparison_lists_the_changed_fields() {
    let before = SongDraft::titled("Pagdayeg");
    let after = SongDraft {
        title: "Bag-ong Pagdayeg".to_owned(),
        aliases: vec!["Praise".to_owned()],
        original_attribution: Some("Traditional".to_owned()),
        provenance: Some("Hymnal".to_owned()),
        rights_notes: Some("Public domain".to_owned()),
        liturgical_moments: vec!["Communion".to_owned()],
        occasions: vec!["Ordinary Time".to_owned()],
    };

    assert_eq!(
        song_changed_fields(&before, &after),
        vec![
            SongField::Title,
            SongField::Aliases,
            SongField::Attribution,
            SongField::Provenance,
            SongField::RightsNotes,
            SongField::Moments,
            SongField::Occasions,
        ]
    );
    assert_eq!(song_changed_fields(&before, &before), Vec::new());

    // Moments are a set: reordering them changes nothing.
    let mut reordered = after.clone();
    reordered.liturgical_moments = vec!["Entrance".to_owned(), "Communion".to_owned()];
    let mut other = reordered.clone();
    other.liturgical_moments.reverse();
    assert_eq!(song_changed_fields(&reordered, &other), Vec::new());
}

#[test]
fn an_edit_is_one_wording_change() {
    let details = details();
    let before = lyrics(vec![section(1, "Una")], vec![(1, 1)]);
    let after = lyrics(vec![section(1, "Una!")], vec![(1, 1)]);
    assert_eq!(
        arrangement_change(&state(&details, &before), &state(&details, &after)),
        ArrangementChange::Wording {
            section: section_id(1)
        }
    );
}

#[test]
fn structure_and_sequence_changes_each_get_one_kind() {
    let details = details();
    let base = lyrics(
        vec![section(1, "Una"), section(2, "Koro")],
        vec![(1, 1), (2, 2)],
    );
    let classify = |after: &ArrangementLyrics| {
        arrangement_change(&state(&details, &base), &state(&details, after))
    };

    let added = lyrics(
        vec![section(1, "Una"), section(2, "Koro"), section(3, "Wakas")],
        vec![(1, 1), (2, 2), (3, 3)],
    );
    assert_eq!(
        classify(&added),
        ArrangementChange::SectionAdded {
            section: section_id(3)
        }
    );
    let removed = lyrics(vec![section(1, "Una")], vec![(1, 1)]);
    assert_eq!(
        classify(&removed),
        ArrangementChange::SectionRemoved {
            section: section_id(2)
        }
    );
    let mut renamed = base.clone();
    renamed.sections[1].label = Some("Refrain".to_owned());
    assert_eq!(
        classify(&renamed),
        ArrangementChange::SectionRenamed {
            section: section_id(2)
        }
    );
    let mut reordered = base.clone();
    reordered.sections.reverse();
    assert_eq!(classify(&reordered), ArrangementChange::SectionsReordered);

    let mut new_section = base.clone();
    new_section.sections.push(section(3, "Wakas"));
    let mut placed = new_section.clone();
    placed
        .sequence
        .insert(1, OccurrenceDraft::new(occurrence_id(9), section_id(3)));
    assert_eq!(
        arrangement_change(&state(&details, &new_section), &state(&details, &placed),),
        ArrangementChange::OccurrenceAdded {
            section: section_id(3),
            position: 1
        }
    );
    let mut middle = base.clone();
    middle
        .sequence
        .insert(1, OccurrenceDraft::new(occurrence_id(9), section_id(1)));
    assert_eq!(
        classify(&middle),
        ArrangementChange::Repeated {
            section: section_id(1),
            at_end: false
        }
    );
    let mut moved = base.clone();
    moved.sequence.reverse();
    // An adjacent swap reads as the occurrence that moved toward the start.
    assert_eq!(
        classify(&moved),
        ArrangementChange::OccurrenceMoved {
            section: section_id(2),
            to: 0
        }
    );
    let mut shorter = base.clone();
    shorter.sequence.remove(1);
    assert_eq!(
        classify(&shorter),
        ArrangementChange::OccurrenceRemoved {
            section: section_id(2),
            position: 1
        }
    );
    // Details beside lyrics is several.
    let mut other_details = details.clone();
    other_details.notes = Some("Other".to_owned());
    assert_eq!(
        arrangement_change(&state(&details, &base), &state(&other_details, &added),),
        ArrangementChange::Several
    );
    assert_eq!(
        arrangement_change(&state(&details, &base), &state(&other_details, &base),),
        ArrangementChange::Details
    );
}

#[test]
fn undo_of_a_wording_edit_is_one_wording_change() {
    let details = details();
    let edited = lyrics(vec![section(1, "Una!")], vec![(1, 1)]);
    let undone = lyrics(vec![section(1, "Una")], vec![(1, 1)]);
    assert_eq!(
        arrangement_change(&state(&details, &edited), &state(&details, &undone)),
        ArrangementChange::Wording {
            section: section_id(1)
        }
    );
}

#[test]
fn undo_of_a_section_removal_is_section_added() {
    let details = details();
    let removed = lyrics(vec![section(1, "Una")], vec![(1, 1)]);
    let undone = lyrics(
        vec![section(1, "Una"), section(2, "Koro")],
        vec![(1, 1), (2, 2)],
    );
    assert_eq!(
        arrangement_change(&state(&details, &removed), &state(&details, &undone)),
        ArrangementChange::SectionAdded {
            section: section_id(2)
        }
    );
}

#[test]
fn a_trailing_newline_alone_is_not_a_slide_boundary() {
    let details = details();
    let before = lyrics(vec![section(1, "Una\nIkaduha")], vec![(1, 1)]);
    let after = lyrics(vec![section(1, "Una\nIkaduha\n")], vec![(1, 1)]);
    assert_eq!(
        arrangement_change(&state(&details, &before), &state(&details, &after)),
        ArrangementChange::Unchanged
    );
}

#[test]
fn adjacent_swaps_name_the_occurrence_that_moved_toward_the_start() {
    let details = details();
    let base = lyrics(
        vec![section(1, "Una"), section(2, "Koro"), section(3, "Wakas")],
        vec![(1, 1), (2, 2), (3, 3)],
    );
    let classify = |sequence: Vec<(u8, u8)>| {
        let after = lyrics(base.sections.clone(), sequence);
        arrangement_change(&state(&details, &base), &state(&details, &after))
    };
    // Move up of the second occurrence, and of the third.
    assert_eq!(
        classify(vec![(2, 2), (1, 1), (3, 3)]),
        ArrangementChange::OccurrenceMoved {
            section: section_id(2),
            to: 0
        }
    );
    assert_eq!(
        classify(vec![(1, 1), (3, 3), (2, 2)]),
        ArrangementChange::OccurrenceMoved {
            section: section_id(3),
            to: 1
        }
    );
    // A longer move down is still the one that travelled furthest.
    assert_eq!(
        classify(vec![(2, 2), (3, 3), (1, 1)]),
        ArrangementChange::OccurrenceMoved {
            section: section_id(1),
            to: 2
        }
    );
}

#[test]
fn session_topic_of_no_changes_is_lyrics() {
    assert_eq!(session_topic(&[]), SessionTopic::Lyrics);
    assert_eq!(
        session_topic(&[ArrangementChange::Details, ArrangementChange::Unchanged]),
        SessionTopic::Details
    );
}
