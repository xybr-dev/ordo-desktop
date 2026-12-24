//! T3.2c: typefaces, capitals and ink on the canonical path. Nothing here reads
//! an installed font: the injected face is the bundled Atkinson renamed.

use std::collections::HashMap;
use std::sync::Arc;

use domain::identity::{EntityId, RevisionId, ThemeId};
use domain::pagination::{
    MeasureRequest, PaginationInput, SlideFit, SlideKind, SlideMeasure, ThemeMetrics, propose,
    slide_body, suggested_breaks,
};
use domain::themes::{
    Background, LetterCase, Lettering, Rgb, RoleStyle, RoleStyles, TextColors, TextRole, Theme,
    ThemeFinding, ThemeSettings, Typeface, ordo_black,
};
use rendering::fonts::{CanonicalFont, renamed_primary};
use rendering::{
    CanonicalMeasure, Frame, InstalledFaceError, InstalledFaces, MAXIMUM_FACE_BYTES, NoBackgrounds,
    ResolvedTheme, TargetDensity, TemplateContent, TemplateKind, ThemeResolution,
    canonical_metrics, contrast_finding, rasterize, render_template, resolve_theme,
};

fn arial() -> InstalledFaces {
    InstalledFaces::with_arial_black(renamed_primary("Arial Black").into())
        .expect("the stand-in is accepted")
}

fn resolution(
    change: impl FnOnce(&mut RoleStyles),
    colors: TextColors,
    installed: &InstalledFaces,
) -> ThemeResolution {
    let black = ordo_black();
    let settings = black.settings();
    let style = |role| settings.style(role).clone();
    let mut roles = RoleStyles {
        lyrics: style(TextRole::Lyrics),
        response: style(TextRole::Response),
        psalm: style(TextRole::Psalm),
        reading_passage: style(TextRole::ReadingPassage),
        general_text: style(TextRole::GeneralText),
        title: style(TextRole::Title),
        song_title: style(TextRole::SongTitle),
        subtitle: style(TextRole::Subtitle),
        meta: style(TextRole::Meta),
        label: style(TextRole::Label),
        citation: style(TextRole::Citation),
    };
    change(&mut roles);
    let settings = ThemeSettings::new(
        roles,
        colors,
        Background::Solid(Rgb::BLACK),
        settings.layout(),
        settings.safe_area(),
    )
    .expect("valid settings");
    let theme = Theme::new(
        ThemeId::from_entity(EntityId::from_random_bytes([1; 16])),
        "Custom",
        settings,
        RevisionId::from_entity(EntityId::from_random_bytes([2; 16])),
    )
    .expect("a parish Theme");
    resolve_theme(&theme, &NoBackgrounds, installed)
}

fn white() -> TextColors {
    TextColors::uniform(Rgb::WHITE)
}

fn style(sizes: &[u32], lettering: Lettering) -> RoleStyle {
    RoleStyle::new(sizes.to_vec(), lettering).expect("valid style")
}

fn arial_black() -> Lettering {
    Lettering {
        typeface: Typeface::ArialBlack,
        ..Lettering::atkinson(900)
    }
}

fn garamond(italic: bool) -> Lettering {
    Lettering {
        typeface: Typeface::EbGaramond,
        italic,
        ..Lettering::atkinson(700)
    }
}

fn capitals(roles: &mut RoleStyles) {
    roles.lyrics = style(
        &[90, 80, 72, 64],
        Lettering {
            letter_case: LetterCase::Capitals,
            ..Lettering::atkinson(400)
        },
    );
}

fn lyrics(header: Option<&str>, body: &str) -> TemplateContent {
    TemplateContent {
        kind: TemplateKind::Lyrics,
        header: header.map(str::to_owned),
        body: body.to_owned(),
        footer: None,
        image: None,
    }
}

fn draw(content: &TemplateContent, theme: &ResolvedTheme) -> Frame {
    render_template(content, theme, TargetDensity::SCALE_100)
        .expect("the slide composes")
        .0
}

