//! Canonical template corpus (T0.4 PR 5).
//!
//! The fixed template relationships `DESIGN.md` adopts, composed through the
//! same Renderer Interface as every other slide: each template maps resolved
//! content onto header, body, and footer zones with a per-zone size,
//! alignment, and vertical placement, and [`render_template`] returns one complete frame plus
//! diagnostics or one structured failure, exactly like [`crate::render`].
//!
//! Zone mapping per kind:
//!
//! - Lyrics: section label at top-left, authored-case body optically centered
//!   in the remainder, no footer, at the largest [`LYRIC_SIZES`] rung that
//!   fits the body zone in at most four rendered lines without a broken word,
//!   else 90. A missing label collapses the header so the body keeps the
//!   space; that absent-label composition is the label-off variant.
//! - Response: resolved header, authored-case emphasized body at the
//!   largest [`RESPONSE_SIZES`] rung that fits, weight 800, centered
//!   horizontally and vertically, no footer.
//! - Reading identification: no header, proclamation title preserved
//!   exactly as authored (mixed case, never uppercased) at the
//!   135px/800 level, left-aligned to the safe-area left edge and centered
//!   vertically in the body, reference at bottom-left.
//! - Reading passage: no header, passage in the body at the
//!   88px/400 level (ReadingPassage only), reference at
//!   bottom-left on every slide. A projected cantor verse uses this kind.
//! - Psalm: resolved header at top-left, refrain at the largest
//!   [`PSALM_SIZES`] rung that fits, weight 700, centered in the remainder,
//!   reference at bottom-left.
//! - Song identification: one bottom-left identity block in the footer, with
//!   the authored-case title leading at 100px/700 and the
//!   composer/source plus optional credit following at meta size. The body
//!   stays empty.
//! - Celebration title: title preserved exactly as authored (mixed case,
//!   never uppercased) at the 135px/800 level plus an optional
//!   Normal-Case subtitle at 68px/300, both left-aligned to the safe-area
//!   left edge with the subtitle below the title; title plus subtitle center
//!   together vertically above the bottom-left localized date. The subtitle
//!   reuses the header slot renderer-locally: absent, empty, or
//!   whitespace-only reserves no space.
//! - General text: optional header, center-left body at 70px, and optional footer as given.
//! - General image: optional header and caption footer, plus the required
//!   resolved foreground element, which joins the frame with
//!   aspect-ratio-contained bounds inside the body zone for the raster pass
//!   to resolve. A missing asset is a structured failure.
//! - Black: everything empty, carrying the black background intent in the
//!   frame for the raster pass to paint.
//!
//! Contract points, not oversights:
//!
//! - Headers arrive resolved and are copied verbatim: the corpus never
//!   supplies header text and performs no lookup of any kind. The two header
//!   slots name zone provenance for the response/psalm pair; every other kind
//!   with chrome reuses the response slot, and no template populates both.
//! - Reading templates take the resolved proclamation title and reference
//!   only. There is no field that could name which reading a slide is, so no
//!   proclamation-number label can reach congregation output.
//! - There is no foreground slot for a theme picture: it stays background
//!   paint outside this module, so a theme picture can never arrive as
//!   foreground content.
//!
//! Relative hierarchy with the levels approved at the T0.4 manual gate
//! (`docs/qualification/T0.4-MANUAL-GATE.md`): display (90px, the
//! shared display baseline and gallery baseline, +25% from the 72px PR 5
//! provisional) starts the Lyrics ladder and floors the Psalm ladder;
//! passage (70px, +25% from 56px) carries general text, smaller than
//! identification titles; Psalm (140–90px/700) and Response
//! (160–100px/800) bodies take the largest ladder rung that fits; Song
//! titles lead at 100px/700; Reading passage carries its own
//! 88px at regular weight (`70 * 1.25 = 87.5`, rounded), used only for
//! `ReadingPassage`; meta (50px, +25% from 40px) carries labels,
//! headers, references, credits, dates, and captions. Celebration title and
//! Reading identification share the one exception: title 135px/800
//! (50% above display), left-aligned to the safe-area left edge, with the
//! Celebration-only optional Normal-Case subtitle at 68px/300 (75% of
//! display). PR 5 carried the provisional 72/56/40 levels; the gallery
//! approved 90/70/50 and these exceptions after the long Cebuano/English
//! cases read comfortably. The `PROVISIONAL_*` names are historical.
//!
//! The Lyrics ladder picks the largest rung that fits the body zone in at
//! most four rendered lines without a broken word, else 90. Line ceilings
//! warn beside a complete frame without changing its fit:
//! lyrics target two logical phrases and no more than four rendered lines,
//! and song titles warn past three rendered lines while celebration titles
//! warn past three rendered title lines (subtitle lines never count). Each
//! warning fires at its boundary: the count at the ceiling is quiet, one
//! past it warns.

