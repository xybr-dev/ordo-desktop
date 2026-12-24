//! Deterministic shaping, wrapping, and measurement for the canonical path.
//!
//! T0.4 PR 4: shape resolved text over the bundled faces with the qualified
//! shaper, wrap to the safe-area width from measured advances, and report the
//! pagination inputs the later review flow consumes. Everything here is
//! integer arithmetic over the bundled bytes, so identical inputs yield
//! identical output in one process, across processes, and on both packaged
//! targets.
//!
//! Scope notes:
//! - Sizes, weights and line spacing come from the Theme's text roles, which
//!   the template corpus resolves per zone (Decision 317). [`BODY_FONT_SIZE`]
//!   is the neutral size of [`crate::render`]. Line advance is
//!   `ceil(size * 1.15)` at Normal spacing. The measured-not-counted rule the
//!   corpus refines is the pinned part.
//! - Placement is neutral by default: lines start at the zone's left edge
//!   unless the caller passes another [`Alignment`]. Alignment shifts come
//!   from measured widths only, so identical inputs stay identical everywhere.
//! - Blank authored lines contribute no rendered lines. In the body zone they
//!   additionally mark a hard split that overrides any automatic proposal
//!   derived from fit; header and footer zones ignore the split flag.
//! - Combining marks shape in their base's face, and breaks never separate a
//!   mark from its base, so decomposed characters survive fallback intact.
//! - Overlong words break between characters and overlong zones keep every
//!   line: this path never shrinks and never clips. Overflow is reported, not
//!   hidden.

use crate::fonts::CanonicalFont;
use crate::interface::{RenderError, ZoneStyle};
use domain::pagination::is_combining_mark;
use domain::themes::{LetterCase, Rgb};

/// The neutral body size, used where no Theme role sets one.
pub const BODY_FONT_SIZE: u32 = 90;
/// Regular weight: the variable-font default instance. Layout and raster
/// apply no `wght` variation here, so every non-celebration zone keeps its
/// pinned advances and masks byte-for-byte.
pub const REGULAR_WEIGHT: u16 = 400;
/// Line advance for a size: `ceil(size * 1.15)` logical units.
pub const fn line_height_for(size: u32) -> u32 {
    (size * 115).div_ceil(100)
}
/// Line advance for the provisional size: ceil(90 * 1.15) = 104 logical units.
pub const BODY_LINE_HEIGHT: u32 = line_height_for(BODY_FONT_SIZE);

/// How body content relates to its zone: it fits, or it overflows with every
/// line still present and a warning riding beside the frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fit {
    Fits,
    Overflows,
}

/// Horizontal alignment inside a zone, applied from measured widths with
/// truncating integer arithmetic, so identical inputs stay identical on both
/// packaged targets.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Alignment {
    /// Lines start at the zone's left edge.
    Left,
    /// Each line centers in the zone: `x = zone + (zone_width - line_width) / 2`.
    Center,
    /// Lines stay left-aligned inside one block, and the block centers: every
    /// line shifts by `(zone_width - widest_line_width) / 2`.
    CenterBlock,
}

/// Vertical placement of a zone's shaped block inside its rect, applied from
/// measured content height. Rects never move; only lines do.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VAlign {
    /// Lines start at the zone's top edge.
    Top,
    /// The block centers: lines shift down by half the leftover height,
    /// truncating, and an overflowing block stays at the top edge beside
    /// its warning.
    Center,
}

/// Measured pagination inputs for one composition: geometry, line counts, and
/// the fit result rather than a boolean.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PaginationInputs {
    /// Authored body lines, split on `'\n'` and counting blanks.
    pub authored_body_lines: u32,
    pub header_lines: u32,
    pub body_lines: u32,
    pub footer_lines: u32,
    /// Measured body content height in logical units.
    pub body_content_height: u32,
    /// Body zone height available in logical units.
    pub body_available_height: u32,
    pub fit: Fit,
    /// A blank authored line divides the slide and overrides any automatic
    /// proposal derived from fit.
    pub hard_split: bool,
    /// Authored index of the first blank body line, when present.
    pub first_hard_split: Option<u32>,
}

