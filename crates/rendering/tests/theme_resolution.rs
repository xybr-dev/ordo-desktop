//! T3.2a: a resolved Theme decides typography, layout, and safe area on the
//! canonical path, and pagination agrees with the drawn frame.

use std::collections::HashMap;

use domain::identity::{EntityId, RevisionId, ThemeId};
use domain::pagination::{
    MeasureRequest, PaginationInput, SlideFit, SlideKind, SlideMeasure, ThemeMetrics, check,
};
use domain::themes::{
    Alignment, Layout, Lettering, LineSpacing, MAXIMUM_META_SIZE, MAXIMUM_SONG_TITLE_SIZE,
    RoleStyle, RoleStyles, SafeArea, TextRole, Theme, ThemeSettings, VerticalPlacement, ordo_black,
};
use rendering::{
    CanonicalMeasure, Fit, ForegroundImage, Frame, InstalledFaces, NoBackgrounds, REGULAR_WEIGHT,
    ResolvedTheme, ShapedLine, TargetDensity, TemplateContent, TemplateKind, canonical_metrics,
    rasterize, render_template, resolve_theme,
};

const KINDS: [TemplateKind; 10] = [
    TemplateKind::Lyrics,
    TemplateKind::Response,
    TemplateKind::ReadingIdentification,
    TemplateKind::ReadingPassage,
    TemplateKind::Psalm,
    TemplateKind::SongIdentification,
    TemplateKind::CelebrationTitle,
    TemplateKind::GeneralText,
    TemplateKind::GeneralImage,
    TemplateKind::Black,
];

/// Everything of Ordo Black a test may change.
struct Draft {
    roles: RoleStyles,
    layout: Layout,
    safe_area: SafeArea,
}

