//! T0.4 PR 5: the canonical template corpus.
//!
//! Every check goes through [`rendering::render_template`] (and [`render`]
//! where the test pins shared behavior), never through corpus or shaping
//! internals. Zones, alignment, and reference placement are asserted from
//! measured geometry, and each ceiling is pinned at its boundary: the count
//! at the ceiling stays quiet, one past it warns.

use domain::pagination::{
    Axis, FitProblem, MeasureError, MeasureRequest, PaginationInput, SlideFit, SlideKind,
    SlideMeasure, check, propose, slide_body,
};
use domain::themes::{TextRole, ThemeFinding, ordo_black};
use rendering::{
    CanonicalMeasure, Fit, ForegroundImage, REGULAR_WEIGHT, RenderError, ResolvedTheme,
    TargetDensity, TemplateContent, TemplateKind, canonical_metrics, line_height_for,
    render_template,
};

/// Ordo Black's size ladder for one role.
fn sizes(role: TextRole) -> Vec<u32> {
    ordo_black().settings().style(role).sizes().to_vec()
}

/// Ordo Black's preferred size for one role.
fn size(role: TextRole) -> u32 {
    sizes(role)[0]
}

/// The ExtraBold weight of responses and psalms.
const SAID_WEIGHT: u16 = 800;
/// Space between the parts of a block.
const GAP: u32 = 28;

/// Space left above the first zone and below the last in the block region,
/// which runs from y 80 to 880.
fn region_gaps(top: u32, bottom: u32) -> (i64, i64) {
    (i64::from(top) - 80, 880 - i64::from(bottom))
}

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

fn image_content(id: &str, natural_width: u32, natural_height: u32) -> TemplateContent {
    TemplateContent {
        kind: TemplateKind::GeneralImage,
        header: Some("Image header".to_owned()),
        body: String::new(),
        footer: Some("Image caption".to_owned()),
        image: Some(ForegroundImage {
            id: id.to_owned(),
            natural_width,
            natural_height,
        }),
    }
}

fn lyrics(body: &str) -> TemplateContent {
    content(TemplateKind::Lyrics, Some("Section label"), body, None)
}

#[test]
fn every_template_composes_through_the_same_interface() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;
    let cases = [
        lyrics("first line\nsecond line"),
        content(
            TemplateKind::Response,
            Some("Authored header"),
            "response text",
            None,
        ),
        content(
            TemplateKind::ReadingIdentification,
            None,
            "Proclamation title",
            Some("Reference text"),
        ),
        content(
            TemplateKind::ReadingPassage,
            None,
            "Passage text",
            Some("Reference text"),
        ),
        content(
            TemplateKind::Psalm,
            Some("Authored header"),
            "refrain text",
            Some("Reference text"),
        ),
        content(
            TemplateKind::SongIdentification,
            None,
            "Song title",
            Some("Composer name\nArrangement credit"),
        ),
        content(
            TemplateKind::CelebrationTitle,
            None,
            "Celebration title",
            Some("Localized date"),
        ),
        content(
            TemplateKind::GeneralText,
            Some("General header"),
            "General body",
            Some("General footer"),
        ),
        image_content("asset-0", 800, 600),
        content(TemplateKind::Black, None, "", None),
    ];

    for case in &cases {
        let (frame, _) = render_template(case, &theme, density)
            .unwrap_or_else(|error| panic!("{kind:?} must compose: {error}", kind = case.kind));
        assert_eq!(frame.logical_size(), (1920, 1080));
        assert_eq!(frame.safe_area().x, 120);
        assert_eq!(frame.safe_area().y, 80);
        // The serialized artifact carries the whole composition for the
        // fixture corpus PR 6 builds on this.
        assert!(frame.serialize().starts_with("ordo-canonical-frame/2\n"));
    }
}

#[test]
fn lyrics_label_sits_above_the_body_and_absence_returns_space_to_the_body() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;

    let (labeled, _) = render_template(&lyrics("short line"), &theme, density).unwrap();
    let header = labeled.header().expect("label reserves the header zone");
    assert_eq!((header.x, header.width), (120, 1680));
    assert_eq!(header.height, line_height_for(size(TextRole::Label)));
    assert_eq!(labeled.footer(), None);
    assert_eq!(labeled.body().y, header.y + header.height + GAP);
    assert_eq!(labeled.body().width, 1680);
    let (above, below) = region_gaps(header.y, labeled.body().y + labeled.body().height);
    assert!((above - below).abs() <= 1, "{above} against {below}");

    // Label-off: no header and no gap, so the body alone is the block.
    let unlabeled_content = content(TemplateKind::Lyrics, None, "short line", None);
    let (unlabeled, _) = render_template(&unlabeled_content, &theme, density).unwrap();
    assert_eq!(unlabeled.header(), None);
    let body = unlabeled.body();
    let (above, below) = region_gaps(body.y, body.y + body.height);
    assert!((above - below).abs() <= 1, "{above} against {below}");
    assert!(
        unlabeled.pagination().body_available_height > labeled.pagination().body_available_height
    );
}

#[test]
fn lyrics_body_centers_each_line_inside_the_zone() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;
    // Two short lines of different widths: each line centers on its own.
    let (frame, _) = render_template(
        &lyrics(
            "short
a much longer line",
        ),
        &theme,
        density,
    )
    .unwrap();
    let lines = frame.body_lines();
    assert_eq!(lines.len(), 2);
    let body = frame.body();
    for line in lines {
        assert_eq!(
            line.x,
            body.x as i32 + (body.width as i32 - line.width) / 2,
            "each lyric line centers horizontally"
        );
    }
    assert!(lines[0].x > lines[1].x, "the shorter line sits further in");
}

#[test]
fn response_header_passes_through_and_body_renders_authored_case_centered() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;
    // The largest rung that fits (160px for this short text), centered. A
    // blank header takes no room and no gap.
    assert_eq!(sizes(TextRole::Response), [160, 140, 120, 104, 96]);
    assert_eq!(line_height_for(sizes(TextRole::Response)[0]), 184);
    for (header, top, what) in [
        (Some("Authored header"), 427, "present"),
        (None, 388, "absent"),
        (Some(""), 388, "empty"),
    ] {
        let (frame, diagnostics) = render_template(
            &content(TemplateKind::Response, header, "response text", None),
            &theme,
            density,
        )
        .unwrap();
        assert!(
            diagnostics.warnings.is_empty(),
            "{what} response must fit without warnings"
        );
        assert_eq!(
            frame.body_lines().len(),
            1,
            "{what} response keeps one line"
        );
        let line = &frame.body_lines()[0];
        assert_eq!(
            line.text, "response text",
            "{what} body keeps authored case"
        );
        assert_eq!(line.size, sizes(TextRole::Response)[0], "{what} body");
        assert_eq!(line.weight, SAID_WEIGHT, "{what} body is ExtraBold");
        assert_eq!(line.height, 184, "{what} advance is 184px");
        let body = frame.body();
        assert_eq!(
            line.x,
            body.x as i32 + (body.width as i32 - line.width) / 2,
            "{what} body centers horizontally"
        );
        assert_eq!(line.y, top, "{what} body");
    }

    let draw = |header| {
        render_template(
            &content(TemplateKind::Response, header, "response text", None),
            &theme,
            density,
        )
        .unwrap()
        .0
    };
    let present = draw(Some("Authored header"));
    assert_eq!(present.header_lines().len(), 1);
    assert_eq!(present.header_lines()[0].text, "AUTHORED HEADER");
    let header = present.header().expect("present header reserves a zone");
    assert_eq!(header.height, line_height_for(size(TextRole::Label)));
    assert_eq!(present.body().y, header.y + header.height + GAP);
    let empty = draw(Some(""));
    assert_eq!(empty.header().expect("an empty header").height, 0);
    assert_eq!(draw(None).header(), None);
}

