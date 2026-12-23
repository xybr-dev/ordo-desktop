//! T3.1 end-to-end acceptance test.
//!
//! Every Song Library operation goes through the public Interface, and every
//! proposed slide is rendered through the canonical template.

use domain::identity::{ArrangementId, EntityId, OccurrenceId, SectionId, SongId, Timestamp};
use domain::pagination::{
    Boundary, MAX_LYRIC_LINES, PaginationInput, ReviewBasis, SlideFit, SlideKind, ThemeMetrics,
    join_with_previous, propose, review_state, slide_body, split_after,
};
use domain::song_library::{
    ArrangementDetails, ArrangementDraft, ArrangementLyrics, OccurrenceDraft, PaginationState,
    SectionDraft, SongDraft, SongLibrary,
};
use rendering::{
    CanonicalMeasure, Fit, TargetDensity, TemplateContent, TemplateKind, Theme, canonical_metrics,
    render_template,
};

fn entity(n: u8) -> EntityId {
    EntityId::from_random_bytes([n; 16])
}

fn at(offset: i64) -> Timestamp {
    Timestamp::from_millis(1_760_000_000_000 + offset)
}

fn lyrics_of(library: &SongLibrary, id: ArrangementId) -> ArrangementLyrics {
    library.arrangement(id).expect("arrangement").lyrics()
}

fn section_state(library: &SongLibrary, id: ArrangementId, section: SectionId) -> PaginationState {
    library
        .arrangement(id)
        .expect("arrangement")
        .sections()
        .iter()
        .find(|stored| stored.id() == section)
        .expect("section")
        .pagination()
}