#[test]
fn bytes_that_are_not_a_usable_arial_black_are_refused_with_the_reason() {
    let refused = |bytes: Vec<u8>| InstalledFaces::with_arial_black(bytes.into()).unwrap_err();
    assert_eq!(refused(Vec::new()), InstalledFaceError::Unreadable);
    assert_eq!(refused(vec![7; 4096]), InstalledFaceError::Unreadable);
    assert_eq!(
        refused(vec![0; MAXIMUM_FACE_BYTES + 1]),
        InstalledFaceError::TooLarge {
            bytes: MAXIMUM_FACE_BYTES + 1
        }
    );
    assert_eq!(
        refused(renamed_primary("Arial")),
        InstalledFaceError::WrongFamily
    );
    // Empty the character map, so the face has a name and no letters.
    let mut unmapped = renamed_primary("Arial Black");
    let record = unmapped
        .windows(4)
        .position(|tag| tag == b"cmap")
        .expect("a cmap record");
    unmapped[record + 12..record + 16].fill(0);
    assert_eq!(
        refused(unmapped),
        InstalledFaceError::MissingGlyph { character: 'A' }
    );
}

/// `bytes` with the directory's length of `table` set to zero.
fn emptied(mut bytes: Vec<u8>, table: &[u8]) -> Vec<u8> {
    let record = bytes
        .windows(4)
        .position(|tag| tag == table)
        .expect("a table record");
    bytes[record + 12..record + 16].fill(0);
    bytes
}

#[test]
fn a_face_that_draws_nothing_is_refused() {
    let refused = |bytes: Vec<u8>| InstalledFaces::with_arial_black(bytes.into()).unwrap_err();
    assert_eq!(
        refused(emptied(renamed_primary("Arial Black"), b"glyf")),
        InstalledFaceError::EmptyGlyph { character: 'A' }
    );
}

#[test]
fn a_face_whose_letters_take_no_room_is_refused() {
    let mut bytes = renamed_primary("Arial Black");
    let record = bytes
        .windows(4)
        .position(|tag| tag == b"hmtx")
        .expect("an hmtx record");
    let word = |at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().expect("4 bytes"));
    let (start, length) = (word(record + 8) as usize, word(record + 12) as usize);
    bytes[start..start + length].fill(0);
    assert_eq!(
        InstalledFaces::with_arial_black(bytes.into()).unwrap_err(),
        InstalledFaceError::EmptyGlyph { character: 'A' }
    );
}

#[test]
fn a_frame_shaped_with_an_installed_face_draws_and_carries_it() {
    let resolved = resolution(
        |roles| roles.lyrics = style(&[90], arial_black()),
        white(),
        &arial(),
    );
    assert_eq!(resolved.findings, []);
    let frame = draw(&lyrics(None, "Amahan namo"), &resolved.theme);
    let line = &frame.body_lines()[0];
    assert_eq!((line.face, line.weight), (CanonicalFont::ArialBlack, 900));
    assert!(
        line.glyphs
            .iter()
            .all(|glyph| glyph.font == CanonicalFont::ArialBlack)
    );
    assert_eq!(
        frame.font_bytes(CanonicalFont::ArialBlack),
        Some(renamed_primary("Arial Black").as_slice())
    );
    assert!(frame.serialize().contains("font=arial-black"));
    let raster = rasterize(&frame, TargetDensity::SCALE_100, &HashMap::new()).expect("raster");
    assert!(raster.rgba().chunks(4).any(|pixel| pixel[0] == 255));
}

#[test]
fn a_missing_arial_black_gives_one_finding_and_atkinson_at_800_stands_in() {
    let resolved = resolution(
        |roles| {
            roles.lyrics = style(&[90], arial_black());
            roles.response = style(&[160], arial_black());
        },
        white(),
        &InstalledFaces::default(),
    );
    assert_eq!(
        resolved.findings,
        [ThemeFinding::TypefaceUnavailable {
            typeface: Typeface::ArialBlack
        }]
    );
    let frame = draw(&lyrics(None, "Amahan namo"), &resolved.theme);
    let line = &frame.body_lines()[0];
    assert_eq!((line.face, line.weight), (CanonicalFont::Primary, 800));
    assert_eq!(frame.font_bytes(CanonicalFont::ArialBlack), None);
}

#[test]
fn ordo_black_draws_the_same_frame_whatever_is_installed() {
    let content = lyrics(Some("Chorus"), "Amahan namo");
    let with = resolve_theme(&ordo_black(), &NoBackgrounds, &arial());
    assert_eq!(
        draw(&content, &with.theme),
        draw(&content, &ResolvedTheme::default())
    );
}