#[test]
fn reading_identification_centers_the_source_above_the_reference() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;
    let (frame, _) = render_template(
        &content(
            TemplateKind::ReadingIdentification,
            None,
            "Proclamation title",
            Some("Reference text"),
        ),
        &theme,
        density,
    )
    .unwrap();

    assert_eq!(frame.header(), None);
    assert_eq!(frame.body_lines().len(), 1);
    // Authored mixed case passes through unchanged, never uppercased.
    assert_eq!(frame.body_lines()[0].text, "Proclamation title");
    let title = &frame.body_lines()[0];
    assert_eq!(title.size, size(TextRole::Subtitle));
    assert_eq!(title.height, line_height_for(size(TextRole::Subtitle)));
    assert_eq!(frame.footer_lines().len(), 1);
    let reference = &frame.footer_lines()[0];
    assert_eq!(reference.text, "Reference text");
    assert_eq!(reference.size, size(TextRole::Citation));
    for line in [title, reference] {
        assert_eq!(line.x, 120 + (1680 - line.width) / 2, "{}", line.text);
    }
    assert_eq!(reference.y, title.y + title.height as i32 + GAP as i32);
    let footer = frame.footer().expect("reference reserves the footer zone");
    let (above, below) = region_gaps(frame.body().y, footer.y + footer.height);
    assert!((above - below).abs() <= 1, "{above} against {below}");
}

#[test]
fn reading_passage_is_smaller_than_the_identification_of_the_same_reference() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;
    let draw = |kind, body| {
        render_template(
            &content(kind, None, body, Some("Reference text")),
            &theme,
            density,
        )
        .unwrap()
        .0
    };
    let passage = draw(TemplateKind::ReadingPassage, "Passage text");
    let identification = draw(TemplateKind::ReadingIdentification, "Proclamation title");

    // ReadingPassage: 88px at regular weight, left-aligned to the safe-area
    // left edge and top-anchored in the body zone.
    assert_eq!(size(TextRole::ReadingPassage), 88);
    assert_eq!(line_height_for(size(TextRole::ReadingPassage)), 102);
    for line in passage.body_lines() {
        assert_eq!(line.size, 88);
        assert_eq!(line.weight, REGULAR_WEIGHT);
        assert_eq!(line.height, 102);
        assert_eq!(line.x, passage.safe_area().x as i32);
    }
    assert_eq!(
        passage.body_lines()[0].y,
        passage.body().y as i32,
        "reading passage stays top-anchored"
    );
    // Its reference is small and bottom-left; the identification's is large.
    let safe = passage.safe_area();
    let footer = passage.footer().expect("reference reserves a footer");
    assert_eq!(
        (footer.x, footer.y + footer.height),
        (safe.x, safe.y + safe.height)
    );
    assert_eq!(passage.footer_lines()[0].x, safe.x as i32);
    assert_eq!(passage.footer_lines()[0].size, size(TextRole::Meta));
    assert!(identification.footer_lines()[0].size > passage.body_lines()[0].size);
}

#[test]
fn reading_passage_keeps_reference_while_general_text_stays_at_70px() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;
    let (passage, _) = render_template(
        &content(
            TemplateKind::ReadingPassage,
            None,
            "Passage text",
            Some("Reference text"),
        ),
        &theme,
        density,
    )
    .unwrap();
    let (general, _) = render_template(
        &content(
            TemplateKind::GeneralText,
            Some("General header"),
            "General body",
            Some("General footer"),
        ),
        &theme,
        density,
    )
    .unwrap();

    // GeneralText is untouched by the ReadingPassage-only candidacy.
    assert_eq!(general.body_lines()[0].size, size(TextRole::GeneralText));
    assert_eq!(general.body_lines()[0].size, 70);
    assert_eq!(general.body_lines()[0].weight, REGULAR_WEIGHT);
    assert_eq!(
        general.body_lines()[0].height,
        line_height_for(size(TextRole::GeneralText))
    );
    assert_ne!(
        passage.body_lines()[0].size,
        general.body_lines()[0].size,
        "the 88px candidate applies to ReadingPassage only"
    );
}

#[test]
fn psalm_places_header_refrain_and_reference() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;
    let (frame, _) = render_template(
        &content(
            TemplateKind::Psalm,
            Some("Authored header"),
            "refrain text",
            Some("Reference text"),
        ),
        &theme,
        density,
    )
    .unwrap();

    assert_eq!(frame.header_lines()[0].text, "AUTHORED HEADER");
    assert_eq!(
        frame.header_lines()[0].height,
        line_height_for(size(TextRole::Label))
    );
    // Refrain keeps authored case and centers, with the reference below it.
    assert_eq!(frame.body_lines()[0].text, "refrain text");
    let body = frame.body();
    let refrain = &frame.body_lines()[0];
    assert_eq!(
        refrain.x,
        body.x as i32 + (body.width as i32 - refrain.width) / 2
    );
    let reference = &frame.footer_lines()[0];
    assert_eq!(reference.text, "Reference text");
    assert_eq!(reference.x, 120 + (1680 - reference.width) / 2);
    assert_eq!(reference.y, refrain.y + refrain.height as i32 + GAP as i32);
}

#[test]
fn song_identification_stacks_the_title_over_its_credits() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;
    let (frame, diagnostics) = render_template(
        &content(
            TemplateKind::SongIdentification,
            None,
            "Song title",
            Some("Composer name\nArrangement credit"),
        ),
        &theme,
        density,
    )
    .unwrap();

    assert!(diagnostics.warnings.is_empty());
    assert_eq!(frame.header(), None);
    assert_eq!(frame.body_lines().len(), 1);
    let title = &frame.body_lines()[0];
    assert_eq!(title.text, "Song title");
    assert_eq!(title.height, line_height_for(size(TextRole::SongTitle)));
    assert_eq!(frame.footer_lines().len(), 2);
    assert_eq!(frame.footer_lines()[0].text, "Composer name");
    assert_eq!(frame.footer_lines()[1].text, "Arrangement credit");
    for line in frame.footer_lines() {
        assert_eq!(line.height, line_height_for(size(TextRole::Meta)));
    }
    for line in frame.body_lines().iter().chain(frame.footer_lines()) {
        assert_eq!(line.x, 120 + (1680 - line.width) / 2, "block is centered");
    }
    let footer = frame.footer().expect("credits reserve the footer");
    assert_eq!(footer.y, frame.body().y + frame.body().height + GAP);
}

