//! Canonical template corpus (T0.4 PR 5).
//!
//! The fixed template relationships `DESIGN.md` adopts, composed through the
//! same Renderer Interface as every other slide: each template maps resolved
//! content onto header, body, and footer zones with a per-zone size,
//! alignment, and vertical placement, and [`render_template`] returns one complete frame plus
//! diagnostics or one structured failure, exactly like [`crate::render`].
//!
//! Zone mapping per kind. Sizes, weights, and line spacing come from the
//! resolved Theme's text roles; headers take Label throughout.
//!
//! Lyrics, Response, Psalm, the two identifications and the celebration title
//! each stack their label, body, and reference as one block with 28 units
//! between parts, placed in the block region. A blank part leaves no gap.
//!
//! - Lyrics: section label and body, at the largest rung of the Lyrics ladder
//!   that fits in at most four rendered lines without a broken word, else the
//!   largest whose height fits, else the smallest.
//! - Response: resolved header and body at the largest rung that fits.
//! - Psalm: resolved header, refrain at the largest rung that fits, reference.
//! - Reading identification: optional label, the proclamation title as the
//!   source (Subtitle), then the reference (Citation) at the largest rung that
//!   keeps it on one line, else the smallest rung wrapped. A reference too
//!   tall even then runs past the block region and is reported. Without a
//!   reference the proclamation title takes the Title role.
//! - Song identification: optional label, title, credits (Meta).
//! - Celebration title: optional header as a label above the title, then the
//!   date (Meta) in the accent ink. Left-aligned at the safe area's edge and
//!   at most 1100 units wide.
//! - Reading passage: passage at the top of the body, reference at bottom-left
//!   on every slide. A projected cantor verse uses this kind.
//! - General text: optional header, center-left body, and optional footer as
//!   given.
//! - General image: optional header and caption footer, plus the required
//!   resolved foreground element, which joins the frame with
//!   aspect-ratio-contained bounds inside the body zone for the raster pass
//!   to resolve. A missing asset is a structured failure.
//! - Black: everything empty, carrying the black background intent in the
//!   frame for the raster pass to paint.
//!
//! The Theme's alignment and vertical placement apply to the Lyrics, Response,
//! and Psalm blocks only. Reading passage, general text, and the ladder kinds
//! step down their role's ladder to the largest rung that fits; titles,
//! subtitle, and meta text use their first size.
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
//! lyrics warn past four rendered lines, song titles warn past three rendered
//! lines and celebration titles warn past three rendered title lines (subtitle lines never count). Each
//! warning fires at its boundary: the count at the ceiling is quiet, one
//! past it warns.

use domain::themes::{TextRole, ThemeFinding};