/// One shaped glyph with its logical position.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlacedGlyph {
    pub id: u32,
    pub font: CanonicalFont,
    pub x: i32,
    pub y: i32,
    pub x_advance: i32,
    pub y_advance: i32,
    pub x_offset: i32,
    pub y_offset: i32,
    /// Byte offset of the source character within its wrapped word.
    pub cluster: u32,
}

/// One wrapped line with its logical bounds and glyphs in visual order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ShapedLine {
    /// Wrapped line text with single-space joins; never contains a newline.
    pub text: String,
    /// Index of the authored line (split on `'\n'`) this line came from.
    pub authored_index: u32,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: u32,
    /// Logical font size the line was shaped at, for the raster pass to
    /// scale. It never enters [`crate::Frame::serialize`], so goldens are
    /// unaffected; the raster pass needs the size that produced the advances.
    pub size: u32,
    /// Variable-font `wght` the line was shaped at, for the raster pass to
    /// match. `REGULAR_WEIGHT` (400) means the default instance with no
    /// variation applied; emphasized and title lines carry their own `wght`.
    /// It is serialized only beside a face or ink other than the usual ones:
    /// the measured advances already pin the composition, and the raster pass
    /// reads this to pick the same axis the shaper used.
    pub weight: u16,
    /// The face the line was shaped in, italic included. A glyph it lacks
    /// comes from [`CanonicalFont::Fallback`].
    pub face: CanonicalFont,
    /// How `text` differs from what was typed.
    pub letter_case: LetterCase,
    /// The color the line is drawn in.
    pub ink: Rgb,
    pub glyphs: Vec<PlacedGlyph>,
}

/// Body text laid out at a provisional origin: the caller shifts it into its
/// measured zone afterwards.
pub struct LaidOutBody {
    pub lines: Vec<ShapedLine>,
    pub authored_line_count: u32,
    pub hard_split: bool,
    pub first_hard_split: Option<u32>,
}

/// Parsed faces plus the integer scales derived from them. Advances depend
/// on the requested size, so ascent and inter-word gap are computed per size
/// rather than stored.
pub struct Faces<'a> {
    primary: rustybuzz::Face<'a>,
    fallback: rustybuzz::Face<'a>,
    primary_font: CanonicalFont,
    upem_primary: i32,
    upem_fallback: i32,
    ascender_units: i32,
}

impl Faces<'_> {
    /// Baseline offset within a line box, from the primary ascender.
    fn ascent_px(&self, size: u32) -> i32 {
        scale_units(self.ascender_units, self.upem_primary, size)
    }

    /// Advance of one inter-word gap, from the primary face.
    fn space_px(&self, size: u32) -> i32 {
        shape_run(" ", self.primary_font, self, size)
            .iter()
            .map(|glyph| glyph.x_advance)
            .sum()
    }
}

/// Parse the default face and the fallback. `None` means the bundle
/// itself is damaged; the caller reports it as a structured failure.
pub fn load_faces() -> Option<Faces<'static>> {
    load_faces_with_weight(REGULAR_WEIGHT)
}

/// Parse Atkinson and the fallback at one variable-font `wght`. `REGULAR_WEIGHT`
/// keeps the default instance with no variation so existing zones stay
/// byte-identical; any other weight sets `wght` on both faces so shaping
/// advances match the raster masks. Vertical metrics stay on the default
/// ascender: weight changes thickness and advances, not the line box.
pub fn load_faces_with_weight(weight: u16) -> Option<Faces<'static>> {
    load_faces_for(CanonicalFont::Primary, weight)
}