#[test]
fn celebration_title_left_aligns_header_title_and_date_as_one_block() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;
    let draw = |header| {
        render_template(
            &content(
                TemplateKind::CelebrationTitle,
                header,
                "Celebration title",
                Some("Localized date"),
            ),
            &theme,
            density,
        )
        .unwrap()
        .0
    };
    let frame = draw(None);
    assert_eq!(frame.header(), None);
    assert_eq!(frame.body_lines()[0].text, "Celebration title");
    let title = &frame.body_lines()[0];
    assert_eq!(title.x, 120, "title hugs the safe-area left edge");
    assert_eq!(title.size, size(TextRole::Title));
    assert_eq!(title.size, 116);
    assert_eq!(title.weight, 700);
    assert_eq!(title.height, line_height_for(size(TextRole::Title)));
    let date = &frame.footer_lines()[0];
    assert_eq!(date.text, "Localized date");
    assert_eq!(date.x, 120);
    assert_eq!(date.height, line_height_for(size(TextRole::Meta)));
    assert_eq!(date.y, title.y + title.height as i32 + GAP as i32);

    let headed = draw(Some("National Catechetical Day"));
    let header = &headed.header_lines()[0];
    assert_eq!(header.text, "NATIONAL CATECHETICAL DAY");
    assert_eq!(header.x, 120);
    assert_eq!(header.size, size(TextRole::Label));
    assert_eq!(
        headed.body_lines()[0].y,
        header.y + header.height as i32 + GAP as i32,
        "title sits below its header"
    );
    let footer = headed.footer().expect("date reserves the footer");
    let top = headed.header().expect("header").y;
    let (above, below) = region_gaps(top, footer.y + footer.height);
    assert!((above - below).abs() <= 1, "{above} against {below}");
}

#[test]
fn celebration_subtitle_absent_empty_and_whitespace_reserve_no_space() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;
    let bodies = [
        content(
            TemplateKind::CelebrationTitle,
            None,
            "Celebration title",
            Some("Localized date"),
        ),
        content(
            TemplateKind::CelebrationTitle,
            Some(""),
            "Celebration title",
            Some("Localized date"),
        ),
        content(
            TemplateKind::CelebrationTitle,
            Some("   "),
            "Celebration title",
            Some("Localized date"),
        ),
    ];
    let mut frames = Vec::new();
    for body in &bodies {
        let (frame, diagnostics) = render_template(body, &theme, density).unwrap();
        assert!(diagnostics.warnings.is_empty());
        assert_eq!(frame.header(), None);
        assert_eq!(frame.body_lines().len(), 1);
        assert_eq!(frame.body_lines()[0].text, "Celebration title");
        frames.push(frame);
    }
    assert_eq!(frames[0].serialize(), frames[1].serialize());
    assert_eq!(frames[0].serialize(), frames[2].serialize());
    assert_eq!(frames[0].body(), frames[1].body());
}

#[test]
fn celebration_title_ceiling_counts_title_lines_only() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;
    let celebration = |title: &str, subtitle: Option<&str>| {
        render_template(
            &content(
                TemplateKind::CelebrationTitle,
                subtitle,
                title,
                Some("Localized date"),
            ),
            &theme,
            density,
        )
        .unwrap()
    };

    // Three title lines plus a header stays quiet: the header never counts.
    let (_, three_plus_sub) = celebration("line one\nline two\nline three", Some("Subtitle here"));
    assert!(
        three_plus_sub.warnings.is_empty(),
        "subtitle must not trip the three-line ceiling"
    );

    // Four title lines plus a header warns about the four title lines.
    let (frame, four_plus_sub) = celebration(
        "line one\nline two\nline three\nline four",
        Some("Subtitle here"),
    );
    assert_eq!(four_plus_sub.warnings.len(), 1);
    assert!(four_plus_sub.warnings[0].contains("three-line"));
    assert!(four_plus_sub.warnings[0].contains('4'));
    assert_eq!(frame.header_lines().len(), 1);
    assert_eq!(frame.body_lines().len(), 4);
}

#[test]
fn general_text_and_image_use_zones_as_given() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;

    let (text, _) = render_template(
        &content(
            TemplateKind::GeneralText,
            Some("General header"),
            "General body",
            Some("General footer"),
        ),
        &theme,
        density,
    )
    .unwrap();
    assert_eq!(text.header_lines()[0].text, "GENERAL HEADER");
    assert_eq!(text.body_lines()[0].text, "General body");
    assert_eq!(text.body_lines()[0].x, text.safe_area().x as i32);
    assert_eq!(text.footer_lines()[0].text, "General footer");

    // The image slide carries its foreground element: the empty body rect
    // reserves the contained bounds asserted below, between header and caption.
    let (image, _) = render_template(&image_content("asset-4", 800, 600), &theme, density).unwrap();
    assert!(image.body_lines().is_empty());
    assert!(image.image().is_some());
    assert_eq!(image.header_lines()[0].text, "IMAGE HEADER");
    assert_eq!(image.footer_lines()[0].text, "Image caption");
    let safe = image.safe_area();
    assert_eq!(image.body().width, safe.width);
    assert_eq!(
        image.body().height,
        safe.height - image.header().unwrap().height - image.footer().unwrap().height
    );
}

#[test]
fn black_composes_empty_and_fits() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;
    let (frame, diagnostics) = render_template(
        &content(TemplateKind::Black, None, "", None),
        &theme,
        density,
    )
    .unwrap();

    assert_eq!(frame.header(), None);
    assert_eq!(frame.footer(), None);
    assert_eq!(frame.body(), frame.safe_area());
    assert!(frame.body_lines().is_empty());
    assert!(diagnostics.warnings.is_empty());
    assert_eq!(frame.pagination().fit, rendering::Fit::Fits);
    assert_eq!(frame.background(), rendering::SlideBackground::Black);
    assert!(frame.serialize().contains("\nbackground black\n"));
}

#[test]
fn black_is_distinguishable_from_any_other_empty_slide() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;
    let (black, _) = render_template(
        &content(TemplateKind::Black, None, "", None),
        &theme,
        density,
    )
    .unwrap();
    // An empty General Text frame has identical zones but no black intent,
    // so the raster pass can tell a required black slide apart.
    let (empty, _) = render_template(
        &content(TemplateKind::GeneralText, None, "", None),
        &theme,
        density,
    )
    .unwrap();
    assert_eq!(empty.background(), rendering::SlideBackground::Theme);
    assert!(empty.serialize().contains("\nbackground theme\n"));
    assert_ne!(black.serialize(), empty.serialize());
    // The plain Interface path stays on the theme background too.
    let (plain, _) = rendering::render(
        &rendering::SemanticContent {
            body: String::new(),
            response_header: None,
            psalm_header: None,
            footer: None,
        },
        &theme,
        density,
    )
    .unwrap();
    assert_eq!(plain.background(), rendering::SlideBackground::Theme);
}

#[test]
fn lyric_ceilings_warn_at_the_boundary_not_one_line_late() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;

    // Up to four lines stay on one slide without a warning.
    for body in ["aaa\nbbb", "aaa\nbbb\nccc", "aaa\nbbb\nccc\nddd"] {
        let (_, quiet) = render_template(&lyrics(body), &theme, density).unwrap();
        assert!(quiet.warnings.is_empty(), "{body:?}");
    }

    // Five lines: the line ceiling warns beside the complete frame.
    let (frame, five) =
        render_template(&lyrics("aaa\nbbb\nccc\nddd\neee"), &theme, density).unwrap();
    assert_eq!(five.warnings.len(), 1);
    assert!(five.warnings[0].contains("four-line"));
    assert_eq!(frame.pagination().body_lines, 5);
}

#[test]
fn song_title_ceiling_warns_past_three_rendered_lines() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;
    let song = |title: &str| {
        render_template(
            &content(
                TemplateKind::SongIdentification,
                None,
                title,
                Some("Composer name"),
            ),
            &theme,
            density,
        )
        .unwrap()
    };

    let (_, three) = song("line one\nline two\nline three");
    assert!(three.warnings.is_empty());

    let (frame, four) = song("line one\nline two\nline three\nline four");
    assert_eq!(four.warnings.len(), 1);
    assert!(four.warnings[0].contains("three-line"));
    assert_eq!(frame.body_lines().len(), 4);
    assert_eq!(frame.footer_lines().len(), 1);
}

