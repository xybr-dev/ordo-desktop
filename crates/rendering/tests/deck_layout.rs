//! T3.2d: the deck layout of Decision 317, under Ordo Black. Positions are in
//! canvas units: the block region runs from y 80 to 880.

use domain::identity::{EntityId, RevisionId, ThemeId};
use domain::pagination::{PaginationInput, SlideFit, SlideKind, propose, slide_body};
use domain::themes::{
    Alignment, Layout, Rgb, SafeArea, TextRole, Theme, ThemeFinding, ThemeSettings,
    VerticalPlacement, ordo_black,
};
use rendering::fonts::CanonicalFont;
use rendering::{
    CanonicalMeasure, Fit, Frame, InstalledFaces, NoBackgrounds, ResolvedTheme, ShapedLine,
    TargetDensity, TemplateContent, TemplateKind, canonical_metrics, contrast_finding,
    render_template, resolve_theme,
};

const ACCENT: Rgb = Rgb {
    r: 0xf4,
    g: 0xd9,
    b: 0x90,
};
const MUTED: Rgb = Rgb {
    r: 0xb5,
    g: 0xc4,
    b: 0xdd,
};
const TEXT: Rgb = Rgb {
    r: 0xfb,
    g: 0xf8,
    b: 0xf0,
};

fn content(
    kind: TemplateKind,
    header: Option<&str>,
    body: &str,
    footer: Option<&str>,
) -> TemplateContent {
    TemplateContent {
        kind,
        header: header.map(str::to_owned),
        body: body.to_owned(),
        footer: footer.map(str::to_owned),
        image: None,
    }
}

fn draw_with(slide: &TemplateContent, theme: &ResolvedTheme) -> Frame {
    render_template(slide, theme, TargetDensity::SCALE_100)
        .expect("the slide composes")
        .0
}

fn draw(slide: &TemplateContent) -> Frame {
    draw_with(slide, &ResolvedTheme::default())
}

fn findings(slide: &TemplateContent) -> Vec<ThemeFinding> {
    render_template(slide, &ResolvedTheme::default(), TargetDensity::SCALE_100)
        .expect("the slide composes")
        .1
        .findings
}

/// Tops of the header, body, and footer zones.
fn tops(frame: &Frame) -> (Option<u32>, u32, Option<u32>) {
    (
        frame.header().map(|rect| rect.y),
        frame.body().y,
        frame.footer().map(|rect| rect.y),
    )
}

/// Every line in reading order.
fn lines(frame: &Frame) -> impl Iterator<Item = &ShapedLine> {
    frame
        .header_lines()
        .iter()
        .chain(frame.body_lines())
        .chain(frame.footer_lines())
}

fn words(lines: &[ShapedLine]) -> String {
    lines
        .iter()
        .flat_map(|line| line.text.split_whitespace())
        .collect::<Vec<_>>()
        .join(" ")
}

fn assert_centered(frame: &Frame) {
    for line in lines(frame) {
        assert_eq!(line.x, 120 + (1680 - line.width) / 2, "{}", line.text);
    }
}

/// Zone tops and line tops agree, so the rects say where the text is.
fn assert_rects_hold_lines(frame: &Frame) {
    for (rect, zone) in [
        (frame.header(), frame.header_lines()),
        (Some(frame.body()), frame.body_lines()),
        (frame.footer(), frame.footer_lines()),
    ] {
        let Some(first) = zone.first() else { continue };
        let rect = rect.expect("a zone with lines has a rect");
        assert_eq!(first.y, rect.y as i32, "{}", first.text);
        let height: u32 = zone.iter().map(|line| line.height).sum();
        assert_eq!(rect.height, height, "{}", first.text);
    }
}

fn block(slide: TemplateContent, expected: (Option<u32>, u32, Option<u32>)) -> Frame {
    let frame = draw(&slide);
    assert_eq!(tops(&frame), expected, "{slide:?}");
    assert_eq!(frame.pagination().fit, Fit::Fits, "{slide:?}");
    assert_rects_hold_lines(&frame);
    frame
}

