//! T3.1 end-to-end acceptance test.
//!
//! Every Song Library operation goes through the public Interface, and every
//! proposed slide is rendered through the canonical template.

use std::fs;
use std::path::PathBuf;

use domain::identity::{ArrangementId, EntityId, OccurrenceId, SectionId, SongId, Timestamp};
use domain::pagination::{
    Boundary, FitProblem, MAX_LYRIC_LINES, Pagination, PaginationInput, ReviewBasis, SlideFit,
    SlideKind, ThemeMetrics, check, join_with_previous, propose, review_state, slide_body, slides,
    split_after,
};
use domain::song_library::{
    ArrangementDetails, ArrangementDraft, ArrangementLyrics, OccurrenceDraft, PaginationState,
    SectionDraft, SongDraft, SongLibrary,
};
use rendering::{
    CanonicalMeasure, Fit, ResolvedTheme, ShapedLine, TargetDensity, TemplateContent, TemplateKind,
    canonical_metrics, render_template,
};
use serde_json::Value;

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

    let theme = ResolvedTheme::default();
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
    let proposed = propose(&input, &CanonicalMeasure::new(&theme));
    assert_eq!(proposed.slides.len(), 2);
    for (index, slide) in proposed.slides.iter().enumerate() {
        assert_eq!(slide.fit, SlideFit::Fits { size: 96 });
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

    let raised_theme = ResolvedTheme::default().with_safe_insets(240, 480);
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

#[derive(Clone, Debug)]
struct ExpectedSlide {
    text: String,
    boundary: String,
    fit: SlideFit,
}

#[derive(Clone, Debug)]
struct Fixture {
    name: String,
    kind: SlideKind,
    header: Option<String>,
    footer: Option<String>,
    safe_inset: (u32, u32),
    text: String,
    propose: Vec<ExpectedSlide>,
}

fn pagination_fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fixtures/pagination")
}

fn fixture_text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("fixture field {key:?} must be a string"))
        .to_owned()
}

fn optional_fixture_text(value: &Value, key: &str) -> Option<String> {
    match value.get(key) {
        Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        _ => panic!("fixture field {key:?} must be a string or null"),
    }
}

fn fixture_u32(value: &Value, field: &str) -> u32 {
    let number = value
        .as_u64()
        .unwrap_or_else(|| panic!("field {field} must be an unsigned integer"));
    u32::try_from(number).unwrap_or_else(|_| panic!("field {field} does not fit in u32"))
}

fn parse_expected_problem(problem: &Value) -> FitProblem {
    let kind = problem
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("problem kind must be a string"));
    match kind {
        "TooManyLines" => FitProblem::TooManyLines {
            lines: usize::try_from(fixture_u32(
                problem.get("lines").expect("TooManyLines has lines"),
                "lines",
            ))
            .expect("lines fit usize"),
        },
        "ExceedsSafeArea" => {
            let axis = match problem.get("axis").and_then(Value::as_str) {
                Some("Height") => domain::pagination::Axis::Height,
                Some("Width") => domain::pagination::Axis::Width,
                other => panic!("unexpected ExceedsSafeArea axis {other:?}"),
            };
            FitProblem::ExceedsSafeArea {
                axis,
                content: fixture_u32(
                    problem.get("content").expect("ExceedsSafeArea has content"),
                    "content",
                ),
                available: fixture_u32(
                    problem
                        .get("available")
                        .expect("ExceedsSafeArea has available"),
                    "available",
                ),
            }
        }
        "BrokenWord" => FitProblem::BrokenWord {
            word: problem
                .get("word")
                .and_then(Value::as_str)
                .expect("BrokenWord has word")
                .to_owned(),
        },
        "NotMeasured" => FitProblem::NotMeasured {
            reason: problem
                .get("reason")
                .and_then(Value::as_str)
                .expect("NotMeasured has reason")
                .to_owned(),
        },
        other => panic!("unknown problem kind {other:?}"),
    }
}

fn parse_expected_slide(slide: &Value) -> ExpectedSlide {
    let fit = match slide.get("size") {
        Some(Value::Number(number)) => {
            let size = u32::try_from(number.as_u64().expect("size is an unsigned integer"))
                .expect("size fits u32");
            SlideFit::Fits { size }
        }
        Some(Value::Null) => {
            let problems = slide
                .get("problems")
                .and_then(Value::as_array)
                .expect("non-fitting slide has problems");
            SlideFit::DoesNotFit(problems.iter().map(parse_expected_problem).collect())
        }
        other => panic!("slide size must be a number or null, got {other:?}"),
    };
    ExpectedSlide {
        text: fixture_text(slide, "text"),
        boundary: fixture_text(slide, "boundary"),
        fit,
    }
}