/// Parse `primary_font` and the fallback at one `wght`.
pub(crate) fn load_faces_for(primary_font: CanonicalFont, weight: u16) -> Option<Faces<'static>> {
    let bytes = primary_font.bytes();
    let fallback_bytes = CanonicalFont::Fallback.bytes();
    let mut primary = rustybuzz::Face::from_slice(bytes, 0)?;
    let mut fallback = rustybuzz::Face::from_slice(fallback_bytes, 0)?;
    if weight != REGULAR_WEIGHT {
        let variation = rustybuzz::Variation {
            tag: ttf_parser::Tag::from_bytes(b"wght"),
            value: f32::from(weight),
        };
        primary.set_variations(&[variation]);
        fallback.set_variations(&[variation]);
    }
    let parsed = ttf_parser::Face::parse(bytes, 0).ok()?;
    let fallback_parsed = ttf_parser::Face::parse(fallback_bytes, 0).ok()?;
    let upem_primary = i32::from(parsed.units_per_em());
    let upem_fallback = i32::from(fallback_parsed.units_per_em());
    if upem_primary <= 0 || upem_fallback <= 0 {
        return None;
    }
    Some(Faces {
        primary,
        fallback,
        primary_font,
        upem_primary,
        upem_fallback,
        ascender_units: i32::from(parsed.ascender()),
    })
}

/// Scale font units to logical units at the requested size. Truncating
/// integer division is deterministic on every target for identical inputs.
fn scale_units(units: i32, upem: i32, size: u32) -> i32 {
    ((i64::from(units) * i64::from(size)) / i64::from(upem)) as i32
}

/// The shaper script for a run: Han when any CJK ideograph is present, Greek
/// when any Greek letter is present, otherwise Latin. Digits, punctuation,
/// and spacing ride with the surrounding run.
fn script_for(text: &str) -> rustybuzz::Script {
    let mut seen_greek = false;
    for c in text.chars() {
        match script_class(c) {
            ScriptClass::Han => return rustybuzz::script::HAN,
            ScriptClass::Greek => seen_greek = true,
            ScriptClass::Latin | ScriptClass::Other => {}
        }
    }
    if seen_greek {
        rustybuzz::script::GREEK
    } else {
        rustybuzz::script::LATIN
    }
}

/// One glyph before placement: scaled advances with an unpositioned origin.
#[derive(Clone, Debug, Eq, PartialEq)]
struct RelativeGlyph {
    id: u32,
    font: CanonicalFont,
    x_advance: i32,
    y_advance: i32,
    x_offset: i32,
    y_offset: i32,
    cluster: u32,
}

/// Shape one single-face run. Direction is always left-to-right: the
/// congregation corpus for this milestone reads that way.
fn shape_run(run: &str, font: CanonicalFont, faces: &Faces, size: u32) -> Vec<RelativeGlyph> {
    let (face, upem) = if font == CanonicalFont::Fallback {
        (&faces.fallback, faces.upem_fallback)
    } else {
        (&faces.primary, faces.upem_primary)
    };
    let mut buffer = rustybuzz::UnicodeBuffer::new();
    buffer.push_str(run);
    buffer.set_direction(rustybuzz::Direction::LeftToRight);
    buffer.set_script(script_for(run));
    let shaped = rustybuzz::shape(face, &[], buffer);
    shaped
        .glyph_infos()
        .iter()
        .zip(shaped.glyph_positions().iter())
        .map(|(info, position)| RelativeGlyph {
            id: info.glyph_id,
            font,
            x_advance: scale_units(position.x_advance, upem, size),
            y_advance: scale_units(position.y_advance, upem, size),
            x_offset: scale_units(position.x_offset, upem, size),
            y_offset: scale_units(position.y_offset, upem, size),
            cluster: info.cluster,
        })
        .collect()
}

/// The scripts this path itemizes. Latin, Greek, and Han are strong: a
/// change between them starts a new shaping run even when the face does
/// not. Everything else (digits, punctuation, spacing, marks) is common:
/// it rides with its neighbors instead of forcing a run boundary. Latin
/// letters run through Extended Additional; rarer Latin extensions ride as
/// common and still shape under the Latin script by default.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ScriptClass {
    Han,
    Greek,
    Latin,
    Other,
}

fn script_class(c: char) -> ScriptClass {
    match c as u32 {
        0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2A6DF => ScriptClass::Han,
        0x0370..=0x03FF | 0x1F00..=0x1FFF => ScriptClass::Greek,
        0x41..=0x5A
        | 0x61..=0x7A
        | 0xC0..=0xD6
        | 0xD8..=0xF6
        | 0xF8..=0xFF
        | 0x100..=0x24F
        | 0x1E00..=0x1EFF => ScriptClass::Latin,
        _ => ScriptClass::Other,
    }
}