use crate::interface::{
    self, CompositionPlan, Diagnostics, ForegroundImage, Frame, RenderError, SemanticContent,
    SlideBackground, TargetDensity, Theme, ZoneStyle,
};
use crate::shaping::{self, Alignment, VAlign};

/// display size (approved at T0.4): the 90px shared display baseline (+25%
/// from the 72px PR 5 provisional baseline). Lyrics start their ladder here
/// and the Psalm ladder floors at it.
pub const PROVISIONAL_DISPLAY_SIZE: u32 = shaping::BODY_FONT_SIZE;
/// passage size (approved at T0.4): general text, smaller
/// than identification titles. 70px, +25% from the 56px PR 5 provisional.
pub const PROVISIONAL_PASSAGE_SIZE: u32 = 70;
/// Reading-passage-only size (approved at T0.4): 88px at regular
/// weight (`70 * 1.25 = 87.5`, rounded). Used only for
/// [`TemplateKind::ReadingPassage`]; [`TemplateKind::GeneralText`] stays at
/// [`PROVISIONAL_PASSAGE_SIZE`].
pub const READING_PASSAGE_SIZE: u32 = 88;
/// Response size ladder (approved at T0.4), largest first: bold
/// bodies take the largest rung whose block fits the body zone, so short
/// responses grow and long ones step down to the 100px floor.
pub const RESPONSE_SIZES: [u32; 4] = [160, 140, 120, 100];
/// Psalm size ladder (approved at T0.4), largest first: bold
/// bodies take the largest rung that fits, down to the 90px display floor.
pub const PSALM_SIZES: [u32; 4] = [140, 120, 105, 90];
/// Lyrics size ladder (T3.1), largest first: Lyrics take the largest rung
/// that fits the body zone in at most four rendered lines without a broken
/// word, down to the 64px minimum.
pub const LYRIC_SIZES: [u32; 4] = [90, 80, 72, 64];
const _: () = assert!(LYRIC_SIZES[LYRIC_SIZES.len() - 1] == domain::pagination::MINIMUM_SIZE);
/// Song identification title size (approved at T0.4): 100px, bold,
/// authored case. Used only for the footer lead of
/// [`TemplateKind::SongIdentification`].
pub const SONG_TITLE_SIZE: u32 = 100;
/// meta size (approved at T0.4): section labels, resolved headers, references,
/// credits, dates, and captions. 50px, +25% from the 40px PR 5 provisional.
pub const PROVISIONAL_META_SIZE: u32 = 50;
/// celebration-title size (approved at T0.4):
/// 135px at weight 800, 50% above the 90px display baseline, left-aligned
/// to the safe-area left edge. Shared by Reading identification titles.
pub const CELEBRATION_TITLE_SIZE: u32 = 135;
/// celebration-subtitle size (approved at T0.4):
/// 68px at weight 300 in Normal Case (75% of the 90px display baseline),
/// same left edge below the title.
pub const CELEBRATION_SUBTITLE_SIZE: u32 = 68;

/// The adopted congregation templates, plus the black slide.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TemplateKind {
    Lyrics,
    Response,
    ReadingIdentification,
    ReadingPassage,
    Psalm,
    SongIdentification,
    CelebrationTitle,
    GeneralText,
    GeneralImage,
    Black,
}