#[test]
fn lyrics_label_and_body_are_one_block_above_the_middle() {
    use TemplateKind::Lyrics as K;
    for (header, body, expected) in [
        (Some("Chorus"), "Amahan namo", (Some(385), 464, None)),
        (None, "Amahan namo", (None, 424, None)),
        (Some("   "), "Amahan namo", (Some(424), 424, None)),
        (
            Some("Chorus"),
            "usa\nduha\ntulo\nupat",
            (Some(218), 297, None),
        ),
        (None, "usa\nduha\ntulo\nupat", (None, 258, None)),
    ] {
        let frame = block(content(K, header, body, None), expected);
        assert_centered(&frame);
        assert!(frame.body_lines().iter().all(|line| line.size == 96));
    }
}

#[test]
fn a_response_takes_160_with_and_without_its_label() {
    use TemplateKind::Response as K;
    for (header, body, expected) in [
        (Some("Tubag:"), "Amen.", (Some(348), 427, None)),
        (None, "Amen.", (None, 388, None)),
        (Some("Tubag:"), "Amen.\nAmen.", (Some(256), 335, None)),
        (None, "Amen.\nAmen.", (None, 296, None)),
    ] {
        let frame = block(content(K, header, body, None), expected);
        assert_centered(&frame);
        assert!(frame.body_lines().iter().all(|line| line.size == 160));
        assert_eq!(frame.body_lines()[0].text, body.split('\n').next().unwrap());
    }
}

#[test]
fn a_psalm_keeps_its_reference_inside_the_block() {
    use TemplateKind::Psalm as K;
    let label = Some("Salmo");
    let reference = Some("Salmo 23:1");
    for (header, body, footer, expected) in [
        (label, "Amen.", reference, (Some(305), 384, Some(596))),
        (None, "Amen.", None, (None, 388, None)),
        (None, "Amen.", reference, (None, 345, Some(557))),
        (label, "Amen.", Some(" "), (Some(348), 427, None)),
        (
            label,
            "Amen.\nAmen.\nAmen.",
            reference,
            (Some(121), 200, Some(780)),
        ),
    ] {
        let frame = block(content(K, header, body, footer), expected);
        assert_centered(&frame);
    }
}

#[test]
fn a_psalm_refrain_of_75_characters_stays_at_104_or_more() {
    let refrain = "The Lord is my shepherd; there is nothing that I shall want in his pasture.";
    assert_eq!(refrain.len(), 75);
    let frame = draw(&content(
        TemplateKind::Psalm,
        Some("Responsorial Psalm"),
        refrain,
        Some("Psalm 23:1"),
    ));
    assert_eq!(frame.pagination().fit, Fit::Fits);
    assert!(frame.body_lines()[0].size >= 104);
    assert_eq!(words(frame.body_lines()), refrain);
}

#[test]
fn a_body_that_cannot_fit_reports_overflow_and_loses_no_text() {
    let body = ["Amen"; 30].join("\n");
    let slide = content(TemplateKind::Psalm, Some("Salmo"), &body, Some("Salmo 1"));
    let frame = draw(&slide);
    assert_eq!(frame.pagination().fit, Fit::Overflows);
    assert_eq!(frame.body_lines().len(), 30);
    assert_eq!(
        findings(&slide),
        [ThemeFinding::Overflow {
            role: TextRole::Psalm
        }]
    );
    // The block starts at the region's top and the reference stays at its end.
    assert_eq!(tops(&frame), (Some(80), 159, Some(822)));
    assert_eq!(frame.body().height, 800 - 79 - 86);
}

#[test]
fn reading_identification_shows_label_source_and_a_large_reference() {
    use TemplateKind::ReadingIdentification as K;
    let source = "Pagbasa gikan sa Basahon";
    for (header, expected) in [
        (Some("Unang Pagbasa"), (Some(304), 383, Some(480))),
        (None, (None, 344, Some(441))),
    ] {
        let frame = block(content(K, header, source, Some("Roma 8:28")), expected);
        assert_centered(&frame);
        let title = &frame.body_lines()[0];
        assert_eq!(
            (title.size, title.face, title.ink, title.text.as_str()),
            (60, CanonicalFont::EbGaramondItalic, MUTED, source)
        );
        let reference = &frame.footer_lines()[0];
        assert_eq!(
            (reference.size, reference.face, reference.ink),
            (152, CanonicalFont::EbGaramond, TEXT)
        );
    }
}

