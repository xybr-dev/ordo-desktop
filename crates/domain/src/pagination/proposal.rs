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

/// Whether at least one finest piece fits, so dividing can help.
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
        let eligible = EligibleCuts::new(line_text, &cuts.space, 0, end);
        let mut cursor = 0;
        let mut carved = false;
        while cursor < end {
            let Some(first) = eligible.first_from(cursor) else {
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

    // With nothing that can fit, such as under a name too wide to show,
    // dividing only breaks up phrases.
    if !prose_piece_fits(text, group, meter, DivideAt::Smallest) {
        return vec![(group.clone(), meter.best_fit(group))];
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
    let eligible = EligibleCuts::new(line_text, &cuts.phrase, 0, end);
    let mut cursor = 0;
    while cursor < end {
        match longest_fitting_cut(
            meter,
            &line,
            cursor,
            eligible.candidates_from(cursor),
            DivideAt::Largest,
        ) {
            LongestCut::AllFit(last) => {
                let remainder = source_for_line(line.start + cursor..line.start + end);
                if meter.fits_at_largest(&remainder) {
                    let fit = meter.best_fit(&remainder);
                    produced.push((remainder, fit));
                    break;
                }
                let source = source_for_line(line.start + cursor..line.start + last.end);
                let fit = meter.best_fit(&source);
                produced.push((source, fit));
                cursor = last.next;
            }
            LongestCut::Fit(chosen) => {
                let source = source_for_line(line.start + cursor..line.start + chosen.end);
                let fit = meter.best_fit(&source);
                produced.push((source, fit));
                cursor = chosen.next;
            }
            LongestCut::None => {
                if let Some(first) = eligible.first_from(cursor) {
                    let source = source_for_line(line.start + cursor..line.start + first.end);
                    let fit = meter.best_fit(&source);
                    produced.push((source, fit));
                    cursor = first.next;
                } else {
                    let source = source_for_line(line.start + cursor..line.start + end);
                    let fit = meter.best_fit(&source);
                    produced.push((source, fit));
                    break;
                }
            }
        }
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
    if level > 2 {
        let whole = source_for_line(context.line.start + start..context.line.start + end);
        let fit = meter.best_fit(&whole);
        produced.push((whole, fit));
        return;
    }
    let class: &[CutPoint] = match level {
        0 => &context.cuts.sentence,
        1 => &context.cuts.phrase,
        _ => &context.cuts.space,
    };
    let eligible = EligibleCuts::new(context.line_text, class, start, end);
    let mut cursor = start;
    while cursor < end {
        match longest_fitting_cut(
            meter,
            context.line,
            cursor,
            eligible.candidates_from(cursor),
            context.divide_at,
        ) {
            LongestCut::AllFit(last) => {
                let remainder =
                    source_for_line(context.line.start + cursor..context.line.start + end);
                if context.divide_at.fits(meter, &remainder) {
                    let fit = meter.best_fit(&remainder);
                    produced.push((remainder, fit));
                    break;
                }
                let source =
                    source_for_line(context.line.start + cursor..context.line.start + last.end);
                let fit = meter.best_fit(&source);
                produced.push((source, fit));
                cursor = last.next;
            }
            LongestCut::Fit(chosen) => {
                let source =
                    source_for_line(context.line.start + cursor..context.line.start + chosen.end);
                let fit = meter.best_fit(&source);
                produced.push((source, fit));
                cursor = chosen.next;
            }
            LongestCut::None => {
                if let Some(first) = eligible.first_from(cursor) {
                    split_prose_slice(meter, context, cursor, first.end, level + 1, produced);
                    cursor = first.next;
                } else {
                    let remainder =
                        source_for_line(context.line.start + cursor..context.line.start + end);
                    if context.divide_at.fits(meter, &remainder) {
                        let fit = meter.best_fit(&remainder);
                        produced.push((remainder, fit));
                        break;
                    }
                    split_prose_slice(meter, context, cursor, end, level + 1, produced);
                    break;
                }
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

enum LongestCut {
    AllFit(CutPoint),
    Fit(CutPoint),
    None,
}

fn longest_fitting_cut<I>(
    meter: &mut Meter<'_, '_>,
    line: &Range<usize>,
    start: usize,
    mut candidates: I,
    divide_at: DivideAt,
) -> LongestCut
where
    I: Iterator<Item = CutPoint>,
{
    let mut seen: Vec<CutPoint> = Vec::new();
    let Some(first) = candidate_at(&mut candidates, &mut seen, 0) else {
        return LongestCut::None;
    };
    if !cut_piece_fits(meter, line, start, first, divide_at) {
        return LongestCut::None;
    }
    let mut best_index = 0;
    let mut probe_index = 1usize;
    loop {
        match candidate_at(&mut candidates, &mut seen, probe_index) {
            Some(cut) => {
                if cut_piece_fits(meter, line, start, cut, divide_at) {
                    best_index = probe_index;
                    probe_index = probe_index.saturating_mul(2).saturating_add(1);
                } else {
                    let chosen = search_fitting_window(
                        meter,
                        line,
                        start,
                        &seen,
                        best_index,
                        probe_index,
                        divide_at,
                    );
                    return LongestCut::Fit(chosen);
                }
            }
            None => {
                let last_index = seen.len() - 1;
                if best_index == last_index {
                    return LongestCut::AllFit(seen[last_index]);
                }
                let last = seen[last_index];
                if cut_piece_fits(meter, line, start, last, divide_at) {
                    return LongestCut::AllFit(last);
                }
                let chosen = search_fitting_window(
                    meter, line, start, &seen, best_index, last_index, divide_at,
                );
                return LongestCut::Fit(chosen);
            }
        }
    }
}

fn candidate_at<I>(candidates: &mut I, seen: &mut Vec<CutPoint>, index: usize) -> Option<CutPoint>
where
    I: Iterator<Item = CutPoint>,
{
    while seen.len() <= index {
        let cut = candidates.next()?;
        seen.push(cut);
    }
    seen.get(index).copied()
}

fn cut_piece_fits(
    meter: &mut Meter<'_, '_>,
    line: &Range<usize>,
    start: usize,
    cut: CutPoint,
    divide_at: DivideAt,
) -> bool {
    let source = source_for_line(line.start + start..line.start + cut.end);
    divide_at.fits(meter, &source)
}

fn search_fitting_window(
    meter: &mut Meter<'_, '_>,
    line: &Range<usize>,
    start: usize,
    candidates: &[CutPoint],
    best_index: usize,
    failing_index: usize,
    divide_at: DivideAt,
) -> CutPoint {
    let mut low = best_index + 1;
    let mut high = failing_index;
    let mut best = best_index;
    while low < high {
        let middle = low + (high - low) / 2;
        let cut = candidates[middle];
        if cut_piece_fits(meter, line, start, cut, divide_at) {
            best = middle;
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    candidates[best]
}

struct EligibleCuts<'a> {
    line: &'a str,
    entries: Vec<EligibleCut>,
}

#[derive(Clone, Copy)]
struct EligibleCut {
    cut: CutPoint,
    last_alnum_before_end: Option<usize>,
}

impl<'a> EligibleCuts<'a> {
    fn new(line: &'a str, cuts: &[CutPoint], start: usize, end: usize) -> Self {
        let mut entries = Vec::new();
        let Some(content) = line.get(start..end) else {
            return Self { line, entries };
        };
        let alnum_positions: Vec<usize> = content
            .char_indices()
            .filter(|(_, character)| character.is_alphanumeric())
            .map(|(offset, _)| start + offset)
            .collect();
        let Some(&last_alnum) = alnum_positions.last() else {
            return Self { line, entries };
        };
        let first = cuts.partition_point(|cut| cut.end <= start);
        for &cut in &cuts[first..] {
            if cut.next >= end {
                break;
            }
            if last_alnum < cut.next {
                continue;
            }
            if line
                .get(cut.next..)
                .and_then(|tail| tail.chars().next())
                .is_some_and(is_combining_mark)
            {
                continue;
            }
            let last_alnum_before_end = alnum_positions
                .partition_point(|&position| position < cut.end)
                .checked_sub(1)
                .map(|index| alnum_positions[index]);
            entries.push(EligibleCut {
                cut,
                last_alnum_before_end,
            });
        }
        Self { line, entries }
    }

    fn candidates_from(&self, cursor: usize) -> impl Iterator<Item = CutPoint> + '_ {
        let first = self
            .entries
            .partition_point(|entry| entry.cut.end <= cursor);
        self.entries[first..].iter().filter_map(move |entry| {
            if entry
                .last_alnum_before_end
                .is_none_or(|position| position < cursor)
            {
                return None;
            }
            let part = self.line.get(cursor..entry.cut.end)?;
            if cursor == 0 && is_lone_marker(part) {
                return None;
            }
            Some(entry.cut)
        })
    }

    fn first_from(&self, cursor: usize) -> Option<CutPoint> {
        self.candidates_from(cursor).next()
    }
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
