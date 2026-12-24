//! Writing a proposal's slide boundaries into the lyrics.
//!
//! Automatic pagination only returns byte-range views; this turns its proposed
//! boundaries into the blank lines the operator would type. The only changes
//! are added line breaks and, inside a line, one run of spaces replaced by the
//! break. Every offset is a UTF-8 byte offset.

use std::ops::Range;

use super::{Boundary, Pagination};

/// Lyrics with a proposal's slide breaks written in.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SuggestedBreaks {
    text: String,
    edits: Vec<Edit>,
}

/// One break: the bytes of the original it replaces and how many it adds.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Edit {
    replaced: Range<usize>,
    inserted: usize,
}

impl SuggestedBreaks {
    /// The lyrics with the breaks in.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// How many slide breaks were added.
    pub fn count(&self) -> usize {
        self.edits.len()
    }

    /// Where a caret at `offset` in the original text now sits, so that it
    /// stays with the text around it. A caret at a line start that gained a
    /// break moves down with its line.
    pub fn offset_after(&self, offset: usize) -> usize {
        let (mut added, mut removed) = (0, 0);
        for edit in &self.edits {
            if offset >= edit.replaced.end {
                added += edit.inserted;
                removed += edit.replaced.len();
            } else if offset > edit.replaced.start {
                return edit.replaced.start + added - removed + edit.inserted;
            }
        }
        offset + added - removed
    }
}

/// Writes the proposed boundaries of `proposal`, made for `text`, into it.
///
/// Authored boundaries and lines are kept. `None` when there is nothing to add,
/// or when `proposal` does not index `text`.
pub fn suggested_breaks(text: &str, proposal: &Pagination) -> Option<SuggestedBreaks> {
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut written = String::with_capacity(text.len());
    let mut edits = Vec::new();
    let mut copied = 0;
    for pair in proposal.slides.windows(2) {
        if pair[1].boundary != Boundary::Proposed {
            continue;
        }
        let (end, start) = (pair[0].source.range.end, pair[1].source.range.start);
        let gap = text.get(end..start)?;
        if !gap.chars().all(char::is_whitespace) {
            return None;
        }
        // Between two lines one more break makes the blank line; inside a
        // line the spaces give way to both.
        let (replaced, inserted) = if gap.contains('\n') {
            (start..start, newline.to_owned())
        } else if gap.is_empty() {
            continue;
        } else {
            (end..start, newline.repeat(2))
        };
        written.push_str(text.get(copied..replaced.start)?);
        written.push_str(&inserted);
        copied = replaced.end;
        edits.push(Edit {
            replaced,
            inserted: inserted.len(),
        });
    }
    if edits.is_empty() {
        return None;
    }
    written.push_str(text.get(copied..)?);
    Some(SuggestedBreaks {
        text: written,
        edits,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pagination::{PaginatedSlide, SlideFit, SlideSource};

    fn proposal(slides: &[(Range<usize>, Boundary)]) -> Pagination {
        Pagination {
            slides: slides
                .iter()
                .map(|(range, boundary)| PaginatedSlide {
                    source: SlideSource {
                        range: range.clone(),
                        lines: vec![range.clone()],
                    },
                    boundary: *boundary,
                    fit: SlideFit::Fits { size: 72 },
                })
                .collect(),
        }
    }

    #[test]
    fn a_boundary_between_two_lines_becomes_a_blank_line() {
        let proposed = proposal(&[(0..3, Boundary::First), (4..7, Boundary::Proposed)]);
        let breaks = suggested_breaks("one\ntwo", &proposed).expect("breaks");
        assert_eq!(breaks.text(), "one\n\ntwo");
        assert_eq!(breaks.count(), 1);
    }

    #[test]
    fn a_boundary_inside_a_line_replaces_its_spaces_with_a_blank_line() {
        let proposed = proposal(&[(0..4, Boundary::First), (6..9, Boundary::Proposed)]);
        let breaks = suggested_breaks("one,  two", &proposed).expect("breaks");
        assert_eq!(breaks.text(), "one,\n\ntwo");
    }

    #[test]
    fn lyrics_with_carriage_returns_gain_breaks_of_the_same_kind() {
        let proposed = proposal(&[(0..4, Boundary::First), (5..8, Boundary::Proposed)]);
        let breaks = suggested_breaks("one\r\ntwo", &proposed).expect("breaks");
        assert_eq!(breaks.text(), "one\r\n\r\ntwo");
    }

    #[test]
    fn a_proposal_with_only_authored_boundaries_changes_nothing() {
        let proposed = proposal(&[(0..3, Boundary::First), (5..8, Boundary::Authored)]);
        assert_eq!(suggested_breaks("one\n\ntwo", &proposed), None);
    }

    #[test]
    fn a_proposal_made_for_other_text_changes_nothing() {
        let proposed = proposal(&[(0..3, Boundary::First), (40..43, Boundary::Proposed)]);
        assert_eq!(suggested_breaks("one\ntwo", &proposed), None);
    }

    #[test]
    fn the_caret_stays_with_the_words_around_it() {
        let proposed = proposal(&[
            (0..4, Boundary::First),
            (6..9, Boundary::Proposed),
            (10..13, Boundary::Proposed),
        ]);
        let breaks = suggested_breaks("one,  two\nsix", &proposed).expect("breaks");
        assert_eq!(breaks.text(), "one,\n\ntwo\n\nsix");
        // Before the first break, in the replaced spaces, in the second word,
        // and at the start of the line that moved down.
        assert_eq!(
            [2, 4, 5, 7, 10].map(|offset| breaks.offset_after(offset)),
            [2, 4, 6, 7, 11]
        );
    }
}
