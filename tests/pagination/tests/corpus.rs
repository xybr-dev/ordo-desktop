//! T3.1 WP3 pagination corpus.
//!
//! Every fixture pins proposed and checked slides through the public domain
//! Interface and the real canonical measurer. A mismatch prints the actual
//! result as JSON; tests never write fixture files.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use domain::pagination::{
    Boundary, FitProblem, MAX_LYRIC_LINES, MeasureRequest, PaginatedSlide, Pagination,
    PaginationInput, SlideFit, SlideKind, SlideMeasure, ThemeMetrics, check, propose, slide_body,
    slides,
};
use rendering::{
    CanonicalMeasure, Fit, ResolvedTheme, TargetDensity, TemplateContent, TemplateKind,
    canonical_metrics, render_template,
};
use serde_json::{Value, json};

const RAISED_SAFE_AREA_FIXTURE: &str = "lyrics_raised_safe_area";

#[derive(Clone, Debug)]
struct FixtureCase {
    name: String,
    kind: SlideKind,
    header: Option<String>,
    footer: Option<String>,
    safe_inset: (u32, u32),
    metrics: ThemeMetrics,
    text: String,
}

impl FixtureCase {
    fn theme(&self) -> ResolvedTheme {
        ResolvedTheme::default().with_safe_insets(self.safe_inset.0, self.safe_inset.1)
    }

    fn input(&self) -> PaginationInput<'_> {
        PaginationInput {
            kind: self.kind,
            text: &self.text,
            header: self.header.as_deref(),
            footer: self.footer.as_deref(),
            metrics: &self.metrics,
        }
    }

    fn actual_json(&self) -> Value {
        let theme = self.theme();
        let measure = CanonicalMeasure::new(&theme);
        let input = self.input();
        let proposed = propose(&input, &measure);
        let checked = check(&input, &measure);
        json!({
            "name": self.name,
            "kind": kind_name(self.kind),
            "header": self.header,
            "footer": self.footer,
            "safe_inset": [self.safe_inset.0, self.safe_inset.1],
            "text": self.text,
            "propose": pagination_json(&self.text, &proposed),
            "check": pagination_json(&self.text, &checked),
        })
    }
}

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fixtures/pagination")
}

fn fixture_path(name: &str) -> PathBuf {
    fixtures_dir().join(format!("{name}.json"))
}

fn load_fixture(name: &str) -> Value {
    let path = fixture_path(name);
    let bytes =
        fs::read(&path).unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    serde_json::from_slice(&bytes)
        .unwrap_or_else(|error| panic!("{} is not valid JSON: {error}", path.display()))
}

fn parse_fixture(value: &Value) -> FixtureCase {
    let name = string_field(value, "name").to_owned();
    let kind = kind_from_name(string_field(value, "kind"));
    let header = optional_text(value, "header");
    let footer = optional_text(value, "footer");
    let inset = value
        .get("safe_inset")
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("{name}: safe_inset must be an array"));
    assert_eq!(inset.len(), 2, "{name}: safe_inset must hold x and y");
    let inset_x = u32_field(&inset[0], "safe_inset[0]");
    let inset_y = u32_field(&inset[1], "safe_inset[1]");
    let theme = ResolvedTheme::default().with_safe_insets(inset_x, inset_y);
    let metrics = canonical_metrics(kind, &theme)
        .unwrap_or_else(|error| panic!("{name}: invalid safe area or ladder: {error}"));
    let text = string_field(value, "text").to_owned();
    FixtureCase {
        name,
        kind,
        header,
        footer,
        safe_inset: (inset_x, inset_y),
        metrics,
        text,
    }
}

fn string_field<'a>(value: &'a Value, key: &str) -> &'a str {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("fixture field {key:?} must be a string"))
}

fn optional_text(value: &Value, key: &str) -> Option<String> {
    match value.get(key) {
        Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        _ => panic!("fixture field {key:?} must be a string or null"),
    }
}