/// One word shaped once, with clusters rebased to word byte offsets.
struct ShapedWord {
    text: String,
    glyphs: Vec<RelativeGlyph>,
    width: i32,
}

/// Widths saturate, so an absurdly long word overflows its column instead of
/// wrapping around.
fn sum_widths(widths: impl Iterator<Item = i32>) -> i32 {
    widths.fold(0, i32::saturating_add)
}

/// `tracking` is extra space after every cluster but the word's last, so a
/// mark never moves off its base.
fn shape_word(word: &str, faces: &Faces, size: u32, tracking: i32) -> ShapedWord {
    let covered = |c| faces.primary.glyph_index(c).is_some();
    // Cluster base characters with their combining marks, then choose one
    // face per cluster: primary only when it carries every member,
    // otherwise the whole cluster shapes in fallback (which stays the
    // catch-all, even for marks neither face carries). The class is the
    // base's; marks inherit it.
    let mut clusters: Vec<(usize, usize, bool, ScriptClass)> = Vec::new();
    for (byte, c) in word.char_indices() {
        let end = byte + c.len_utf8();
        match clusters.last_mut() {
            Some((_, cluster_end, covers, _)) if is_combining_mark(c) => {
                *cluster_end = end;
                *covers &= covered(c);
            }
            _ => clusters.push((byte, end, covered(c), script_class(c))),
        }
    }
    // Merge adjacent clusters into single-face, single-script runs. A
    // strong-script change starts a new run even when the face does not; a
    // common cluster joins its neighbors, and a still-neutral run adopts
    // the first strong script that reaches it so leading commons can never
    // bridge two strong scripts into one run.
    let mut runs: Vec<(CanonicalFont, ScriptClass, usize, usize)> = Vec::new();
    for (start, end, covers, class) in clusters {
        let font = if covers {
            faces.primary_font
        } else {
            CanonicalFont::Fallback
        };
        match runs.last_mut() {
            Some((run_font, run_class, _, run_end))
                if *run_font == font
                    && (*run_class == ScriptClass::Other
                        || class == ScriptClass::Other
                        || *run_class == class) =>
            {
                *run_end = end;
                if *run_class == ScriptClass::Other {
                    *run_class = class;
                }
            }
            _ => runs.push((font, class, start, end)),
        }
    }
    let mut glyphs = Vec::new();
    for (font, _, start, end) in runs {
        for mut glyph in shape_run(&word[start..end], font, faces, size) {
            glyph.cluster += start as u32;
            glyphs.push(glyph);
        }
    }
    if tracking != 0 {
        for index in 1..glyphs.len() {
            if glyphs[index].cluster != glyphs[index - 1].cluster {
                glyphs[index - 1].x_advance = glyphs[index - 1].x_advance.saturating_add(tracking);
            }
        }
    }
    let width = sum_widths(glyphs.iter().map(|glyph| glyph.x_advance));
    ShapedWord {
        text: word.to_owned(),
        glyphs,
        width,
    }
}

/// One wrapped line before placement.
struct LinePlan {
    text: String,
    width: i32,
    glyphs: Vec<RelativeGlyph>,
    /// Glyph indices after which one inter-word gap follows.
    gaps: Vec<usize>,
}

fn push_line(plans: &mut Vec<LinePlan>, words: &[ShapedWord], indices: &[usize], space_px: i32) {
    let mut text = String::new();
    let mut glyphs = Vec::new();
    let mut gaps = Vec::new();
    for (n, &i) in indices.iter().enumerate() {
        if n > 0 {
            text.push(' ');
        }
        text.push_str(&words[i].text);
        glyphs.extend_from_slice(&words[i].glyphs);
        if n + 1 < indices.len() {
            gaps.push(glyphs.len() - 1);
        }
    }
    let gap_count = i32::try_from(indices.len().saturating_sub(1)).unwrap_or(i32::MAX);
    let width = sum_widths(indices.iter().map(|&i| words[i].width))
        .saturating_add(gap_count.saturating_mul(space_px));
    plans.push(LinePlan {
        text,
        width,
        glyphs,
        gaps,
    });
}