/// Resolved content for one template of [`TemplateKind`].
///
/// `header` is the section label or resolved header where the kind has
/// chrome; `body` is the main resolved text (the song title for
/// SongIdentification, empty for GeneralImage and Black); `footer` is the
/// reference, credit block, localized date, caption, or general footer.
/// `image` is the resolved foreground element, required for GeneralImage
/// and ignored by every other kind. Absent chrome is `None`, never an
/// invented default.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TemplateContent {
    pub kind: TemplateKind,
    pub header: Option<String>,
    pub body: String,
    pub footer: Option<String>,
    pub image: Option<ForegroundImage>,
}

/// One template's zone plan: per-zone styles, the footer lead for the song
/// identity block, the optional second body segment for the celebration
/// title plus subtitle, and the body's vertical placement inside its rect.
struct Composition {
    semantic: SemanticContent,
    header: ZoneStyle,
    body: ZoneStyle,
    footer: ZoneStyle,
    footer_lead: Option<(ZoneStyle, u32)>,
    body_tail: Option<(ZoneStyle, u32)>,
    body_valign: VAlign,
}

fn meta_left() -> ZoneStyle {
    ZoneStyle {
        size: PROVISIONAL_META_SIZE,
        align: Alignment::Left,
        weight: shaping::REGULAR_WEIGHT,
    }
}

fn song_title() -> ZoneStyle {
    ZoneStyle {
        size: SONG_TITLE_SIZE,
        align: Alignment::Left,
        weight: shaping::SONG_TITLE_WEIGHT,
    }
}

fn celebration_title() -> ZoneStyle {
    ZoneStyle {
        size: CELEBRATION_TITLE_SIZE,
        align: Alignment::Left,
        weight: shaping::CELEBRATION_TITLE_WEIGHT,
    }
}

fn celebration_subtitle() -> ZoneStyle {
    ZoneStyle {
        size: CELEBRATION_SUBTITLE_SIZE,
        align: Alignment::Left,
        weight: shaping::CELEBRATION_SUBTITLE_WEIGHT,
    }
}