fn u32_field(value: &Value, field: &str) -> u32 {
    let number = value
        .as_u64()
        .unwrap_or_else(|| panic!("{field} must be an unsigned integer"));
    u32::try_from(number).unwrap_or_else(|_| panic!("{field} does not fit in u32"))
}

fn kind_from_name(name: &str) -> SlideKind {
    match name {
        "Lyrics" => SlideKind::Lyrics,
        "Response" => SlideKind::Response,
        "ReadingPassage" => SlideKind::ReadingPassage,
        "Psalm" => SlideKind::Psalm,
        "GeneralText" => SlideKind::GeneralText,
        other => panic!("unknown slide kind {other:?}"),
    }
}

fn kind_name(kind: SlideKind) -> &'static str {
    match kind {
        SlideKind::Lyrics => "Lyrics",
        SlideKind::Response => "Response",
        SlideKind::ReadingPassage => "ReadingPassage",
        SlideKind::Psalm => "Psalm",
        SlideKind::GeneralText => "GeneralText",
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

fn pagination_json(text: &str, pagination: &Pagination) -> Value {
    Value::Array(
        pagination
            .slides
            .iter()
            .map(|slide| slide_json(text, slide))
            .collect(),
    )
}

fn slide_json(text: &str, slide: &PaginatedSlide) -> Value {
    let (size, problems) = match &slide.fit {
        SlideFit::Fits { size } => (json!(size), Vec::new()),
        SlideFit::DoesNotFit(problems) => (Value::Null, problems.clone()),
    };
    json!({
        "text": slide_body(text, &slide.source),
        "size": size,
        "boundary": boundary_name(slide.boundary),
        "problems": problems.iter().map(problem_json).collect::<Vec<_>>(),
    })
}

fn boundary_name(boundary: Boundary) -> &'static str {
    match boundary {
        Boundary::First => "First",
        Boundary::Authored => "Authored",
        Boundary::Proposed => "Proposed",
    }
}

fn problem_json(problem: &FitProblem) -> Value {
    match problem {
        FitProblem::TooManyLines { lines } => json!({
            "kind": "TooManyLines",
            "lines": lines,
        }),
        FitProblem::ExceedsSafeArea {
            axis,
            content,
            available,
        } => json!({
            "kind": "ExceedsSafeArea",
            "axis": match axis {
                domain::pagination::Axis::Height => "Height",
                domain::pagination::Axis::Width => "Width",
            },
            "content": content,
            "available": available,
        }),
        FitProblem::BrokenWord { word } => json!({
            "kind": "BrokenWord",
            "word": word,
        }),
        FitProblem::NotMeasured { reason } => json!({
            "kind": "NotMeasured",
            "reason": reason,
        }),
    }
}

fn check_fixture(name: &str) {
    let expected = load_fixture(name);
    let case = parse_fixture(&expected);
    assert_eq!(case.name, name, "fixture name must match its file name");
    let actual = case.actual_json();
    if actual != expected {
        panic!(
            "{name} does not match its recorded expectation\nactual result:\n{}",
            serde_json::to_string_pretty(&actual).expect("actual result serializes as JSON")
        );
    }
}