/// Break one overlong word between characters so no text is ever dropped.
/// Each fragment is re-shaped so its advances stay truthful to the fragment.
/// Base characters cluster with their combining marks so a break never
/// separates a mark from its base.
fn split_word(
    word: &ShapedWord,
    max_width: i32,
    faces: &Faces,
    size: u32,
    tracking: i32,
) -> Vec<LinePlan> {
    let mut units: Vec<(usize, usize)> = Vec::new();
    for (byte, c) in word.text.char_indices() {
        match units.last_mut() {
            Some((_, end)) if is_combining_mark(c) => *end = byte + c.len_utf8(),
            _ => units.push((byte, byte + c.len_utf8())),
        }
    }
    let mut plans = Vec::new();
    let mut start = 0;
    while start < units.len() {
        let mut end = start + 1;
        let first = &word.text[units[start].0..units[start].1];
        let mut shaped = shape_word(first, faces, size, tracking);
        while end < units.len() {
            let candidate = &word.text[units[start].0..units[end].1];
            let candidate_shaped = shape_word(candidate, faces, size, tracking);
            if candidate_shaped.width > max_width {
                break;
            }
            shaped = candidate_shaped;
            end += 1;
        }
        let base = units[start].0 as u32;
        let mut glyphs = shaped.glyphs;
        for glyph in &mut glyphs {
            glyph.cluster += base;
        }
        plans.push(LinePlan {
            text: shaped.text,
            width: shaped.width,
            glyphs,
            gaps: Vec::new(),
        });
        start = end;
    }
    plans
}

/// Wrap one authored line (no newlines, non-blank) into line plans.
/// Capitals are applied here, word by word, so the authored lines that split
/// the text are never rewritten.
fn wrap_authored_line(
    line: &str,
    max_width: i32,
    faces: &Faces,
    style: &ZoneStyle,
) -> Vec<LinePlan> {
    let size = style.size;
    let tracking = style.tracking as i32;
    let words: Vec<ShapedWord> = line
        .split_whitespace()
        .map(|word| shape_word(&style.letter_case.apply(word), faces, size, tracking))
        .collect();
    let mut plans = Vec::new();
    let mut current: Vec<usize> = Vec::new();
    let mut current_width: i32 = 0;
    let space_px = gap_px(faces, style);
    for (i, word) in words.iter().enumerate() {
        if word.width > max_width {
            if !current.is_empty() {
                push_line(&mut plans, &words, &current, space_px);
                current.clear();
                current_width = 0;
            }
            plans.extend(split_word(word, max_width, faces, size, tracking));
        } else if current.is_empty() {
            current.push(i);
            current_width = word.width;
        } else if sum_widths([current_width, space_px, word.width].into_iter()) <= max_width {
            current.push(i);
            current_width = sum_widths([current_width, space_px, word.width].into_iter());
        } else {
            push_line(&mut plans, &words, &current, space_px);
            current.clear();
            current.push(i);
            current_width = word.width;
        }
    }
    if !current.is_empty() {
        push_line(&mut plans, &words, &current, space_px);
    }
    plans
}

/// The space between two words: the space glyph, tracked on both sides.
fn gap_px(faces: &Faces, style: &ZoneStyle) -> i32 {
    faces.space_px(style.size) + 2 * style.tracking as i32
}

/// Discards an outline; only its bounds are wanted.
struct NoOutline;

impl ttf_parser::OutlineBuilder for NoOutline {
    fn move_to(&mut self, _: f32, _: f32) {}
    fn line_to(&mut self, _: f32, _: f32) {}
    fn quad_to(&mut self, _: f32, _: f32, _: f32, _: f32) {}
    fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {}
    fn close(&mut self) {}
}

/// The canvas pixels a line's glyph outlines can touch, rounded outwards.
#[derive(Clone, Copy, Debug)]
pub(crate) struct InkBounds {
    pub(crate) left: i64,
    pub(crate) top: i64,
    pub(crate) right: i64,
    pub(crate) bottom: i64,
}

