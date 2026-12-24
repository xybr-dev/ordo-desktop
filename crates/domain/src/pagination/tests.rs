use std::cell::{Cell, RefCell};

use crate::song_library::PaginationState;
use crate::themes::{LetterCase, Lettering, LineSpacing, Typeface};

use super::*;

#[derive(Clone, Debug)]
struct Seen {
    kind: SlideKind,
    size: u32,
    header: Option<String>,
    footer: Option<String>,
    body: String,
    inset_x: u32,
    inset_y: u32,
    sizes: Vec<u32>,
}

struct Fake {
    chars: fn(u32) -> usize,
    fail_sizes: Vec<u32>,
    always_fail: Option<String>,
    count: Cell<usize>,
    bytes: Cell<usize>,
    seen: RefCell<Vec<Seen>>,
}

impl Fake {
    fn new() -> Self {
        Self {
            chars: standard_chars,
            fail_sizes: Vec::new(),
            always_fail: None,
            count: Cell::new(0),
            bytes: Cell::new(0),
            seen: RefCell::new(Vec::new()),
        }
    }

    fn with_chars(chars: fn(u32) -> usize) -> Self {
        let mut fake = Self::new();
        fake.chars = chars;
        fake
    }

    fn failing(mut self, sizes: &[u32]) -> Self {
        self.fail_sizes = sizes.to_vec();
        self
    }

    fn always_failing(message: &str) -> Self {
        let mut fake = Self::new();
        fake.always_fail = Some(message.to_owned());
        fake
    }

    fn count(&self) -> usize {
        self.count.get()
    }

    fn bytes(&self) -> usize {
        self.bytes.get()
    }

    fn seen(&self) -> Vec<Seen> {
        self.seen.borrow().clone()
    }
}

impl SlideMeasure for Fake {
    fn measure(&self, request: &MeasureRequest<'_>) -> Result<Measurement, MeasureError> {
        self.count.set(self.count.get() + 1);
        self.bytes.set(self.bytes.get() + request.body.len());
        self.seen.borrow_mut().push(Seen {
            kind: request.kind,
            size: request.size,
            header: request.header.map(str::to_owned),
            footer: request.footer.map(str::to_owned),
            body: request.body.to_owned(),
            inset_x: request.metrics.safe_inset_x(),
            inset_y: request.metrics.safe_inset_y(),
            sizes: request.metrics.sizes().to_vec(),
        });
        if let Some(message) = &self.always_fail {
            return Err(MeasureError(message.clone()));
        }
        if self.fail_sizes.contains(&request.size) {
            return Err(MeasureError(format!("failed at {}", request.size)));
        }
        let chars_per_line = (self.chars)(request.size).max(1);
        let lines = request
            .body
            .split('\n')
            .map(|line| {
                let count = line.chars().count();
                if count == 0 {
                    0
                } else {
                    count.div_ceil(chars_per_line)
                }
            })
            .sum();
        let broken_word = request
            .body
            .split_whitespace()
            .find(|word| word.chars().count() > chars_per_line)
            .map(str::to_owned);
        let line_height = (request.size * 115).div_ceil(100);
        let content_height = lines as u32 * line_height;
        let mut available = 920i64 - 2 * (request.metrics.safe_inset_y() as i64 - 80);
        if request.header.is_some() {
            available -= 58;
        }
        if request.footer.is_some() {
            available -= 58;
        }
        Ok(Measurement {
            lines,
            content_height,
            available_height: available.max(0) as u32,
            widest_line: 100,
            available_width: 1680,
            broken_word,
        })
    }
}

struct Static {
    result: Result<Measurement, MeasureError>,
}

impl SlideMeasure for Static {
    fn measure(&self, _: &MeasureRequest<'_>) -> Result<Measurement, MeasureError> {
        self.result.clone()
    }
}

fn standard_chars(size: u32) -> usize {
    (12_000 / size.max(1)) as usize
}

fn chars_ten(_: u32) -> usize {
    10
}

fn chars_five(_: u32) -> usize {
    5
}

fn chars_eleven(_: u32) -> usize {
    11
}

fn metrics(sizes: &[u32]) -> ThemeMetrics {
    ThemeMetrics::new(120, 80, sizes.to_vec()).expect("valid metrics")
}

fn metrics_y(safe_inset_y: u32, sizes: &[u32]) -> ThemeMetrics {
    ThemeMetrics::new(120, safe_inset_y, sizes.to_vec()).expect("valid metrics")
}

fn input<'a>(kind: SlideKind, text: &'a str, metrics: &'a ThemeMetrics) -> PaginationInput<'a> {
    PaginationInput {
        kind,
        text,
        header: None,
        footer: None,
        metrics,
    }
}

fn slide_texts(text: &str, pagination: &Pagination) -> Vec<String> {
    pagination
        .slides
        .iter()
        .map(|slide| slide_body(text, &slide.source))
        .collect()
}

fn line_counts(pagination: &Pagination) -> Vec<usize> {
    pagination
        .slides
        .iter()
        .map(|slide| slide.source.lines.len())
        .collect()
}

fn concatenated_without_whitespace(text: &str, pagination: &Pagination) -> String {
    let mut all = String::new();
    for slide in &pagination.slides {
        assert_eq!(
            slide.source.range.start,
            slide.source.lines.first().expect("slide has a line").start
        );
        assert_eq!(
            slide.source.range.end,
            slide.source.lines.last().expect("slide has a line").end
        );
        for line in &slide.source.lines {
            all.push_str(text.get(line.clone()).expect("range is inside text"));
        }
    }
    all.chars().filter(|c| !c.is_whitespace()).collect()
}