#[test]
fn eb_garamond_has_an_upright_and_an_italic_face() {
    for (italic, face) in [
        (false, CanonicalFont::EbGaramond),
        (true, CanonicalFont::EbGaramondItalic),
    ] {
        let theme = resolution(
            |roles| roles.lyrics = style(&[90], garamond(italic)),
            white(),
            &InstalledFaces::default(),
        )
        .theme;
        let frame = draw(&lyrics(None, "Amahan namo"), &theme);
        let line = &frame.body_lines()[0];
        assert_eq!(line.face, face);
        assert!(line.glyphs.iter().all(|glyph| glyph.font == face));
        rasterize(&frame, TargetDensity::SCALE_100, &HashMap::new()).expect("raster");
    }
}

#[test]
fn a_glyph_the_chosen_face_lacks_falls_back_to_noto() {
    for (lettering, installed) in [
        (garamond(false), InstalledFaces::default()),
        (arial_black(), arial()),
    ] {
        let theme = resolution(
            |roles| roles.lyrics = style(&[90], lettering),
            white(),
            &installed,
        )
        .theme;
        // A Han character is in neither face.
        let frame = draw(&lyrics(None, "a \u{4E2D}"), &theme);
        let fonts: Vec<CanonicalFont> = frame.body_lines()[0]
            .glyphs
            .iter()
            .map(|glyph| glyph.font)
            .collect();
        assert_eq!(fonts.last(), Some(&CanonicalFont::Fallback));
        assert_ne!(fonts.first(), Some(&CanonicalFont::Fallback));
    }
}

#[test]
fn headers_take_the_label_role() {
    let theme = resolution(
        |roles| roles.label = style(&[44], garamond(false)),
        white(),
        &InstalledFaces::default(),
    )
    .theme;
    let frame = draw(&lyrics(Some("Chorus"), "Amahan namo"), &theme);
    let header = &frame.header_lines()[0];
    assert_eq!((header.size, header.face), (44, CanonicalFont::EbGaramond));
}

const RED: Rgb = Rgb { r: 255, g: 0, b: 0 };
const GREEN: Rgb = Rgb { r: 0, g: 255, b: 0 };

#[test]
fn each_line_is_drawn_in_its_own_ink() {
    let colors = TextColors {
        text: GREEN,
        accent: RED,
        muted: Rgb::WHITE,
    };
    let theme = resolution(|_| {}, colors, &InstalledFaces::default()).theme;
    let frame = draw(&lyrics(Some("Chorus"), "Amahan namo"), &theme);
    assert_eq!(frame.header_lines()[0].ink, RED);
    assert_eq!(frame.body_lines()[0].ink, GREEN);
    assert!(frame.serialize().contains("ink=#ff0000"));
    let raster = rasterize(&frame, TargetDensity::SCALE_100, &HashMap::new()).expect("raster");
    let body_top = frame.body_lines()[0].y as usize;
    let (header, body) = raster.rgba().split_at(body_top * 1920 * 4);
    let inked = |bytes: &[u8], channel: usize| {
        let lit: Vec<&[u8]> = bytes.chunks(4).filter(|p| p[..3] != [0, 0, 0]).collect();
        !lit.is_empty()
            && lit
                .iter()
                .all(|p| (0..3).all(|c| c == channel || p[c] == 0))
    };
    assert!(inked(header, 0), "the header is red");
    assert!(inked(body, 1), "the body is green");
}

#[test]
fn contrast_judges_every_line_in_its_own_ink() {
    let colors = TextColors {
        accent: Rgb { r: 30, g: 0, b: 0 },
        ..white()
    };
    let theme = resolution(|_| {}, colors, &InstalledFaces::default()).theme;
    let labelled = draw(&lyrics(Some("Chorus"), "Amahan namo"), &theme);
    assert!(matches!(
        contrast_finding(&labelled),
        Some(ThemeFinding::LowContrast { .. })
    ));
    let bare = draw(&lyrics(None, "Amahan namo"), &theme);
    assert_eq!(contrast_finding(&bare), None);
}

#[test]
fn capitals_change_the_frame_and_keep_the_authored_positions_and_hard_split() {
    let theme = resolution(capitals, white(), &InstalledFaces::default()).theme;
    let body = "ni\u{f1}o sa stra\u{df}e\n\n\u{149} e\u{301}";
    let frame = draw(&lyrics(None, body), &theme);
    let drawn: Vec<(&str, u32)> = frame
        .body_lines()
        .iter()
        .map(|line| (line.text.as_str(), line.authored_index))
        .collect();
    assert_eq!(
        drawn,
        [("NI\u{d1}O SA STRASSE", 0), ("\u{2bc}N E\u{301}", 2)]
    );
    assert!(frame.pagination().hard_split);
    assert_eq!(frame.pagination().first_hard_split, Some(1));
}