/// Measure a line's ink at its own weight. `faces` must be the line's face
/// loaded at the line's weight. A line of spaces has none.
pub(crate) fn ink_bounds(line: &ShapedLine, faces: &Faces) -> Option<InkBounds> {
    let size = i64::from(line.size);
    line.glyphs
        .iter()
        .filter_map(|glyph| {
            let (face, upem) = if glyph.font == CanonicalFont::Fallback {
                (&faces.fallback, faces.upem_fallback)
            } else {
                (&faces.primary, faces.upem_primary)
            };
            let id = ttf_parser::GlyphId(u16::try_from(glyph.id).ok()?);
            let outline = face.outline_glyph(id, &mut NoOutline)?;
            let upem = i64::from(upem);
            let down = |units: i16| (i64::from(units) * size).div_euclid(upem);
            let up = |units: i16| -(-i64::from(units) * size).div_euclid(upem);
            let (x, y) = (i64::from(glyph.x), i64::from(glyph.y));
            Some(InkBounds {
                left: x + down(outline.x_min),
                top: y - up(outline.y_max),
                right: x + up(outline.x_max),
                bottom: y - down(outline.y_min),
            })
        })
        .reduce(|a, b| InkBounds {
            left: a.left.min(b.left),
            top: a.top.min(b.top),
            right: a.right.max(b.right),
            bottom: a.bottom.max(b.bottom),
        })
}

/// The characters of these lines that neither their face nor the fallback has,
/// each once, in reading order. They draw as a replacement box.
pub(crate) fn missing_characters<'a>(lines: impl Iterator<Item = &'a ShapedLine>) -> String {
    let mut missing = String::new();
    // Only a line that drew a replacement glyph is worth a second look; that
    // keeps invisible joiners out.
    for line in lines.filter(|line| line.glyphs.iter().any(|glyph| glyph.id == 0)) {
        // The bundled bytes parse, or no frame could have been shaped with them.
        let Some(faces) = load_faces_for(line.face, line.weight) else {
            continue;
        };
        for c in line.text.chars().filter(|c| !c.is_whitespace()) {
            if faces.primary.glyph_index(c).is_none()
                && faces.fallback.glyph_index(c).is_none()
                && !missing.contains(c)
            {
                missing.push(c);
            }
        }
    }
    missing
}

/// Where the baseline sits under a line box's top. A line advance tighter
/// than Normal raises it by the difference, so ink reaches no further below
/// the box than under Normal.
fn baseline_offset(faces: &Faces, style: &ZoneStyle) -> i32 {
    let raise = line_height_for(style.size).saturating_sub(style.line_height);
    faces.ascent_px(style.size) - raise as i32
}

/// Assign logical positions to one planned line. `x_shift` moves the whole
/// line right inside its zone; it comes from the zone's [`Alignment`] and its
/// measured widths, and there is no other input it could come from.
struct LinePlacement {
    authored_index: u32,
    origin_x: i32,
    line_y: i32,
    line_height: u32,
    size: u32,
    weight: u16,
    face: CanonicalFont,
    letter_case: LetterCase,
    ink: Rgb,
    ascent_px: i32,
    space_px: i32,
    x_shift: i32,
}

fn place(plan: LinePlan, at: LinePlacement) -> ShapedLine {
    let baseline = at.line_y + at.ascent_px;
    let mut glyphs = Vec::with_capacity(plan.glyphs.len());
    let mut cursor = at.origin_x + at.x_shift;
    for (i, glyph) in plan.glyphs.into_iter().enumerate() {
        glyphs.push(PlacedGlyph {
            x: cursor.saturating_add(glyph.x_offset),
            // Font offsets point up; canvas rows point down.
            y: baseline - glyph.y_offset,
            x_advance: glyph.x_advance,
            y_advance: glyph.y_advance,
            x_offset: glyph.x_offset,
            y_offset: glyph.y_offset,
            id: glyph.id,
            font: glyph.font,
            cluster: glyph.cluster,
        });
        cursor = cursor.saturating_add(glyph.x_advance);
        if plan.gaps.contains(&i) {
            cursor = cursor.saturating_add(at.space_px);
        }
    }
    ShapedLine {
        text: plan.text,
        authored_index: at.authored_index,
        x: at.origin_x + at.x_shift,
        y: at.line_y,
        width: plan.width,
        height: at.line_height,
        size: at.size,
        weight: at.weight,
        face: at.face,
        letter_case: at.letter_case,
        ink: at.ink,
        glyphs,
    }
}