#[test]
fn celebration_title_ceiling_warns_past_three_rendered_lines() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;
    let celebration = |title: &str| {
        render_template(
            &content(
                TemplateKind::CelebrationTitle,
                None,
                title,
                Some("Localized date"),
            ),
            &theme,
            density,
        )
        .unwrap()
    };

    let (_, three) = celebration("line one\nline two\nline three");
    assert!(three.warnings.is_empty());

    let (frame, four) = celebration("line one\nline two\nline three\nline four");
    assert_eq!(four.warnings.len(), 1);
    assert!(four.warnings[0].contains("three-line"));
    assert_eq!(frame.pagination().body_lines, 4);
}

#[test]
fn headers_are_copied_verbatim_never_derived() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;
    // Distinctive strings no renderer could invent: what goes in is exactly
    // what composes.
    let (response, _) = render_template(
        &content(
            TemplateKind::Response,
            Some("Header: with punctuation! 123"),
            "body",
            None,
        ),
        &theme,
        density,
    )
    .unwrap();
    assert_eq!(
        response.header_lines()[0].text,
        "HEADER: WITH PUNCTUATION! 123"
    );
    let (psalm, _) = render_template(
        &content(
            TemplateKind::Psalm,
            Some("Another header (kept whole)"),
            "body",
            Some("ref"),
        ),
        &theme,
        density,
    )
    .unwrap();
    assert_eq!(psalm.header_lines()[0].text, "ANOTHER HEADER (KEPT WHOLE)");
}

#[test]
fn ordo_black_carries_the_deck_hierarchy() {
    assert_eq!(size(TextRole::Lyrics), 96);
    assert_eq!(line_height_for(size(TextRole::Lyrics)), 111);
    assert_eq!(sizes(TextRole::Response), [160, 140, 120, 104, 96]);
    assert_eq!(sizes(TextRole::Psalm), [160, 140, 120, 104, 96]);
    assert_eq!(size(TextRole::Label), 44);
    assert_eq!(size(TextRole::SongTitle), 112);
    assert_eq!(sizes(TextRole::Citation), [152, 128, 112]);
    assert_eq!(size(TextRole::Title), 116);
    assert_eq!(size(TextRole::Subtitle), 60);
    assert_eq!(size(TextRole::Meta), 50);
    assert_eq!(line_height_for(size(TextRole::Meta)), 58);
    assert_eq!(size(TextRole::GeneralText), 70);
    assert_eq!(line_height_for(size(TextRole::GeneralText)), 81);
    assert_eq!(size(TextRole::ReadingPassage), 88);
    assert_eq!(line_height_for(size(TextRole::ReadingPassage)), 102);

    let (frame, _) = render_template(
        &content(TemplateKind::Response, None, "response text", None),
        &ResolvedTheme::default(),
        TargetDensity::SCALE_100,
    )
    .unwrap();
    assert_eq!(frame.body_lines()[0].height, 184);
    assert_eq!(frame.body_lines()[0].size, sizes(TextRole::Response)[0]);
}

#[test]
fn templates_are_deterministic_and_density_free() {
    let theme = ResolvedTheme::default();
    let cases = [
        lyrics("first line\nsecond line"),
        content(
            TemplateKind::SongIdentification,
            None,
            "Song title",
            Some("Composer"),
        ),
    ];
    for case in &cases {
        let (first, first_diagnostics) =
            render_template(case, &theme, TargetDensity::SCALE_100).unwrap();
        let (second, second_diagnostics) =
            render_template(case, &theme, TargetDensity::SCALE_100).unwrap();
        assert_eq!(first.serialize(), second.serialize());
        assert_eq!(first_diagnostics, second_diagnostics);

        let dense = TargetDensity::from_percent(200).unwrap();
        let (at_dense, dense_diagnostics) = render_template(case, &theme, dense).unwrap();
        assert_eq!(first, at_dense);
        assert_eq!(first.serialize(), at_dense.serialize());
        assert_eq!(first_diagnostics, dense_diagnostics);
    }
}

#[test]
fn template_failures_travel_like_interface_failures() {
    let case = lyrics("body");
    let density = TargetDensity::SCALE_100;
    assert_eq!(
        render_template(
            &case,
            &ResolvedTheme::default().with_safe_insets(119, 80),
            density,
        ),
        Err(RenderError::SafeAreaBelowMinimum {
            requested_x: 119,
            requested_y: 80,
            minimum_x: 120,
            minimum_y: 80,
        })
    );
}

#[test]
fn centered_templates_offset_the_block_from_its_measured_height() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;
    // One-line bodies: an odd leftover leaves top and bottom gaps within one
    // unit, exactly like horizontal centering.
    let cases = [
        lyrics("short line"),
        content(
            TemplateKind::ReadingIdentification,
            None,
            "Proclamation title",
            Some("Reference text"),
        ),
        content(
            TemplateKind::Psalm,
            Some("Authored header"),
            "refrain text",
            Some("Reference text"),
        ),
        content(
            TemplateKind::CelebrationTitle,
            None,
            "Celebration title",
            Some("Localized date"),
        ),
    ];
    for case in &cases {
        let (frame, diagnostics) = render_template(case, &theme, density).unwrap();
        assert!(diagnostics.warnings.is_empty());
        assert_eq!(frame.body_lines().len(), 1);
        let top = frame.header().unwrap_or(frame.body()).y;
        let last = frame.footer().unwrap_or(frame.body());
        let (above, below) = region_gaps(top, last.y + last.height);
        assert!(above > 0, "{kind:?} hugs the top edge", kind = case.kind);
        assert!(
            (above - below).abs() <= 1,
            "{kind:?} is off-center: {above} vs {below}",
            kind = case.kind
        );
    }

    let general = content(
        TemplateKind::GeneralText,
        Some("General header"),
        "General body",
        Some("General footer"),
    );
    let (frame, _) = render_template(&general, &theme, density).unwrap();
    let body = frame.body();
    let line = &frame.body_lines()[0];
    let top_gap = line.y - body.y as i32;
    let bottom_gap = body.y as i32 + body.height as i32 - (line.y + line.height as i32);
    assert!(top_gap > 0 && (top_gap - bottom_gap).abs() <= 1);
}

#[test]
fn top_templates_start_at_the_body_edge() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;
    // ReadingPassage keeps top placement: no vertical offset. Response now
    // centers (see the Response centering test above).
    let case = content(
        TemplateKind::ReadingPassage,
        None,
        "Passage text",
        Some("Reference text"),
    );
    let (frame, diagnostics) = render_template(&case, &theme, density).unwrap();
    assert!(diagnostics.warnings.is_empty());
    assert_eq!(frame.body_lines()[0].y, frame.body().y as i32);
}