fn themed(change: impl FnOnce(&mut Draft)) -> ResolvedTheme {
    let black = ordo_black();
    let settings = black.settings();
    let style = |role| settings.style(role).clone();
    let mut draft = Draft {
        roles: RoleStyles {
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
        },
        layout: settings.layout(),
        safe_area: settings.safe_area(),
    };
    change(&mut draft);
    let settings = ThemeSettings::new(
        draft.roles,
        settings.colors(),
        settings.background().clone(),
        draft.layout,
        draft.safe_area,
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

fn style(sizes: &[u32], weight: u16, spacing: LineSpacing) -> RoleStyle {
    let lettering = Lettering {
        spacing,
        ..Lettering::atkinson(weight)
    };
    RoleStyle::new(sizes.to_vec(), lettering).expect("valid style")
}

fn set_role(roles: &mut RoleStyles, role: TextRole, value: RoleStyle) {
    let slot = match role {
        TextRole::Lyrics => &mut roles.lyrics,
        TextRole::Response => &mut roles.response,
        TextRole::Psalm => &mut roles.psalm,
        TextRole::ReadingPassage => &mut roles.reading_passage,
        TextRole::GeneralText => &mut roles.general_text,
        TextRole::Title => &mut roles.title,
        TextRole::SongTitle => &mut roles.song_title,
        TextRole::Subtitle => &mut roles.subtitle,
        TextRole::Meta => &mut roles.meta,
        TextRole::Label => &mut roles.label,
        TextRole::Citation => &mut roles.citation,
    };
    *slot = value;
}

/// One short slide of `kind` with every zone it can show.
fn sample(kind: TemplateKind) -> TemplateContent {
    TemplateContent {
        kind,
        header: Some("Label".to_owned()),
        body: "Amahan namo".to_owned(),
        footer: Some("Reference".to_owned()),
        image: Some(ForegroundImage {
            id: "picture".to_owned(),
            natural_width: 1600,
            natural_height: 900,
        }),
    }
}

fn draw(content: &TemplateContent, theme: &ResolvedTheme) -> Frame {
    render_template(content, theme, TargetDensity::SCALE_100)
        .expect("the slide composes")
        .0
}

fn lines(frame: &Frame) -> impl Iterator<Item = &ShapedLine> {
    frame
        .header_lines()
        .iter()
        .chain(frame.body_lines())
        .chain(frame.footer_lines())
}

#[test]
fn the_default_theme_is_the_approved_ordo_black_look() {
    let theme = ResolvedTheme::default();
    assert_eq!(
        resolve_theme(&ordo_black(), &NoBackgrounds, &InstalledFaces::default()).theme,
        theme
    );
    assert_eq!((theme.safe_inset_x(), theme.safe_inset_y()), (120, 80));
    for (kind, ladder) in [
        (SlideKind::Lyrics, vec![96, 88, 80, 72, 64]),
        (SlideKind::Response, vec![160, 140, 120, 104, 96]),
        (SlideKind::Psalm, vec![160, 140, 120, 104, 96]),
        (SlideKind::ReadingPassage, vec![88]),
        (SlideKind::GeneralText, vec![70]),
    ] {
        let metrics = canonical_metrics(kind, &theme).expect("valid metrics");
        assert_eq!(metrics.sizes(), ladder, "{kind:?}");
    }
    use TemplateKind as K;
    // Size, weight, and line advance of the first header, body, and footer line.
    let label = Some((44, 700, 51));
    let meta = Some((50, 700, 58));
    let said = Some((160, 800, 184));
    for (kind, header, body, footer) in [
        (K::Lyrics, label, Some((96, 800, 111)), None),
        (K::Response, label, said, None),
        (K::Psalm, label, said, meta),
        (
            K::ReadingIdentification,
            label,
            Some((60, 700, 69)),
            Some((152, 700, 175)),
        ),
        (K::ReadingPassage, None, Some((88, 400, 102)), meta),
        (K::GeneralText, label, Some((70, 400, 81)), meta),
        (K::SongIdentification, label, Some((112, 700, 129)), meta),
        (K::CelebrationTitle, label, Some((116, 700, 134)), meta),
    ] {
        let frame = draw(&sample(kind), &theme);
        let first = |lines: &[ShapedLine]| {
            lines
                .first()
                .map(|line| (line.size, line.weight, line.height))
        };
        assert_eq!(first(frame.header_lines()), header, "{kind:?}");
        assert_eq!(first(frame.body_lines()), body, "{kind:?}");
        assert_eq!(first(frame.footer_lines()), footer, "{kind:?}");
    }
}

#[test]
fn a_role_style_reaches_only_the_kinds_that_use_the_role() {
    use TemplateKind as K;
    // Every sample has a label and a reference.
    let users: [(TextRole, &[TemplateKind]); 11] = [
        (TextRole::Lyrics, &[K::Lyrics]),
        (TextRole::Response, &[K::Response]),
        (TextRole::Psalm, &[K::Psalm]),
        (TextRole::ReadingPassage, &[K::ReadingPassage]),
        (TextRole::GeneralText, &[K::GeneralText]),
        (TextRole::Title, &[K::CelebrationTitle]),
        (TextRole::SongTitle, &[K::SongIdentification]),
        (TextRole::Subtitle, &[K::ReadingIdentification]),
        (TextRole::Citation, &[K::ReadingIdentification]),
        (
            TextRole::Meta,
            &[
                K::ReadingPassage,
                K::Psalm,
                K::SongIdentification,
                K::CelebrationTitle,
                K::GeneralText,
                K::GeneralImage,
            ],
        ),
        (
            TextRole::Label,
            &[
                K::Lyrics,
                K::Response,
                K::Psalm,
                K::ReadingIdentification,
                K::SongIdentification,
                K::CelebrationTitle,
                K::GeneralText,
                K::GeneralImage,
            ],
        ),
    ];
    for (role, kinds) in users {
        let theme = themed(|draft| {
            set_role(
                &mut draft.roles,
                role,
                style(&[77], 200, LineSpacing::Normal),
            );
        });
        for kind in KINDS {
            let frame = draw(&sample(kind), &theme);
            if kinds.contains(&kind) {
                assert!(
                    lines(&frame).any(|line| line.size == 77 && line.weight == 200),
                    "{role:?} must reach {kind:?}"
                );
            } else {
                assert_eq!(
                    frame,
                    draw(&sample(kind), &ResolvedTheme::default()),
                    "{role:?} must not change {kind:?}"
                );
            }
        }
    }
}

#[test]
fn label_and_meta_weights_change_the_shaped_width_of_headers_and_footers() {
    let weighted = |weight| {
        themed(|draft| {
            draft.roles.label = style(&[50], weight, LineSpacing::Normal);
            draft.roles.meta = style(&[50], weight, LineSpacing::Normal);
        })
    };
    let heavy = weighted(800);
    let content = sample(TemplateKind::Psalm);
    let regular = draw(&content, &weighted(REGULAR_WEIGHT));
    let bold = draw(&content, &heavy);
    assert_eq!(regular.header_lines()[0].weight, REGULAR_WEIGHT);
    assert!(bold.header_lines()[0].width > regular.header_lines()[0].width);
    assert!(bold.footer_lines()[0].width > regular.footer_lines()[0].width);
}

#[test]
fn title_song_title_subtitle_and_meta_use_only_their_first_size() {
    let theme = themed(|draft| {
        draft.roles.title = style(&[300, 40], 800, LineSpacing::Normal);
        draft.roles.song_title = style(&[120, 40], 700, LineSpacing::Normal);
        draft.roles.subtitle = style(&[110, 40], 300, LineSpacing::Normal);
        draft.roles.meta = style(&[60, 40], 400, LineSpacing::Normal);
        draft.roles.label = style(&[55, 40], 400, LineSpacing::Normal);
        draft.roles.citation = style(&[90], 400, LineSpacing::Normal);
    });
    let long = "Solemnity of the Most Holy Body and Blood";
    for (kind, sizes) in [
        (TemplateKind::ReadingIdentification, [110, 90, 55]),
        (TemplateKind::SongIdentification, [120, 60, 55]),
        (TemplateKind::CelebrationTitle, [300, 60, 55]),
    ] {
        let mut content = sample(kind);
        content.body = long.to_owned();
        let frame = draw(&content, &theme);
        for line in lines(&frame) {
            assert!(sizes.contains(&line.size), "{kind:?} {}", line.size);
        }
        assert!(lines(&frame).any(|line| line.size == sizes[0]), "{kind:?}");
    }
    let mut content = sample(TemplateKind::CelebrationTitle);
    content.body = long.to_owned();
    assert_eq!(draw(&content, &theme).pagination().fit, Fit::Overflows);
}

/// Check `words`-long slides of one paginated kind against their drawn frames,
/// returning the sizes approved and how many did not fit.
fn agreement(kind: SlideKind, theme: &ResolvedTheme) -> (Vec<u32>, usize) {
    let template = match kind {
        SlideKind::Lyrics => TemplateKind::Lyrics,
        SlideKind::Response => TemplateKind::Response,
        SlideKind::Psalm => TemplateKind::Psalm,
        SlideKind::ReadingPassage => TemplateKind::ReadingPassage,
        SlideKind::GeneralText => TemplateKind::GeneralText,
    };
    let metrics = canonical_metrics(kind, theme).expect("valid metrics");
    let mut approved = Vec::new();
    let mut refused = 0;
    for words in [
        1, 2, 3, 4, 6, 8, 10, 13, 16, 20, 25, 30, 40, 50, 65, 80, 120, 200,
    ] {
        let body = vec!["Alleluia"; words].join(" ");
        let input = PaginationInput {
            kind,
            text: &body,
            header: Some("Label"),
            footer: Some("Reference"),
            metrics: &metrics,
        };
        let checked = check(&input, &CanonicalMeasure::new(theme));
        let frame = draw(
            &TemplateContent {
                kind: template,
                header: Some("Label".to_owned()),
                body: body.clone(),
                footer: Some("Reference".to_owned()),
                image: None,
            },
            theme,
        );
        let too_many_lines = kind == SlideKind::Lyrics && frame.body_lines().len() > 4;
        match checked.slides[0].fit {
            SlideFit::Fits { size } => {
                assert_eq!(frame.pagination().fit, Fit::Fits, "{kind:?} {words} words");
                assert!(!too_many_lines, "{kind:?} {words} words");
                assert!(
                    frame.body_lines().iter().all(|line| line.size == size),
                    "{kind:?} {words} words approved at {size}"
                );
                approved.push(size);
            }
            SlideFit::DoesNotFit(_) => {
                assert!(
                    frame.pagination().fit == Fit::Overflows || too_many_lines,
                    "{kind:?} {words} words"
                );
                refused += 1;
            }
        }
    }
    (approved, refused)
}

const PAGINATED: [(SlideKind, TextRole); 5] = [
    (SlideKind::Lyrics, TextRole::Lyrics),
    (SlideKind::Response, TextRole::Response),
    (SlideKind::Psalm, TextRole::Psalm),
    (SlideKind::ReadingPassage, TextRole::ReadingPassage),
    (SlideKind::GeneralText, TextRole::GeneralText),
];

#[test]
fn a_custom_ladder_approves_the_size_that_is_drawn() {
    let ladder = [190, 130, 96, 68];
    for (kind, role) in PAGINATED {
        let theme = themed(|draft| {
            set_role(
                &mut draft.roles,
                role,
                style(&ladder, 500, LineSpacing::Normal),
            );
        });
        let (approved, refused) = agreement(kind, &theme);
        for size in ladder {
            assert!(approved.contains(&size), "{kind:?} never used {size}");
        }
        assert!(refused > 0, "{kind:?}");
    }
}

#[test]
fn tight_and_loose_spacing_change_block_height_and_pagination_agrees() {
    for (spacing, advance) in [(LineSpacing::Tight, 110), (LineSpacing::Loose, 130)] {
        for (kind, role) in PAGINATED {
            let theme = themed(|draft| {
                set_role(&mut draft.roles, role, style(&[100, 80, 64], 400, spacing));
            });
            let (approved, refused) = agreement(kind, &theme);
            assert!(approved.contains(&100), "{kind:?} {spacing:?}: none fit");
            assert!(
                approved.iter().any(|&size| size < 100),
                "{kind:?} {spacing:?}: none stepped down"
            );
            assert!(refused > 0, "{kind:?} {spacing:?}: all fit");
        }
        let theme = themed(|draft| {
            draft.roles.general_text = style(&[100], 400, spacing);
        });
        let mut content = sample(TemplateKind::GeneralText);
        content.body = "usa\nduha\ntulo".to_owned();
        let frame = draw(&content, &theme);
        assert_eq!(frame.pagination().body_content_height, 3 * advance);
        let tops: Vec<i32> = frame.body_lines().iter().map(|line| line.y).collect();
        assert_eq!(tops[1] - tops[0], advance as i32);
        assert_eq!(tops[2] - tops[1], advance as i32);
    }
}

#[test]
fn header_footer_and_stacked_segments_use_their_own_line_spacing() {
    let theme = themed(|draft| {
        draft.roles.label = style(&[100], 400, LineSpacing::Loose);
        draft.roles.meta = style(&[100], 400, LineSpacing::Loose);
        draft.roles.title = style(&[100], 800, LineSpacing::Tight);
        draft.roles.song_title = style(&[100], 700, LineSpacing::Tight);
        draft.roles.subtitle = style(&[100], 300, LineSpacing::Loose);
    });

    let psalm = draw(&sample(TemplateKind::Psalm), &theme);
    assert_eq!(psalm.header().expect("header").height, 130);
    assert_eq!(psalm.footer().expect("footer").height, 130);

    let mut content = sample(TemplateKind::SongIdentification);
    content.body = "usa\nduha".to_owned();
    let song = draw(&content, &theme);
    assert_eq!(song.body().height, 2 * 110);
    assert_eq!(song.body_lines()[1].y - song.body_lines()[0].y, 110);
    assert_eq!(song.footer().expect("footer").height, 130);

    let identification = draw(&sample(TemplateKind::ReadingIdentification), &theme);
    assert_eq!(identification.body().height, 130);
}

#[test]
fn left_alignment_and_upper_placement_change_only_lyrics_response_and_psalm() {
    let theme = themed(|draft| {
        draft.layout = Layout {
            alignment: Alignment::Left,
            placement: VerticalPlacement::Upper,
        };
    });
    for kind in KINDS {
        let frame = draw(&sample(kind), &theme);
        if !matches!(
            kind,
            TemplateKind::Lyrics | TemplateKind::Response | TemplateKind::Psalm
        ) {
            assert_eq!(
                frame,
                draw(&sample(kind), &ResolvedTheme::default()),
                "{kind:?}"
            );
            continue;
        }
        assert!(
            lines(&frame).all(|line| line.x == frame.safe_area().x as i32),
            "{kind:?}"
        );
        assert_eq!(
            frame.header().expect("a label").y,
            frame.safe_area().y,
            "{kind:?}"
        );
    }
}

#[test]
fn a_larger_safe_area_moves_every_zone_inward_and_holds_every_glyph() {
    let theme = themed(|draft| draft.safe_area = SafeArea::new(300, 200).expect("safe area"));
    for kind in KINDS {
        let frame = draw(&sample(kind), &theme);
        let safe = frame.safe_area();
        assert_eq!(
            (safe.x, safe.y, safe.width, safe.height),
            (300, 200, 1320, 680)
        );
        for rect in [frame.header(), Some(frame.body()), frame.footer()]
            .into_iter()
            .flatten()
        {
            assert!(rect.x >= 300 && rect.x + rect.width <= 1620, "{kind:?}");
            assert!(rect.y >= 200 && rect.y + rect.height <= 880, "{kind:?}");
        }
        if let Some(image) = frame.image() {
            assert!(image.bounds.x >= 300 && image.bounds.y >= 200, "{kind:?}");
        }
        for glyph in lines(&frame).flat_map(|line| &line.glyphs) {
            assert!((300..=1620).contains(&glyph.x), "{kind:?}");
            assert!((200..=880).contains(&glyph.y), "{kind:?}");
        }
    }
}

#[test]
fn the_largest_header_and_footer_roles_still_compose_two_lines_each() {
    let widest = SafeArea::new(480, 270).expect("the largest safe area");
    let theme = themed(|draft| {
        draft.safe_area = widest;
        draft.roles.meta = style(&[MAXIMUM_META_SIZE], 800, LineSpacing::Loose);
        draft.roles.song_title = style(&[MAXIMUM_SONG_TITLE_SIZE], 800, LineSpacing::Loose);
    });
    let mut psalm = sample(TemplateKind::Psalm);
    psalm.header = Some("usa\nduha".to_owned());
    psalm.footer = Some("usa\nduha".to_owned());
    let frame = draw(&psalm, &theme);
    assert_eq!(
        (frame.header_lines().len(), frame.footer_lines().len()),
        (2, 2)
    );

    let mut song = sample(TemplateKind::SongIdentification);
    song.header = Some("usa\nduha".to_owned());
    song.footer = Some("usa\nduha".to_owned());
    let frame = draw(&song, &theme);
    assert_eq!(
        (frame.header_lines().len(), frame.footer_lines().len()),
        (2, 2)
    );
}

/// First and last raster rows, in logical units, that hold any ink.
fn ink_rows(frame: &Frame) -> (i32, i32) {
    let raster = rasterize(frame, TargetDensity::SCALE_100, &HashMap::new()).expect("rasterizes");
    let width = raster.width() as usize;
    let mut rows = raster
        .rgba()
        .chunks_exact(width * 4)
        .enumerate()
        .filter(|(_, row)| row.chunks_exact(4).any(|pixel| pixel[0] > 0))
        .map(|(y, _)| y as i32);
    let first = rows.next().expect("some ink");
    (first, rows.next_back().unwrap_or(first))
}

fn bare(kind: TemplateKind, body: &str, footer: Option<&str>) -> TemplateContent {
    TemplateContent {
        kind,
        header: None,
        body: body.to_owned(),
        footer: footer.map(str::to_owned),
        image: None,
    }
}

fn response_at(spacing: LineSpacing) -> ResolvedTheme {
    themed(|draft| draft.roles.response = style(&[160], 800, spacing))
}

#[test]
fn tight_lines_never_touch_the_line_above() {
    let theme = response_at(LineSpacing::Tight);
    let baseline = |frame: &Frame, line: usize| frame.body_lines()[line].glyphs[0].y;
    // Ink of one letter alone, measured from its baseline.
    let extent = |text: &str| {
        let frame = draw(&bare(TemplateKind::Response, text, None), &theme);
        let (top, bottom) = ink_rows(&frame);
        (top - baseline(&frame, 0), bottom - baseline(&frame, 0))
    };
    let both = draw(&bare(TemplateKind::Response, "g\n\u{c1}", None), &theme);
    let bottom_of_g = baseline(&both, 0) + extent("g").1;
    let top_of_a = baseline(&both, 1) + extent("\u{c1}").0;
    assert!(top_of_a > bottom_of_g, "{top_of_a} against {bottom_of_g}");
}

#[test]
fn tight_text_spills_below_its_zone_no_further_than_normal() {
    // How far ink reaches below the last line box.
    let spill = |content: &TemplateContent, theme: &ResolvedTheme| {
        let frame = draw(content, theme);
        let last = lines(&frame).last().expect("a line");
        ink_rows(&frame).1 - (last.y + last.height as i32)
    };
    // Five lines fill the body under Normal spacing.
    let response = bare(TemplateKind::Response, "g\ng\ng\ng\ng", None);
    assert!(
        spill(&response, &response_at(LineSpacing::Tight))
            <= spill(&response, &response_at(LineSpacing::Normal))
    );
    let passage = bare(TemplateKind::ReadingPassage, "a", Some("g"));
    let meta_at = |spacing| themed(|draft| draft.roles.meta = style(&[100], 800, spacing));
    let tight = draw(&passage, &meta_at(LineSpacing::Tight));
    let footer = tight.footer().expect("a footer");
    let safe = tight.safe_area();
    assert_eq!(footer.y + footer.height, safe.y + safe.height);
    assert!(
        spill(&passage, &meta_at(LineSpacing::Tight))
            <= spill(&passage, &meta_at(LineSpacing::Normal))
    );
}

// 7a
#[test]
fn a_celebration_title_of_four_lines_warns_at_a_custom_title_size() {
    let warnings = |title: u32, subtitle: u32, body: &str| {
        let theme = themed(|draft| {
            draft.roles.title = style(&[title], 800, LineSpacing::Normal);
            draft.roles.subtitle = style(&[subtitle], 300, LineSpacing::Normal);
        });
        let mut content = sample(TemplateKind::CelebrationTitle);
        content.body = body.to_owned();
        render_template(&content, &theme, TargetDensity::SCALE_100)
            .expect("the slide composes")
            .1
            .warnings
            .into_iter()
            .filter(|warning| warning.contains("celebration title"))
            .count()
    };
    assert_eq!(warnings(100, 68, "usa\nduha\ntulo\nupat"), 1);
    assert_eq!(warnings(100, 100, "usa\nduha\ntulo\nupat"), 1);
    assert_eq!(warnings(100, 100, "usa\nduha\ntulo"), 0);
}

fn measure_at(
    theme: &ResolvedTheme,
    inset_x: u32,
    size: u32,
) -> Result<domain::pagination::Measurement, domain::pagination::MeasureError> {
    let ladder = ordo_black()
        .settings()
        .style(TextRole::Lyrics)
        .sizes()
        .to_vec();
    let lettering = canonical_metrics(SlideKind::Lyrics, theme)
        .expect("valid metrics")
        .lettering();
    let metrics = ThemeMetrics::new(inset_x, 80, ladder)
        .expect("valid metrics")
        .with_lettering(lettering);
    CanonicalMeasure::new(theme).measure(&MeasureRequest {
        kind: SlideKind::Lyrics,
        header: None,
        footer: None,
        metrics: &metrics,
        body: "usa",
        size,
    })
}

#[test]
fn measuring_refuses_insets_that_are_not_the_themes() {
    let theme = ResolvedTheme::default();
    assert!(measure_at(&theme, 120, 96).is_ok());
    assert!(measure_at(&theme, 240, 96).is_err());
}

#[test]
fn measuring_refuses_a_size_outside_the_roles_ladder() {
    let theme = ResolvedTheme::default();
    assert!(measure_at(&theme, 120, 64).is_ok());
    assert!(measure_at(&theme, 120, 100).is_err());
}