/// Map one template onto resolved zones. Every body and title passes
/// through exactly as authored (never uppercased), as do headers and
/// references. `body_size` picks the body zone size when given; `None`
/// takes the kind's fixed size or ladder floor.
/// CelebrationTitle reuses the header slot renderer-locally as an optional
/// Normal-Case subtitle: absent, empty, or whitespace-only reserves no
/// space, and title plus subtitle center together via the zoned `body_tail`
/// segment.
fn compose_content(content: &TemplateContent, body_size: Option<u32>) -> Composition {
    let neutral = ZoneStyle::neutral();
    match content.kind {
        TemplateKind::Lyrics => Composition {
            semantic: SemanticContent {
                body: content.body.clone(),
                response_header: content.header.clone(),
                psalm_header: None,
                footer: None,
            },
            header: meta_left(),
            body: ZoneStyle {
                size: body_size.unwrap_or(PROVISIONAL_DISPLAY_SIZE),
                align: Alignment::Center,
                weight: shaping::REGULAR_WEIGHT,
            },
            footer: neutral,
            footer_lead: None,
            body_tail: None,
            body_valign: VAlign::Center,
        },
        TemplateKind::Response => Composition {
            semantic: SemanticContent {
                body: content.body.clone(),
                response_header: content.header.clone(),
                psalm_header: None,
                footer: None,
            },
            header: meta_left(),
            body: ZoneStyle {
                size: body_size.unwrap_or(RESPONSE_SIZES[RESPONSE_SIZES.len() - 1]),
                align: Alignment::Center,
                weight: shaping::RESPONSE_WEIGHT,
            },
            footer: neutral,
            footer_lead: None,
            body_tail: None,
            body_valign: VAlign::Center,
        },
        TemplateKind::ReadingIdentification => Composition {
            semantic: SemanticContent {
                body: content.body.clone(),
                response_header: None,
                psalm_header: None,
                footer: content.footer.clone(),
            },
            header: neutral,
            body: celebration_title(),
            footer: meta_left(),
            footer_lead: None,
            body_tail: None,
            body_valign: VAlign::Center,
        },
        TemplateKind::ReadingPassage => Composition {
            semantic: SemanticContent {
                body: content.body.clone(),
                response_header: None,
                psalm_header: None,
                footer: content.footer.clone(),
            },
            header: neutral,
            body: ZoneStyle {
                size: body_size.unwrap_or(READING_PASSAGE_SIZE),
                align: Alignment::Left,
                weight: shaping::REGULAR_WEIGHT,
            },
            footer: meta_left(),
            footer_lead: None,
            body_tail: None,
            body_valign: VAlign::Top,
        },
        TemplateKind::Psalm => Composition {
            semantic: SemanticContent {
                body: content.body.clone(),
                response_header: None,
                psalm_header: content.header.clone(),
                footer: content.footer.clone(),
            },
            header: meta_left(),
            body: ZoneStyle {
                size: body_size.unwrap_or(PSALM_SIZES[PSALM_SIZES.len() - 1]),
                align: Alignment::Center,
                weight: shaping::EMPHASIS_WEIGHT,
            },
            footer: meta_left(),
            footer_lead: None,
            body_tail: None,
            body_valign: VAlign::Center,
        },
        TemplateKind::SongIdentification => {
            let title = content.body.clone();
            let lead_authored = title.split('\n').count() as u32;
            let footer_text = match content.footer.as_deref() {
                Some(credits) if !credits.is_empty() => format!("{title}\n{credits}"),
                _ => title,
            };
            Composition {
                semantic: SemanticContent {
                    body: String::new(),
                    response_header: None,
                    psalm_header: None,
                    footer: Some(footer_text),
                },
                header: neutral,
                body: neutral,
                footer: meta_left(),
                footer_lead: Some((song_title(), lead_authored)),
                body_tail: None,
                body_valign: VAlign::Top,
            }
        }
        TemplateKind::CelebrationTitle => {
            // The title stays exactly as authored (mixed case, never
            // uppercased); the header slot becomes an optional Normal-Case
            // subtitle below it. Absent, empty, or whitespace-only reserves
            // nothing, and title plus subtitle center together.
            let title = content.body.clone();
            let subtitle = match content.header.as_deref() {
                None => None,
                Some(header) if header.trim().is_empty() => None,
                Some(header) => Some(header.to_owned()),
            };
            let (body_text, body_tail) = match subtitle {
                None => (title, None),
                Some(subtitle) => {
                    let split_at = if title.is_empty() {
                        0
                    } else {
                        title.split('\n').count() as u32
                    };
                    let combined = if title.is_empty() {
                        subtitle
                    } else {
                        format!("{title}\n{subtitle}")
                    };
                    (combined, Some((celebration_subtitle(), split_at)))
                }
            };
            Composition {
                semantic: SemanticContent {
                    body: body_text,
                    response_header: None,
                    psalm_header: None,
                    footer: content.footer.clone(),
                },
                header: neutral,
                body: celebration_title(),
                footer: meta_left(),
                footer_lead: None,
                body_tail,
                body_valign: VAlign::Center,
            }
        }
        TemplateKind::GeneralText => Composition {
            semantic: SemanticContent {
                body: content.body.clone(),
                response_header: content.header.clone(),
                psalm_header: None,
                footer: content.footer.clone(),
            },
            header: meta_left(),
            body: ZoneStyle {
                size: body_size.unwrap_or(PROVISIONAL_PASSAGE_SIZE),
                align: Alignment::Left,
                weight: shaping::REGULAR_WEIGHT,
            },
            footer: meta_left(),
            footer_lead: None,
            body_tail: None,
            body_valign: VAlign::Center,
        },
        TemplateKind::GeneralImage => Composition {
            semantic: SemanticContent {
                body: String::new(),
                response_header: content.header.clone(),
                psalm_header: None,
                footer: content.footer.clone(),
            },
            header: meta_left(),
            body: neutral,
            footer: meta_left(),
            footer_lead: None,
            body_tail: None,
            body_valign: VAlign::Top,
        },
        TemplateKind::Black => Composition {
            semantic: SemanticContent {
                body: String::new(),
                response_header: None,
                psalm_header: None,
                footer: None,
            },
            header: neutral,
            body: neutral,
            footer: neutral,
            footer_lead: None,
            body_tail: None,
            body_valign: VAlign::Top,
        },
    }
}