fn all_cases() -> Vec<FixtureCase> {
    let mut paths: Vec<PathBuf> = fs::read_dir(fixtures_dir())
        .expect("the pagination fixture directory exists")
        .map(|entry| entry.expect("a fixture directory entry").path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .collect();
    paths.sort();
    paths
        .iter()
        .map(|path| {
            let bytes = fs::read(path)
                .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
            let value: Value = serde_json::from_slice(&bytes)
                .unwrap_or_else(|error| panic!("{} is not valid JSON: {error}", path.display()));
            let case = parse_fixture(&value);
            let stem = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .expect("a UTF-8 fixture file name");
            assert_eq!(case.name, stem, "{} must name its fixture", path.display());
            case
        })
        .collect()
}

macro_rules! fixture_tests {
    ($(($test:ident, $fixture:literal)),* $(,)?) => {
        $(
            #[test]
            fn $test() {
                check_fixture($fixture);
            }
        )*

        const CORPUS_FIXTURES: &[&str] = &[$($fixture),*];
    };
}

fixture_tests!(
    (
        lyrics_one_line_fixture_matches_expected_propose_and_check,
        "lyrics_one_line"
    ),
    (
        lyrics_two_lines_fixture_matches_expected_propose_and_check,
        "lyrics_two_lines"
    ),
    (
        lyrics_three_lines_fixture_matches_expected_propose_and_check,
        "lyrics_three_lines"
    ),
    (
        lyrics_four_lines_fixture_matches_expected_propose_and_check,
        "lyrics_four_lines"
    ),
    (
        lyrics_five_lines_fixture_matches_expected_propose_and_check,
        "lyrics_five_lines"
    ),
    (
        lyrics_repeated_section_fixture_matches_expected_propose_and_check,
        "lyrics_repeated_section"
    ),
    (
        lyrics_authored_boundaries_fixture_matches_expected_propose_and_check,
        "lyrics_authored_boundaries"
    ),
    (
        lyrics_long_phrase_with_commas_fixture_matches_expected_propose_and_check,
        "lyrics_long_phrase_with_commas"
    ),
    (
        lyrics_long_phrase_without_punctuation_fixture_matches_expected_propose_and_check,
        "lyrics_long_phrase_without_punctuation"
    ),
    (
        lyrics_unbreakable_word_fixture_matches_expected_propose_and_check,
        "lyrics_unbreakable_word"
    ),
    (
        lyrics_minimum_size_failure_fixture_matches_expected_propose_and_check,
        "lyrics_minimum_size_failure"
    ),
    (
        lyrics_mixed_languages_fixture_matches_expected_propose_and_check,
        "lyrics_mixed_languages"
    ),
    (
        response_short_fixture_matches_expected_propose_and_check,
        "response_short"
    ),
    (
        response_long_fixture_matches_expected_propose_and_check,
        "response_long"
    ),
    (
        psalm_refrain_fixture_matches_expected_propose_and_check,
        "psalm_refrain"
    ),
    (
        reading_passage_fixture_matches_expected_propose_and_check,
        "reading_passage"
    ),
    (
        general_text_fixture_matches_expected_propose_and_check,
        "general_text"
    ),
);

#[test]
fn lyrics_raised_safe_area_fixture_matches_expected_propose_and_check() {
    check_fixture(RAISED_SAFE_AREA_FIXTURE);
    let value = load_fixture(RAISED_SAFE_AREA_FIXTURE);
    let case = parse_fixture(&value);
    let minimum_theme = ResolvedTheme::default();
    let minimum_metrics = canonical_metrics(case.kind, &minimum_theme)
        .expect("the minimum safe area accepts the kind's ladder");
    let minimum_input = PaginationInput {
        kind: case.kind,
        text: &case.text,
        header: case.header.as_deref(),
        footer: case.footer.as_deref(),
        metrics: &minimum_metrics,
    };
    let at_minimum = propose(&minimum_input, &CanonicalMeasure::new(&minimum_theme));
    assert!(!at_minimum.slides.is_empty());
    assert!(
        at_minimum
            .slides
            .iter()
            .all(|slide| matches!(slide.fit, SlideFit::Fits { .. })),
        "the raised-safe-area fixture text fits at the minimum safe area"
    );
    let raised_input = case.input();
    let theme = case.theme();
    let raised = propose(&raised_input, &CanonicalMeasure::new(&theme));
    assert!(
        raised
            .slides
            .iter()
            .all(|slide| matches!(slide.fit, SlideFit::DoesNotFit(_))),
        "the raised-safe-area fixture text does not fit its raised safe area"
    );
}

#[test]
fn every_fixture_file_has_exactly_one_corpus_test() {
    let tested: BTreeSet<&str> = CORPUS_FIXTURES
        .iter()
        .copied()
        .chain([RAISED_SAFE_AREA_FIXTURE])
        .collect();
    let on_disk: BTreeSet<String> = fs::read_dir(fixtures_dir())
        .expect("the pagination fixture directory exists")
        .map(|entry| entry.expect("a fixture directory entry").path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .map(|path| {
            path.file_stem()
                .and_then(|stem| stem.to_str())
                .expect("a UTF-8 fixture file name")
                .to_owned()
        })
        .collect();
    let tested_strings: BTreeSet<String> = tested.iter().map(|name| (*name).to_owned()).collect();
    assert_eq!(
        on_disk, tested_strings,
        "every fixture file needs a corpus test and every corpus test needs a fixture file"
    );
}

fn without_whitespace(text: &str) -> String {
    text.chars()
        .filter(|character| !character.is_whitespace())
        .collect()
}

fn concatenated_slide_text(text: &str, pagination: &Pagination) -> String {
    pagination
        .slides
        .iter()
        .map(|slide| slide_body(text, &slide.source))
        .collect()
}

fn assert_slide_endings_are_word_boundaries(case: &FixtureCase, pagination: &Pagination) {
    for slide in &pagination.slides {
        let range = &slide.source.range;
        let suffix = case
            .text
            .get(range.start..range.end)
            .unwrap_or_else(|| panic!("{}: slide range {range:?} is out of bounds", case.name));
        assert_eq!(
            suffix.len(),
            range.end - range.start,
            "{}: slide range {range:?} must lie on character boundaries",
            case.name
        );
        if range.end < case.text.len() {
            let next = case
                .text
                .get(range.end..)
                .and_then(|tail| tail.chars().next())
                .expect("a nonempty suffix has a character");
            assert!(
                next.is_whitespace(),
                "{}: slide ending at byte {} splits a word before {next:?}",
                case.name,
                range.end
            );
        }
    }
}

fn assert_pagination_invariants(case: &FixtureCase, pagination: &Pagination, label: &str) {
    assert_eq!(
        without_whitespace(&concatenated_slide_text(&case.text, pagination)),
        without_whitespace(&case.text),
        "{}: {label} slides must cover every non-whitespace character once",
        case.name
    );
    assert_slide_endings_are_word_boundaries(case, pagination);

    let non_fitting: Vec<&PaginatedSlide> = pagination
        .slides
        .iter()
        .filter(|slide| matches!(slide.fit, SlideFit::DoesNotFit(_)))
        .collect();
    assert_eq!(
        pagination.findings(),
        non_fitting,
        "{}: {label} findings must list every non-fitting slide in order",
        case.name
    );
}

fn assert_fitting_slot_renders(case: &FixtureCase, slide: &PaginatedSlide, size: u32) {
    let body = slide_body(&case.text, &slide.source);
    let content = TemplateContent {
        kind: template_kind(case.kind),
        header: case.header.clone(),
        body: body.clone(),
        footer: case.footer.clone(),
        image: None,
    };
    let theme = case.theme();
    let (frame, _) = render_template(&content, &theme, TargetDensity::SCALE_100)
        .unwrap_or_else(|error| panic!("{}: slide {body:?} must render: {error}", case.name));
    assert_eq!(
        frame.pagination().fit,
        Fit::Fits,
        "{}: fitting slide {body:?} must render with Fit::Fits",
        case.name
    );
    let measurement = CanonicalMeasure::new(&theme)
        .measure(&MeasureRequest {
            kind: case.kind,
            header: case.header.as_deref(),
            footer: case.footer.as_deref(),
            metrics: &case.metrics,
            body: &body,
            size,
        })
        .unwrap_or_else(|error| panic!("{}: canonical measure failed: {error}", case.name));
    assert!(
        measurement.broken_word.is_none(),
        "{}: fitting slide {body:?} at size {size} must not break a word",
        case.name
    );
    if case.kind == SlideKind::Lyrics {
        assert!(
            measurement.lines <= MAX_LYRIC_LINES,
            "{}: fitting lyric slide {body:?} renders {} lines at size {size}",
            case.name,
            measurement.lines
        );
        assert!(
            frame.body_lines().len() <= MAX_LYRIC_LINES,
            "{}: fitting lyric frame renders {} body lines",
            case.name,
            frame.body_lines().len()
        );
    }
    for line in frame.body_lines() {
        assert_eq!(
            line.size, size,
            "{}: fitting slide {body:?} renders body line {:?} at {} instead of {size}",
            case.name, line.text, line.size
        );
    }
}

fn whole_authored_line_sources(case: &FixtureCase, pagination: &Pagination) -> bool {
    let authored: Vec<_> = slides(&case.text)
        .into_iter()
        .flat_map(|slide| slide.lines)
        .collect();
    let produced: Vec<_> = pagination
        .slides
        .iter()
        .flat_map(|slide| slide.source.lines.clone())
        .collect();
    produced == authored
}

#[test]
fn every_corpus_slide_preserves_text_ends_on_word_boundaries_and_lists_findings() {
    for case in all_cases() {
        let theme = case.theme();
        let measure = CanonicalMeasure::new(&theme);
        let input = case.input();
        let proposed = propose(&input, &measure);
        let checked = check(&input, &measure);
        assert_pagination_invariants(&case, &proposed, "proposed");
        assert_pagination_invariants(&case, &checked, "checked");
    }
}

#[test]
fn every_fitting_corpus_slide_renders_a_fitting_frame_without_broken_words() {
    for case in all_cases() {
        let theme = case.theme();
        let measure = CanonicalMeasure::new(&theme);
        let input = case.input();
        for pagination in [propose(&input, &measure), check(&input, &measure)] {
            for slide in &pagination.slides {
                if let SlideFit::Fits { size } = slide.fit {
                    assert_fitting_slot_renders(&case, slide, size);
                }
            }
        }
    }
}

#[test]
fn proposing_a_fixture_twice_gives_the_same_pagination() {
    for case in all_cases() {
        let theme = case.theme();
        let measure = CanonicalMeasure::new(&theme);
        let input = case.input();
        let first = propose(&input, &measure);
        let second = propose(&input, &measure);
        assert_eq!(first, second, "{}: propose is deterministic", case.name);
    }
}

#[test]
fn reproposing_applied_whole_line_boundaries_uses_only_first_and_authored() {
    for case in all_cases() {
        let theme = case.theme();
        let measure = CanonicalMeasure::new(&theme);
        let input = case.input();
        let proposed = propose(&input, &measure);
        if !whole_authored_line_sources(&case, &proposed) {
            continue;
        }
        let applied = proposed
            .slides
            .iter()
            .map(|slide| slide_body(&case.text, &slide.source))
            .collect::<Vec<_>>()
            .join("\n\n");
        let applied_input = PaginationInput {
            kind: case.kind,
            text: &applied,
            header: case.header.as_deref(),
            footer: case.footer.as_deref(),
            metrics: &case.metrics,
        };
        let reproposed = propose(&applied_input, &measure);
        let boundaries: Vec<Boundary> = reproposed
            .slides
            .iter()
            .map(|slide| slide.boundary)
            .collect();
        assert_eq!(
            boundaries.first(),
            Some(&Boundary::First),
            "{}: an applied text starts First",
            case.name
        );
        assert!(
            boundaries
                .iter()
                .skip(1)
                .all(|boundary| *boundary == Boundary::Authored),
            "{}: applied boundaries must stay Authored, got {boundaries:?}",
            case.name
        );
        let applied_texts: Vec<String> = reproposed
            .slides
            .iter()
            .map(|slide| slide_body(&applied, &slide.source))
            .collect();
        let original_texts: Vec<String> = proposed
            .slides
            .iter()
            .map(|slide| slide_body(&case.text, &slide.source))
            .collect();
        assert_eq!(
            applied_texts, original_texts,
            "{}: applying proposed boundaries must keep the same slides",
            case.name
        );
    }
}