/// Refuse a block whose line positions would overflow, so the placement
/// arithmetic after it cannot. One spare line below the block covers the last
/// baseline and mark offsets.
fn check_block(origin_y: i32, lines: usize, line_height: u32) -> Result<(), RenderError> {
    i32::try_from(lines)
        .ok()
        .and_then(|lines| lines.checked_add(1))
        .zip(i32::try_from(line_height).ok())
        .and_then(|(lines, height)| lines.checked_mul(height))
        .and_then(|height| origin_y.checked_add(height))
        .map(|_| ())
        .ok_or(RenderError::TextTooTall {
            lines: lines as u64,
        })
}

/// Horizontal shift for one line under an alignment: truncating division
/// keeps it deterministic, and an overwide line keeps a negative shift so
/// the measured geometry stays truthful beside the overflow warning.
fn shift_for(align: Alignment, zone_width: i32, line_width: i32, block_width: i32) -> i32 {
    match align {
        Alignment::Left => 0,
        Alignment::Center => (zone_width - line_width) / 2,
        Alignment::CenterBlock => (zone_width - block_width) / 2,
    }
}

/// Wrap a header/footer-style zone at a provisional origin. Blank authored
/// lines contribute nothing. `faces` must be loaded at the style's weight,
/// which each line keeps for the raster pass.
pub(crate) fn layout_zone(
    text: &str,
    style: &ZoneStyle,
    max_width: i32,
    origin: (i32, i32),
    faces: &Faces,
) -> Result<Vec<ShapedLine>, RenderError> {
    let ZoneStyle {
        size,
        line_height,
        align,
        weight,
        face,
        letter_case,
        ink,
        ..
    } = *style;
    let (origin_x, origin_y) = origin;
    let ascent_px = baseline_offset(faces, style);
    let space_px = gap_px(faces, style);
    let mut planned: Vec<(LinePlan, u32)> = Vec::new();
    for (authored_index, authored) in text.split('\n').enumerate() {
        if authored.trim().is_empty() {
            continue;
        }
        for plan in wrap_authored_line(authored, max_width, faces, style) {
            planned.push((plan, authored_index as u32));
        }
    }
    let block_width = planned
        .iter()
        .map(|(plan, _)| plan.width)
        .max()
        .unwrap_or(0);
    check_block(origin_y, planned.len(), line_height)?;
    let lines = planned
        .into_iter()
        .enumerate()
        .map(|(index, (plan, authored_index))| {
            let line_y = origin_y + index as i32 * line_height as i32;
            let x_shift = shift_for(align, max_width, plan.width, block_width);
            place(
                plan,
                LinePlacement {
                    authored_index,
                    origin_x,
                    line_y,
                    line_height,
                    size,
                    weight,
                    face,
                    letter_case,
                    ink,
                    ascent_px,
                    space_px,
                    x_shift,
                },
            )
        })
        .collect();
    Ok(lines)
}

/// Wrap the body zone, recording the hard split blank lines mark. `faces`
/// must be loaded at the style's weight, which each line keeps for the raster
/// pass.
pub(crate) fn layout_body(
    text: &str,
    style: &ZoneStyle,
    max_width: i32,
    origin: (i32, i32),
    faces: &Faces,
) -> Result<LaidOutBody, RenderError> {
    let ZoneStyle {
        size,
        line_height,
        align,
        weight,
        face,
        letter_case,
        ink,
        ..
    } = *style;
    let (origin_x, origin_y) = origin;
    let ascent_px = baseline_offset(faces, style);
    let space_px = gap_px(faces, style);
    let mut planned: Vec<(LinePlan, u32)> = Vec::new();
    let mut authored_line_count = 0;
    let mut hard_split = false;
    let mut first_hard_split = None;
    for (authored_index, authored) in text.split('\n').enumerate() {
        authored_line_count += 1;
        if authored.trim().is_empty() {
            hard_split = true;
            if first_hard_split.is_none() {
                first_hard_split = Some(authored_index as u32);
            }
            continue;
        }
        for plan in wrap_authored_line(authored, max_width, faces, style) {
            planned.push((plan, authored_index as u32));
        }
    }
    let block_width = planned
        .iter()
        .map(|(plan, _)| plan.width)
        .max()
        .unwrap_or(0);
    check_block(origin_y, planned.len(), line_height)?;
    let lines = planned
        .into_iter()
        .enumerate()
        .map(|(index, (plan, authored_index))| {
            let line_y = origin_y + index as i32 * line_height as i32;
            let x_shift = shift_for(align, max_width, plan.width, block_width);
            place(
                plan,
                LinePlacement {
                    authored_index,
                    origin_x,
                    line_y,
                    line_height,
                    size,
                    weight,
                    face,
                    letter_case,
                    ink,
                    ascent_px,
                    space_px,
                    x_shift,
                },
            )
        })
        .collect();
    Ok(LaidOutBody {
        lines,
        authored_line_count,
        hard_split,
        first_hard_split,
    })
}