fn without_whitespace(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

#[test]
fn theme_metrics_new_rejects_each_invalid_input() {
    assert_eq!(
        ThemeMetrics::new(119, 80, vec![90]).unwrap_err(),
        ThemeMetricsError::SafeInsetXBelowMinimum { inset: 119 }
    );
    assert_eq!(
        ThemeMetrics::new(120, 79, vec![90]).unwrap_err(),
        ThemeMetricsError::SafeInsetYBelowMinimum { inset: 79 }
    );
    assert_eq!(
        ThemeMetrics::new(120, 80, Vec::new()).unwrap_err(),
        ThemeMetricsError::EmptySizes
    );
    assert_eq!(
        ThemeMetrics::new(120, 80, vec![90, 90]).unwrap_err(),
        ThemeMetricsError::SizesNotDescending {
            earlier: 90,
            later: 90
        }
    );
    assert_eq!(
        ThemeMetrics::new(120, 80, vec![90, 95]).unwrap_err(),
        ThemeMetricsError::SizesNotDescending {
            earlier: 90,
            later: 95
        }
    );
    assert_eq!(
        ThemeMetrics::new(120, 80, vec![90, 63]).unwrap_err(),
        ThemeMetricsError::SizeBelowMinimum { size: 63 }
    );
    assert!(!ThemeMetricsError::EmptySizes.to_string().is_empty());
}

#[test]
fn theme_metrics_new_rejects_sizes_above_maximum_and_insets_that_leave_no_body() {
    assert_eq!(
        ThemeMetrics::new(120, 80, vec![MAXIMUM_SIZE + 1]).unwrap_err(),
        ThemeMetricsError::SizeAboveMaximum {
            size: MAXIMUM_SIZE + 1
        }
    );
    assert!(ThemeMetrics::new(120, 80, vec![MAXIMUM_SIZE]).is_ok());
    assert_eq!(
        ThemeMetrics::new(960, 80, vec![90]).unwrap_err(),
        ThemeMetricsError::SafeInsetXLeavesNoBody { inset: 960 }
    );
    assert_eq!(
        ThemeMetrics::new(u32::MAX, 80, vec![90]).unwrap_err(),
        ThemeMetricsError::SafeInsetXLeavesNoBody { inset: u32::MAX }
    );
    assert!(ThemeMetrics::new(959, 80, vec![90]).is_ok());
    assert_eq!(
        ThemeMetrics::new(120, 540, vec![90]).unwrap_err(),
        ThemeMetricsError::SafeInsetYLeavesNoBody { inset: 540 }
    );
    assert!(ThemeMetrics::new(120, 539, vec![90]).is_ok());
}

#[test]
fn theme_metrics_new_accepts_the_minimum_insets_and_ladder() {
    let value = ThemeMetrics::new(120, 80, vec![90, 80, 72, 64]).expect("valid metrics");
    assert_eq!(value.safe_inset_x(), 120);
    assert_eq!(value.safe_inset_y(), 80);
    assert_eq!(value.sizes(), &[90, 80, 72, 64]);
}

#[test]
fn fit_result_collects_every_problem_and_applies_line_ceiling_to_lyrics_only() {
    let m = metrics(&[90, 64]);
    let measurement = Measurement {
        lines: 5,
        content_height: 1000,
        available_height: 900,
        widest_line: 100,
        available_width: 1680,
        broken_word: Some("unbreakable".to_owned()),
    };
    let lyrics_input = input(SlideKind::Lyrics, "line", &m);
    let lyrics = check(
        &lyrics_input,
        &Static {
            result: Ok(measurement.clone()),
        },
    );
    assert_eq!(
        lyrics.slides[0].fit,
        SlideFit::DoesNotFit(vec![
            FitProblem::TooManyLines { lines: 5 },
            FitProblem::ExceedsSafeArea {
                axis: Axis::Height,
                content: 1000,
                available: 900
            },
            FitProblem::BrokenWord {
                word: "unbreakable".to_owned()
            },
        ])
    );

    let response_input = input(SlideKind::Response, "line", &m);
    let response = check(
        &response_input,
        &Static {
            result: Ok(measurement),
        },
    );
    assert_eq!(
        response.slides[0].fit,
        SlideFit::DoesNotFit(vec![
            FitProblem::ExceedsSafeArea {
                axis: Axis::Height,
                content: 1000,
                available: 900
            },
            FitProblem::BrokenWord {
                word: "unbreakable".to_owned()
            },
        ])
    );
}

#[test]
fn measurement_error_never_passes_a_slide() {
    let m = metrics(&[90, 64]);
    let lyrics_input = input(SlideKind::Lyrics, "one line", &m);
    let pagination = check(
        &lyrics_input,
        &Static {
            result: Err(MeasureError("renderer failed".to_owned())),
        },
    );
    assert_eq!(
        pagination.slides[0].fit,
        SlideFit::DoesNotFit(vec![FitProblem::NotMeasured {
            reason: "renderer failed".to_owned()
        }])
    );
    assert_eq!(pagination.findings().len(), 1);

    let fake = Fake::always_failing("always broken");
    let proposed = propose(&lyrics_input, &fake);
    assert_eq!(
        proposed.slides[0].fit,
        SlideFit::DoesNotFit(vec![FitProblem::NotMeasured {
            reason: "always broken".to_owned()
        }])
    );
}

#[test]
fn failing_only_the_largest_size_steps_down_without_passing_the_error() {
    let m = metrics(&[90, 64]);
    let lyrics_input = input(SlideKind::Lyrics, "short line", &m);
    let fake = Fake::new().failing(&[90]);
    let pagination = propose(&lyrics_input, &fake);
    assert_eq!(pagination.slides.len(), 1);
    assert_eq!(pagination.slides[0].fit, SlideFit::Fits { size: 64 });
    assert!(
        fake.seen()
            .iter()
            .any(|seen| seen.size == 90 && !seen.body.is_empty())
    );
}

#[test]
fn lyrics_one_to_nine_short_lines_group_as_decided() {
    let m = metrics(&[90, 80, 72, 64]);
    let fake = Fake::new();
    let expected: [&[usize]; 9] = [
        &[1],
        &[2],
        &[3],
        &[4],
        &[3, 2],
        &[4, 2],
        &[4, 3],
        &[4, 4],
        &[4, 3, 2],
    ];
    for (index, count) in (1usize..=9).enumerate() {
        let text = (1..=count)
            .map(|line| format!("short {line}"))
            .collect::<Vec<_>>()
            .join("\n");
        let pagination = propose(&input(SlideKind::Lyrics, &text, &m), &fake);
        assert_eq!(line_counts(&pagination), expected[index].to_vec());
        assert_eq!(
            pagination.slides[0].boundary,
            Boundary::First,
            "first boundary for {count} lines"
        );
        for slide in pagination.slides.iter().skip(1) {
            assert_eq!(slide.boundary, Boundary::Proposed);
        }
        for slide in &pagination.slides {
            assert_eq!(slide.fit, SlideFit::Fits { size: 90 });
        }
        assert_eq!(
            without_whitespace(&slide_texts(&text, &pagination).concat()),
            without_whitespace(&text)
        );
    }
}

#[test]
fn lyrics_pair_splits_into_singles_when_pair_exceeds_largest_size() {
    let m = metrics(&[90, 80, 72, 64]);
    let long = "a ".repeat(180);
    let long = long.trim_end();
    let text = format!("{long}\n{long}");
    let pagination = propose(&input(SlideKind::Lyrics, &text, &m), &Fake::new());
    assert_eq!(line_counts(&pagination), vec![1, 1]);
    assert_eq!(pagination.slides[0].fit, SlideFit::Fits { size: 90 });
    assert_eq!(pagination.slides[1].fit, SlideFit::Fits { size: 90 });
    assert_eq!(pagination.slides[0].boundary, Boundary::First);
    assert_eq!(pagination.slides[1].boundary, Boundary::Proposed);
}

#[test]
fn lyrics_never_hold_a_single_line_when_the_same_slide_count_can_avoid_it() {
    let m = metrics(&[90, 80, 72, 64]);
    let long = "a ".repeat(180);
    let long = long.trim_end();
    let text = format!("short one\nshort two\n{long}");
    let pagination = propose(&input(SlideKind::Lyrics, &text, &m), &Fake::new());
    assert_eq!(line_counts(&pagination), vec![2, 1]);
    assert_eq!(pagination.slides[0].fit, SlideFit::Fits { size: 90 });
    assert_eq!(pagination.slides[1].fit, SlideFit::Fits { size: 90 });

    let five = format!("a\nb\nc\nd\n{long}");
    let pagination = propose(&input(SlideKind::Lyrics, &five, &m), &Fake::new());
    assert_eq!(line_counts(&pagination), vec![3, 2]);
}

#[test]
fn lyrics_long_line_splits_greedily_at_phrase_punctuation_and_never_merges_pieces() {
    let m = metrics(&[90, 80, 72, 64]);
    let phrase = format!("{}end, ", "word ".repeat(39));
    let long = format!("{phrase}{phrase}{phrase}{phrase}");
    let long = long.trim_end();
    let text = format!("short one\n{long}\nshort two");
    let pagination = propose(&input(SlideKind::Lyrics, &text, &m), &Fake::new());
    assert_eq!(line_counts(&pagination), vec![1, 1, 1, 1]);
    let texts = slide_texts(&text, &pagination);
    assert_eq!(texts[0], "short one");
    assert_eq!(texts[3], "short two");
    assert_eq!(texts[1].matches(',').count(), 2);
    assert_eq!(texts[2].matches(',').count(), 2);
    assert!(texts[1].ends_with(','));
    assert!(texts[2].ends_with(','));
    for slide in &pagination.slides {
        assert_eq!(slide.fit, SlideFit::Fits { size: 90 });
    }
    assert_eq!(pagination.slides[0].boundary, Boundary::First);
    for slide in pagination.slides.iter().skip(1) {
        assert_eq!(slide.boundary, Boundary::Proposed);
    }
}

#[test]
fn lyrics_phrase_cuts_respect_whitespace_closers_and_non_spaced_punctuation() {
    let m = metrics(&[90, 80, 72, 64]);
    let head = format!("{}3,000 10:30 well-known end.) ", "word ".repeat(40));
    let tail = format!("{}tail", "word ".repeat(60));
    let line = format!("{head}{tail}");
    let pagination = propose(&input(SlideKind::Lyrics, &line, &m), &Fake::new());
    assert_eq!(pagination.slides.len(), 2);
    let texts = slide_texts(&line, &pagination);
    assert!(texts[0].contains("3,000"));
    assert!(texts[0].contains("10:30"));
    assert!(texts[0].contains("well-known"));
    assert!(texts[0].ends_with("end.)"));
    assert!(!texts[0].ends_with(' '));
    assert_eq!(texts[1], tail);
    assert_eq!(
        concatenated_without_whitespace(&line, &pagination),
        without_whitespace(&line)
    );
}

#[test]
fn lyrics_dash_cuts_use_only_en_and_em_dashes_followed_by_a_space() {
    let m = metrics(&[90, 80, 72, 64]);
    let fake = Fake::new();
    for dash in ["-", "−"] {
        let line = format!(
            "{}Glo {dash} ri {dash} a in ex {dash} cel {dash} sis",
            "word ".repeat(160)
        );
        let line = line.trim_end().to_owned();
        let pagination = propose(&input(SlideKind::Lyrics, &line, &m), &fake);
        assert_eq!(pagination.slides.len(), 1, "dash {dash:?} must not cut");
        assert_eq!(slide_texts(&line, &pagination), vec![line.clone()]);
    }
    for dash in ["–", "—"] {
        let head = format!("{}alpha {dash} ", "word ".repeat(55));
        let tail = format!("{}tail", "word ".repeat(70));
        let line = format!("{head}{tail}");
        let pagination = propose(&input(SlideKind::Lyrics, &line, &m), &fake);
        assert_eq!(pagination.slides.len(), 2, "dash {dash:?} must cut");
        let texts = slide_texts(&line, &pagination);
        assert!(
            texts[0].ends_with(dash),
            "cut after {dash:?}: {:?}",
            texts[0]
        );
        let unspaced = format!(
            "{}alpha{dash}beta{}",
            "word ".repeat(160),
            "word ".repeat(60)
        );
        let unspaced = unspaced.trim_end().to_owned();
        let pagination = propose(&input(SlideKind::Lyrics, &unspaced, &m), &fake);
        assert_eq!(pagination.slides.len(), 1, "unspaced {dash:?} must not cut");
    }
}

#[test]
fn lyrics_piece_steps_down_sizes_or_reports_at_smallest_size() {
    let m = metrics(&[90, 80, 72, 64]);
    let text = "word ".repeat(130);
    let text = text.trim_end();
    let pagination = propose(&input(SlideKind::Lyrics, text, &m), &Fake::new());
    assert_eq!(pagination.slides.len(), 1);
    assert_eq!(pagination.slides[0].fit, SlideFit::Fits { size: 72 });

    let word = "x".repeat(150);
    let pagination = propose(&input(SlideKind::Lyrics, &word, &m), &Fake::new());
    assert_eq!(pagination.slides.len(), 1);
    assert_eq!(pagination.slides[0].fit, SlideFit::Fits { size: 80 });

    let word = "x".repeat(400);
    let pagination = propose(&input(SlideKind::Lyrics, &word, &m), &Fake::new());
    assert_eq!(pagination.slides.len(), 1);
    assert_eq!(
        pagination.slides[0].fit,
        SlideFit::DoesNotFit(vec![FitProblem::BrokenWord {
            word: "x".repeat(400)
        }])
    );
}

#[test]
fn lyrics_cut_keeps_combining_marks_with_their_base() {
    let m = metrics(&[90, 80, 72, 64]);
    let phrase = format!("{}cafe\u{301} nai\u{306}, ", "word ".repeat(40));
    let line = format!("{phrase}{phrase}{phrase}{phrase}");
    let line = line.trim_end();
    let pagination = propose(&input(SlideKind::Lyrics, line, &m), &Fake::new());
    assert!(pagination.slides.len() >= 2);
    for slide in &pagination.slides {
        for range in &slide.source.lines {
            assert!(line.is_char_boundary(range.start));
            assert!(line.is_char_boundary(range.end));
        }
    }
    let texts = slide_texts(line, &pagination);
    for text in &texts[..texts.len() - 1] {
        assert!(text.ends_with("cafe\u{301} nai\u{306},"));
    }
    assert_eq!(
        concatenated_without_whitespace(line, &pagination),
        without_whitespace(line)
    );
}

#[test]
fn prose_whole_authored_lines_fill_slides_greedily_at_largest_size() {
    let m = metrics(&[100]);
    let line = "word ".repeat(60);
    let line = line.trim_end();
    let text = format!("{line}\n{line}\n{line}");
    for kind in [SlideKind::ReadingPassage, SlideKind::GeneralText] {
        let pagination = propose(&input(kind, &text, &m), &Fake::new());
        assert_eq!(line_counts(&pagination), vec![2, 1]);
        assert_eq!(pagination.slides[0].fit, SlideFit::Fits { size: 100 });
        assert_eq!(pagination.slides[1].fit, SlideFit::Fits { size: 100 });
        assert_eq!(pagination.slides[0].boundary, Boundary::First);
        assert_eq!(pagination.slides[1].boundary, Boundary::Proposed);
    }
}

#[test]
fn prose_sentences_beat_phrase_punctuation_and_ellipsis_ends_sentences() {
    let m = metrics_y(480, &[100]);
    let fake = Fake::with_chars(chars_ten);
    let text = "One!\" Two... Three… Four.";
    let pagination = propose(&input(SlideKind::ReadingPassage, text, &m), &fake);
    assert_eq!(
        slide_texts(text, &pagination),
        vec!["One!\"", "Two...", "Three…", "Four."]
    );

    let text = "a, b. c";
    let small = Fake::with_chars(chars_five);
    let pagination = propose(&input(SlideKind::ReadingPassage, text, &m), &small);
    assert_eq!(slide_texts(text, &pagination), vec!["a, b.", "c"]);
}

#[test]
fn prose_phrase_punctuation_falls_back_to_spaces_and_respects_numbers_and_dashes() {
    let m = metrics_y(480, &[100]);
    let fake = Fake::with_chars(chars_ten);
    let text = "alpha, beta gamma";
    let pagination = propose(&input(SlideKind::GeneralText, text, &m), &fake);
    assert_eq!(slide_texts(text, &pagination), vec!["alpha,", "beta gamma"]);

    let text = "alpha beta gamma";
    let pagination = propose(&input(SlideKind::GeneralText, text, &m), &fake);
    assert_eq!(slide_texts(text, &pagination), vec!["alpha beta", "gamma"]);

    let text = "3,000 10:30";
    let pagination = propose(&input(SlideKind::GeneralText, text, &m), &fake);
    assert_eq!(slide_texts(text, &pagination), vec!["3,000", "10:30"]);

    let text = "well-known word";
    let pagination = propose(&input(SlideKind::GeneralText, text, &m), &fake);
    assert_eq!(slide_texts(text, &pagination), vec!["well-known", "word"]);

    let text = "well – known";
    let pagination = propose(&input(SlideKind::GeneralText, text, &m), &fake);
    assert_eq!(slide_texts(text, &pagination), vec!["well –", "known"]);

    let text = "well — known";
    let pagination = propose(&input(SlideKind::GeneralText, text, &m), &fake);
    assert_eq!(slide_texts(text, &pagination), vec!["well —", "known"]);
}

#[test]
fn prose_too_long_sentence_falls_back_to_phrase_punctuation_inside_it() {
    let m = metrics_y(480, &[100]);
    let fake = Fake::with_chars(chars_five);
    let text = "a, b c. d";
    let pagination = propose(&input(SlideKind::GeneralText, text, &m), &fake);
    assert_eq!(slide_texts(text, &pagination), vec!["a,", "b c.", "d"]);
}

#[test]
fn prose_indivisible_piece_steps_down_sizes_or_fails() {
    let word = "x".repeat(150);
    let m = metrics(&[100, 64]);
    let pagination = propose(&input(SlideKind::ReadingPassage, &word, &m), &Fake::new());
    assert_eq!(pagination.slides.len(), 1);
    assert_eq!(pagination.slides[0].fit, SlideFit::Fits { size: 64 });

    let m = metrics(&[100]);
    let pagination = propose(&input(SlideKind::ReadingPassage, &word, &m), &Fake::new());
    assert_eq!(
        pagination.slides[0].fit,
        SlideFit::DoesNotFit(vec![FitProblem::BrokenWord { word }])
    );
}

#[test]
fn response_and_psalm_use_the_whole_group_at_largest_fitting_size() {
    let m = metrics(&[160, 140, 120, 100]);
    let line = "word ".repeat(78);
    let line = line.trim_end();
    let text = format!("{line}\n{line}");
    for kind in [SlideKind::Response, SlideKind::Psalm] {
        let pagination = propose(&input(kind, &text, &m), &Fake::new());
        assert_eq!(pagination.slides.len(), 1);
        assert_eq!(pagination.slides[0].boundary, Boundary::First);
        assert_eq!(line_counts(&pagination), vec![2]);
        assert_eq!(
            pagination.slides[0].fit,
            SlideFit::Fits { size: 100 },
            "kind {kind:?}"
        );
    }
}

#[test]
fn response_and_psalm_divide_between_lines_when_no_size_fits_the_whole_group() {
    let m = metrics(&[100, 80]);
    let line = "word ".repeat(12);
    let line = line.trim_end();
    let text = format!("{line}\n{line}");
    let fake = Fake::with_chars(chars_ten);
    for kind in [SlideKind::Response, SlideKind::Psalm] {
        let pagination = propose(&input(kind, &text, &m), &fake);
        assert_eq!(line_counts(&pagination), vec![1, 1]);
        assert_eq!(pagination.slides[0].fit, SlideFit::Fits { size: 100 });
        assert_eq!(pagination.slides[1].fit, SlideFit::Fits { size: 100 });
        assert_eq!(pagination.slides[0].boundary, Boundary::First);
        assert_eq!(pagination.slides[1].boundary, Boundary::Proposed);
    }
}

#[test]
fn response_and_psalm_divide_against_the_smallest_size_then_size_each_slide() {
    let m = metrics(&[100, 64]);
    let line = "word ".repeat(10);
    let line = line.trim_end();
    let text = format!("{line}\n{line}\n{line}\n{line}");
    let fake = Fake::with_chars(chars_ten);
    for kind in [SlideKind::Response, SlideKind::Psalm] {
        let pagination = propose(&input(kind, &text, &m), &fake);
        assert_eq!(line_counts(&pagination), vec![2, 2], "kind {kind:?}");
        assert_eq!(
            pagination.slides[0].fit,
            SlideFit::Fits { size: 64 },
            "kind {kind:?}"
        );
        assert_eq!(
            pagination.slides[1].fit,
            SlideFit::Fits { size: 64 },
            "kind {kind:?}"
        );
        assert_eq!(pagination.slides[0].boundary, Boundary::First);
        assert_eq!(pagination.slides[1].boundary, Boundary::Proposed);
    }
}

#[test]
fn check_measures_authored_groups_as_they_are_without_dividing() {
    let m = metrics(&[90, 80, 72, 64]);
    let text = "one\ntwo\nthree\nfour\nfive\n\nsecond group";
    let pagination = check(&input(SlideKind::Lyrics, text, &m), &Fake::new());
    assert_eq!(line_counts(&pagination), vec![5, 1]);
    assert_eq!(pagination.slides[0].boundary, Boundary::First);
    assert_eq!(pagination.slides[1].boundary, Boundary::Authored);
    assert_eq!(
        pagination.slides[0].fit,
        SlideFit::DoesNotFit(vec![FitProblem::TooManyLines { lines: 5 }])
    );
    assert_eq!(pagination.slides[1].fit, SlideFit::Fits { size: 90 });
    assert_eq!(pagination.findings().len(), 1);

    let long = "word ".repeat(130);
    let long = long.trim_end();
    let pagination = check(&input(SlideKind::Lyrics, long, &m), &Fake::new());
    assert_eq!(pagination.slides.len(), 1);
    assert_eq!(line_counts(&pagination), vec![1]);
    assert_eq!(pagination.slides[0].fit, SlideFit::Fits { size: 72 });
}

#[test]
fn boundaries_distinguish_first_authored_and_proposed_slides() {
    let m = metrics(&[90, 80, 72, 64]);
    let text = "a\nb\n\nc\nd\ne";
    let pagination = propose(&input(SlideKind::Lyrics, text, &m), &Fake::new());
    assert_eq!(line_counts(&pagination), vec![2, 3]);
    assert_eq!(pagination.slides[0].boundary, Boundary::First);
    assert_eq!(pagination.slides[1].boundary, Boundary::Authored);

    let text = "a\nb\nc";
    let pagination = propose(&input(SlideKind::Lyrics, text, &m), &Fake::new());
    assert_eq!(line_counts(&pagination), vec![3]);

    let text = "a\nb\n\nc\nd\ne\n\nf";
    let pagination = check(&input(SlideKind::Lyrics, text, &m), &Fake::new());
    assert_eq!(
        pagination
            .slides
            .iter()
            .map(|slide| slide.boundary)
            .collect::<Vec<_>>(),
        vec![Boundary::First, Boundary::Authored, Boundary::Authored]
    );
}

#[test]
fn empty_or_whitespace_only_text_gives_no_slides() {
    let m = metrics(&[90, 64]);
    for kind in [
        SlideKind::Lyrics,
        SlideKind::Response,
        SlideKind::ReadingPassage,
        SlideKind::Psalm,
        SlideKind::GeneralText,
    ] {
        for text in ["", "   ", "\n\n", " \t\r\n\t "] {
            let fake = Fake::new();
            let pagination = propose(&input(kind, text, &m), &fake);
            assert!(pagination.slides.is_empty());
            assert!(pagination.findings().is_empty());
            assert_eq!(fake.count(), 0);
            let checked = check(&input(kind, text, &m), &fake);
            assert!(checked.slides.is_empty());
            assert!(checked.findings().is_empty());
            assert_eq!(fake.count(), 0);
        }
    }
}

#[test]
fn crlf_is_never_part_of_a_measured_body() {
    let m = metrics(&[90, 80, 72, 64]);
    let text = "line one\r\nline two\r\n\r\nline three\r\n";
    let fake = Fake::new();
    let pagination = propose(&input(SlideKind::Lyrics, text, &m), &fake);
    assert_eq!(
        slide_texts(text, &pagination),
        vec!["line one\nline two", "line three"]
    );
    for seen in fake.seen() {
        assert!(!seen.body.contains('\r'), "body was {:?}", seen.body);
    }
}

#[test]
fn requests_carry_the_input_metrics_sizes_header_and_footer() {
    let m = metrics(&[90, 80]);
    let fake = Fake::new();
    let input = PaginationInput {
        kind: SlideKind::Psalm,
        text: "body text",
        header: Some("HEADER"),
        footer: Some("FOOTER"),
        metrics: &m,
    };
    let pagination = propose(&input, &fake);
    assert_eq!(pagination.slides.len(), 1);
    let seen = fake.seen();
    assert!(!seen.is_empty());
    for request in &seen {
        assert_eq!(request.kind, SlideKind::Psalm);
        assert_eq!(request.header.as_deref(), Some("HEADER"));
        assert_eq!(request.footer.as_deref(), Some("FOOTER"));
        assert_eq!(request.inset_x, 120);
        assert_eq!(request.inset_y, 80);
        assert_eq!(request.sizes, vec![90, 80]);
        assert_eq!(request.body, "body text");
    }
    let measured_sizes = seen.iter().map(|request| request.size).collect::<Vec<_>>();
    assert!(measured_sizes.contains(&90));
}

#[test]
fn header_and_footer_presence_reduces_available_height() {
    let m = metrics(&[100]);
    let line = "word ".repeat(61);
    let line = line.trim_end();
    let without = input(SlideKind::GeneralText, line, &m);
    let with_header = PaginationInput {
        header: Some("H"),
        ..without
    };
    let with_both = PaginationInput {
        header: Some("H"),
        footer: Some("F"),
        ..without
    };
    let a = propose(&without, &Fake::with_chars(chars_ten));
    let b = propose(&with_header, &Fake::with_chars(chars_ten));
    let c = propose(&with_both, &Fake::with_chars(chars_ten));
    assert_eq!(a.slides.len(), 4);
    assert_eq!(b.slides.len(), 5);
    assert_eq!(c.slides.len(), 6);
}

#[test]
fn review_basis_tracks_only_relevant_inputs_and_normalizes_crlf() {
    let m = metrics(&[90, 80, 72, 64]);
    let base = input(SlideKind::Lyrics, "line one\r\nline two", &m);
    assert_eq!(review_state(None, &base), PaginationState::Draft);
    let basis = ReviewBasis::of(&base);
    assert_eq!(review_state(Some(&basis), &base), PaginationState::Approved);
    let same_text_lf = input(SlideKind::Lyrics, "line one\nline two", &m);
    assert_eq!(
        review_state(Some(&basis), &same_text_lf),
        PaginationState::Approved
    );

    let with_header = PaginationInput {
        header: Some("Title A"),
        ..base
    };
    let header_basis = ReviewBasis::of(&with_header);
    let changed_header = PaginationInput {
        header: Some("Title B"),
        ..base
    };
    assert_eq!(
        review_state(Some(&header_basis), &changed_header),
        PaginationState::Approved
    );
    assert_eq!(
        review_state(Some(&basis), &with_header),
        PaginationState::NeedsReview
    );

    let with_footer = PaginationInput {
        footer: Some("Footer A"),
        ..base
    };
    let footer_basis = ReviewBasis::of(&with_footer);
    let changed_footer = PaginationInput {
        footer: Some("Footer B"),
        ..base
    };
    assert_eq!(
        review_state(Some(&footer_basis), &changed_footer),
        PaginationState::Approved
    );
    assert_eq!(
        review_state(Some(&footer_basis), &base),
        PaginationState::NeedsReview
    );

    let changed_text = input(SlideKind::Lyrics, "line one\nline TWO", &m);
    assert_eq!(
        review_state(Some(&basis), &changed_text),
        PaginationState::NeedsReview
    );
    let lone_cr = input(SlideKind::Lyrics, "line one\rline two", &m);
    assert_eq!(
        review_state(Some(&basis), &lone_cr),
        PaginationState::NeedsReview
    );
    let changed_kind = input(SlideKind::GeneralText, "line one\r\nline two", &m);
    assert_eq!(
        review_state(Some(&basis), &changed_kind),
        PaginationState::NeedsReview
    );

    let other_insets = ThemeMetrics::new(121, 80, vec![90, 80, 72, 64]).expect("valid");
    let changed_inset = input(SlideKind::Lyrics, "line one\r\nline two", &other_insets);
    assert_eq!(
        review_state(Some(&basis), &changed_inset),
        PaginationState::NeedsReview
    );
    let other_sizes = ThemeMetrics::new(120, 80, vec![90, 80, 72]).expect("valid");
    let changed_sizes = input(SlideKind::Lyrics, "line one\r\nline two", &other_sizes);
    assert_eq!(
        review_state(Some(&basis), &changed_sizes),
        PaginationState::NeedsReview
    );
}

#[test]
fn slides_cover_every_non_whitespace_character_for_many_inputs() {
    let ladders = [&[90, 80, 72, 64][..], &[160, 140, 120, 100][..], &[100][..]];
    let texts = [
        String::new(),
        "short".to_owned(),
        "one\ntwo\n\nthree\n\n\nfour".to_owned(),
        "  leading\n\tmiddle\t\n\r\ntrailing  ".to_owned(),
        "line one\r\nline two\r\n\r\nline three\r\n".to_owned(),
        "Sentence one. Sentence two! Question? Next… End.".to_owned(),
        "Cebuano, English and Tagalog mixed: Ang Ginoo, Lord, Panginoon.".to_owned(),
        "A, B - C; D: E. F! G? H… I.".to_owned(),
        "3,000 and 10:30 are not cuts; well-known is not either.".to_owned(),
        "cafe\u{301} na\u{301}o combining marks stay attached.".to_owned(),
        "supercalifragilisticexpialidocious".to_owned(),
        "word ".repeat(80),
    ];
    let kinds = [
        SlideKind::Lyrics,
        SlideKind::Response,
        SlideKind::ReadingPassage,
        SlideKind::Psalm,
        SlideKind::GeneralText,
    ];
    for sizes in ladders {
        let safe = metrics(sizes);
        let tiny = metrics_y(480, sizes);
        for (metrics_index, ladder) in [&safe, &tiny].into_iter().enumerate() {
            for kind in kinds {
                for (text_index, text) in texts.iter().enumerate() {
                    let fake = if metrics_index == 1 {
                        Fake::with_chars(chars_ten)
                    } else {
                        Fake::new()
                    };
                    let pagination = propose(&input(kind, text.as_str(), ladder), &fake);
                    assert_eq!(
                        concatenated_without_whitespace(text, &pagination),
                        without_whitespace(text),
                        "propose {kind:?} text {text_index}"
                    );
                    let checked = check(&input(kind, text.as_str(), ladder), &fake);
                    assert_eq!(
                        concatenated_without_whitespace(text, &checked),
                        without_whitespace(text),
                        "check {kind:?} text {text_index}"
                    );
                    for slide in &pagination.slides {
                        for range in &slide.source.lines {
                            assert!(range.start < range.end || text.trim().is_empty());
                            assert!(text.is_char_boundary(range.start));
                            assert!(text.is_char_boundary(range.end));
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn proposal_work_is_bounded_for_two_thousand_sentences() {
    let m = metrics_y(480, &[100]);
    let mut text = String::new();
    for index in 0..2000 {
        text.push('S');
        text.push_str(&index.to_string());
        text.push_str(" ok. ");
    }
    let text = text.trim_end();
    let fake = Fake::with_chars(chars_eleven);
    let pagination = propose(&input(SlideKind::ReadingPassage, text, &m), &fake);
    assert_eq!(pagination.slides.len(), 2000);
    assert!(fake.count() < 40_000, "measured {} times", fake.count());
    assert!(
        fake.bytes() <= 40 * text.len(),
        "measured {} bytes for {} bytes of text",
        fake.bytes(),
        text.len()
    );
    assert_eq!(
        concatenated_without_whitespace(text, &pagination),
        without_whitespace(text)
    );
}

#[test]
fn propose_stays_near_linear_on_one_very_long_line() {
    let m = metrics(&[90, 80, 72, 64]);
    let text = "Amen, ".repeat(10_000);
    let fake = Fake::new();
    let pagination = propose(&input(SlideKind::Lyrics, &text, &m), &fake);
    assert!(pagination.slides.len() > 1);
    assert_eq!(
        concatenated_without_whitespace(&text, &pagination),
        without_whitespace(&text)
    );
    assert!(
        fake.bytes() <= 40 * text.len(),
        "measured {} bytes for {} bytes of text",
        fake.bytes(),
        text.len()
    );
}

#[test]
fn cuts_are_refused_when_the_text_after_has_no_letter_or_digit() {
    let m = metrics_y(480, &[100]);
    let fake = Fake::with_chars(chars_ten);
    let text = "Alleluia! …";
    for kind in [SlideKind::GeneralText, SlideKind::Lyrics] {
        let pagination = propose(&input(kind, text, &m), &fake);
        assert_eq!(
            slide_texts(text, &pagination),
            vec![text],
            "{kind:?}: a punctuation-only tail stays on the same slide"
        );
    }
}

#[test]
fn fit_result_reports_a_line_wider_than_the_zone_with_the_width_pair() {
    let m = metrics(&[90, 64]);
    let measurement = Measurement {
        lines: 1,
        content_height: 104,
        available_height: 920,
        widest_line: 1900,
        available_width: 1680,
        broken_word: None,
    };
    let pagination = check(
        &input(SlideKind::Lyrics, "W", &m),
        &Static {
            result: Ok(measurement),
        },
    );
    assert_eq!(
        pagination.slides[0].fit,
        SlideFit::DoesNotFit(vec![FitProblem::ExceedsSafeArea {
            axis: Axis::Width,
            content: 1900,
            available: 1680,
        }])
    );
}

#[test]
fn cuts_never_leave_a_piece_without_a_letter_or_digit() {
    let m = metrics_y(480, &[100]);
    let fake = Fake::with_chars(chars_ten);
    for kind in [SlideKind::GeneralText, SlideKind::Lyrics] {
        let text = if kind == SlideKind::Lyrics {
            format!("... {}end", "word ".repeat(160))
        } else {
            "... alpha beta gamma".to_owned()
        };
        let text = text.trim_end();
        let pagination = propose(&input(kind, text, &m), &fake);
        let texts = slide_texts(text, &pagination);
        assert!(
            texts
                .iter()
                .all(|body| body.chars().any(|c| c.is_alphanumeric())),
            "{kind:?}: slide without a letter or digit in {texts:?}"
        );
        assert_eq!(
            concatenated_without_whitespace(text, &pagination),
            without_whitespace(text),
            "{kind:?}"
        );
    }
}

#[test]
fn cuts_never_follow_a_lone_letter_marker_at_the_start_of_a_line() {
    let m = metrics_y(480, &[100]);
    let fake = Fake::with_chars(chars_five);
    let text = "R. We come";
    let pagination = propose(&input(SlideKind::GeneralText, text, &m), &fake);
    assert_eq!(slide_texts(text, &pagination), vec!["R. We", "come"]);
}

#[test]
fn non_breaking_spaces_are_not_cut_points() {
    let m = metrics_y(480, &[100]);
    let fake = Fake::with_chars(chars_five);
    for space in ['\u{00A0}', '\u{2007}', '\u{202F}'] {
        let text = format!("alpha{space}beta gamma");
        let pagination = propose(&input(SlideKind::GeneralText, &text, &m), &fake);
        assert_eq!(
            slide_texts(&text, &pagination)[0],
            format!("alpha{space}beta"),
            "space {space:?} must not be a cut point"
        );
        let joined = format!("alpha.{space}beta");
        let ten = Fake::with_chars(chars_ten);
        let punctuation = propose(&input(SlideKind::GeneralText, &joined, &m), &ten);
        assert_eq!(
            slide_texts(&joined, &punctuation),
            vec![joined.clone()],
            "punctuation before {space:?} must not cut"
        );
    }
}

#[test]
fn cuts_never_start_a_slide_with_a_combining_mark() {
    let m = metrics_y(480, &[100]);
    let fake = Fake::with_chars(chars_ten);
    let text = "alpha \u{0301}beta gamma";
    let pagination = propose(&input(SlideKind::GeneralText, text, &m), &fake);
    let texts = slide_texts(text, &pagination);
    assert!(
        texts.iter().all(|body| !body.starts_with('\u{0301}')),
        "slide starts with a combining mark: {texts:?}"
    );
    assert_eq!(
        concatenated_without_whitespace(text, &pagination),
        without_whitespace(text)
    );
}

#[test]
fn prose_that_cannot_fit_even_the_shortest_piece_stays_one_whole_group() {
    let m = metrics_y(480, &[100]);
    let fake = Fake::with_chars(chars_five);
    let text = "gather lanterns morning";
    let pagination = propose(&input(SlideKind::GeneralText, text, &m), &fake);
    assert_eq!(slide_texts(text, &pagination), vec![text]);
    assert!(matches!(pagination.slides[0].fit, SlideFit::DoesNotFit(_)));
}

#[test]
fn prose_where_measuring_fails_stays_one_whole_group() {
    let m = metrics_y(480, &[100]);
    let text = "alpha beta gamma\ndelta epsilon zeta";
    for kind in [
        SlideKind::Response,
        SlideKind::ReadingPassage,
        SlideKind::Psalm,
        SlideKind::GeneralText,
    ] {
        let fake = Fake::always_failing("broken");
        let pagination = propose(&input(kind, text, &m), &fake);
        assert_eq!(slide_texts(text, &pagination), vec![text], "{kind:?}");
        assert_eq!(pagination.slides.len(), 1, "{kind:?}");
        assert_eq!(
            pagination.slides[0].fit,
            SlideFit::DoesNotFit(vec![FitProblem::NotMeasured {
                reason: "broken".to_owned()
            }]),
            "{kind:?}"
        );
    }
}

#[test]
fn lyrics_odd_phrase_joins_a_split_pair_single_when_the_two_fit() {
    let m = metrics(&[90]);
    let three = "a ".repeat(200);
    let three = three.trim_end();
    let two = "a ".repeat(133);
    let two = two.trim_end();
    let one = "short";
    let text = format!("{three}\n{two}\n{one}");
    let pagination = propose(&input(SlideKind::Lyrics, &text, &m), &Fake::new());
    assert_eq!(line_counts(&pagination), vec![1, 2]);
    assert_eq!(
        slide_texts(&text, &pagination),
        vec![three, &format!("{two}\n{one}")]
    );
    for slide in &pagination.slides {
        assert_eq!(slide.fit, SlideFit::Fits { size: 90 });
    }
}

#[test]
fn pagination_findings_lists_non_fitting_slides_in_order() {
    let line = 0..1;
    let source = SlideSource {
        range: line.clone(),
        lines: vec![line],
    };
    let pagination = Pagination {
        slides: vec![
            PaginatedSlide {
                source: source.clone(),
                boundary: Boundary::First,
                fit: SlideFit::Fits { size: 90 },
            },
            PaginatedSlide {
                source: source.clone(),
                boundary: Boundary::Proposed,
                fit: SlideFit::DoesNotFit(vec![FitProblem::TooManyLines { lines: 5 }]),
            },
            PaginatedSlide {
                source,
                boundary: Boundary::Authored,
                fit: SlideFit::DoesNotFit(vec![FitProblem::BrokenWord {
                    word: "long".to_owned(),
                }]),
            },
        ],
    };
    let findings = pagination.findings();
    assert_eq!(findings.len(), 2);
    assert_eq!(findings[0].boundary, Boundary::Proposed);
    assert_eq!(findings[1].boundary, Boundary::Authored);
}

/// Measures as [`Fake`] does, except that any header holds a word too long for
/// a line.
struct NameTooWide(Fake);

impl SlideMeasure for NameTooWide {
    fn measure(&self, request: &MeasureRequest<'_>) -> Result<Measurement, MeasureError> {
        let mut measurement = self.0.measure(request)?;
        if request.header.is_some() {
            measurement.broken_word = request.header.map(str::to_owned);
        }
        Ok(measurement)
    }
}

#[test]
fn lyrics_are_not_divided_when_no_piece_of_them_could_fit() {
    let m = metrics(&[90, 80]);
    let text = "one line\ntwo, line\nthree line\nfour line\nfive line\n\nsix line";
    let input = PaginationInput {
        header: Some("Name"),
        ..input(SlideKind::Lyrics, text, &m)
    };
    let pagination = propose(&input, &NameTooWide(Fake::new()));
    assert_eq!(
        slide_texts(text, &pagination),
        [
            "one line\ntwo, line\nthree line\nfour line\nfive line",
            "six line"
        ]
    );
    assert!(
        pagination
            .slides
            .iter()
            .all(|slide| slide.boundary != Boundary::Proposed)
    );
}

#[test]
fn a_verse_with_a_wrapped_line_stays_together_within_four_rendered_lines() {
    let m = metrics(&[90]);
    let text = "one\ntwo three four\nfive";
    let fake = Fake::with_chars(chars_ten);
    let pagination = propose(&input(SlideKind::Lyrics, text, &m), &fake);
    assert_eq!(line_counts(&pagination), vec![3]);
}

#[test]
fn two_and_two_lines_beat_three_and_one_when_four_do_not_fit() {
    let m = metrics(&[90]);
    let text = "one\ntwo three four\nfive\nsix";
    let fake = Fake::with_chars(chars_ten);
    let pagination = propose(&input(SlideKind::Lyrics, text, &m), &fake);
    assert_eq!(
        slide_texts(text, &pagination),
        vec!["one\ntwo three four", "five\nsix"]
    );
}

#[test]
fn a_line_that_must_be_divided_ends_the_run_before_it_and_starts_another_after() {
    let m = metrics(&[90]);
    let phrase = format!("{}end,", "word ".repeat(79));
    let long = format!("{phrase} {phrase}");
    let text = format!("a\nb\nc\n{long}\nd\ne\nf\ng\nh");
    let pagination = propose(&input(SlideKind::Lyrics, &text, &m), &Fake::new());
    assert_eq!(
        slide_texts(&text, &pagination),
        vec!["a\nb\nc", &phrase, &phrase, "d\ne\nf", "g\nh"]
    );
}

#[test]
fn suggesting_breaks_again_on_a_suggestion_adds_nothing() {
    let m = metrics(&[90]);
    let phrase = format!("{}end,", "word ".repeat(79));
    let texts = [
        "1\n2\n3\n4\n5".to_owned(),
        "1\n2\n3\n4\n5\n6\n7\n8\n9\n\n10\n11".to_owned(),
        format!("a\nb\n{phrase} {phrase}\nc\nd\ne\nf\ng"),
    ];
    for text in texts {
        let first = propose(&input(SlideKind::Lyrics, &text, &m), &Fake::new());
        let written = suggested_breaks(&text, &first).expect("breaks to add");
        let again = propose(&input(SlideKind::Lyrics, written.text(), &m), &Fake::new());
        assert_eq!(suggested_breaks(written.text(), &again), None, "{text}");
    }
}

#[test]
fn an_approved_section_returns_to_review_when_any_lettering_changes() {
    let plain = metrics(&[90, 80, 72, 64]);
    let basis = ReviewBasis::of(&input(SlideKind::Lyrics, "line one", &plain));
    let default = SlideLettering::default();
    let regular = default.body;
    let changes = [
        Lettering {
            typeface: Typeface::EbGaramond,
            ..regular
        },
        Lettering {
            italic: true,
            ..regular
        },
        Lettering {
            letter_case: LetterCase::Capitals,
            ..regular
        },
        Lettering {
            weight: 500,
            ..regular
        },
        Lettering {
            spacing: LineSpacing::Tight,
            ..regular
        },
    ];
    for change in changes {
        for lettering in [
            SlideLettering {
                body: change,
                ..default
            },
            SlideLettering {
                label: change,
                ..default
            },
            SlideLettering {
                meta: change,
                ..default
            },
        ] {
            let changed = plain.clone().with_lettering(lettering);
            assert_eq!(
                review_state(
                    Some(&basis),
                    &input(SlideKind::Lyrics, "line one", &changed)
                ),
                PaginationState::NeedsReview,
                "{lettering:?}"
            );
        }
    }
}