fn parse_slide_kind(kind: &str) -> SlideKind {
    match kind {
        "Lyrics" => SlideKind::Lyrics,
        "Response" => SlideKind::Response,
        "ReadingPassage" => SlideKind::ReadingPassage,
        "Psalm" => SlideKind::Psalm,
        "GeneralText" => SlideKind::GeneralText,
        other => panic!("unknown slide kind {other:?}"),
    }
}

fn template_kind(kind: SlideKind) -> TemplateKind {
    match kind {
        SlideKind::Lyrics => TemplateKind::Lyrics,
        SlideKind::Response => TemplateKind::Response,
        SlideKind::ReadingPassage => TemplateKind::ReadingPassage,
        SlideKind::Psalm => TemplateKind::Psalm,
        SlideKind::GeneralText => TemplateKind::GeneralText,
    }
}

fn parse_fixture(value: &Value) -> Fixture {
    let name = fixture_text(value, "name");
    let kind = parse_slide_kind(&fixture_text(value, "kind"));
    let inset = value
        .get("safe_inset")
        .and_then(Value::as_array)
        .expect("safe_inset is an array");
    assert_eq!(inset.len(), 2, "{name}: safe_inset holds x and y");
    let propose = value
        .get("propose")
        .and_then(Value::as_array)
        .expect("propose is an array")
        .iter()
        .map(parse_expected_slide)
        .collect();
    Fixture {
        name,
        kind,
        header: optional_fixture_text(value, "header"),
        footer: optional_fixture_text(value, "footer"),
        safe_inset: (
            fixture_u32(&inset[0], "safe_inset[0]"),
            fixture_u32(&inset[1], "safe_inset[1]"),
        ),
        text: fixture_text(value, "text"),
        propose,
    }
}

fn pagination_fixtures() -> Vec<Fixture> {
    let mut paths: Vec<PathBuf> = fs::read_dir(pagination_fixtures_dir())
        .expect("the pagination fixture directory exists")
        .map(|entry| entry.expect("a fixture directory entry").path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "the corpus has pagination fixtures");
    paths
        .iter()
        .map(|path| {
            let bytes = fs::read(path)
                .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
            let value: Value = serde_json::from_slice(&bytes)
                .unwrap_or_else(|error| panic!("{} is not valid JSON: {error}", path.display()));
            let fixture = parse_fixture(&value);
            let stem = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .expect("a UTF-8 fixture file name");
            assert_eq!(
                fixture.name,
                stem,
                "{} must name its fixture",
                path.display()
            );
            fixture
        })
        .collect()
}

fn boundary_name(boundary: Boundary) -> &'static str {
    match boundary {
        Boundary::First => "First",
        Boundary::Authored => "Authored",
        Boundary::Proposed => "Proposed",
    }
}

fn apply_proposed_boundaries(text: &str, pagination: &Pagination) -> String {
    let mut applied = String::new();
    for (index, slide) in pagination.slides.iter().enumerate() {
        if index > 0 {
            applied.push_str("\n\n");
        }
        applied.push_str(
            text.get(slide.source.range.clone())
                .expect("slide range lies inside the authored text"),
        );
    }
    applied
}

fn move_one_boundary(text: &str) -> Option<String> {
    let generated = slides(text);
    if generated.len() >= 2 {
        return join_with_previous(text, 1);
    }
    let first = generated.first()?;
    if first.lines.len() >= 2 {
        split_after(text, 0, 1)
    } else {
        None
    }
}

