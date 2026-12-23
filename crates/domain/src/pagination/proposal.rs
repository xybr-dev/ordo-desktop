//! Automatic slide proposals from authored groups and canonical fit.
//!
//! Every generated slide is a [`SlideSource`] whose ranges index the authored
//! text. Cuts only fall at whitespace, and a group's bytes are never rewritten.

use std::ops::Range;

use super::validation::Meter;
use super::{
    Boundary, FitProblem, PaginatedSlide, Pagination, PaginationInput, SlideFit, SlideKind,
    SlideMeasure, SlideSource, is_combining_mark,
};

/// Propose slides, dividing authored groups when their units do not fit.
pub fn propose(input: &PaginationInput<'_>, measure: &dyn SlideMeasure) -> Pagination {
    let mut meter = Meter::new(input, measure);
    let mut slides = Vec::new();
    for (group_index, group) in super::slides(input.text).into_iter().enumerate() {
        let first_boundary = if group_index == 0 {
            Boundary::First
        } else {
            Boundary::Authored
        };
        let produced = match input.kind {
            SlideKind::Lyrics => propose_lyrics(input.text, &group, &mut meter),
            SlideKind::Response | SlideKind::Psalm => {
                propose_content_sized(input.text, &group, &mut meter)
            }
            SlideKind::ReadingPassage | SlideKind::GeneralText => {
                propose_prose(input.text, &group, &mut meter, DivideAt::Largest)
            }
        };
        for (index, (source, fit)) in produced.into_iter().enumerate() {
            let boundary = if index == 0 {
                first_boundary
            } else {
                Boundary::Proposed
            };
            slides.push(PaginatedSlide {
                source,
                boundary,
                fit,
            });
        }
    }
    Pagination { slides }
}

fn source_for_line(range: Range<usize>) -> SlideSource {
    SlideSource {
        range: range.clone(),
        lines: vec![range],
    }
}

fn source_for_lines(lines: Vec<Range<usize>>) -> SlideSource {
    let range = match (lines.first(), lines.last()) {
        (Some(first), Some(last)) => first.start..last.end,
        _ => 0..0,
    };
    SlideSource { range, lines }
}

#[derive(Clone, Copy)]
enum DivideAt {
    Largest,
    Smallest,
}

impl DivideAt {
    fn fits(self, meter: &mut Meter<'_, '_>, source: &SlideSource) -> bool {
        match self {
            Self::Largest => meter.fits_at_largest(source),
            Self::Smallest => meter.fits_at_smallest(source),
        }
    }
}

fn propose_content_sized(
    text: &str,
    group: &SlideSource,
    meter: &mut Meter<'_, '_>,
) -> Vec<(SlideSource, SlideFit)> {
    if let fit @ SlideFit::Fits { .. } = meter.best_fit(group) {
        return vec![(group.clone(), fit)];
    }
    propose_prose(text, group, meter, DivideAt::Smallest)
}

fn propose_prose(
    text: &str,
    group: &SlideSource,
    meter: &mut Meter<'_, '_>,
    divide_at: DivideAt,
) -> Vec<(SlideSource, SlideFit)> {
    let whole_fit = meter.best_fit(group);
    match &whole_fit {
        SlideFit::Fits { .. } => return vec![(group.clone(), whole_fit)],
        SlideFit::DoesNotFit(problems)
            if problems
                .iter()
                .any(|problem| matches!(problem, FitProblem::NotMeasured { .. })) =>
        {
            return vec![(group.clone(), whole_fit)];
        }
        _ => {}
    }
    if !prose_piece_fits(text, group, meter, divide_at) {
        return vec![(group.clone(), whole_fit)];
    }
    let mut produced = Vec::new();
    let mut current: Vec<Range<usize>> = Vec::new();
    for line in &group.lines {
        let line_source = source_for_line(line.clone());
        if divide_at.fits(meter, &line_source) {
            if current.is_empty() {
                current.push(line.clone());
            } else {
                let mut candidate = current.clone();
                candidate.push(line.clone());
                let candidate_source = source_for_lines(candidate.clone());
                if divide_at.fits(meter, &candidate_source) {
                    current = candidate;
                } else {
                    let source = source_for_lines(current);
                    let fit = meter.best_fit(&source);
                    produced.push((source, fit));
                    current = vec![line.clone()];
                }
            }
        } else {
            if !current.is_empty() {
                let source = source_for_lines(current);
                let fit = meter.best_fit(&source);
                produced.push((source, fit));
                current = Vec::new();
            }
            let line_text = text.get(line.clone()).unwrap_or("");
            let cuts = LineCuts::new(line_text);
            let mut pieces = Vec::new();
            let context = SliceContext {
                line,
                line_text,
                cuts: &cuts,
                divide_at,
            };
            split_prose_slice(meter, &context, 0, cuts.content_end, 0, &mut pieces);
            produced.extend(pieces);
        }
    }
    if !current.is_empty() {
        let source = source_for_lines(current);
        let fit = meter.best_fit(&source);
        produced.push((source, fit));
    }
    produced
}