#[test]
fn overflowing_centered_body_stays_top_anchored_beside_its_warning() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;
    let body = (1..=20)
        .map(|n| format!("lyric line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    let (frame, diagnostics) = render_template(&lyrics(&body), &theme, density).unwrap();

    assert!(!diagnostics.warnings.is_empty());
    // No room to center: the block stays top-anchored with every line kept.
    assert_eq!(frame.body_lines()[0].y, frame.body().y as i32);
    assert_eq!(frame.body_lines().len(), 20);
}

#[test]
fn omissions_are_structural_not_conventional() {
    // Reading templates take a resolved title and reference only: no reading
    // number can be named, and no theme picture can arrive as foreground
    // content, because neither is expressible in the template input. The scan
    // below keeps it that way.
    const FORBIDDEN: &[&str] = &[
        "First Reading",
        "Second Reading",
        "Gospel",
        "ThemeImage",
        "theme_image",
        "background_image",
    ];
    let mut checked = 0;
    visit(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut checked,
    );
    assert!(checked > 0, "expected rendering sources to scan");

    fn visit(directory: &std::path::Path, checked: &mut usize) {
        for entry in std::fs::read_dir(directory).expect("rendering src must be readable") {
            let path = entry.expect("readable entry").path();
            if path.is_dir() {
                visit(&path, checked);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                *checked += 1;
                let source = std::fs::read_to_string(&path).expect("readable source");
                for token in FORBIDDEN {
                    assert!(
                        !source.contains(token),
                        "{} expresses {token:?}",
                        path.display()
                    );
                }
            }
        }
    }
}

#[test]
fn general_image_carries_the_foreground_element_with_contained_bounds() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;
    // Body zone: full width under one label line (51) and over one meta
    // caption line (58).
    let body = rendering::Rect {
        x: 120,
        y: 131,
        width: 1680,
        height: 811,
    };
    let (frame, diagnostics) =
        render_template(&image_content("asset-1", 800, 600), &theme, density)
            .expect("resolved image must compose");
    assert!(diagnostics.warnings.is_empty());
    assert_eq!(frame.body(), body);
    // 800x600 in 1680x811 fits by height: 1081x811, centered horizontally.
    let placed = frame.image().expect("frame carries the foreground element");
    assert_eq!(placed.id, "asset-1");
    assert_eq!(
        placed.bounds,
        rendering::Rect {
            x: 419,
            y: 131,
            width: 1081,
            height: 811,
        }
    );
    assert!(
        frame
            .serialize()
            .contains("\nimage id=asset-1 419 131 1081 811\n"),
        "serialization pins the identity and bounds"
    );
    // Same content twice: byte-identical, density-free.
    let (second, _) =
        render_template(&image_content("asset-1", 800, 600), &theme, density).unwrap();
    assert_eq!(frame.serialize(), second.serialize());
    let dense = TargetDensity::from_percent(200).unwrap();
    let (at_dense, _) =
        render_template(&image_content("asset-1", 800, 600), &theme, dense).unwrap();
    assert_eq!(frame, at_dense);
}

#[test]
fn general_image_contains_tall_assets_by_width() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;
    // 600x800 in 1680x811 fits by height: 608x811, centered horizontally.
    let (frame, _) = render_template(&image_content("asset-2", 600, 800), &theme, density).unwrap();
    let placed = frame.image().expect("frame carries the foreground element");
    assert_eq!(
        placed.bounds,
        rendering::Rect {
            x: 656,
            y: 131,
            width: 608,
            height: 811,
        }
    );
}

#[test]
fn general_image_without_an_asset_fails_structurally() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;
    assert_eq!(
        render_template(
            &content(
                TemplateKind::GeneralImage,
                Some("Image header"),
                "",
                Some("Image caption"),
            ),
            &theme,
            density,
        ),
        Err(RenderError::MissingForegroundImage)
    );
}

#[test]
fn foreground_images_without_extent_fail_structurally() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;
    for (natural_width, natural_height) in [(0, 600), (800, 0), (0, 0)] {
        assert_eq!(
            render_template(
                &image_content("asset-3", natural_width, natural_height),
                &theme,
                density,
            ),
            Err(RenderError::InvalidImageDimensions {
                natural_width,
                natural_height,
            })
        );
    }
}

#[test]
fn foreground_images_outside_general_image_stay_out_of_the_frame() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;
    let mut case = lyrics("short line");
    case.image = Some(ForegroundImage {
        id: "stray".to_owned(),
        natural_width: 800,
        natural_height: 600,
    });
    let (frame, _) = render_template(&case, &theme, density).unwrap();
    assert_eq!(frame.image(), None);
    assert!(frame.serialize().contains("\nimage-absent\n"));
}

#[test]
fn five_line_lyric_body_stays_at_the_preferred_size_with_a_warning() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;
    let (frame, diagnostics) =
        render_template(&lyrics("aaa\nbbb\nccc\nddd\neee"), &theme, density).unwrap();
    assert!(
        frame.body_lines().iter().all(|line| line.size == 96),
        "a five-line body stays at 96"
    );
    assert_eq!(frame.body_lines().len(), 5);
    assert!(
        diagnostics
            .warnings
            .iter()
            .any(|warning| warning.contains("four-line")),
        "the line ceiling still warns at 96"
    );
}

#[test]
fn long_lyric_phrase_steps_down_to_four_lines_without_a_ceiling_warning() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;
    let body = "song ".repeat(30);
    let (frame, diagnostics) = render_template(&lyrics(body.trim_end()), &theme, density).unwrap();
    assert!(frame.body_lines().iter().all(|line| line.size == 80));
    assert_eq!(frame.body_lines().len(), 4);
    assert!(
        diagnostics.warnings.is_empty(),
        "a fitting smaller rung has no ceiling warning: {:?}",
        diagnostics.warnings
    );
}

#[test]
fn unbreakable_lyric_word_that_fits_at_seventy_two_renders_at_seventy_two() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;
    let word = "W".repeat(24);
    let (frame, diagnostics) = render_template(&lyrics(&word), &theme, density).unwrap();
    assert!(frame.body_lines().iter().all(|line| line.size == 72));
    assert_eq!(frame.body_lines().len(), 1);
    assert_eq!(frame.body_lines()[0].text, word);
    assert!(diagnostics.warnings.is_empty());
}

#[test]
fn unbreakable_lyric_word_that_never_fits_stays_at_the_preferred_size() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;
    let word = "W".repeat(60);
    let (frame, _) = render_template(&lyrics(&word), &theme, density).unwrap();
    assert!(frame.body_lines().iter().all(|line| line.size == 96));
    assert_eq!(frame.body_lines().len(), 4);
}

#[test]
fn blank_line_in_a_lyric_body_keeps_the_preferred_size() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;
    let phrase = "song ".repeat(16);
    let phrase = phrase.trim_end();
    let body = format!("{phrase}\n\n{phrase}");
    let (frame, diagnostics) = render_template(&lyrics(&body), &theme, density).unwrap();
    assert!(frame.body_lines().iter().all(|line| line.size == 96));
    assert_eq!(frame.body_lines().len(), 6);
    assert!(frame.pagination().hard_split);
    assert!(
        diagnostics
            .warnings
            .iter()
            .any(|warning| warning.contains("four-line"))
    );
}

#[test]
fn psalm_and_response_bodies_step_down_the_ladder_as_content_grows() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;
    let long = "a long refrain that keeps going and going\n".repeat(5);
    for (kind, ladder, expected_weight) in [
        (
            TemplateKind::Response,
            sizes(TextRole::Response),
            SAID_WEIGHT,
        ),
        (TemplateKind::Psalm, sizes(TextRole::Psalm), SAID_WEIGHT),
    ] {
        let sized = |body: &str| {
            let (frame, _) =
                render_template(&content(kind, None, body, None), &theme, density).unwrap();
            let line = &frame.body_lines()[0];
            (line.size, line.weight)
        };
        assert_eq!(sized("Short"), (ladder[0], expected_weight));
        let (size, weight) = sized(long.trim_end());
        assert!(
            size < ladder[0] && ladder.contains(&size),
            "{kind:?}: {size}"
        );
        assert_eq!(weight, expected_weight);
    }
}