#[cfg(test)]
mod placement_tests {
    use super::*;

    #[test]
    fn a_block_is_placed_only_while_its_coordinates_fit() {
        // One spare line below the block covers the last baseline.
        let fits = (i32::MAX - 80) / 200 - 1;
        assert!(check_block(80, fits as usize, 200).is_ok());
        for lines in [fits as usize + 1, usize::MAX] {
            assert_eq!(
                check_block(80, lines, 200),
                Err(RenderError::TextTooTall {
                    lines: lines as u64
                })
            );
        }
    }
}

#[cfg(test)]
mod width_tests {
    use super::*;

    #[test]
    fn the_widths_of_absurdly_long_words_saturate() {
        let word = || ShapedWord {
            text: "W".to_owned(),
            glyphs: vec![RelativeGlyph {
                id: 1,
                font: CanonicalFont::Primary,
                x_advance: i32::MAX,
                y_advance: 0,
                x_offset: 0,
                y_offset: 0,
                cluster: 0,
            }],
            width: i32::MAX,
        };
        let mut plans = Vec::new();
        push_line(&mut plans, &[word(), word()], &[0, 1], 30);
        assert_eq!(plans[0].width, i32::MAX);
    }
}

#[cfg(test)]
mod tracking_tests {
    use super::*;

    fn zone(tracking: u32, align: Alignment) -> ZoneStyle {
        ZoneStyle {
            align,
            tracking,
            ..ZoneStyle::neutral(Rgb::WHITE)
        }
    }

    fn line(text: &str, style: &ZoneStyle, width: i32) -> Vec<ShapedLine> {
        let faces = load_faces().expect("bundled faces");
        layout_zone(text, style, width, (0, 0), &faces).expect("layout")
    }

    #[test]
    fn tracking_goes_between_glyphs_and_never_after_the_last() {
        let text = "ab cd";
        let plain = line(text, &zone(0, Alignment::Left), 1680);
        let tracked = line(text, &zone(8, Alignment::Left), 1680);
        // Five glyph positions, the space included, have four between them.
        assert_eq!(tracked[0].width, plain[0].width + 4 * 8);
        let last = |lines: &[ShapedLine]| lines[0].glyphs.last().map(|glyph| glyph.x_advance);
        assert_eq!(last(&tracked), last(&plain));
    }

    #[test]
    fn centering_and_wrapping_count_the_tracking() {
        let centered = line("abcd", &zone(8, Alignment::Center), 1680);
        assert_eq!(centered[0].x, (1680 - centered[0].width) / 2);
        let width = line("ab cd", &zone(0, Alignment::Left), 1680)[0].width;
        assert_eq!(line("ab cd", &zone(0, Alignment::Left), width).len(), 1);
        assert_eq!(line("ab cd", &zone(8, Alignment::Left), width).len(), 2);
    }

    #[test]
    fn tracking_never_separates_a_mark_from_its_base() {
        let plain = line("e\u{301}a", &zone(0, Alignment::Left), 1680);
        let tracked = line("e\u{301}a", &zone(8, Alignment::Left), 1680);
        assert_eq!(tracked[0].width, plain[0].width + 8);
    }
}