/// Whether at least one finest prose piece fits, so dividing can help.
fn prose_piece_fits(
    text: &str,
    group: &SlideSource,
    meter: &mut Meter<'_, '_>,
    divide_at: DivideAt,
) -> bool {
    for line in &group.lines {
        let line_text = text.get(line.clone()).unwrap_or("");
        let cuts = LineCuts::new(line_text);
        let end = cuts.content_end;
        let mut cursor = 0;
        let mut carved = false;
        while cursor < end {
            let candidates = allowed_cuts(line_text, cursor, &cuts.space, end);
            let Some(&first) = candidates.first() else {
                break;
            };
            let source = source_for_line(line.start + cursor..line.start + first.end);
            if divide_at.fits(meter, &source) {
                return true;
            }
            cursor = first.next;
            carved = true;
        }
        if carved || cursor < end {
            let source = source_for_line(line.start + cursor..line.start + end);
            if divide_at.fits(meter, &source) {
                return true;
            }
        }
    }
    false
}

fn propose_lyrics(
    text: &str,
    group: &SlideSource,
    meter: &mut Meter<'_, '_>,
) -> Vec<(SlideSource, SlideFit)> {
    enum Unit {
        Fitting(Range<usize>),
        Divided(Vec<(SlideSource, SlideFit)>),
    }

    let mut units = Vec::new();
    for line in &group.lines {
        let source = source_for_line(line.clone());
        if meter.fits_at_largest(&source) {
            units.push(Unit::Fitting(line.clone()));
        } else {
            units.push(Unit::Divided(divide_lyrics_line(text, line.clone(), meter)));
        }
    }

    let mut produced = Vec::new();
    let mut run: Vec<Range<usize>> = Vec::new();
    for unit in units {
        match unit {
            Unit::Fitting(line) => run.push(line),
            Unit::Divided(pieces) => {
                flush_lyric_run(std::mem::take(&mut run), meter, &mut produced);
                produced.extend(pieces);
            }
        }
    }
    flush_lyric_run(run, meter, &mut produced);
    produced
}

fn flush_lyric_run(
    run: Vec<Range<usize>>,
    meter: &mut Meter<'_, '_>,
    produced: &mut Vec<(SlideSource, SlideFit)>,
) {
    if run.is_empty() {
        return;
    }
    let mut chunks: Vec<Vec<Range<usize>>> = Vec::new();
    let mut index = 0;
    while index < run.len() {
        if index + 1 < run.len() {
            let pair = vec![run[index].clone(), run[index + 1].clone()];
            let source = source_for_lines(pair.clone());
            if meter.fits_at_largest(&source) {
                chunks.push(pair);
            } else {
                chunks.push(vec![run[index].clone()]);
                chunks.push(vec![run[index + 1].clone()]);
            }
            index += 2;
            continue;
        }
        let leftover = run[index].clone();
        if let Some(last) = chunks.last_mut() {
            let mut joined = last.clone();
            joined.push(leftover.clone());
            let source = source_for_lines(joined.clone());
            if meter.fits_at_largest(&source) {
                *last = joined;
            } else {
                chunks.push(vec![leftover]);
            }
        } else {
            chunks.push(vec![leftover]);
        }
        index += 1;
    }
    for chunk in chunks {
        if chunk.len() == 1 {
            let source = source_for_line(chunk[0].clone());
            let fit = meter.best_fit(&source);
            produced.push((source, fit));
        } else {
            let source = source_for_lines(chunk);
            let fit = meter.best_fit(&source);
            produced.push((source, fit));
        }
    }
}

