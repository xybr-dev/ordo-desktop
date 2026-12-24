//! Canonical template corpus (T0.4 PR 5).
//!
//! The fixed template relationships `DESIGN.md` adopts, composed through the
//! same Renderer Interface as every other slide: each template maps resolved
//! content onto header, body, and footer zones with a per-zone size,
//! alignment, and vertical placement, and [`render_template`] returns one complete frame plus
//! diagnostics or one structured failure, exactly like [`crate::render`].
//!
//! Zone mapping per kind. Sizes, weights, and line spacing come from the
//! resolved Theme's text roles; the zone-to-role map is [`body_role`] for
//! bodies and titles, Subtitle for the celebration subtitle, Label for headers
//! and labels, and Meta for references, credits, dates, and captions.
//!
//! - Lyrics: section label at top-left, authored-case body in the remainder,
//!   no footer, at the largest rung of the Lyrics ladder that fits the body
//!   zone in at most four rendered lines without a broken word, else the
//!   first rung. A missing label collapses the header so the body keeps the
//!   space; that absent-label composition is the label-off variant.
//! - Response: resolved header, authored-case emphasized body at the largest
//!   rung that fits, no footer.
//! - Reading identification: no header, proclamation title preserved
//!   exactly as authored (mixed case, never uppercased), left-aligned to the
//!   safe-area left edge and centered vertically in the body, reference at
//!   bottom-left.
//! - Reading passage: no header, passage at the top of the body, reference at
//!   bottom-left on every slide. A projected cantor verse uses this kind.
//! - Psalm: resolved header at top-left, refrain at the largest rung that
//!   fits, centered in the remainder, reference at bottom-left.
//! - Song identification: one bottom-left identity block in the footer, with
//!   the authored-case title leading and the composer/source plus optional
//!   credit following. The body stays empty.
//! - Celebration title: title preserved exactly as authored (mixed case,
//!   never uppercased) plus an optional Normal-Case subtitle, both
//!   left-aligned to the safe-area left edge with the subtitle below the
//!   title; title plus subtitle center together vertically above the
//!   bottom-left localized date. The subtitle reuses the header slot
//!   renderer-locally: absent, empty, or whitespace-only reserves no space.
//! - General text: optional header, center-left body, and optional footer as
//!   given.
//! - General image: optional header and caption footer, plus the required
//!   resolved foreground element, which joins the frame with
//!   aspect-ratio-contained bounds inside the body zone for the raster pass
//!   to resolve. A missing asset is a structured failure.
//! - Black: everything empty, carrying the black background intent in the
//!   frame for the raster pass to paint.
//!
//! The Theme's alignment and vertical placement apply to Lyrics and Response
//! only. Reading passage, general text, and the ladder kinds step down their
//! role's ladder to the largest rung that fits; titles, subtitle, and meta
//! text use their first size.
//!
//! A Theme may draw any role in capitals; the content itself is never
//! rewritten.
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
//! The approved relative hierarchy lives in Ordo Black
//! (`domain::themes::ordo_black`), recorded at the T0.4 manual gate
//! (`docs/qualification/T0.4-MANUAL-GATE.md`).
//!
//! Line ceilings warn beside a complete frame without changing its fit:
//! lyrics target two logical phrases and no more than four rendered lines,
//! and song titles warn past three rendered lines while celebration titles
//! warn past three rendered title lines (subtitle lines never count). Each
//! warning fires at its boundary: the count at the ceiling is quiet, one
//! past it warns.

use domain::themes::{TextRole, ThemeFinding};

use crate::interface::{
    self, CompositionPlan, Diagnostics, ForegroundImage, Frame, RenderError, SemanticContent,
    SlideBackground, TargetDensity, ZoneStyle,
};
use crate::shaping::{self, Alignment, VAlign};
use crate::theme_resolution::ResolvedTheme;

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