/// Compose one complete template frame through the same core as [`crate::render`].
///
/// Density is accepted and ignored for composition, exactly like [`crate::render`]:
/// it may change raster dimensions later without altering this frame.
/// Ceiling warnings ride beside the complete frame; geometric fit is
/// untouched by them.
pub fn render_template(
    content: &TemplateContent,
    theme: &Theme,
    density: TargetDensity,
) -> Result<(Frame, Diagnostics), RenderError> {
    // The adopted image slide requires one foreground image; anything else
    // composes imageless, so the missing asset must fail here rather than
    // reach the raster pass as an empty frame.
    if content.kind == TemplateKind::GeneralImage && content.image.is_none() {
        return Err(RenderError::MissingForegroundImage);
    }
    if content.kind == TemplateKind::Lyrics {
        // Compose at the display size first and return at once when it fits;
        // a hard split keeps the display rendering instead of shrinking.
        let (at_display, display_diagnostics) =
            render_sized(content, theme, density, Some(LYRIC_SIZES[0]))?;
        if frame_fit(&content.body, &at_display).fits(content.kind)
            || at_display.pagination().hard_split
        {
            return Ok((at_display, display_diagnostics));
        }
        for &size in &LYRIC_SIZES[1..] {
            let (frame, diagnostics) = render_sized(content, theme, density, Some(size))?;
            if frame_fit(&content.body, &frame).fits(content.kind) {
                return Ok((frame, diagnostics));
            }
        }
        return Ok((at_display, display_diagnostics));
    }
    // Psalm and Response bodies pick the largest ladder rung that fits the
    // zone without cutting a word; if every rung cuts one, the largest rung
    // that fits the zone stands, and the floor when none remains.
    let ladder: &[u32] = match content.kind {
        TemplateKind::Psalm => &PSALM_SIZES,
        TemplateKind::Response => &RESPONSE_SIZES,
        _ => &[],
    };
    let mut largest_fitting = None;
    for &size in ladder {
        let (frame, diagnostics) = render_sized(content, theme, density, Some(size))?;
        let fit = frame_fit(&content.body, &frame);
        if fit.geometry_fits && fit.broken_word.is_none() {
            return Ok((frame, diagnostics));
        }
        if size == ladder[ladder.len() - 1] {
            if let Some(fallback) = largest_fitting {
                return Ok(fallback);
            }
            return Ok((frame, diagnostics));
        }
        if fit.geometry_fits && largest_fitting.is_none() {
            largest_fitting = Some((frame, diagnostics));
        }
    }
    render_sized(content, theme, density, None)
}

/// What one composed frame reports about fit: geometry, rendered lyrics
/// lines, and any word shaping had to break.
pub(crate) struct FrameFit {
    geometry_fits: bool,
    lyric_lines: usize,
    pub(crate) broken_word: Option<String>,
}

impl FrameFit {
    /// Whether this frame fits for `kind`; Lyrics also honour the line
    /// ceiling and reject a broken word.
    pub(crate) fn fits(&self, kind: TemplateKind) -> bool {
        self.geometry_fits
            && (kind != TemplateKind::Lyrics
                || (self.lyric_lines <= domain::pagination::MAX_LYRIC_LINES
                    && self.broken_word.is_none()))
    }
}

/// Judge one composed frame's body against its authored text.
pub(crate) fn frame_fit(body: &str, frame: &Frame) -> FrameFit {
    FrameFit {
        geometry_fits: frame.pagination().fit == shaping::Fit::Fits,
        lyric_lines: frame.pagination().body_lines as usize,
        broken_word: broken_word(body, frame.body_lines()),
    }
}

/// The first authored word that shaping split between rendered lines, if any.
pub(crate) fn broken_word(body: &str, lines: &[shaping::ShapedLine]) -> Option<String> {
    let mut cursor = 0usize;
    for (authored_index, authored_line) in body.split('\n').enumerate() {
        let authored_words: Vec<&str> = authored_line.split_whitespace().collect();
        let mut rendered_count = 0usize;
        let mut mismatch = None;
        while cursor < lines.len() && lines[cursor].authored_index as usize == authored_index {
            for word in lines[cursor].text.split_whitespace() {
                if mismatch.is_none()
                    && rendered_count < authored_words.len()
                    && word != authored_words[rendered_count]
                {
                    mismatch = Some(authored_words[rendered_count].to_owned());
                }
                rendered_count += 1;
            }
            cursor += 1;
        }
        if rendered_count <= authored_words.len() {
            continue;
        }
        if let Some(word) = mismatch {
            return Some(word);
        }
        if let Some(last) = authored_words.last() {
            return Some((*last).to_owned());
        }
    }
    None
}