fn divide_lyrics_line(
    text: &str,
    line: Range<usize>,
    meter: &mut Meter<'_, '_>,
) -> Vec<(SlideSource, SlideFit)> {
    let line_text = text.get(line.clone()).unwrap_or("");
    let cuts = LineCuts::new(line_text);
    let end = cuts.content_end;
    let mut produced = Vec::new();
    if end == 0 {
        return produced;
    }
    let mut cursor = 0;
    while cursor < end {
        let remainder = source_for_line(line.start + cursor..line.start + end);
        if meter.fits_at_largest(&remainder) {
            let fit = meter.best_fit(&remainder);
            produced.push((remainder, fit));
            break;
        }
        let remaining = &cuts.phrase[cuts.phrase.partition_point(|cut| cut.end <= cursor)..];
        let candidates = allowed_cuts(line_text, cursor, remaining, end);
        if candidates.is_empty() {
            let source = source_for_line(line.start + cursor..line.start + end);
            let fit = meter.best_fit(&source);
            produced.push((source, fit));
            break;
        }
        let chosen = match longest_fitting_cut(meter, &line, cursor, &candidates, DivideAt::Largest)
        {
            Some(cut) => cut,
            None => candidates[0],
        };
        let source = source_for_line(line.start + cursor..line.start + chosen.end);
        let fit = meter.best_fit(&source);
        produced.push((source, fit));
        cursor = chosen.next;
    }
    produced
}

struct SliceContext<'a> {
    line: &'a Range<usize>,
    line_text: &'a str,
    cuts: &'a LineCuts,
    divide_at: DivideAt,
}

fn split_prose_slice(
    meter: &mut Meter<'_, '_>,
    context: &SliceContext<'_>,
    start: usize,
    end: usize,
    level: usize,
    produced: &mut Vec<(SlideSource, SlideFit)>,
) {
    if start >= end {
        return;
    }
    let whole = source_for_line(context.line.start + start..context.line.start + end);
    if context.divide_at.fits(meter, &whole) {
        let fit = meter.best_fit(&whole);
        produced.push((whole, fit));
        return;
    }
    if level > 2 {
        let fit = meter.best_fit(&whole);
        produced.push((whole, fit));
        return;
    }
    let class: &[CutPoint] = match level {
        0 => &context.cuts.sentence,
        1 => &context.cuts.phrase,
        _ => &context.cuts.space,
    };
    let mut cursor = start;
    while cursor < end {
        let remainder = source_for_line(context.line.start + cursor..context.line.start + end);
        if context.divide_at.fits(meter, &remainder) {
            let fit = meter.best_fit(&remainder);
            produced.push((remainder, fit));
            break;
        }
        let remaining = &class[class.partition_point(|cut| cut.end <= cursor)..];
        let candidates = allowed_cuts(context.line_text, cursor, remaining, end);
        if candidates.is_empty() {
            split_prose_slice(meter, context, cursor, end, level + 1, produced);
            break;
        }
        match longest_fitting_cut(meter, context.line, cursor, &candidates, context.divide_at) {
            Some(chosen) => {
                let source =
                    source_for_line(context.line.start + cursor..context.line.start + chosen.end);
                let fit = meter.best_fit(&source);
                produced.push((source, fit));
                cursor = chosen.next;
            }
            None => {
                let first = candidates[0];
                split_prose_slice(meter, context, cursor, first.end, level + 1, produced);
                cursor = first.next;
            }
        }
    }
}

#[derive(Clone, Copy)]
struct CutPoint {
    end: usize,
    next: usize,
}

struct LineCuts {
    content_end: usize,
    sentence: Vec<CutPoint>,
    phrase: Vec<CutPoint>,
    space: Vec<CutPoint>,
}

impl LineCuts {
    fn new(line: &str) -> Self {
        let content_end = line.trim_end().len();
        Self {
            content_end,
            sentence: punctuation_cuts(line, content_end, Punctuation::SentenceEnd),
            phrase: punctuation_cuts(line, content_end, Punctuation::Phrase),
            space: space_cuts(line, content_end),
        }
    }
}