#[test]
fn response_and_psalm_ladders_skip_a_size_that_cuts_a_word() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;
    let cases = [
        (TemplateKind::Response, "W".repeat(12), 140),
        (TemplateKind::Psalm, "W".repeat(14), 120),
    ];
    for (kind, word, expected) in cases {
        let (frame, diagnostics) =
            render_template(&content(kind, None, &word, None), &theme, density).unwrap();
        assert!(
            frame.body_lines().iter().all(|line| line.size == expected),
            "{kind:?} must skip the rung that cuts the word: {:?}",
            frame
                .body_lines()
                .iter()
                .map(|line| line.size)
                .collect::<Vec<_>>()
        );
        assert_eq!(frame.body_lines().len(), 1, "{kind:?} keeps one whole line");
        assert_eq!(frame.body_lines()[0].text, word, "{kind:?} keeps the word");
        assert!(diagnostics.warnings.is_empty(), "{kind:?} warnings");
    }

    // When every rung cuts the word, the smallest rung stands and the cut is
    // reported.
    for (kind, role) in [
        (TemplateKind::Response, TextRole::Response),
        (TemplateKind::Psalm, TextRole::Psalm),
    ] {
        let word = "W".repeat(22);
        let (frame, diagnostics) =
            render_template(&content(kind, None, &word, None), &theme, density).unwrap();
        let floor = sizes(role)[sizes(role).len() - 1];
        assert!(
            frame.body_lines().iter().all(|line| line.size == floor),
            "{kind:?} falls back to the floor: {:?}",
            frame
                .body_lines()
                .iter()
                .map(|line| line.size)
                .collect::<Vec<_>>()
        );
        assert_eq!(diagnostics.findings, overflow(role), "{kind:?}");
    }

    // When no rung fits the zone, keep the floor.
    for (kind, floor) in [
        (
            TemplateKind::Response,
            sizes(TextRole::Response)[sizes(TextRole::Response).len() - 1],
        ),
        (
            TemplateKind::Psalm,
            sizes(TextRole::Psalm)[sizes(TextRole::Psalm).len() - 1],
        ),
    ] {
        let word = "W".repeat(200);
        let (frame, _) =
            render_template(&content(kind, None, &word, None), &theme, density).unwrap();
        assert!(
            frame.body_lines().iter().all(|line| line.size == floor),
            "{kind:?} falls back to the floor: {:?}",
            frame
                .body_lines()
                .iter()
                .map(|line| line.size)
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn lyric_ladder_floors_at_the_domain_minimum() {
    assert_eq!(sizes(TextRole::Lyrics), [96, 88, 80, 72, 64]);
    assert_eq!(sizes(TextRole::Lyrics)[0], size(TextRole::Lyrics));
    assert_eq!(
        sizes(TextRole::Lyrics)[sizes(TextRole::Lyrics).len() - 1],
        domain::pagination::MINIMUM_SIZE
    );
}

#[test]
fn canonical_metrics_uses_each_kind_ladder_and_theme_insets() {
    let theme = ResolvedTheme::default().with_safe_insets(140, 90);
    let cases = [
        (SlideKind::Lyrics, sizes(TextRole::Lyrics).to_vec()),
        (SlideKind::Response, sizes(TextRole::Response).to_vec()),
        (SlideKind::Psalm, sizes(TextRole::Psalm).to_vec()),
        (
            SlideKind::ReadingPassage,
            vec![size(TextRole::ReadingPassage)],
        ),
        (SlideKind::GeneralText, vec![size(TextRole::GeneralText)]),
    ];
    for (kind, expected) in cases {
        let metrics = canonical_metrics(kind, &theme).expect("theme is valid");
        assert_eq!(metrics.safe_inset_x(), 140, "kind {kind:?}");
        assert_eq!(metrics.safe_inset_y(), 90, "kind {kind:?}");
        assert_eq!(metrics.sizes(), expected.as_slice(), "kind {kind:?}");
    }

    let invalid = ResolvedTheme::default().with_safe_insets(119, 80);
    let error = canonical_metrics(SlideKind::Lyrics, &invalid).expect_err("below the minimum");
    assert!(!error.to_string().is_empty());
}

#[test]
fn canonical_measure_uses_the_requested_size_exactly() {
    let theme = ResolvedTheme::default();
    let metrics = canonical_metrics(SlideKind::Lyrics, &theme).expect("valid metrics");
    let measure = |size: u32| {
        let request = MeasureRequest {
            kind: SlideKind::Lyrics,
            header: Some("Section label"),
            footer: None,
            metrics: &metrics,
            body: "short line",
            size,
        };
        CanonicalMeasure::new(&theme)
            .measure(&request)
            .expect("measurable")
    };
    let at_preferred = measure(96);
    let at_seventy_two = measure(72);
    assert_eq!(at_preferred.lines, 1);
    assert_eq!(at_preferred.content_height, line_height_for(96));
    // The 800 unit region less the 51 unit label and its gap.
    assert_eq!(at_preferred.available_height, 721);
    assert_eq!(at_seventy_two.lines, 1);
    assert_eq!(at_seventy_two.content_height, line_height_for(72));
    assert_eq!(at_seventy_two.available_height, 721);
}

#[test]
fn canonical_measure_reports_the_first_broken_word_across_repetitions_and_three_pieces() {
    let theme = ResolvedTheme::default();
    let metrics = canonical_metrics(SlideKind::Lyrics, &theme).expect("valid metrics");
    let measure = |body: &str| {
        let request = MeasureRequest {
            kind: SlideKind::Lyrics,
            header: None,
            footer: None,
            metrics: &metrics,
            body,
            size: 96,
        };
        CanonicalMeasure::new(&theme)
            .measure(&request)
            .expect("measurable")
    };

    let repeated_word = "W".repeat(26);
    let repeated = format!("keep keep {repeated_word}");
    assert_eq!(measure(&repeated).broken_word, Some(repeated_word.clone()));

    let three_pieces = "W".repeat(44);
    let measured = measure(&format!("keep {three_pieces}"));
    assert_eq!(measured.lines, 4);
    assert_eq!(measured.broken_word, Some(three_pieces));

    let two_cut = format!("{} {}", "W".repeat(44), "M".repeat(60));
    assert_eq!(measure(&two_cut).broken_word, Some("W".repeat(44)));
}

#[test]
fn canonical_measure_reports_broken_words_in_header_and_footer_with_body_first() {
    let theme = ResolvedTheme::default();
    let metrics = canonical_metrics(SlideKind::Psalm, &theme).expect("valid metrics");
    let body_word = "B".repeat(80);
    let header_word = "H".repeat(80);
    let footer_word = "F".repeat(80);
    let measure = |body: &str, header: Option<&str>, footer: Option<&str>| {
        CanonicalMeasure::new(&theme)
            .measure(&MeasureRequest {
                kind: SlideKind::Psalm,
                header,
                footer,
                metrics: &metrics,
                body,
                size: 96,
            })
            .expect("measurable")
    };
    assert_eq!(
        measure(&body_word, Some(&header_word), Some(&footer_word)).broken_word,
        Some(body_word.clone())
    );
    assert_eq!(
        measure("short body", Some(&header_word), Some(&footer_word)).broken_word,
        Some(header_word.clone())
    );
    assert_eq!(
        measure("short body", Some("Header"), Some(&footer_word)).broken_word,
        Some(footer_word.clone())
    );
    assert_eq!(
        measure("short body", Some("Header"), Some("Footer")).broken_word,
        None
    );
}

#[test]
fn canonical_measure_converts_render_errors_to_measure_errors() {
    let theme = ResolvedTheme::default();
    let metrics = canonical_metrics(SlideKind::Psalm, &theme).expect("valid metrics");
    let header = (0..20)
        .map(|index| format!("header line {index}"))
        .collect::<Vec<_>>()
        .join("\n");
    let request = MeasureRequest {
        kind: SlideKind::Psalm,
        header: Some(&header),
        footer: None,
        metrics: &metrics,
        body: "refrain",
        size: sizes(TextRole::Psalm)[0],
    };
    let error = CanonicalMeasure::new(&theme)
        .measure(&request)
        .expect_err("zones overflow the safe area");
    let expected = RenderError::ZonesExceedSafeArea {
        header_height: 20 * line_height_for(size(TextRole::Label)),
        footer_height: 0,
        safe_height: 800,
    };
    assert_eq!(error, MeasureError(expected.to_string()));
}

#[test]
fn check_with_canonical_measure_reports_broken_word_for_unfittable_lyric() {
    let theme = ResolvedTheme::default();
    let metrics = canonical_metrics(SlideKind::Lyrics, &theme).expect("valid metrics");
    let word = "W".repeat(60);
    let input = PaginationInput {
        kind: SlideKind::Lyrics,
        text: &word,
        header: Some("Section label"),
        footer: None,
        metrics: &metrics,
    };
    let checked = check(&input, &CanonicalMeasure::new(&theme));
    assert_eq!(checked.slides.len(), 1);
    match &checked.slides[0].fit {
        SlideFit::DoesNotFit(problems) => assert!(
            problems.iter().any(
                |problem| matches!(problem, FitProblem::BrokenWord { word: broken } if broken == &word)
            ),
            "expected BrokenWord in {problems:?}"
        ),
        other => panic!("expected a non-fitting slide, got {other:?}"),
    }
}

#[test]
fn canonical_measure_and_render_template_agree_when_a_line_exceeds_the_safe_width() {
    let theme = ResolvedTheme::default().with_safe_insets(930, 80);
    let metrics = canonical_metrics(SlideKind::Lyrics, &theme).expect("valid metrics");
    let input = PaginationInput {
        kind: SlideKind::Lyrics,
        text: "W",
        header: None,
        footer: None,
        metrics: &metrics,
    };
    let checked = check(&input, &CanonicalMeasure::new(&theme));
    let proposed = propose(&input, &CanonicalMeasure::new(&theme));
    assert_eq!(checked.slides.len(), 1);
    assert_eq!(proposed.slides.len(), 1);
    let (frame, _) = render_template(
        &content(TemplateKind::Lyrics, None, "W", None),
        &theme,
        TargetDensity::SCALE_100,
    )
    .expect("W composes");
    let domain_fits = matches!(checked.slides[0].fit, SlideFit::Fits { .. });
    let rendered_fits = frame.pagination().fit == Fit::Fits;
    assert_eq!(
        domain_fits,
        rendered_fits,
        "domain {:?} vs rendered {:?}",
        checked.slides[0].fit,
        frame.pagination().fit
    );
    assert_eq!(
        domain_fits,
        matches!(proposed.slides[0].fit, SlideFit::Fits { .. })
    );
    match checked.slides[0].fit {
        SlideFit::Fits { size } => {
            assert!(!frame.body_lines().is_empty());
            for line in frame.body_lines() {
                assert_eq!(line.size, size);
            }
        }
        SlideFit::DoesNotFit(ref problems) => {
            assert_eq!(frame.pagination().fit, Fit::Overflows);
            assert!(
                problems.iter().any(|problem| matches!(
                    problem,
                    FitProblem::ExceedsSafeArea {
                        axis: Axis::Width,
                        ..
                    }
                )),
                "expected a width overflow, got {problems:?}"
            );
        }
    }
}

#[test]
fn proposal_output_renders_at_the_size_the_proposal_named() {
    let theme = ResolvedTheme::default();
    let density = TargetDensity::SCALE_100;
    let metrics = canonical_metrics(SlideKind::Lyrics, &theme).expect("valid metrics");
    let short = "short line".to_owned();
    let at_seventy_two = "W".repeat(24);
    let at_sixty_four = "W".repeat(26);
    let text = format!("{short}\n\n{at_seventy_two}\n\n{at_sixty_four}");
    let input = PaginationInput {
        kind: SlideKind::Lyrics,
        text: &text,
        header: Some("Section label"),
        footer: None,
        metrics: &metrics,
    };
    let pagination = propose(&input, &CanonicalMeasure::new(&theme));
    assert_eq!(pagination.slides.len(), 3);
    let declared: Vec<u32> = pagination
        .slides
        .iter()
        .map(|slide| match slide.fit {
            SlideFit::Fits { size } => size,
            ref other => panic!("expected a fitting slide, got {other:?}"),
        })
        .collect();
    assert_eq!(declared, vec![96, 72, 64]);
    for (slide, size) in pagination.slides.iter().zip(declared) {
        let body = slide_body(&text, &slide.source);
        let (frame, _) = render_template(&lyrics(&body), &theme, density).unwrap();
        assert!(!frame.body_lines().is_empty());
        for line in frame.body_lines() {
            assert_eq!(line.size, size, "body {body:?}");
        }
    }
}

/// T3.2: overflow reaches the operator as a finding naming the role.
fn overflow_findings(content: &TemplateContent, theme: &ResolvedTheme) -> Vec<ThemeFinding> {
    render_template(content, theme, TargetDensity::SCALE_100)
        .expect("the slide composes")
        .1
        .findings
}

/// A safe area ten pixels wide, narrower than any one letter.
fn narrow() -> ResolvedTheme {
    ResolvedTheme::default().with_safe_insets(955, 80)
}

fn overflow(role: TextRole) -> Vec<ThemeFinding> {
    vec![ThemeFinding::Overflow { role }]
}

#[test]
fn a_body_taller_than_its_zone_names_the_body_role() {
    let body = ["Amen"; 30].join("\n");
    let slide = content(TemplateKind::Response, None, &body, None);
    assert_eq!(
        overflow_findings(&slide, &ResolvedTheme::default()),
        overflow(TextRole::Response)
    );
}

#[test]
fn a_line_too_wide_names_the_role_of_its_zone_once() {
    for (kind, header, body, footer, roles) in [
        (
            TemplateKind::Response,
            None,
            "W",
            None,
            &[TextRole::Response][..],
        ),
        (
            TemplateKind::Lyrics,
            Some("W"),
            "",
            None,
            &[TextRole::Label],
        ),
        (
            TemplateKind::GeneralText,
            None,
            "",
            Some("W"),
            &[TextRole::Meta],
        ),
        (
            TemplateKind::GeneralText,
            Some("W"),
            "",
            Some("W"),
            &[TextRole::Label, TextRole::Meta],
        ),
        (
            TemplateKind::CelebrationTitle,
            Some("W"),
            "",
            None,
            &[TextRole::Label],
        ),
        (
            TemplateKind::SongIdentification,
            None,
            "W",
            None,
            &[TextRole::SongTitle],
        ),
    ] {
        let slide = content(kind, header, body, footer);
        let expected: Vec<ThemeFinding> = roles.iter().flat_map(|&role| overflow(role)).collect();
        assert_eq!(
            overflow_findings(&slide, &narrow()),
            expected,
            "{kind:?} {header:?} {body:?} {footer:?}"
        );
    }
}

#[test]
fn a_line_ceiling_names_the_body_role() {
    for (kind, lines, role) in [
        (TemplateKind::Lyrics, 5, TextRole::Lyrics),
        (TemplateKind::CelebrationTitle, 4, TextRole::Title),
        (TemplateKind::SongIdentification, 4, TextRole::SongTitle),
    ] {
        let slide = content(kind, None, &vec!["Amen"; lines].join("\n"), None);
        assert_eq!(
            overflow_findings(&slide, &ResolvedTheme::default()),
            overflow(role),
            "{kind:?}"
        );
    }
}

#[test]
fn an_image_slide_whose_text_takes_the_whole_safe_area_is_refused() {
    // Equal counts of label and caption lines fill this safe area exactly.
    let pair = line_height_for(size(TextRole::Label)) + line_height_for(size(TextRole::Meta));
    let half = 8;
    let theme = ResolvedTheme::default().with_safe_insets(120, (1080 - half * pair) / 2);
    let text = vec!["Amen"; half as usize].join("\n");
    let mut slide = image_content("foreground", 1600, 900);
    slide.header = Some(text.clone());
    slide.footer = Some(text);
    assert_eq!(
        render_template(&slide, &theme, TargetDensity::SCALE_100),
        Err(RenderError::NoRoomForImage {
            body_width: 1680,
            body_height: 0,
        })
    );
}

#[test]
fn an_image_too_narrow_to_cover_a_pixel_is_refused_on_the_live_path_too() {
    let slide = image_content("foreground", 1, 100_000);
    assert!(matches!(
        rendering::compose(&slide),
        Err(rendering::UnavailableReason::Render(
            RenderError::NoRoomForImage { .. }
        ))
    ));
}

#[test]
fn metrics_with_another_ladder_than_the_theme_are_refused() {
    let theme = ResolvedTheme::default();
    let other = domain::pagination::ThemeMetrics::new(120, 80, vec![64]).expect("valid metrics");
    let request = MeasureRequest {
        kind: SlideKind::Lyrics,
        header: None,
        footer: None,
        metrics: &other,
        body: "short line",
        size: 64,
    };
    assert_eq!(
        CanonicalMeasure::new(&theme).measure(&request),
        Err(MeasureError(
            "the metrics' size ladder is not the Theme's".to_owned()
        ))
    );
}

const LONG_REFERENCE: &str = "Isaias 52:13-53:12; Hebreohanon 4:14-16, 5:7-9; Juan 18:1-19:42";

fn identification(header: Option<&str>, reference: &str) -> TemplateContent {
    content(
        TemplateKind::ReadingIdentification,
        header,
        "Basahon gikan sa Basahon ni Propeta Isaias",
        Some(reference),
    )
}

/// The reference's words as drawn, in order.
fn drawn_reference(frame: &rendering::Frame) -> String {
    frame
        .footer_lines()
        .iter()
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn a_reference_too_tall_at_the_largest_size_takes_a_smaller_one() {
    let narrow_band = ResolvedTheme::default().with_safe_insets(120, 270);
    let five_lines = [LONG_REFERENCE; 2].join(" ");
    for (theme, header, reference) in [
        (&narrow_band, Some("Unang Pagbasa"), LONG_REFERENCE),
        (&ResolvedTheme::default(), None, five_lines.as_str()),
    ] {
        let slide = identification(header, reference);
        let (frame, diagnostics) = render_template(&slide, theme, TargetDensity::SCALE_100)
            .expect("a smaller size is tried");
        assert!(frame.footer_lines()[0].size < size(TextRole::Citation));
        assert_eq!(drawn_reference(&frame), reference);
        assert!(
            !diagnostics.findings.contains(&ThemeFinding::Overflow {
                role: TextRole::Citation
            }),
            "{:?}",
            diagnostics.findings
        );
    }
}

#[test]
fn a_reference_too_tall_at_every_size_still_draws_and_is_reported() {
    let reference = [LONG_REFERENCE; 8].join(" ");
    let slide = identification(Some("Unang Pagbasa"), &reference);
    let (frame, diagnostics) =
        render_template(&slide, &ResolvedTheme::default(), TargetDensity::SCALE_100)
            .expect("one long reference never refuses the slide");
    let smallest = sizes(TextRole::Citation)[sizes(TextRole::Citation).len() - 1];
    assert!(
        frame
            .footer_lines()
            .iter()
            .all(|line| line.size == smallest)
    );
    assert_eq!(drawn_reference(&frame), reference);
    assert_eq!(frame.pagination().fit, Fit::Overflows);
    assert!(diagnostics.findings.contains(&ThemeFinding::Overflow {
        role: TextRole::Citation
    }));
    // Nothing overlaps: the parts keep their reading order.
    let source = frame.body_lines().last().expect("the source");
    assert!(frame.footer_lines()[0].y >= source.y + source.height as i32);
}

#[test]
fn a_word_cut_in_two_is_reported_for_its_zone() {
    let long_reference = "R".repeat(80);
    let cases = [
        (
            content(
                TemplateKind::CelebrationTitle,
                None,
                "Pagpapanibagong-buhay",
                None,
            ),
            TextRole::Title,
        ),
        (
            content(TemplateKind::Response, None, &"W".repeat(22), None),
            TextRole::Response,
        ),
        (
            content(TemplateKind::Psalm, None, "Amen", Some(&long_reference)),
            TextRole::Meta,
        ),
        (
            content(TemplateKind::Lyrics, None, &"W".repeat(60), None),
            TextRole::Lyrics,
        ),
        (
            content(
                TemplateKind::SongIdentification,
                None,
                &"W".repeat(30),
                None,
            ),
            TextRole::SongTitle,
        ),
        (
            content(TemplateKind::Lyrics, Some(&"W".repeat(80)), "Amen", None),
            TextRole::Label,
        ),
    ];
    for (slide, role) in cases {
        assert_eq!(
            overflow_findings(&slide, &ResolvedTheme::default()),
            overflow(role),
            "{slide:?}"
        );
    }
}

#[test]
fn lyrics_that_fit_at_no_size_take_the_largest_that_stays_on_the_canvas() {
    let ten = ["Amen"; 10].join("\n");
    let split = format!("{}\n\n{}", ["Amen"; 5].join("\n"), ["Amen"; 5].join("\n"));
    for body in [ten, split] {
        let slide = content(TemplateKind::Lyrics, None, &body, None);
        let (frame, diagnostics) =
            render_template(&slide, &ResolvedTheme::default(), TargetDensity::SCALE_100).unwrap();
        assert!(
            frame.body_lines().iter().all(|line| line.size == 64),
            "{body:?}"
        );
        assert!(frame.pagination().body_content_height <= frame.pagination().body_available_height);
        assert_eq!(diagnostics.findings, overflow(TextRole::Lyrics));
        assert!(
            !diagnostics
                .warnings
                .iter()
                .any(|warning| warning.contains("needs")),
            "the diagnostics describe the drawn size: {:?}",
            diagnostics.warnings
        );
    }
}

#[test]
fn characters_no_bundled_face_has_are_named() {
    let theme = ResolvedTheme::default();
    let missing = |characters: &str| ThemeFinding::MissingCharacters {
        characters: characters.to_owned(),
    };
    for (slide, expected) in [
        (lyrics("\u{271D} Amen \u{4E2D}\u{271D}"), "\u{271D}\u{4E2D}"),
        (
            content(TemplateKind::Response, Some("\u{271D}"), "Amen", None),
            "\u{271D}",
        ),
    ] {
        assert_eq!(
            overflow_findings(&slide, &theme),
            vec![missing(expected)],
            "{slide:?}"
        );
    }
    assert!(overflow_findings(&lyrics("Dayegon \u{3B1} e\u{301}"), &theme).is_empty());
}