fn measure(theme: &ResolvedTheme, body: &str) -> domain::pagination::Measurement {
    let metrics = canonical_metrics(SlideKind::Lyrics, theme).expect("metrics");
    CanonicalMeasure::new(theme)
        .measure(&MeasureRequest {
            kind: SlideKind::Lyrics,
            header: Some("stra\u{df}e"),
            footer: None,
            metrics: &metrics,
            body,
            size: 90,
        })
        .expect("measured")
}

#[test]
fn capitals_report_a_broken_word_only_when_one_breaks_and_as_typed() {
    let theme = resolution(capitals, white(), &InstalledFaces::default()).theme;
    let whole = "ni\u{f1}o stra\u{df}e \u{149} e\u{301} ".repeat(4);
    assert_eq!(measure(&theme, &whole).broken_word, None);
    let long = "stra\u{df}e".repeat(12);
    assert_eq!(
        measure(&theme, &format!("usa {long}")).broken_word,
        Some(long)
    );
}

#[test]
fn proposals_under_capitals_cut_the_typed_text_where_it_was_typed() {
    let theme = resolution(capitals, white(), &InstalledFaces::default()).theme;
    let metrics = canonical_metrics(SlideKind::Lyrics, &theme).expect("metrics");
    // Every sharp s is two bytes typed and two capitals drawn.
    let text = "gro\u{df}e stra\u{df}e \u{149}, ".repeat(30);
    let proposal = propose(
        &PaginationInput {
            kind: SlideKind::Lyrics,
            text: &text,
            header: None,
            footer: None,
            metrics: &metrics,
        },
        &CanonicalMeasure::new(&theme),
    );
    assert!(proposal.slides.len() > 1);
    for slide in &proposal.slides {
        assert!(
            matches!(slide.fit, SlideFit::Fits { .. }),
            "{:?}",
            slide.fit
        );
        let body = slide_body(&text, &slide.source);
        assert!(
            body.starts_with("gro\u{df}e") || body.starts_with("stra\u{df}e"),
            "{body}"
        );
    }
    let written = suggested_breaks(&text, &proposal).expect("breaks");
    assert_eq!(
        written.text().split_whitespace().collect::<Vec<_>>(),
        text.split_whitespace().collect::<Vec<_>>()
    );
}

#[test]
fn metrics_carry_the_lettering_that_is_drawn_and_other_lettering_is_refused() {
    let theme = resolution(
        |roles| {
            roles.lyrics = style(&[90], arial_black());
            roles.label = style(&[44], garamond(false));
        },
        white(),
        &InstalledFaces::default(),
    )
    .theme;
    let metrics = canonical_metrics(SlideKind::Lyrics, &theme).expect("metrics");
    assert_eq!(metrics.lettering().body, Lettering::atkinson(800));
    assert_eq!(metrics.lettering().label, garamond(false));
    let plain = ThemeMetrics::new(120, 80, vec![90]).expect("metrics");
    let refused = CanonicalMeasure::new(&theme).measure(&MeasureRequest {
        kind: SlideKind::Lyrics,
        header: None,
        footer: None,
        metrics: &plain,
        body: "usa",
        size: 90,
    });
    assert!(refused.is_err(), "{refused:?}");
}

#[test]
fn frames_shaped_with_different_bytes_differ() {
    let other = InstalledFaces::with_arial_black({
        let mut bytes = renamed_primary("Arial Black");
        bytes.push(0);
        Arc::from(bytes)
    })
    .expect("trailing bytes are ignored by the parser");
    let frame = |installed: &InstalledFaces| {
        let theme = resolution(
            |roles| roles.lyrics = style(&[90], arial_black()),
            white(),
            installed,
        )
        .theme;
        draw(&lyrics(None, "Amahan namo"), &theme)
    };
    assert_eq!(frame(&arial()), frame(&arial()));
    assert_ne!(frame(&arial()), frame(&other));
    assert_ne!(frame(&arial()).serialize(), frame(&other).serialize());
}