fn longest_fitting_cut(
    meter: &mut Meter<'_, '_>,
    line: &Range<usize>,
    start: usize,
    cuts: &[CutPoint],
    divide_at: DivideAt,
) -> Option<CutPoint> {
    let mut low = 0;
    let mut high = cuts.len();
    while low < high {
        let middle = low + (high - low) / 2;
        let source = source_for_line(line.start + start..line.start + cuts[middle].end);
        if divide_at.fits(meter, &source) {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    if low == 0 {
        return None;
    }
    let chosen = cuts[low - 1];
    let source = source_for_line(line.start + start..line.start + chosen.end);
    if divide_at.fits(meter, &source) {
        Some(chosen)
    } else {
        None
    }
}

/// Candidate cuts that keep a slide's content whole and attach combining
/// marks to their base character.
fn allowed_cuts(line: &str, cursor: usize, cuts: &[CutPoint], end: usize) -> Vec<CutPoint> {
    let remaining = &cuts[cuts.partition_point(|cut| cut.end <= cursor)..];
    let count = remaining.partition_point(|cut| cut.next < end);
    remaining[..count]
        .iter()
        .copied()
        .filter(|cut| cut_allowed(line, cursor, *cut))
        .collect()
}

fn cut_allowed(line: &str, cursor: usize, cut: CutPoint) -> bool {
    let Some(part) = line.get(cursor..cut.end) else {
        return false;
    };
    if !part.chars().any(|character| character.is_alphanumeric()) {
        return false;
    }
    if cursor == 0 && is_lone_marker(part) {
        return false;
    }
    if let Some(next) = line.get(cut.next..).and_then(|tail| tail.chars().next())
        && is_combining_mark(next)
    {
        return false;
    }
    true
}

fn is_lone_marker(part: &str) -> bool {
    let mut characters = part.chars();
    matches!(
        (characters.next(), characters.next(), characters.next()),
        (Some(letter), Some('.'), None) if letter.is_alphabetic()
    )
}

#[derive(Clone, Copy)]
enum Punctuation {
    SentenceEnd,
    Phrase,
}

fn is_punctuation(character: char, class: Punctuation) -> bool {
    match class {
        Punctuation::SentenceEnd => matches!(character, '.' | '!' | '?' | '…' | '⋯'),
        Punctuation::Phrase => matches!(
            character,
            '.' | '!' | '?' | ';' | ':' | ',' | '…' | '⋯' | '–' | '—'
        ),
    }
}

/// Whitespace that may separate two slides; non-breaking spaces bind words.
fn is_cut_whitespace(character: char) -> bool {
    character.is_whitespace() && !matches!(character, '\u{00A0}' | '\u{2007}' | '\u{202F}')
}

fn is_closer(character: char) -> bool {
    matches!(
        character,
        '"' | '\'' | '”' | '’' | '»' | '›' | ')' | ']' | '}' | '）' | '］' | '｝'
    )
}

fn punctuation_cuts(line: &str, content_end: usize, class: Punctuation) -> Vec<CutPoint> {
    let mut cuts = Vec::new();
    for (index, character) in line.char_indices() {
        if index >= content_end {
            break;
        }
        if !is_punctuation(character, class) {
            continue;
        }
        let mut end = index + character.len_utf8();
        while let Some(next) = line.get(end..).and_then(|tail| tail.chars().next()) {
            if is_closer(next) {
                end += next.len_utf8();
            } else {
                break;
            }
        }
        let next = line.get(end..).and_then(|tail| tail.chars().next());
        if !next.is_some_and(is_cut_whitespace) {
            continue;
        }
        let mut after = end;
        let Some(tail) = line.get(end..) else {
            continue;
        };
        for whitespace in tail.chars() {
            if is_cut_whitespace(whitespace) {
                after += whitespace.len_utf8();
            } else {
                break;
            }
        }
        if after < content_end {
            cuts.push(CutPoint { end, next: after });
        }
    }
    cuts
}

fn space_cuts(line: &str, content_end: usize) -> Vec<CutPoint> {
    let mut cuts = Vec::new();
    let mut characters = line.char_indices().peekable();
    while let Some((start, character)) = characters.next() {
        if start >= content_end {
            break;
        }
        if !is_cut_whitespace(character) {
            continue;
        }
        let mut end = start + character.len_utf8();
        while let Some(&(index, next)) = characters.peek() {
            if index >= content_end || !is_cut_whitespace(next) {
                break;
            }
            end += next.len_utf8();
            characters.next();
        }
        if start > 0 && end < content_end {
            cuts.push(CutPoint {
                end: start,
                next: end,
            });
        }
    }
    cuts
}