/// The text role of each kind's body or title, the one place kinds map to
/// roles. Kinds without body text have none.
pub(crate) fn body_role(kind: TemplateKind) -> Option<TextRole> {
    match kind {
        TemplateKind::Lyrics => Some(TextRole::Lyrics),
        TemplateKind::Response => Some(TextRole::Response),
        TemplateKind::Psalm => Some(TextRole::Psalm),
        TemplateKind::ReadingPassage => Some(TextRole::ReadingPassage),
        TemplateKind::GeneralText => Some(TextRole::GeneralText),
        TemplateKind::ReadingIdentification | TemplateKind::CelebrationTitle => {
            Some(TextRole::Title)
        }
        TemplateKind::SongIdentification => Some(TextRole::SongTitle),
        TemplateKind::GeneralImage | TemplateKind::Black => None,
    }
}

/// Map one template onto resolved zones. Every body and title passes
/// through exactly as authored (never uppercased), as do headers and
/// references. `body_size` picks the body zone size when given; `None`
/// takes the role's preferred size.
/// CelebrationTitle reuses the header slot renderer-locally as an optional
/// Normal-Case subtitle: absent, empty, or whitespace-only reserves no
/// space, and title plus subtitle center together via the zoned `body_tail`
/// segment.
fn compose_content(
    content: &TemplateContent,
    theme: &ResolvedTheme,
    body_size: Option<u32>,
) -> Composition {
    let neutral = ZoneStyle::neutral(theme.text_color());
    let label_left = theme.zone(TextRole::Label, None, Alignment::Left);
    let meta_left = theme.zone(TextRole::Meta, None, Alignment::Left);
    let body =
        |align| body_role(content.kind).map_or(neutral, |role| theme.zone(role, body_size, align));
    match content.kind {
        TemplateKind::Lyrics => Composition {
            semantic: SemanticContent {
                body: content.body.clone(),
                response_header: content.header.clone(),
                psalm_header: None,
                footer: None,
            },
            header: label_left,
            body: body(theme.lyric_alignment()),
            footer: neutral,
            footer_lead: None,
            body_tail: None,
            body_valign: theme.lyric_placement(),
        },
        TemplateKind::Response => Composition {
            semantic: SemanticContent {
                body: content.body.clone(),
                response_header: content.header.clone(),
                psalm_header: None,
                footer: None,
            },
            header: label_left,
            body: body(theme.lyric_alignment()),
            footer: neutral,
            footer_lead: None,
            body_tail: None,
            body_valign: theme.lyric_placement(),
        },
        TemplateKind::ReadingIdentification => Composition {
            semantic: SemanticContent {
                body: content.body.clone(),
                response_header: None,
                psalm_header: None,
                footer: content.footer.clone(),
            },
            header: neutral,
            body: body(Alignment::Left),
            footer: meta_left,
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
            body: body(Alignment::Left),
            footer: meta_left,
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
            header: label_left,
            body: body(Alignment::Center),
            footer: meta_left,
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
                footer: meta_left,
                footer_lead: Some((body(Alignment::Left), lead_authored)),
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
                    let style = theme.zone(TextRole::Subtitle, None, Alignment::Left);
                    (combined, Some((style, split_at)))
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
                body: body(Alignment::Left),
                footer: meta_left,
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
            header: label_left,
            body: body(Alignment::Left),
            footer: meta_left,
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
            header: label_left,
            body: neutral,
            footer: meta_left,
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
    theme: &ResolvedTheme,
    density: TargetDensity,
) -> Result<(Frame, Diagnostics), RenderError> {
    // The adopted image slide requires one foreground image; anything else
    // composes imageless, so the missing asset must fail here rather than
    // reach the raster pass as an empty frame.
    if content.kind == TemplateKind::GeneralImage && content.image.is_none() {
        return Err(RenderError::MissingForegroundImage);
    }
    let ladder = body_role(content.kind).map_or(&[][..], |role| theme.ladder(role));
    if content.kind == TemplateKind::Lyrics {
        // Compose at the preferred size first and return at once when it
        // fits; a hard split keeps that rendering instead of shrinking.
        let (preferred, preferred_diagnostics) = render_sized(content, theme, density, None)?;
        if frame_fit(&content.body, &preferred).fits(content.kind)
            || preferred.pagination().hard_split
        {
            return Ok((preferred, preferred_diagnostics));
        }
        for &size in ladder.iter().skip(1) {
            let (frame, diagnostics) = render_sized(content, theme, density, Some(size))?;
            if frame_fit(&content.body, &frame).fits(content.kind) {
                return Ok((frame, diagnostics));
            }
        }
        return Ok((preferred, preferred_diagnostics));
    }
    // The other paginated bodies pick the largest ladder rung that fits the
    // zone without cutting a word; if every rung cuts one, the largest rung
    // that fits the zone stands, and the floor when none remains.
    let ladder = match content.kind {
        TemplateKind::Response
        | TemplateKind::Psalm
        | TemplateKind::ReadingPassage
        | TemplateKind::GeneralText => ladder,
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
/// Rendered words are compared in each line's letter case.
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
                    && word
                        != lines[cursor]
                            .letter_case
                            .apply(authored_words[rendered_count])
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

/// Report `role` as overflowing, once however many ways it does.
fn add_overflow(diagnostics: &mut Diagnostics, role: TextRole) {
    let finding = ThemeFinding::Overflow { role };
    if !diagnostics.findings.contains(&finding) {
        diagnostics.findings.push(finding);
    }
}

/// Name the role of every zone whose text does not fit: a body taller than its
/// zone, or a line wider than the safe area. The header is Label and the footer
/// Meta, apart from the song title leading the footer and the celebration subtitle ending
/// the body.
fn record_overflow(
    diagnostics: &mut Diagnostics,
    kind: TemplateKind,
    composition: &Composition,
    frame: &Frame,
) {
    let body = body_role(kind);
    let pagination = frame.pagination();
    if pagination.body_content_height > pagination.body_available_height
        && let Some(role) = body
    {
        add_overflow(diagnostics, role);
    }
    let max_width = i64::from(frame.safe_area().width);
    let wide = |line: &&shaping::ShapedLine| i64::from(line.width) > max_width;
    if frame.header_lines().iter().any(|line| wide(&line)) {
        add_overflow(diagnostics, TextRole::Label);
    }
    for line in frame.body_lines().iter().filter(wide) {
        let subtitle = composition
            .body_tail
            .is_some_and(|(_, split_at)| line.authored_index >= split_at);
        match body {
            _ if subtitle => add_overflow(diagnostics, TextRole::Subtitle),
            Some(role) => add_overflow(diagnostics, role),
            None => {}
        }
    }
    for line in frame.footer_lines().iter().filter(wide) {
        let lead = composition
            .footer_lead
            .is_some_and(|(_, count)| line.authored_index < count);
        match body {
            Some(role) if lead => add_overflow(diagnostics, role),
            _ => add_overflow(diagnostics, TextRole::Meta),
        }
    }
}

pub(crate) fn render_sized(
    content: &TemplateContent,
    theme: &ResolvedTheme,
    density: TargetDensity,
    body_size: Option<u32>,
) -> Result<(Frame, Diagnostics), RenderError> {
    let composition = compose_content(content, theme, body_size);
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
    record_overflow(&mut diagnostics, content.kind, &composition, &frame);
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
                add_overflow(&mut diagnostics, TextRole::Lyrics);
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
                add_overflow(&mut diagnostics, TextRole::SongTitle);
                diagnostics.warnings.push(format!(
                    "song title has {title_lines} rendered lines against a three-line ceiling; split before shrinking"
                ));
            }
        }
        TemplateKind::CelebrationTitle => {
            // The three-line ceiling counts title-sized lines only; subtitle
            // lines never trip it.
            let title_authored = composition.body_tail.map(|(_, count)| count);
            let title_lines = frame
                .body_lines()
                .iter()
                .filter(|line| title_authored.is_none_or(|count| line.authored_index < count))
                .count();
            if title_lines > 3 {
                add_overflow(&mut diagnostics, TextRole::Title);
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
            size: 50,
            weight: shaping::REGULAR_WEIGHT,
            face: crate::fonts::CanonicalFont::Primary,
            letter_case: domain::themes::LetterCase::AsTyped,
            ink: domain::themes::Rgb::WHITE,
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