fn without_whitespace(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

fn rendered_zone_text(lines: &[ShapedLine]) -> String {
    lines.iter().map(|line| line.text.as_str()).collect()
}

fn assert_review_basis(fixture: &Fixture, input: &PaginationInput<'_>) {
    let basis = ReviewBasis::of(input);
    assert_eq!(
        review_state(Some(&basis), input),
        PaginationState::Approved,
        "{}: the same input keeps approval",
        fixture.name
    );

    let edited_text = format!("{}\n\nAdditional edit line", fixture.text);
    let edited_input = PaginationInput {
        text: &edited_text,
        ..*input
    };
    assert_eq!(
        review_state(Some(&basis), &edited_input),
        PaginationState::NeedsReview,
        "{}: a text edit needs review",
        fixture.name
    );

    let raised_theme = ResolvedTheme::default()
        .with_safe_insets(fixture.safe_inset.0 + 1, fixture.safe_inset.1 + 1);
    let raised_metrics = canonical_metrics(fixture.kind, &raised_theme)
        .unwrap_or_else(|error| panic!("{}: invalid raised theme: {error}", fixture.name));
    let raised_input = PaginationInput {
        metrics: &raised_metrics,
        ..*input
    };
    assert_eq!(
        review_state(Some(&basis), &raised_input),
        PaginationState::NeedsReview,
        "{}: a raised safe area needs review",
        fixture.name
    );

    let changed_footer = match fixture.footer {
        Some(_) => None,
        None => Some("Added footer".to_owned()),
    };
    let footer_input = PaginationInput {
        footer: changed_footer.as_deref(),
        ..*input
    };
    assert_eq!(
        review_state(Some(&basis), &footer_input),
        PaginationState::NeedsReview,
        "{}: {} footer needs review",
        fixture.name,
        if fixture.footer.is_some() {
            "removing the"
        } else {
            "adding a"
        }
    );
}

#[test]
fn t3_1_e2e_covers_every_fixture() {
    let mut moved_boundaries = 0usize;
    for (fixture_index, fixture) in pagination_fixtures().iter().enumerate() {
        let theme =
            ResolvedTheme::default().with_safe_insets(fixture.safe_inset.0, fixture.safe_inset.1);
        let metrics = canonical_metrics(fixture.kind, &theme)
            .unwrap_or_else(|error| panic!("{}: invalid theme: {error}", fixture.name));
        let input = PaginationInput {
            kind: fixture.kind,
            text: &fixture.text,
            header: fixture.header.as_deref(),
            footer: fixture.footer.as_deref(),
            metrics: &metrics,
        };
        assert_review_basis(fixture, &input);
        let proposed = propose(&input, &CanonicalMeasure::new(&theme));
        assert_eq!(
            proposed.slides.len(),
            fixture.propose.len(),
            "{}: proposed slide count",
            fixture.name
        );
        for (slide, expected) in proposed.slides.iter().zip(&fixture.propose) {
            let text = slide_body(&fixture.text, &slide.source);
            assert_eq!(text, expected.text, "{}: proposed slide text", fixture.name);
            assert_eq!(
                boundary_name(slide.boundary),
                expected.boundary,
                "{}: proposed slide boundary",
                fixture.name
            );
            assert_eq!(
                slide.fit, expected.fit,
                "{}: proposed slide fit for {text:?}",
                fixture.name
            );
        }

        let applied_text = apply_proposed_boundaries(&fixture.text, &proposed);
        let applied_input = PaginationInput {
            kind: fixture.kind,
            text: &applied_text,
            header: fixture.header.as_deref(),
            footer: fixture.footer.as_deref(),
            metrics: &metrics,
        };
        let checked = check(&applied_input, &CanonicalMeasure::new(&theme));
        let checked_texts: Vec<String> = checked
            .slides
            .iter()
            .map(|slide| slide_body(&applied_text, &slide.source))
            .collect();
        let proposed_texts: Vec<String> = proposed
            .slides
            .iter()
            .map(|slide| slide_body(&fixture.text, &slide.source))
            .collect();
        assert_eq!(
            checked_texts, proposed_texts,
            "{}: applied check slide texts",
            fixture.name
        );
        let checked_fits: Vec<&SlideFit> = checked.slides.iter().map(|slide| &slide.fit).collect();
        let proposed_fits: Vec<&SlideFit> =
            proposed.slides.iter().map(|slide| &slide.fit).collect();
        assert_eq!(
            checked_fits, proposed_fits,
            "{}: applied check slide fits",
            fixture.name
        );

        for (slide, expected) in proposed.slides.iter().zip(&fixture.propose) {
            let body = slide_body(&fixture.text, &slide.source);
            let content = TemplateContent {
                kind: template_kind(fixture.kind),
                header: fixture.header.clone(),
                body: body.clone(),
                footer: fixture.footer.clone(),
                image: None,
            };
            let (frame, _) = render_template(&content, &theme, TargetDensity::SCALE_100)
                .unwrap_or_else(|error| panic!("{}: render {body:?}: {error}", fixture.name));
            assert_eq!(
                without_whitespace(&rendered_zone_text(frame.body_lines())),
                without_whitespace(&body),
                "{}: rendered body for {body:?} holds every authored word",
                fixture.name
            );
            assert_eq!(
                without_whitespace(&rendered_zone_text(frame.header_lines())),
                without_whitespace(&fixture.header.as_deref().unwrap_or("").to_uppercase()),
                "{}: rendered header for {body:?} holds every authored word in capitals",
                fixture.name
            );
            assert_eq!(
                without_whitespace(&rendered_zone_text(frame.footer_lines())),
                without_whitespace(fixture.footer.as_deref().unwrap_or("")),
                "{}: rendered footer for {body:?} holds every authored word",
                fixture.name
            );
            if let SlideFit::Fits { size } = expected.fit {
                assert_eq!(
                    frame.pagination().fit,
                    Fit::Fits,
                    "{}: fitting slide {body:?} renders as Fits",
                    fixture.name
                );
                assert!(
                    !frame.body_lines().is_empty(),
                    "{}: fitting slide {body:?} has rendered body lines",
                    fixture.name
                );
                for line in frame.body_lines() {
                    assert_eq!(
                        line.size, size,
                        "{}: slide {body:?} rendered line {:?} at {} instead of {size}",
                        fixture.name, line.text, line.size
                    );
                }
            }
        }

        let mut working_text = applied_text.clone();
        if let Some(moved) = move_one_boundary(&applied_text) {
            assert_ne!(
                moved, applied_text,
                "{}: boundary move changes text",
                fixture.name
            );
            working_text = moved;
            moved_boundaries += 1;
        } else {
            assert!(
                fixture.text.lines().count() < 2,
                "{}: fixture has two or more lines but no boundary moved",
                fixture.name
            );
        }

        let song = SongId::from_entity(entity(1));
        let arrangement = ArrangementId::from_entity(entity(2));
        let section = SectionId::from_entity(entity(3));
        let occurrence = OccurrenceId::from_entity(entity(4));
        let mut library = SongLibrary::new();
        library
            .create_song(
                song,
                at(0),
                SongDraft::titled(format!("Fixture {}", fixture_index)),
            )
            .expect("song");
        library
            .create_arrangement(
                arrangement,
                song,
                at(10),
                ArrangementDraft {
                    title: Some(fixture.name.clone()),
                    languages: vec!["English".to_owned()],
                    rendition_attribution: Some("Test choir".to_owned()),
                    occasions: vec!["Morning".to_owned()],
                    notes: Some("Fixture seed".to_owned()),
                    sections: vec![SectionDraft::labeled(
                        section,
                        "Verse 1",
                        fixture.text.clone(),
                    )],
                    sequence: vec![OccurrenceDraft::new(occurrence, section)],
                },
                Vec::new(),
            )
            .expect("arrangement");
        let mut working = lyrics_of(&library, arrangement);
        working
            .set_section_lyrics(section, working_text.clone())
            .expect("set lyrics");
        library
            .edit_arrangement_lyrics(arrangement, working)
            .expect("save through the library");
        assert_eq!(
            lyrics_of(&library, arrangement).sections[0].lyrics,
            working_text,
            "{}: saved lyrics match the applied boundaries",
            fixture.name
        );
        assert_eq!(
            section_state(&library, arrangement, section),
            PaginationState::Draft,
            "{}: saved lyrics are Draft before approval",
            fixture.name
        );

        let mut working = lyrics_of(&library, arrangement);
        assert_eq!(
            working.approve_section(section),
            Ok(true),
            "{}: approve section",
            fixture.name
        );
        library
            .edit_arrangement_lyrics(arrangement, working)
            .expect("save approval");
        assert_eq!(
            section_state(&library, arrangement, section),
            PaginationState::Approved,
            "{}: approved",
            fixture.name
        );

        let before_rename = lyrics_of(&library, arrangement);
        let mut renamed = before_rename.clone();
        renamed
            .rename_section(section, "Renamed Verse")
            .expect("rename section");
        let renamed = renamed.reviewed_against(&before_rename);
        assert_eq!(
            renamed.sections[0].pagination,
            PaginationState::Approved,
            "{}: rename keeps approval",
            fixture.name
        );
        library
            .edit_arrangement_lyrics(arrangement, renamed)
            .expect("save rename");
        assert_eq!(
            section_state(&library, arrangement, section),
            PaginationState::Approved,
            "{}: saved rename keeps approval",
            fixture.name
        );

        let details = library
            .arrangement(arrangement)
            .expect("arrangement")
            .details();
        let changed_details = ArrangementDetails {
            title: Some(format!("Renamed {}", fixture.name)),
            rendition_attribution: Some("Renamed ensemble".to_owned()),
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
            "{}: metadata changes keep approval",
            fixture.name
        );

        let before_edit = lyrics_of(&library, arrangement);
        let mut edited = before_edit.clone();
        let edited_text = format!("{}\n\nAdditional edit line", working_text);
        edited
            .set_section_lyrics(section, edited_text)
            .expect("edit lyrics");
        let edited = edited.reviewed_against(&before_edit);
        assert_eq!(
            edited.sections[0].pagination,
            PaginationState::NeedsReview,
            "{}: a lyric edit needs review",
            fixture.name
        );
        library
            .edit_arrangement_lyrics(arrangement, edited)
            .expect("save lyric edit");
        assert_eq!(
            section_state(&library, arrangement, section),
            PaginationState::NeedsReview,
            "{}: saved lyric edit needs review",
            fixture.name
        );
    }
    assert!(
        moved_boundaries > 0,
        "the corpus moved at least one boundary"
    );
}