#[test]
fn t3_1_e2e_propose_render_adjust_approve_edit_invalidate() {
    let song = SongId::from_entity(entity(1));
    let arrangement = ArrangementId::from_entity(entity(2));
    let section = SectionId::from_entity(entity(3));
    let occurrence = OccurrenceId::from_entity(entity(4));

    let l1 = "Lanterns glow beside the harbor";
    let l2 = "Paper boats drift past the pier";
    let l3 = "Silver clouds lean over rooftops";
    let l4 = "Warm bread waits upon the table";
    let l5 = "Footsteps gather near the doorway";
    let initial_lyrics = format!("{l1}\n{l2}\n\n{l3}\n{l4}");

    let mut library = SongLibrary::new();
    library
        .create_song(song, at(0), SongDraft::titled("Lanterns Song"))
        .expect("song");
    library
        .create_arrangement(
            arrangement,
            song,
            at(10),
            ArrangementDraft {
                title: Some("Lanterns setting".to_owned()),
                languages: vec!["English".to_owned()],
                rendition_attribution: Some("Parish choir".to_owned()),
                occasions: vec!["Morning".to_owned()],
                notes: Some("Original seed text".to_owned()),
                sections: vec![SectionDraft::labeled(
                    section,
                    "Verse 1",
                    initial_lyrics.clone(),
                )],
                sequence: vec![OccurrenceDraft::new(occurrence, section)],
            },
            Vec::new(),
        )
        .expect("arrangement");
    assert_eq!(
        section_state(&library, arrangement, section),
        PaginationState::Draft
    );

    let theme = Theme::minimum();
    let metrics = canonical_metrics(SlideKind::Lyrics, &theme).expect("lyrics metrics");
    let stored = lyrics_of(&library, arrangement);
    let initial_text = stored.sections[0].lyrics.clone();
    let input = PaginationInput {
        kind: SlideKind::Lyrics,
        text: &initial_text,
        header: stored.sections[0].label.as_deref(),
        footer: None,
        metrics: &metrics,
    };
    let proposed = propose(&input, &CanonicalMeasure);
    assert_eq!(proposed.slides.len(), 2);
    for (index, slide) in proposed.slides.iter().enumerate() {
        assert_eq!(slide.fit, SlideFit::Fits { size: 90 });
        assert_eq!(
            slide.boundary,
            if index == 0 {
                Boundary::First
            } else {
                Boundary::Authored
            }
        );
        let body = slide_body(&initial_text, &slide.source);
        let content = TemplateContent {
            kind: TemplateKind::Lyrics,
            header: stored.sections[0].label.clone(),
            body,
            footer: None,
            image: None,
        };
        let (frame, _diagnostics) =
            render_template(&content, &theme, TargetDensity::SCALE_100).expect("rendered slide");
        assert_eq!(frame.pagination().fit, Fit::Fits);
        assert!(frame.body_lines().len() <= MAX_LYRIC_LINES);
    }

    let joined = join_with_previous(&initial_text, 1).expect("join second slide");
    assert_eq!(joined, format!("{l1}\n{l2}\n{l3}\n{l4}"));
    let moved_lyrics = split_after(&joined, 0, 1).expect("split after first line");
    assert_eq!(moved_lyrics, format!("{l1}\n\n{l2}\n{l3}\n{l4}"));
    let mut working = lyrics_of(&library, arrangement);
    working
        .set_section_lyrics(section, moved_lyrics.clone())
        .expect("set lyrics");
    library
        .edit_arrangement_lyrics(arrangement, working)
        .expect("save lyrics");
    assert_eq!(
        lyrics_of(&library, arrangement).sections[0].lyrics,
        moved_lyrics
    );

    let mut working = lyrics_of(&library, arrangement);
    assert_eq!(working.approve_section(section), Ok(true));
    library
        .edit_arrangement_lyrics(arrangement, working)
        .expect("save approval");
    assert_eq!(
        section_state(&library, arrangement, section),
        PaginationState::Approved
    );

    let before_rename = lyrics_of(&library, arrangement);
    let mut renamed = before_rename.clone();
    renamed
        .rename_section(section, "Opening Verse")
        .expect("rename section");
    let renamed = renamed.reviewed_against(&before_rename);
    assert_eq!(renamed.sections[0].pagination, PaginationState::Approved);
    library
        .edit_arrangement_lyrics(arrangement, renamed)
        .expect("save rename");
    assert_eq!(
        section_state(&library, arrangement, section),
        PaginationState::Approved,
        "renaming the section keeps approval"
    );

    let details = library
        .arrangement(arrangement)
        .expect("arrangement")
        .details();
    let changed_details = ArrangementDetails {
        title: Some("Lanterns for morning".to_owned()),
        rendition_attribution: Some("Parish ensemble".to_owned()),
        occasions: vec!["Evening".to_owned()],
        notes: Some("Updated notice".to_owned()),
        ..details
    };
    library
        .edit_arrangement_details(arrangement, changed_details)
        .expect("change arrangement metadata");
    assert_eq!(
        section_state(&library, arrangement, section),
        PaginationState::Approved,
        "changing metadata keeps approval"
    );

    let before_edit = lyrics_of(&library, arrangement);
    let mut edited = before_edit.clone();
    let edited_text = format!("{l1}\n{l2}\n\n{l3}\n{l4}\n\n{l5}");
    edited
        .set_section_lyrics(section, edited_text.clone())
        .expect("edit lyrics");
    let edited = edited.reviewed_against(&before_edit);
    assert_eq!(
        edited.sections[0].pagination,
        PaginationState::NeedsReview,
        "editing lyrics moves an approved section to NeedsReview"
    );
    library
        .edit_arrangement_lyrics(arrangement, edited)
        .expect("save lyrics edit");
    assert_eq!(
        section_state(&library, arrangement, section),
        PaginationState::NeedsReview
    );

    let mut working = lyrics_of(&library, arrangement);
    assert_eq!(working.approve_section(section), Ok(true));
    library
        .edit_arrangement_lyrics(arrangement, working)
        .expect("save second approval");
    assert_eq!(
        section_state(&library, arrangement, section),
        PaginationState::Approved
    );

    let approved_lyrics = lyrics_of(&library, arrangement);
    let current = &approved_lyrics.sections[0];
    let approved_metrics = canonical_metrics(SlideKind::Lyrics, &theme).expect("lyrics metrics");
    let approved_input = PaginationInput {
        kind: SlideKind::Lyrics,
        text: &current.lyrics,
        header: current.label.as_deref(),
        footer: None,
        metrics: &approved_metrics,
    };
    let basis = ReviewBasis::of(&approved_input);
    let same_input = PaginationInput {
        kind: SlideKind::Lyrics,
        text: &current.lyrics,
        header: current.label.as_deref(),
        footer: None,
        metrics: &approved_metrics,
    };
    assert_eq!(
        review_state(Some(&basis), &same_input),
        PaginationState::Approved
    );

    let raised_theme = Theme {
        safe_inset_x: 240,
        safe_inset_y: 480,
    };
    let raised_metrics =
        canonical_metrics(SlideKind::Lyrics, &raised_theme).expect("raised lyrics metrics");
    let raised_input = PaginationInput {
        kind: SlideKind::Lyrics,
        text: &current.lyrics,
        header: current.label.as_deref(),
        footer: None,
        metrics: &raised_metrics,
    };
    assert_eq!(
        review_state(Some(&basis), &raised_input),
        PaginationState::NeedsReview,
        "a raised safe area invalidates approval"
    );

    let different_ladder = ThemeMetrics::new(120, 80, vec![90, 72, 64]).expect("valid ladder");
    let ladder_input = PaginationInput {
        kind: SlideKind::Lyrics,
        text: &current.lyrics,
        header: current.label.as_deref(),
        footer: None,
        metrics: &different_ladder,
    };
    assert_eq!(
        review_state(Some(&basis), &ladder_input),
        PaginationState::NeedsReview,
        "a different size ladder invalidates approval"
    );

    let added_footer_input = PaginationInput {
        kind: SlideKind::Lyrics,
        text: &current.lyrics,
        header: current.label.as_deref(),
        footer: Some("Original notice 1"),
        metrics: &approved_metrics,
    };
    assert_eq!(
        review_state(Some(&basis), &added_footer_input),
        PaginationState::NeedsReview,
        "an added footer invalidates approval"
    );
}