#[test]
fn a_long_reference_steps_down_to_one_line_and_then_wraps() {
    let reference = |footer: &str| {
        let frame = draw(&content(
            TemplateKind::ReadingIdentification,
            None,
            "A reading",
            Some(footer),
        ));
        assert_eq!(words(frame.footer_lines()), footer);
        (frame.footer_lines()[0].size, frame.footer_lines().len())
    };
    assert_eq!(reference("Roma 8:28"), (152, 1));
    let (size, count) = reference("1 Corinthians 12:31-13:13, 14:1");
    assert_eq!(count, 1);
    assert!(size < 152);
    let (size, count) =
        reference("Deuteronomy 4:1-2, 6-8; Ephesians 4:30-5:2; John 6:1-15, 24-35, 41-51, 60-69");
    assert_eq!(size, 112);
    assert!(count > 1);
}

#[test]
fn without_a_reference_the_proclamation_title_takes_the_title_style() {
    for footer in [None, Some("  ")] {
        let frame = draw(&content(
            TemplateKind::ReadingIdentification,
            None,
            "A reading",
            footer,
        ));
        let title = &frame.body_lines()[0];
        assert_eq!(
            (title.size, title.face, title.ink),
            (116, CanonicalFont::EbGaramond, TEXT)
        );
        assert_eq!(frame.body().y, 413);
        assert!(frame.footer_lines().is_empty());
    }
}

#[test]
fn song_identification_centers_label_title_and_credits() {
    use TemplateKind::SongIdentification as K;
    let credits = Some("John Newton\nParish Choir");
    let frame = block(
        content(K, Some("Entrance"), "Amazing Grace", credits),
        (Some(304), 383, Some(540)),
    );
    assert_centered(&frame);
    assert_eq!(frame.body_lines()[0].text, "Amazing Grace");
    assert_eq!(frame.body_lines()[0].size, 112);
    assert_eq!(words(frame.footer_lines()), "John Newton Parish Choir");
    assert!(frame.footer_lines().iter().all(|line| line.size == 50));
    block(content(K, None, "Amazing Grace", None), (None, 415, None));
}

#[test]
fn a_very_long_song_title_with_credits_keeps_every_word() {
    let title = "A very long processional hymn title that goes on and on ".repeat(6);
    let title = title.trim_end();
    let slide = content(
        TemplateKind::SongIdentification,
        None,
        title,
        Some("Composer name"),
    );
    let frame = draw(&slide);
    assert!(frame.body_lines().len() > 3);
    assert_eq!(words(frame.body_lines()), title);
    assert_eq!(words(frame.footer_lines()), "Composer name");
    assert!(findings(&slide).contains(&ThemeFinding::Overflow {
        role: TextRole::SongTitle
    }));
}

#[test]
fn a_celebration_title_is_left_aligned_with_its_header_above() {
    use TemplateKind::CelebrationTitle as K;
    let date = Some("December 25");
    let frame = block(
        content(K, Some("Solemnity"), "Christmas Day", date),
        (Some(330), 409, Some(571)),
    );
    assert!(lines(&frame).all(|line| line.x == 120));
    assert_eq!(frame.body().width, 1100);
    assert_eq!(frame.header_lines()[0].text, "SOLEMNITY");
    assert_eq!(frame.header_lines()[0].ink, ACCENT);
    assert_eq!(frame.body_lines()[0].size, 116);
    assert_eq!(frame.footer_lines()[0].ink, ACCENT);
    assert_eq!(frame.footer_lines()[0].size, 50);
    block(
        content(K, None, "Christmas Day", date),
        (None, 370, Some(532)),
    );

    let long = "The Solemnity of the Most Holy Body and Blood of Christ";
    let frame = draw(&content(K, None, long, date));
    assert!(frame.body_lines().len() > 1);
    assert!(lines(&frame).all(|line| line.width <= 1100));
}

#[test]
fn a_very_long_label_wraps_without_losing_words() {
    let label = "Entrance antiphon for the whole assembly ".repeat(5);
    let label = label.trim_end();
    for kind in [
        TemplateKind::Lyrics,
        TemplateKind::Response,
        TemplateKind::Psalm,
        TemplateKind::ReadingIdentification,
        TemplateKind::SongIdentification,
        TemplateKind::CelebrationTitle,
    ] {
        let frame = draw(&content(kind, Some(label), "Amen.", Some("Psalm 1")));
        assert!(frame.header_lines().len() > 1, "{kind:?}");
        assert_eq!(
            words(frame.header_lines()),
            label.to_uppercase(),
            "{kind:?}"
        );
        assert_eq!(frame.pagination().fit, Fit::Fits, "{kind:?}");
        assert_rects_hold_lines(&frame);
    }
}

