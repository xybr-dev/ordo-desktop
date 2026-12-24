//! T3.2a: a resolved Theme decides typography, layout, and safe area on the
//! canonical path, and pagination agrees with the drawn frame.

use domain::identity::{EntityId, RevisionId, ThemeId};
use domain::pagination::{PaginationInput, SlideFit, SlideKind, check};
use domain::themes::{
    Alignment, Layout, LineSpacing, RoleStyle, RoleStyles, SafeArea, TextRole, Theme,
    ThemeSettings, VerticalPlacement, ordo_black,
};
use rendering::{
    CanonicalMeasure, Fit, ForegroundImage, Frame, REGULAR_WEIGHT, ResolvedTheme, ShapedLine,
    TargetDensity, TemplateContent, TemplateKind, canonical_metrics, render_template,
    resolve_theme,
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
        },
        layout: settings.layout(),
        safe_area: settings.safe_area(),
    };
    change(&mut draft);
    let settings = ThemeSettings::new(
        draft.roles,
        settings.text(),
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
    resolve_theme(&theme)
}

fn style(sizes: &[u32], weight: u16, spacing: LineSpacing) -> RoleStyle {
    RoleStyle::new(sizes.to_vec(), weight, spacing).expect("valid style")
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
fn ordo_black_resolves_to_the_default_theme() {
    assert_eq!(resolve_theme(&ordo_black()), ResolvedTheme::default());
}

#[test]
fn a_role_style_reaches_only_the_kinds_that_use_the_role() {
    use TemplateKind as K;
    let users: [(TextRole, &[TemplateKind]); 9] = [
        (TextRole::Lyrics, &[K::Lyrics]),
        (TextRole::Response, &[K::Response]),
        (TextRole::Psalm, &[K::Psalm]),
        (TextRole::ReadingPassage, &[K::ReadingPassage]),
        (TextRole::GeneralText, &[K::GeneralText]),
        (
            TextRole::Title,
            &[K::ReadingIdentification, K::CelebrationTitle],
        ),
        (TextRole::SongTitle, &[K::SongIdentification]),
        (TextRole::Subtitle, &[K::CelebrationTitle]),
        (
            TextRole::Meta,
            &[
                K::Lyrics,
                K::Response,
                K::ReadingIdentification,
                K::ReadingPassage,
                K::Psalm,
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
fn a_meta_weight_changes_the_shaped_width_of_headers_and_footers() {
    let heavy = themed(|draft| draft.roles.meta = style(&[50], 800, LineSpacing::Normal));
    let content = sample(TemplateKind::Psalm);
    let regular = draw(&content, &ResolvedTheme::default());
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
    });
    let long = "Solemnity of the Most Holy Body and Blood";
    for (kind, sizes) in [
        (TemplateKind::ReadingIdentification, [300, 60]),
        (TemplateKind::SongIdentification, [120, 60]),
        (TemplateKind::CelebrationTitle, [300, 60]),
    ] {
        let mut content = sample(kind);
        content.body = long.to_owned();
        let frame = draw(&content, &theme);
        for line in lines(&frame) {
            let subtitle = kind == TemplateKind::CelebrationTitle && line.size == 110;
            assert!(
                subtitle || sizes.contains(&line.size),
                "{kind:?} {}",
                line.size
            );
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
    for (spacing, advance) in [(LineSpacing::Tight, 105), (LineSpacing::Loose, 130)] {
        for (kind, role) in PAGINATED {
            let theme = themed(|draft| {
                set_role(&mut draft.roles, role, style(&[100, 80, 64], 400, spacing));
            });
            agreement(kind, &theme);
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
        draft.roles.meta = style(&[100], 400, LineSpacing::Loose);
        draft.roles.title = style(&[100], 800, LineSpacing::Tight);
        draft.roles.song_title = style(&[100], 700, LineSpacing::Tight);
        draft.roles.subtitle = style(&[100], 300, LineSpacing::Loose);
    });

    let psalm = draw(&sample(TemplateKind::Psalm), &theme);
    assert_eq!(psalm.header().expect("header").height, 130);
    assert_eq!(psalm.footer().expect("footer").height, 130);

    let song = draw(&sample(TemplateKind::SongIdentification), &theme);
    assert_eq!(song.footer().expect("footer").height, 105 + 130);
    assert_eq!(song.footer_lines()[1].y - song.footer_lines()[0].y, 105);

    let title = draw(&sample(TemplateKind::CelebrationTitle), &theme);
    let body = title.body_lines();
    assert_eq!((body[0].height, body[1].height), (105, 130));
    assert_eq!(body[1].y - body[0].y, 105);
    assert_eq!(title.pagination().body_content_height, 105 + 130);
}

#[test]
fn left_alignment_and_upper_placement_change_only_lyrics_and_response() {
    let theme = themed(|draft| {
        draft.layout = Layout {
            alignment: Alignment::Left,
            placement: VerticalPlacement::Upper,
        };
    });
    for kind in KINDS {
        let frame = draw(&sample(kind), &theme);
        let black = draw(&sample(kind), &ResolvedTheme::default());
        if !matches!(kind, TemplateKind::Lyrics | TemplateKind::Response) {
            assert_eq!(frame, black, "{kind:?}");
            continue;
        }
        let line = &frame.body_lines()[0];
        assert_eq!(line.x, frame.safe_area().x as i32, "{kind:?}");
        assert_eq!(line.y, frame.body().y as i32, "{kind:?}");
        assert_eq!(frame.body(), black.body(), "{kind:?}");
        assert_eq!(frame.header_lines(), black.header_lines(), "{kind:?}");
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