pub(crate) fn render_sized(
    content: &TemplateContent,
    theme: &Theme,
    density: TargetDensity,
    body_size: Option<u32>,
) -> Result<(Frame, Diagnostics), RenderError> {
    let composition = compose_content(content, body_size);
    let plan = CompositionPlan {
        header: composition.header,
        body: composition.body,
        footer: composition.footer,
        footer_lead: composition.footer_lead,
        body_tail: composition.body_tail,
        body_valign: composition.body_valign,
        // Only the black slide carries the black intent; every other kind,
        // however empty, stays on the theme background.
        background: if content.kind == TemplateKind::Black {
            SlideBackground::Black
        } else {
            SlideBackground::Theme
        },
    };
    // Only the image slide records a foreground element; any other kind
    // leaves the frame imageless even if one was supplied.
    let image = if content.kind == TemplateKind::GeneralImage {
        content.image.clone()
    } else {
        None
    };
    let (frame, mut diagnostics) =
        interface::compose_zoned(&composition.semantic, &plan, image.as_ref(), theme, density)?;
    match content.kind {
        TemplateKind::Lyrics => {
            let phrases = composition
                .semantic
                .body
                .split('\n')
                .filter(|line| !line.trim().is_empty())
                .count();
            if phrases > 2 {
                diagnostics.warnings.push(format!(
                    "lyric body carries {phrases} phrases against a two-phrase target; split before shrinking"
                ));
            }
            let lines = frame.pagination().body_lines;
            if lines > 4 {
                diagnostics.warnings.push(format!(
                    "lyric body has {lines} rendered lines against a four-line ceiling; split before shrinking"
                ));
            }
        }
        TemplateKind::SongIdentification => {
            let lead_authored = composition.footer_lead.map_or(0, |(_, count)| count);
            let title_lines = frame
                .footer_lines()
                .iter()
                .filter(|line| line.authored_index < lead_authored)
                .count();
            if title_lines > 3 {
                diagnostics.warnings.push(format!(
                    "song title has {title_lines} rendered lines against a three-line ceiling; split before shrinking"
                ));
            }
        }
        TemplateKind::CelebrationTitle => {
            // The three-line ceiling counts title-sized lines only; subtitle
            // lines never trip it.
            let title_lines = frame
                .body_lines()
                .iter()
                .filter(|line| line.size == CELEBRATION_TITLE_SIZE)
                .count();
            if title_lines > 3 {
                diagnostics.warnings.push(format!(
                    "celebration title has {title_lines} rendered lines against a three-line ceiling; split before shrinking"
                ));
            }
        }
        TemplateKind::Response
        | TemplateKind::ReadingIdentification
        | TemplateKind::ReadingPassage
        | TemplateKind::Psalm
        | TemplateKind::GeneralText
        | TemplateKind::GeneralImage
        | TemplateKind::Black => {}
    }
    Ok((frame, diagnostics))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn shaped_line(authored_index: u32, text: &str) -> shaping::ShapedLine {
        shaping::ShapedLine {
            text: text.to_owned(),
            authored_index,
            x: 0,
            y: 0,
            width: 0,
            height: 0,
            size: PROVISIONAL_META_SIZE,
            weight: shaping::REGULAR_WEIGHT,
            glyphs: Vec::new(),
        }
    }

    #[test]
    fn broken_word_walks_twenty_thousand_short_lines_once() {
        let count = 20_000;
        let body = vec!["a"; count].join("\n");
        let lines: Vec<shaping::ShapedLine> = (0..count)
            .map(|index| shaped_line(index as u32, "a"))
            .collect();
        let started = Instant::now();
        assert_eq!(broken_word(&body, &lines), None);
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_secs(2),
            "broken word check took {elapsed:?}"
        );
    }
}