use crate::interface::{
    self, CompositionPlan, Diagnostics, ForegroundImage, Frame, LOGICAL_WIDTH, RenderError,
    SemanticContent, SlideBackground, TargetDensity, ZoneStyle,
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

/// The widest a celebration title block is set, so it reads as a title page
/// and not as one long line.
const CELEBRATION_WIDTH: u32 = 1100;
/// Song and celebration titles warn past this many rendered lines.
const MAX_TITLE_LINES: usize = 3;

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

/// One template's zone plan and content, with the roles its body and footer
/// are drawn in so overflow can name them. Headers are always Label.
struct Composition {
    semantic: SemanticContent,
    header: ZoneStyle,
    body: ZoneStyle,
    footer: ZoneStyle,
    block_width: Option<u32>,
    body_valign: VAlign,
    body_role: Option<TextRole>,
    footer_role: TextRole,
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

/// Map one template onto resolved zones. Text passes through as authored;
/// capitals are the Theme's lettering. `size` picks the size of the kind's
/// stepped zone, the reference for a reading identification and the body for
/// every other kind; `None` takes the role's preferred size.
fn compose_content(
    content: &TemplateContent,
    theme: &ResolvedTheme,
    size: Option<u32>,
) -> Composition {
    let kind = content.kind;
    let neutral = ZoneStyle::neutral(theme.text_color());
    // Blank chrome counts as absent where nothing depends on the difference.
    let shown = |text: &Option<String>| text.clone().filter(|text| !text.trim().is_empty());
    let zoned = |role, size, align| theme.zone(role, size, align);
    // The General kinds and reading passage: chrome on the safe area's edges.
    let framed = |header: Option<String>, body: String, footer: Option<String>, valign| {
        let role = body_role(kind);
        Composition {
            semantic: SemanticContent {
                body,
                response_header: header,
                psalm_header: None,
                footer,
            },
            header: zoned(TextRole::Label, None, Alignment::Left),
            body: role.map_or(neutral, |role| zoned(role, size, Alignment::Left)),
            footer: zoned(TextRole::Meta, None, Alignment::Left),
            block_width: None,
            body_valign: valign,
            body_role: role,
            footer_role: TextRole::Meta,
        }
    };
    // One block, its parts in reading order.
    let block = |header: Option<String>,
                 (body_role, body_size): (TextRole, Option<u32>),
                 footer: Option<String>,
                 (footer_role, footer_size): (TextRole, Option<u32>),
                 align| Composition {
        semantic: SemanticContent {
            body: content.body.clone(),
            response_header: header,
            psalm_header: None,
            footer,
        },
        header: zoned(TextRole::Label, None, align),
        body: zoned(body_role, body_size, align),
        footer: zoned(footer_role, footer_size, align),
        block_width: Some(LOGICAL_WIDTH),
        body_valign: VAlign::Center,
        body_role: Some(body_role),
        footer_role,
    };
    // Lyrics, Response and Psalm follow the Theme's layout.
    let said = |role, footer| {
        let mut composition = block(
            content.header.clone(),
            (role, size),
            footer,
            (TextRole::Meta, None),
            theme.lyric_alignment(),
        );
        composition.body_valign = theme.lyric_placement();
        composition
    };
    match kind {
        TemplateKind::Lyrics => said(TextRole::Lyrics, None),
        TemplateKind::Response => said(TextRole::Response, None),
        TemplateKind::Psalm => said(TextRole::Psalm, shown(&content.footer)),
        TemplateKind::ReadingIdentification => {
            let reference = shown(&content.footer);
            let source = if reference.is_some() {
                TextRole::Subtitle
            } else {
                TextRole::Title
            };
            block(
                shown(&content.header),
                (source, None),
                reference,
                (TextRole::Citation, size),
                Alignment::Center,
            )
        }
        TemplateKind::SongIdentification => block(
            shown(&content.header),
            (TextRole::SongTitle, None),
            shown(&content.footer),
            (TextRole::Meta, None),
            Alignment::Center,
        ),
        TemplateKind::CelebrationTitle => {
            let mut composition = block(
                shown(&content.header),
                (TextRole::Title, None),
                shown(&content.footer),
                (TextRole::Meta, None),
                Alignment::Left,
            );
            composition.footer.ink = theme.accent();
            composition.block_width = Some(CELEBRATION_WIDTH);
            composition
        }
        TemplateKind::ReadingPassage => framed(
            None,
            content.body.clone(),
            content.footer.clone(),
            VAlign::Top,
        ),
        TemplateKind::GeneralText => framed(
            content.header.clone(),
            content.body.clone(),
            content.footer.clone(),
            VAlign::Center,
        ),
        TemplateKind::GeneralImage => framed(
            content.header.clone(),
            String::new(),
            content.footer.clone(),
            VAlign::Top,
        ),
        TemplateKind::Black => framed(None, String::new(), None, VAlign::Top),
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
    if content.kind == TemplateKind::ReadingIdentification {
        let rungs = theme.ladder(TextRole::Citation);
        for &size in rungs {
            let smallest = rungs.last() == Some(&size);
            match render_sized(content, theme, density, Some(size)) {
                Ok((frame, diagnostics)) if smallest || frame.footer_lines().len() <= 1 => {
                    return Ok((frame, diagnostics));
                }
                // A smaller size may fit. At the smallest, the slide is drawn
                // past its region and reported rather than refused.
                Err(RenderError::ZonesExceedSafeArea { .. }) if smallest => {
                    let (frame, mut diagnostics) =
                        render_planned(content, theme, density, Some(size), true)?;
                    let role = if frame.footer_lines().is_empty() {
                        TextRole::Label
                    } else {
                        TextRole::Citation
                    };
                    add_overflow(&mut diagnostics, role);
                    return Ok((frame, diagnostics));
                }
                Ok(_) | Err(RenderError::ZonesExceedSafeArea { .. }) => {}
                Err(error) => return Err(error),
            }
        }
    }
    let ladder = body_role(content.kind).map_or(&[][..], |role| theme.ladder(role));
    if content.kind == TemplateKind::Lyrics {
        // Compose at the preferred size first and return at once when it
        // fits; a hard split keeps that rendering instead of shrinking.
        let preferred = render_sized(content, theme, density, None)?;
        let hard_split = preferred.0.pagination().hard_split;
        if frame_fit(&content.body, &preferred.0).fits(content.kind)
            || (hard_split && height_fits(&preferred.0))
        {
            return Ok(preferred);
        }
        // When no size fits, the largest that stays on the canvas is drawn,
        // else the smallest.
        let mut tallest = None;
        let mut smallest = preferred;
        for &size in ladder.iter().skip(1) {
            if tallest.is_none() && height_fits(&smallest.0) {
                tallest = Some(smallest.clone());
            }
            smallest = render_sized(content, theme, density, Some(size))?;
            let fits = if hard_split {
                height_fits(&smallest.0)
            } else {
                frame_fit(&content.body, &smallest.0).fits(content.kind)
            };
            if fits {
                return Ok(smallest);
            }
        }
        return Ok(tallest.unwrap_or(smallest));
    }
    // The other paginated bodies pick the largest ladder rung that fits the
    // zone without cutting a word. When none does, Response and Psalm keep the
    // smallest rung; the others the largest rung that fits the zone, else the
    // smallest.
    let ladder = match content.kind {
        TemplateKind::Response
        | TemplateKind::Psalm
        | TemplateKind::ReadingPassage
        | TemplateKind::GeneralText => ladder,
        _ => &[],
    };
    let keeps_smallest = matches!(content.kind, TemplateKind::Response | TemplateKind::Psalm);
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
        if !keeps_smallest && fit.geometry_fits && largest_fitting.is_none() {
            largest_fitting = Some((frame, diagnostics));
        }
    }
    render_sized(content, theme, density, None)
}

/// Whether every body line stays inside the body zone's height.
fn height_fits(frame: &Frame) -> bool {
    let pagination = frame.pagination();
    pagination.body_content_height <= pagination.body_available_height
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
/// zone, or a line wider than its column.
fn record_overflow(diagnostics: &mut Diagnostics, composition: &Composition, frame: &Frame) {
    let body = composition.body_role;
    let pagination = frame.pagination();
    if pagination.body_content_height > pagination.body_available_height
        && let Some(role) = body
    {
        add_overflow(diagnostics, role);
    }
    let max_width = i64::from(frame.body().width);
    let wide = |line: &shaping::ShapedLine| i64::from(line.width) > max_width;
    if frame.header_lines().iter().any(wide) {
        add_overflow(diagnostics, TextRole::Label);
    }
    if frame.body_lines().iter().any(wide)
        && let Some(role) = body
    {
        add_overflow(diagnostics, role);
    }
    if frame.footer_lines().iter().any(wide) {
        add_overflow(diagnostics, composition.footer_role);
    }
    let semantic = &composition.semantic;
    let cut =
        |text: Option<&str>, lines| text.is_some_and(|text| broken_word(text, lines).is_some());
    if cut(semantic.response_header.as_deref(), frame.header_lines()) {
        add_overflow(diagnostics, TextRole::Label);
    }
    if cut(Some(&semantic.body), frame.body_lines())
        && let Some(role) = body
    {
        add_overflow(diagnostics, role);
    }
    if cut(semantic.footer.as_deref(), frame.footer_lines()) {
        add_overflow(diagnostics, composition.footer_role);
    }
}

pub(crate) fn render_sized(
    content: &TemplateContent,
    theme: &ResolvedTheme,
    density: TargetDensity,
    size: Option<u32>,
) -> Result<(Frame, Diagnostics), RenderError> {
    render_planned(content, theme, density, size, false)
}

/// [`render_sized`], optionally drawing chrome taller than its region rather
/// than failing.
fn render_planned(
    content: &TemplateContent,
    theme: &ResolvedTheme,
    density: TargetDensity,
    size: Option<u32>,
    keep_tall_chrome: bool,
) -> Result<(Frame, Diagnostics), RenderError> {
    let composition = compose_content(content, theme, size);
    let plan = CompositionPlan {
        header: composition.header,
        body: composition.body,
        footer: composition.footer,
        block_width: composition.block_width,
        body_valign: composition.body_valign,
        // Only the black slide carries the black intent; every other kind,
        // however empty, stays on the theme background.
        background: if content.kind == TemplateKind::Black {
            SlideBackground::Black
        } else {
            SlideBackground::Theme
        },
        keep_tall_chrome,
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
    record_overflow(&mut diagnostics, &composition, &frame);
    let missing = shaping::missing_characters(
        frame
            .header_lines()
            .iter()
            .chain(frame.body_lines())
            .chain(frame.footer_lines()),
    );
    if !missing.is_empty() {
        diagnostics.findings.push(ThemeFinding::MissingCharacters {
            characters: missing,
        });
    }
    match content.kind {
        TemplateKind::Lyrics => {
            let lines = frame.pagination().body_lines;
            if lines > 4 {
                add_overflow(&mut diagnostics, TextRole::Lyrics);
                diagnostics.warnings.push(format!(
                    "lyric body has {lines} rendered lines against a four-line ceiling; split before shrinking"
                ));
            }
        }
        TemplateKind::SongIdentification => {
            let lines = frame.body_lines().len();
            if lines > MAX_TITLE_LINES {
                add_overflow(&mut diagnostics, TextRole::SongTitle);
                diagnostics.warnings.push(format!(
                    "song title has {lines} rendered lines against a three-line ceiling; split before shrinking"
                ));
            }
        }
        TemplateKind::CelebrationTitle => {
            let lines = frame.body_lines().len();
            if lines > MAX_TITLE_LINES {
                add_overflow(&mut diagnostics, TextRole::Title);
                diagnostics.warnings.push(format!(
                    "celebration title has {lines} rendered lines against a three-line ceiling; split before shrinking"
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