#[test]
fn every_line_is_readable_on_ordo_black() {
    for kind in [
        TemplateKind::Psalm,
        TemplateKind::ReadingIdentification,
        TemplateKind::SongIdentification,
        TemplateKind::CelebrationTitle,
    ] {
        let frame = draw(&content(kind, Some("Label"), "Amen.", Some("Psalm 1")));
        assert_eq!(contrast_finding(&frame), None, "{kind:?}");
    }
}

fn custom(layout: Layout, safe_area: SafeArea) -> ResolvedTheme {
    let black = ordo_black();
    let settings = black.settings();
    let style = |role| settings.style(role).clone();
    let roles = domain::themes::RoleStyles {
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
    let settings = ThemeSettings::new(
        roles,
        settings.colors(),
        settings.background().clone(),
        layout,
        safe_area,
    )
    .expect("valid settings");
    let theme = Theme::new(
        ThemeId::from_entity(EntityId::from_random_bytes([1; 16])),
        "Custom",
        settings,
        RevisionId::from_entity(EntityId::from_random_bytes([2; 16])),
    )
    .expect("a parish Theme");
    resolve_theme(&theme, &NoBackgrounds, &InstalledFaces::default()).theme
}

#[test]
fn left_alignment_and_upper_placement_move_the_whole_block() {
    let theme = custom(
        Layout {
            alignment: Alignment::Left,
            placement: VerticalPlacement::Upper,
        },
        SafeArea::MINIMUM,
    );
    for kind in [
        TemplateKind::Lyrics,
        TemplateKind::Response,
        TemplateKind::Psalm,
    ] {
        let frame = draw_with(
            &content(kind, Some("Label"), "Amen.", Some("Psalm 1")),
            &theme,
        );
        assert!(lines(&frame).all(|line| line.x == 120), "{kind:?}");
        assert_eq!(frame.header().expect("a label").y, 80, "{kind:?}");
        assert_eq!(frame.body().y, 159, "{kind:?}");
    }
}

#[test]
fn the_largest_safe_area_holds_the_whole_block() {
    let theme = custom(
        ordo_black().settings().layout(),
        SafeArea::new(480, 270).expect("the largest safe area"),
    );
    for kind in [
        TemplateKind::Lyrics,
        TemplateKind::Response,
        TemplateKind::Psalm,
        TemplateKind::ReadingIdentification,
        TemplateKind::SongIdentification,
        TemplateKind::CelebrationTitle,
    ] {
        let frame = draw_with(
            &content(kind, Some("Label"), "Amen.", Some("Psalm 1")),
            &theme,
        );
        assert_eq!(frame.pagination().fit, Fit::Fits, "{kind:?}");
        for line in lines(&frame) {
            assert!(line.x >= 480 && line.x + line.width <= 1440, "{kind:?}");
            assert!(
                line.y >= 270 && line.y + line.height as i32 <= 810,
                "{kind:?}"
            );
        }
    }
}

#[test]
fn suggested_slides_fit_beside_their_label_and_an_unbreakable_word_does_not() {
    let theme = ResolvedTheme::default();
    let metrics = canonical_metrics(SlideKind::Response, &theme).expect("metrics");
    let measure = CanonicalMeasure::new(&theme);
    let long = "Lord, hear our prayer and keep us in your peace. ".repeat(8);
    let too_long = "W".repeat(80);
    for (text, fits) in [(long.trim_end(), true), (too_long.as_str(), false)] {
        let proposal = propose(
            &PaginationInput {
                kind: SlideKind::Response,
                text,
                header: Some("Response:"),
                footer: None,
                metrics: &metrics,
            },
            &measure,
        );
        for slide in &proposal.slides {
            let body = slide_body(text, &slide.source);
            let frame = draw(&content(
                TemplateKind::Response,
                Some("Response:"),
                &body,
                None,
            ));
            match slide.fit {
                SlideFit::Fits { size } => {
                    assert!(fits);
                    assert_eq!(frame.pagination().fit, Fit::Fits);
                    assert!(frame.body_lines().iter().all(|line| line.size == size));
                }
                SlideFit::DoesNotFit(_) => assert!(!fits),
            }
        }
    }
}
