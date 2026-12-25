use super::*;
use crate::identity::{ManagedAssetId, RevisionId, ThemeId};
use crate::pagination::{self, ThemeMetrics};
use crate::presentation::ThemeKind;

fn uuid(n: u8) -> String {
    format!("00000000-0000-4000-8000-0000000000{n:02x}")
}

fn theme_id(n: u8) -> ThemeId {
    ThemeId::parse(&uuid(n)).unwrap()
}

fn revision(n: u8) -> RevisionId {
    RevisionId::parse(&uuid(n)).unwrap()
}

fn asset(n: u8) -> ManagedAssetId {
    ManagedAssetId::parse(&uuid(n)).unwrap()
}

fn style(sizes: &[u32]) -> RoleStyle {
    RoleStyle::new(sizes.to_vec(), Lettering::atkinson(400)).unwrap()
}

fn roles(all: &RoleStyle) -> RoleStyles {
    RoleStyles {
        lyrics: all.clone(),
        response: all.clone(),
        psalm: all.clone(),
        reading_passage: all.clone(),
        general_text: all.clone(),
        title: all.clone(),
        song_title: all.clone(),
        subtitle: all.clone(),
        meta: all.clone(),
        label: all.clone(),
        citation: all.clone(),
    }
}

fn settings_with(roles: RoleStyles) -> Result<ThemeSettings, SettingsError> {
    ThemeSettings::new(
        roles,
        TextColors::uniform(Rgb::WHITE),
        Background::Solid(Rgb::BLACK),
        Layout {
            alignment: Alignment::Left,
            placement: VerticalPlacement::Upper,
        },
        SafeArea::MINIMUM,
    )
}

fn parish_settings() -> ThemeSettings {
    settings_with(roles(&style(&[90, 64]))).unwrap()
}

fn parish_theme() -> Theme {
    Theme::new(theme_id(1), "Easter", parish_settings(), revision(1)).unwrap()
}

#[test]
fn colors_parse_either_case_and_print_lowercase() {
    let color = Rgb::parse("#A0b1C2").unwrap();
    assert_eq!(
        color,
        Rgb {
            r: 0xa0,
            g: 0xb1,
            b: 0xc2
        }
    );
    assert_eq!(color.to_string(), "#a0b1c2");
    assert_eq!("#000000".parse(), Ok(Rgb::BLACK));
}

#[test]
fn colors_in_any_other_form_are_refused() {
    for text in [
        "", "#", "000000", "#00000", "#0000000", "#00000g", "#+00000", "0000000", " #000000",
        "#000000 ", "#0000é", "#é0000",
    ] {
        assert_eq!(Rgb::parse(text), Err(RgbError), "{text:?}");
    }
}

#[test]
fn a_ladder_is_non_empty_strictly_descending_and_non_zero() {
    let new = |sizes: &[u32]| RoleStyle::new(sizes.to_vec(), spaced(LineSpacing::Tight));
    assert_eq!(new(&[50]).unwrap().sizes(), [50]);
    assert_eq!(new(&[]), Err(RoleStyleError::EmptySizes));
    assert_eq!(new(&[90, 0]), Err(RoleStyleError::ZeroSize));
    assert_eq!(
        new(&[90, 90]),
        Err(RoleStyleError::SizesNotDescending {
            earlier: 90,
            later: 90
        })
    );
    assert_eq!(
        new(&[64, 90]),
        Err(RoleStyleError::SizesNotDescending {
            earlier: 64,
            later: 90
        })
    );
}

#[test]
fn a_ladder_is_bounded_in_count_and_size() {
    let new = |sizes: Vec<u32>| RoleStyle::new(sizes, spaced(LineSpacing::Loose));
    let longest: Vec<u32> = (0..MAXIMUM_RUNGS as u32).map(|rung| 500 - rung).collect();
    let mut too_long = longest.clone();
    too_long.push(64);
    assert!(new(longest).is_ok());
    assert_eq!(
        new(too_long),
        Err(RoleStyleError::TooManySizes {
            count: MAXIMUM_RUNGS + 1
        })
    );
    assert!(new(vec![pagination::MAXIMUM_SIZE]).is_ok());
    assert_eq!(
        new(vec![pagination::MAXIMUM_SIZE + 1]),
        Err(RoleStyleError::SizeAboveMaximum {
            size: pagination::MAXIMUM_SIZE + 1
        })
    );
}

#[test]
fn weights_run_from_200_to_800() {
    let new = |weight| RoleStyle::new(vec![90], Lettering::atkinson(weight));
    assert_eq!(new(200).unwrap().weight(), 200);
    assert_eq!(new(800).unwrap().weight(), 800);
    for weight in [199, 801] {
        assert_eq!(
            new(weight),
            Err(RoleStyleError::WeightOutOfRange {
                typeface: Typeface::AtkinsonHyperlegibleNext,
                weight
            })
        );
    }
}

#[test]
fn paginated_roles_may_not_go_below_the_pagination_minimum() {
    let low = style(&[pagination::MINIMUM_SIZE - 1]);
    let at_minimum = style(&[pagination::MINIMUM_SIZE]);
    for role in [
        TextRole::Lyrics,
        TextRole::Response,
        TextRole::Psalm,
        TextRole::ReadingPassage,
        TextRole::GeneralText,
    ] {
        let mut styles = roles(&at_minimum);
        *match role {
            TextRole::Lyrics => &mut styles.lyrics,
            TextRole::Response => &mut styles.response,
            TextRole::Psalm => &mut styles.psalm,
            TextRole::ReadingPassage => &mut styles.reading_passage,
            _ => &mut styles.general_text,
        } = low.clone();
        assert_eq!(
            settings_with(styles),
            Err(SettingsError::SizeBelowMinimum {
                role,
                size: pagination::MINIMUM_SIZE - 1
            })
        );
    }
    let mut styles = roles(&at_minimum);
    styles.title = low.clone();
    styles.song_title = low.clone();
    styles.subtitle = low.clone();
    styles.meta = low;
    assert!(settings_with(styles).is_ok());
}

#[test]
fn every_paginated_ladder_a_theme_accepts_is_accepted_by_pagination() {
    let longest: Vec<u32> = (0..MAXIMUM_RUNGS as u32)
        .map(|rung| pagination::MAXIMUM_SIZE - rung)
        .collect();
    for sizes in [vec![pagination::MINIMUM_SIZE], longest] {
        let mut styles = roles(&style(&sizes));
        for chrome in [
            &mut styles.song_title,
            &mut styles.meta,
            &mut styles.label,
            &mut styles.citation,
        ] {
            *chrome = style(&[MAXIMUM_META_SIZE]);
        }
        let settings = settings_with(styles).unwrap();
        let area = settings.safe_area();
        for role in TextRole::ALL {
            let ladder = settings.style(role).sizes().to_vec();
            assert!(ThemeMetrics::new(area.x(), area.y(), ladder).is_ok());
        }
    }
}

const UNPAGINATED: [TextRole; 6] = [
    TextRole::Title,
    TextRole::SongTitle,
    TextRole::Subtitle,
    TextRole::Meta,
    TextRole::Label,
    TextRole::Citation,
];

fn roles_with(role: TextRole, sizes: &[u32]) -> RoleStyles {
    let mut styles = roles(&style(&[90]));
    *match role {
        TextRole::Title => &mut styles.title,
        TextRole::SongTitle => &mut styles.song_title,
        TextRole::Subtitle => &mut styles.subtitle,
        TextRole::Meta => &mut styles.meta,
        TextRole::Label => &mut styles.label,
        TextRole::Citation => &mut styles.citation,
        other => panic!("{other:?} is paginated"),
    } = style(sizes);
    styles
}

#[test]
fn unpaginated_roles_may_not_go_below_the_readable_minimum() {
    for role in UNPAGINATED {
        assert_eq!(
            settings_with(roles_with(role, &[50, MINIMUM_UNPAGINATED_SIZE - 1])),
            Err(SettingsError::SizeBelowReadableMinimum {
                role,
                size: MINIMUM_UNPAGINATED_SIZE - 1
            })
        );
        assert!(settings_with(roles_with(role, &[MINIMUM_UNPAGINATED_SIZE])).is_ok());
    }
}

#[test]
fn header_and_footer_roles_may_not_exceed_their_maximum() {
    for (role, maximum) in [
        (TextRole::Meta, MAXIMUM_META_SIZE),
        (TextRole::Label, MAXIMUM_META_SIZE),
        (TextRole::Citation, MAXIMUM_CITATION_SIZE),
        (TextRole::SongTitle, MAXIMUM_SONG_TITLE_SIZE),
    ] {
        assert_eq!(
            settings_with(roles_with(role, &[maximum + 1, 50])),
            Err(SettingsError::SizeAboveRoleMaximum {
                role,
                size: maximum + 1,
                maximum
            })
        );
        assert!(settings_with(roles_with(role, &[maximum])).is_ok());
    }
}

#[test]
fn each_role_keeps_its_own_style() {
    let mut styles = roles(&style(&[90]));
    styles.meta = style(&[50]);
    let settings = settings_with(styles).unwrap();
    assert_eq!(settings.style(TextRole::Meta).sizes(), [50]);
    assert_eq!(settings.style(TextRole::Lyrics).sizes(), [90]);
}

#[test]
fn the_safe_area_only_grows_and_keeps_a_usable_body() {
    let widest = (1920 - MINIMUM_BODY_WIDTH) / 2;
    let tallest = (1080 - MINIMUM_BODY_HEIGHT) / 2;
    let minimum = SafeArea::new(120, 80).unwrap();
    assert_eq!(minimum, SafeArea::MINIMUM);
    let largest = SafeArea::new(widest, tallest).unwrap();
    assert_eq!((largest.x(), largest.y()), (widest, tallest));
    assert!(ThemeMetrics::new(largest.x(), largest.y(), vec![90]).is_ok());
    assert_eq!(
        SafeArea::new(119, 80),
        Err(SafeAreaError::BelowMinimum { x: 119, y: 80 })
    );
    assert_eq!(
        SafeArea::new(120, 79),
        Err(SafeAreaError::BelowMinimum { x: 120, y: 79 })
    );
    for (x, y) in [
        (widest + 1, 80),
        (120, tallest + 1),
        (u32::MAX, 80),
        (120, u32::MAX),
    ] {
        assert_eq!(
            SafeArea::new(x, y),
            Err(SafeAreaError::LeavesTooLittleBody { x, y })
        );
    }
}

#[test]
fn focal_points_and_overlay_opacity_are_percentages() {
    for (x, y) in [(0, 0), (0, 100), (100, 0), (100, 100)] {
        let focal = FocalPoint::new(x, y).unwrap();
        assert_eq!((focal.x(), focal.y()), (x, y));
    }
    assert_eq!(FocalPoint::new(101, 0), Err(PercentError { value: 101 }));
    assert_eq!(FocalPoint::new(0, 101), Err(PercentError { value: 101 }));
    for opacity in [0, 100] {
        let overlay = Overlay::new(Rgb::WHITE, opacity).unwrap();
        assert_eq!((overlay.color(), overlay.opacity()), (Rgb::WHITE, opacity));
    }
    assert_eq!(
        Overlay::new(Rgb::WHITE, 101),
        Err(PercentError { value: 101 })
    );
}

#[test]
fn every_background_answers_for_its_fallback_color() {
    assert_eq!(Background::Solid(Rgb::WHITE).fallback_color(), Rgb::WHITE);
    let image = Background::Image {
        asset: asset(1),
        focal: FocalPoint::new(50, 50).unwrap(),
        overlay: None,
        fallback: Rgb::BLACK,
    };
    assert_eq!(image.fallback_color(), Rgb::BLACK);
}

#[test]
fn theme_names_are_trimmed_and_not_blank() {
    let theme = Theme::new(theme_id(1), "  Advent \t", parish_settings(), revision(1)).unwrap();
    assert_eq!(theme.name(), "Advent");
    assert_eq!(theme.kind(), ThemeKind::Custom);
    assert_eq!(
        Theme::new(theme_id(1), " \n", parish_settings(), revision(1)),
        Err(ThemeError::BlankName)
    );
}

#[test]
fn replacing_the_background_keeps_every_other_setting() {
    let settings = parish_settings();
    let background = Background::Solid(Rgb::WHITE);
    let changed = settings.with_background(background.clone());
    assert_eq!(changed.background(), &background);
    assert_eq!(
        changed.with_background(Background::Solid(Rgb::BLACK)),
        settings
    );
}

#[test]
fn a_parish_theme_can_be_edited_renamed_and_archived() {
    let mut theme = parish_theme();
    let settings = settings_with(roles(&style(&[100]))).unwrap();
    theme.edit(settings.clone(), revision(2)).unwrap();
    assert_eq!(
        (theme.settings(), theme.revision()),
        (&settings, revision(2))
    );
    theme.rename(" Lent ", revision(3)).unwrap();
    assert_eq!((theme.name(), theme.revision()), ("Lent", revision(3)));
    assert_eq!(theme.rename("  ", revision(4)), Err(ThemeError::BlankName));
    assert_eq!((theme.name(), theme.revision()), ("Lent", revision(3)));
    assert_eq!(theme.check_archive(), Ok(()));
}

#[test]
fn an_edit_or_rename_needs_a_new_revision() {
    let mut theme = parish_theme();
    let before = theme.clone();
    assert_eq!(
        theme.edit(settings_with(roles(&style(&[90]))).unwrap(), revision(1)),
        Err(ThemeError::RevisionUnchanged)
    );
    assert_eq!(
        theme.rename("Lent", revision(1)),
        Err(ThemeError::RevisionUnchanged)
    );
    assert_eq!(theme, before);
}

#[test]
fn a_duplicate_needs_its_own_identity_and_revision() {
    let source = parish_theme();
    assert_eq!(
        source.duplicate(source.id(), revision(2), "Copy"),
        Err(ThemeError::DuplicateIdentity)
    );
    assert_eq!(
        source.duplicate(theme_id(7), source.revision(), "Copy"),
        Err(ThemeError::DuplicateRevision)
    );
    assert_eq!(
        ordo_black().duplicate(theme_id(7), ordo_black().revision(), "Copy"),
        Err(ThemeError::DuplicateRevision)
    );
}

#[test]
fn a_parish_theme_cannot_be_permanently_deleted() {
    assert_eq!(
        parish_theme().check_delete(),
        Err(ThemeError::DeletionNotSupported)
    );
}

#[test]
fn ordo_black_is_always_the_same_theme() {
    assert_eq!(ordo_black(), ordo_black());
    assert_eq!(ordo_black().name(), "Ordo Black");
    assert_eq!(ordo_black().kind(), ThemeKind::Fallback);
}

#[test]
fn ordo_black_carries_the_approved_look() {
    let theme = ordo_black();
    let settings = theme.settings();
    assert_eq!(settings.text(), Rgb::parse("#fbf8f0").unwrap());
    assert_eq!(settings.background(), &Background::Solid(Rgb::BLACK));
    assert_eq!(settings.safe_area(), SafeArea::MINIMUM);
    assert_eq!(
        settings.layout(),
        Layout {
            alignment: Alignment::Centered,
            placement: VerticalPlacement::Middle,
        }
    );
    use LetterCase::{AsTyped, Capitals};
    use Typeface::{AtkinsonHyperlegibleNext as Atkinson, EbGaramond};
    let said: &[u32] = &[160, 140, 120, 104, 96];
    let expected: [(TextRole, &[u32], Typeface, u16, LetterCase); 11] = [
        (
            TextRole::Lyrics,
            &[96, 88, 80, 72, 64],
            Atkinson,
            800,
            AsTyped,
        ),
        (TextRole::Response, said, Atkinson, 800, AsTyped),
        (TextRole::Psalm, said, Atkinson, 800, AsTyped),
        (TextRole::ReadingPassage, &[88], Atkinson, 400, AsTyped),
        (TextRole::GeneralText, &[70], Atkinson, 400, AsTyped),
        (TextRole::Title, &[116], EbGaramond, 700, AsTyped),
        (TextRole::SongTitle, &[112], EbGaramond, 700, AsTyped),
        (TextRole::Subtitle, &[60], EbGaramond, 700, AsTyped),
        (TextRole::Meta, &[50], EbGaramond, 700, AsTyped),
        (TextRole::Label, &[44], EbGaramond, 700, Capitals),
        (
            TextRole::Citation,
            &[152, 128, 112],
            EbGaramond,
            700,
            AsTyped,
        ),
    ];
    for (role, sizes, typeface, weight, case) in expected {
        let style = settings.style(role);
        assert_eq!(
            (
                style.sizes(),
                style.typeface(),
                style.weight(),
                style.letter_case(),
                style.italic(),
                style.spacing()
            ),
            (
                sizes,
                typeface,
                weight,
                case,
                role == TextRole::Subtitle,
                LineSpacing::Normal
            ),
            "{role:?}"
        );
    }
}

#[test]
fn ordo_black_passes_the_same_validation_as_a_parish_theme() {
    let theme = ordo_black();
    let settings = theme.settings();
    let rebuild = |role| {
        let style = settings.style(role);
        RoleStyle::new(style.sizes().to_vec(), style.lettering()).unwrap()
    };
    let rebuilt = ThemeSettings::new(
        RoleStyles {
            lyrics: rebuild(TextRole::Lyrics),
            response: rebuild(TextRole::Response),
            psalm: rebuild(TextRole::Psalm),
            reading_passage: rebuild(TextRole::ReadingPassage),
            general_text: rebuild(TextRole::GeneralText),
            title: rebuild(TextRole::Title),
            song_title: rebuild(TextRole::SongTitle),
            subtitle: rebuild(TextRole::Subtitle),
            meta: rebuild(TextRole::Meta),
            label: rebuild(TextRole::Label),
            citation: rebuild(TextRole::Citation),
        },
        settings.colors(),
        settings.background().clone(),
        settings.layout(),
        settings.safe_area(),
    );
    assert_eq!(rebuilt.as_ref(), Ok(settings));
}

#[test]
fn ordo_black_cannot_be_edited() {
    let mut theme = ordo_black();
    assert_eq!(
        theme.edit(parish_settings(), revision(2)),
        Err(ThemeError::Protected)
    );
    assert_eq!(theme, ordo_black());
}

#[test]
fn ordo_black_cannot_be_renamed() {
    let mut theme = ordo_black();
    assert_eq!(
        theme.rename("Mine", revision(2)),
        Err(ThemeError::Protected)
    );
    assert_eq!(theme.rename(" ", revision(2)), Err(ThemeError::Protected));
    assert_eq!(theme, ordo_black());
}

#[test]
fn ordo_black_cannot_be_archived() {
    assert_eq!(ordo_black().check_archive(), Err(ThemeError::Protected));
}

#[test]
fn ordo_black_cannot_be_deleted() {
    assert_eq!(ordo_black().check_delete(), Err(ThemeError::Protected));
}

#[test]
fn a_parish_theme_cannot_take_ordo_blacks_identity() {
    assert_eq!(
        Theme::new(ordo_black().id(), "Mine", parish_settings(), revision(1)),
        Err(ThemeError::ReservedIdentity)
    );
    assert_eq!(
        parish_theme().duplicate(ordo_black().id(), revision(2), "Copy"),
        Err(ThemeError::ReservedIdentity)
    );
    assert_eq!(
        ordo_black().duplicate(ordo_black().id(), revision(2), "Copy"),
        Err(ThemeError::ReservedIdentity)
    );
}

#[test]
fn duplicating_either_kind_gives_an_editable_parish_theme() {
    for source in [ordo_black(), parish_theme()] {
        let mut copy = source
            .duplicate(theme_id(7), revision(7), " Copy ")
            .unwrap();
        assert_eq!(copy.id(), theme_id(7));
        assert_eq!(copy.revision(), revision(7));
        assert_eq!(copy.name(), "Copy");
        assert_eq!(copy.kind(), ThemeKind::Custom);
        assert_eq!(copy.settings(), source.settings());
        assert!(copy.edit(parish_settings(), revision(8)).is_ok());
    }
    assert_eq!(
        ordo_black().duplicate(theme_id(7), revision(7), ""),
        Err(ThemeError::BlankName)
    );
}

#[test]
fn contrast_follows_the_wcag_formula_in_either_order() {
    let grey = Rgb::parse("#767676").unwrap();
    assert!((contrast_ratio(Rgb::BLACK, Rgb::WHITE) - 21.0).abs() < 1e-9);
    assert!((contrast_ratio(grey, Rgb::WHITE) - 4.542).abs() < 0.001);
    assert_eq!(
        contrast_ratio(grey, Rgb::WHITE),
        contrast_ratio(Rgb::WHITE, grey)
    );
    assert_eq!(contrast_ratio(grey, grey), 1.0);
}

#[test]
fn contrast_levels_classify_the_unrounded_ratio() {
    assert_eq!(ContrastLevel::of(7.0), ContrastLevel::Good);
    assert_eq!(ContrastLevel::of(6.999_999), ContrastLevel::Warning);
    assert_eq!(ContrastLevel::of(4.5), ContrastLevel::Warning);
    assert_eq!(ContrastLevel::of(4.499_999), ContrastLevel::TooLow);
}

#[test]
fn images_of_full_hd_or_larger_at_sixteen_by_nine_raise_nothing() {
    assert_eq!(image_findings(1920, 1080), Ok(vec![]));
    assert_eq!(image_findings(3840, 2160), Ok(vec![]));
}

#[test]
fn an_image_one_pixel_short_on_either_side_is_low_resolution() {
    for (width, height) in [(1919, 1080), (1920, 1079)] {
        assert_eq!(
            image_findings(width, height),
            Ok(vec![ThemeFinding::LowSourceResolution { width, height }])
        );
    }
}

#[test]
fn an_image_outside_the_aspect_tolerance_is_not_sixteen_by_nine() {
    for width in [15_984, 16_016] {
        assert_eq!(image_findings(width, 9_000), Ok(vec![]), "{width}");
    }
    for width in [15_983, 16_017] {
        assert_eq!(
            image_findings(width, 9_000),
            Ok(vec![ThemeFinding::NotSixteenByNine {
                width,
                height: 9_000
            }]),
            "{width}"
        );
    }
}

#[test]
fn small_and_portrait_images_raise_both_advisories() {
    for (width, height) in [(1, 1), (1080, 1920), (u32::MAX, 1), (1, u32::MAX)] {
        assert_eq!(
            image_findings(width, height),
            Ok(vec![
                ThemeFinding::NotSixteenByNine { width, height },
                ThemeFinding::LowSourceResolution { width, height },
            ])
        );
    }
}

#[test]
fn an_image_without_area_is_an_error() {
    for (width, height) in [(0, 1080), (1920, 0), (0, 0)] {
        assert_eq!(image_findings(width, height), Err(EmptyImageError));
    }
}

fn degraded(theme: u8, image: u8, cause: DegradedCause) -> ThemeFinding {
    ThemeFinding::Degraded {
        theme: theme_id(theme),
        asset: asset(image),
        cause,
    }
}

#[test]
fn only_aspect_and_resolution_findings_are_advisory() {
    let advisory = image_findings(1, 1).unwrap();
    assert!(advisory.iter().all(|f| f.severity() == Severity::Advisory));
    for finding in [
        ThemeFinding::LowContrast {
            ratio: 1.0,
            level: ContrastLevel::TooLow,
        },
        ThemeFinding::Overflow {
            role: TextRole::Lyrics,
        },
        degraded(1, 1, DegradedCause::Missing),
    ] {
        assert_eq!(finding.severity(), Severity::Warning);
    }
}

#[test]
fn findings_from_many_slides_are_reported_once_in_first_seen_order() {
    let lyrics = ThemeFinding::Overflow {
        role: TextRole::Lyrics,
    };
    let psalm = ThemeFinding::Overflow {
        role: TextRole::Psalm,
    };
    let found = [
        degraded(1, 1, DegradedCause::Missing),
        lyrics.clone(),
        degraded(1, 1, DegradedCause::Corrupt),
        psalm.clone(),
        lyrics.clone(),
        degraded(2, 1, DegradedCause::Missing),
        degraded(1, 2, DegradedCause::Missing),
        degraded(1, 1, DegradedCause::Missing),
    ];
    assert_eq!(
        distinct_findings(found),
        [
            degraded(1, 1, DegradedCause::Missing),
            lyrics,
            psalm,
            degraded(2, 1, DegradedCause::Missing),
            degraded(1, 2, DegradedCause::Missing),
        ]
    );
}

#[test]
fn every_error_displays_a_message() {
    let messages = [
        RgbError.to_string(),
        EmptyImageError.to_string(),
        PercentError { value: 101 }.to_string(),
        RoleStyleError::EmptySizes.to_string(),
        RoleStyleError::TooManySizes { count: 9 }.to_string(),
        RoleStyleError::ZeroSize.to_string(),
        RoleStyleError::SizeAboveMaximum { size: 2000 }.to_string(),
        RoleStyleError::SizesNotDescending {
            earlier: 1,
            later: 2,
        }
        .to_string(),
        RoleStyleError::WeightOutOfRange {
            typeface: Typeface::AtkinsonHyperlegibleNext,
            weight: 1,
        }
        .to_string(),
        SettingsError::SizeBelowMinimum {
            role: TextRole::Lyrics,
            size: 1,
        }
        .to_string(),
        SafeAreaError::BelowMinimum { x: 1, y: 1 }.to_string(),
        SafeAreaError::LeavesTooLittleBody { x: 1, y: 1 }.to_string(),
        ThemeError::Protected.to_string(),
        ThemeError::DeletionNotSupported.to_string(),
        ThemeError::BlankName.to_string(),
        ThemeError::ReservedIdentity.to_string(),
        ThemeError::RevisionUnchanged.to_string(),
        ThemeError::DuplicateIdentity.to_string(),
        ThemeError::DuplicateRevision.to_string(),
        SettingsError::SizeBelowReadableMinimum {
            role: TextRole::Meta,
            size: 1,
        }
        .to_string(),
        SettingsError::SizeAboveRoleMaximum {
            role: TextRole::Meta,
            size: 101,
            maximum: 100,
        }
        .to_string(),
    ];
    assert!(messages.iter().all(|message| !message.is_empty()));
}

#[test]
fn a_prepared_text_color_gives_the_same_ratios_as_the_pairwise_function() {
    let colors =
        [(0, 0, 0), (255, 255, 255), (10, 11, 12), (200, 90, 0)].map(|(r, g, b)| Rgb { r, g, b });
    for text in colors {
        let prepared = TextContrast::new(text);
        for behind in colors {
            assert_eq!(prepared.ratio(behind), contrast_ratio(text, behind));
        }
    }
}

fn spaced(spacing: LineSpacing) -> Lettering {
    Lettering {
        spacing,
        ..Lettering::atkinson(400)
    }
}

fn lettered(typeface: Typeface, weight: u16, italic: bool) -> Result<RoleStyle, RoleStyleError> {
    RoleStyle::new(
        vec![90],
        Lettering {
            typeface,
            italic,
            ..Lettering::atkinson(weight)
        },
    )
}

#[test]
fn each_typeface_accepts_only_the_weights_it_has() {
    for (typeface, lightest, heaviest) in [
        (Typeface::AtkinsonHyperlegibleNext, 200, 800),
        (Typeface::EbGaramond, 400, 800),
    ] {
        for weight in [lightest, heaviest] {
            let style = lettered(typeface, weight, false).unwrap();
            assert_eq!((style.typeface(), style.weight()), (typeface, weight));
        }
        for weight in [lightest - 1, heaviest + 1] {
            assert_eq!(
                lettered(typeface, weight, false),
                Err(RoleStyleError::WeightOutOfRange { typeface, weight })
            );
        }
    }
}

#[test]
fn only_eb_garamond_has_an_italic() {
    assert!(lettered(Typeface::EbGaramond, 700, true).unwrap().italic());
    let typeface = Typeface::AtkinsonHyperlegibleNext;
    assert_eq!(
        lettered(typeface, 400, true),
        Err(RoleStyleError::ItalicUnavailable { typeface })
    );
}

#[test]
fn capitals_are_applied_to_a_copy_of_the_text() {
    let typed = "Ni\u{f1}o sa Stra\u{df}e";
    assert_eq!(LetterCase::AsTyped.apply(typed), typed);
    assert_eq!(LetterCase::Capitals.apply(typed), "NI\u{d1}O SA STRASSE");
}

#[test]
fn ordo_black_is_cream_gold_and_grey_blue_and_labels_take_the_accent() {
    let rgb = |text| Rgb::parse(text).unwrap();
    assert_eq!(
        ordo_black().settings().colors(),
        TextColors {
            text: rgb("#fbf8f0"),
            accent: rgb("#f4d990"),
            muted: rgb("#b5c4dd"),
        }
    );
    assert_eq!(TextRole::Label.ink(), Ink::Accent);
    assert_eq!(TextRole::Meta.ink(), Ink::Muted);
    assert_eq!(TextRole::Subtitle.ink(), Ink::Muted);
    assert_eq!(TextRole::Lyrics.ink(), Ink::Text);
}

/// The sizes a kind draws with.
fn sizes(settings: &ThemeSettings, role: TextRole) -> Vec<u32> {
    settings.style(role).sizes().to_vec()
}

fn black() -> ThemeSettings {
    ordo_black().settings().clone()
}

fn resized(
    settings: &ThemeSettings,
    group: TextGroup,
    largest: u32,
    smallest: u32,
) -> ThemeSettings {
    let change = GroupChange::Sizes { largest, smallest };
    settings.with_group(group, change).unwrap()
}

/// Every kind outside `group` is as it was.
fn assert_others_unchanged(before: &ThemeSettings, after: &ThemeSettings, group: TextGroup) {
    for role in TextRole::ALL {
        if !group.kinds().contains(&role) {
            assert_eq!(after.style(role), before.style(role), "{role:?}");
        }
    }
    assert_eq!(after.colors(), before.colors());
    assert_eq!(after.background(), before.background());
    assert_eq!(after.layout(), before.layout());
    assert_eq!(after.safe_area(), before.safe_area());
}

#[test]
fn the_four_groups_hold_each_kind_of_text_once() {
    let held: Vec<TextRole> = TextGroup::ALL
        .into_iter()
        .flat_map(|group| group.kinds().iter().copied())
        .collect();
    assert_eq!(held.len(), TextRole::ALL.len());
    for role in TextRole::ALL {
        assert!(held.contains(&role), "{role:?}");
    }
}

#[test]
fn each_group_reads_the_values_of_its_main_kind() {
    let read = |group| black().group(group);
    let said = read(TextGroup::ResponsesAndPsalm);
    assert_eq!((said.largest, said.smallest, said.weight), (160, 96, 800));
    let sung = read(TextGroup::Lyrics);
    assert_eq!((sung.largest, sung.smallest, sung.weight), (96, 64, 800));
    let readings = read(TextGroup::ReadingsAndOther);
    assert_eq!((readings.largest, readings.smallest), (88, 88));
    assert_eq!(readings.typeface, Typeface::AtkinsonHyperlegibleNext);
    let titles = read(TextGroup::TitlesAndLabels);
    assert_eq!(
        (titles.largest, titles.smallest, titles.weight),
        (116, 116, 700)
    );
    assert_eq!(titles.typeface, Typeface::EbGaramond);
    assert_eq!(titles.letter_case, LetterCase::AsTyped);
}

#[test]
fn only_the_said_and_sung_groups_have_a_range_of_sizes() {
    let ranged: Vec<bool> = TextGroup::ALL.map(TextGroup::has_size_range).to_vec();
    assert_eq!(ranged, [true, true, false, false]);
}

#[test]
fn choosing_ordo_blacks_sizes_gives_ordo_blacks_ladders() {
    let start = resized(&black(), TextGroup::Lyrics, 120, 72);
    let back = resized(&start, TextGroup::Lyrics, 96, 64);
    assert_eq!(back, black());
    for group in TextGroup::ALL {
        let now = black().group(group);
        assert_eq!(resized(&black(), group, now.largest, now.smallest), black());
    }
}

#[test]
fn repeated_size_changes_do_not_drift() {
    let mut settings = black();
    for size in [152, 104, 200, 136] {
        settings = resized(&settings, TextGroup::TitlesAndLabels, size, size);
    }
    assert_eq!(
        settings,
        resized(&black(), TextGroup::TitlesAndLabels, 136, 136)
    );
}

#[test]
fn the_steps_between_two_sizes_are_spaced_as_in_ordo_black() {
    let settings = resized(&black(), TextGroup::Lyrics, 128, 64);
    assert_eq!(sizes(&settings, TextRole::Lyrics), [128, 112, 96, 80, 64]);
    let settings = resized(&black(), TextGroup::ResponsesAndPsalm, 128, 96);
    assert_eq!(
        sizes(&settings, TextRole::Response),
        [128, 118, 108, 100, 96]
    );
    assert_eq!(sizes(&settings, TextRole::Psalm), [128, 118, 108, 100, 96]);
}

#[test]
fn equal_sizes_leave_one_size_and_a_smallest_above_the_largest_is_held_to_it() {
    for smallest in [112, 160] {
        let settings = resized(&black(), TextGroup::Lyrics, 112, smallest);
        assert_eq!(sizes(&settings, TextRole::Lyrics), [112], "{smallest}");
    }
}

#[test]
fn the_other_kinds_keep_their_proportion_to_the_main_kind() {
    let readings = resized(&black(), TextGroup::ReadingsAndOther, 132, 132);
    assert_eq!(sizes(&readings, TextRole::ReadingPassage), [132]);
    assert_eq!(sizes(&readings, TextRole::GeneralText), [105]);
    let titles = resized(&black(), TextGroup::TitlesAndLabels, 87, 87);
    assert_eq!(sizes(&titles, TextRole::Title), [87]);
    assert_eq!(sizes(&titles, TextRole::SongTitle), [84]);
    assert_eq!(sizes(&titles, TextRole::Subtitle), [45]);
    assert_eq!(sizes(&titles, TextRole::Meta), [38]);
    assert_eq!(sizes(&titles, TextRole::Label), [33]);
    assert_eq!(sizes(&titles, TextRole::Citation), [114, 96, 84]);
}

#[test]
fn every_size_stays_inside_its_kinds_limits() {
    let large = resized(&black(), TextGroup::TitlesAndLabels, 1080, 1080);
    assert_eq!(sizes(&large, TextRole::Meta), [MAXIMUM_META_SIZE]);
    assert_eq!(sizes(&large, TextRole::Label), [MAXIMUM_META_SIZE]);
    assert_eq!(
        sizes(&large, TextRole::SongTitle),
        [MAXIMUM_SONG_TITLE_SIZE]
    );
    assert_eq!(sizes(&large, TextRole::Citation), [MAXIMUM_CITATION_SIZE]);
    let small = resized(&black(), TextGroup::TitlesAndLabels, 1, 1);
    assert_eq!(sizes(&small, TextRole::Title), [MINIMUM_UNPAGINATED_SIZE]);
    let low = resized(&black(), TextGroup::Lyrics, 1, 1);
    assert_eq!(sizes(&low, TextRole::Lyrics), [pagination::MINIMUM_SIZE]);
    let high = resized(&black(), TextGroup::Lyrics, 5000, 64);
    assert_eq!(
        high.style(TextRole::Lyrics).sizes()[0],
        pagination::MAXIMUM_SIZE
    );
}

#[test]
fn a_change_writes_every_kind_of_its_group_and_no_other() {
    let changes = [
        GroupChange::Typeface(Typeface::EbGaramond),
        GroupChange::LetterCase(LetterCase::Capitals),
        GroupChange::Weight(400),
        GroupChange::Sizes {
            largest: 120,
            smallest: 80,
        },
    ];
    for group in TextGroup::ALL {
        for change in changes {
            let after = black().with_group(group, change).unwrap();
            assert_others_unchanged(&black(), &after, group);
        }
    }
    let after = black()
        .with_group(TextGroup::ResponsesAndPsalm, GroupChange::Weight(400))
        .unwrap();
    assert_eq!(after.style(TextRole::Psalm).weight(), 400);
}

#[test]
fn a_change_of_weight_leaves_the_sizes_a_theme_saved() {
    let saved = parish_settings();
    let after = saved
        .with_group(TextGroup::TitlesAndLabels, GroupChange::Weight(700))
        .unwrap();
    for role in TextRole::ALL {
        assert_eq!(sizes(&after, role), sizes(&saved, role), "{role:?}");
    }
}

#[test]
fn the_case_of_titles_and_labels_is_set_for_the_titles_only() {
    let kept = [
        TextRole::Subtitle,
        TextRole::Meta,
        TextRole::Label,
        TextRole::Citation,
    ];
    for case in [LetterCase::AsTyped, LetterCase::Capitals] {
        let after = black()
            .with_group(TextGroup::TitlesAndLabels, GroupChange::LetterCase(case))
            .unwrap();
        assert_eq!(after.style(TextRole::Title).letter_case(), case);
        assert_eq!(after.style(TextRole::SongTitle).letter_case(), case);
        for role in kept {
            let before = black().style(role).letter_case();
            assert_eq!(after.style(role).letter_case(), before, "{role:?}");
        }
    }
}

#[test]
fn italic_is_kept_only_where_the_typeface_has_it() {
    let typeface = |settings: &ThemeSettings, typeface| {
        settings
            .with_group(TextGroup::TitlesAndLabels, GroupChange::Typeface(typeface))
            .unwrap()
    };
    let plain = typeface(&black(), Typeface::AtkinsonHyperlegibleNext);
    assert!(!plain.style(TextRole::Subtitle).italic());
    let again = typeface(&plain, Typeface::EbGaramond);
    assert_eq!(again, black());
}

#[test]
fn a_typeface_holds_the_weight_to_what_it_has() {
    let light = settings_with(roles(
        &RoleStyle::new(vec![90], Lettering::atkinson(200)).unwrap(),
    ))
    .unwrap();
    let after = light
        .with_group(
            TextGroup::Lyrics,
            GroupChange::Typeface(Typeface::EbGaramond),
        )
        .unwrap();
    assert_eq!(after.style(TextRole::Lyrics).weight(), 400);
}

#[test]
fn a_weight_the_typeface_lacks_is_refused() {
    let refused = black().with_group(TextGroup::TitlesAndLabels, GroupChange::Weight(200));
    assert!(matches!(
        refused,
        Err(GroupError::Style(RoleStyleError::WeightOutOfRange {
            weight: 200,
            ..
        }))
    ));
}

#[test]
fn line_spacing_changes_every_kind_and_nothing_else() {
    let after = black().with_line_spacing(LineSpacing::Loose);
    assert_eq!(after.line_spacing(), LineSpacing::Loose);
    for role in TextRole::ALL {
        let mut lettering = black().style(role).lettering();
        lettering.spacing = LineSpacing::Loose;
        assert_eq!(after.style(role).lettering(), lettering);
        assert_eq!(sizes(&after, role), sizes(&black(), role));
    }
    assert_eq!(after.with_line_spacing(LineSpacing::Normal), black());
}

#[test]
fn a_layout_replaces_only_the_layout() {
    let layout = Layout {
        alignment: Alignment::Left,
        placement: VerticalPlacement::Upper,
    };
    let after = black().with_layout(layout);
    assert_eq!(after.layout(), layout);
    assert_eq!(after.with_layout(black().layout()), black());
}

fn rgb(text: &str) -> Rgb {
    Rgb::parse(text).unwrap()
}

#[test]
fn a_color_mixed_from_hue_saturation_and_brightness_is_the_nearest_rgb() {
    let cases = [
        (0, 100, 100, "#ff0000"),
        (60, 100, 100, "#ffff00"),
        (120, 100, 50, "#008000"),
        (240, 50, 100, "#8080ff"),
        (300, 100, 100, "#ff00ff"),
        (30, 100, 100, "#ff8000"),
        (200, 0, 100, "#ffffff"),
        (200, 100, 0, "#000000"),
        // Held at the ends of each range.
        (900, 200, 200, "#ff0004"),
    ];
    for (hue, saturation, brightness, expected) in cases {
        let mixed = Hsv::new(hue, saturation, brightness).to_rgb();
        assert_eq!(mixed, rgb(expected), "{hue} {saturation} {brightness}");
    }
}

#[test]
fn every_color_comes_back_from_the_mixing_model_within_three_steps() {
    let channels: Vec<u8> = (0..=255).step_by(5).collect();
    for &r in &channels {
        for &g in &channels {
            for &b in &channels {
                let color = Rgb { r, g, b };
                let back = Hsv::from_rgb(color, 0).to_rgb();
                let far = [(r, back.r), (g, back.g), (b, back.b)]
                    .into_iter()
                    .any(|(was, is)| was.abs_diff(is) > 3);
                assert!(!far, "{color} came back as {back}");
            }
        }
    }
}

#[test]
fn a_gray_keeps_the_hue_it_is_given_and_a_color_has_its_own() {
    let gray = Hsv::from_rgb(rgb("#808080"), 210);
    assert_eq!(
        (gray.hue(), gray.saturation(), gray.brightness()),
        (210, 0, 50)
    );
    assert_eq!(Hsv::from_rgb(rgb("#0000ff"), 210).hue(), 240);
    // A hue just short of a whole turn stays below it.
    assert_eq!(Hsv::from_rgb(rgb("#ff0001"), 0).hue(), 0);
}

fn suggested(behind: Rgb) -> Vec<Suggestion> {
    suggested_text_colors(|color| Some(contrast_ratio(color, behind)))
}

#[test]
fn suggested_text_colors_are_at_most_eight_that_read_well_on_what_is_behind() {
    let on_black: Vec<&str> = suggested(Rgb::BLACK).iter().map(|one| one.name).collect();
    assert_eq!(
        on_black,
        [
            "Gold", "Cream", "White", "Yellow", "Sky", "Green", "Rose", "Violet"
        ]
    );
    for behind in [Rgb::WHITE, rgb("#10254a"), rgb("#808080")] {
        let offered = suggested(behind);
        assert!(offered.len() <= MAXIMUM_SUGGESTIONS);
        for one in offered {
            let level = ContrastLevel::of(contrast_ratio(one.color, behind));
            assert_eq!(level, ContrastLevel::Good, "{} on {behind}", one.name);
        }
    }
    assert!(!suggested(Rgb::WHITE).is_empty(), "dark colors on white");
    assert!(
        suggested_text_colors(|_| None).is_empty(),
        "nothing to judge against"
    );
}

#[test]
fn a_suggested_background_reads_well_under_every_text_color() {
    let black = ordo_black();
    let colors = black.settings().colors();
    let inks = [colors.text, colors.accent, colors.muted];
    let offered = suggested_backgrounds(&inks);
    assert_eq!(offered.len(), MAXIMUM_SUGGESTIONS);
    assert_eq!(offered[0].color, Rgb::BLACK);
    for one in &offered {
        for ink in inks {
            let level = ContrastLevel::of(contrast_ratio(ink, one.color));
            assert_eq!(level, ContrastLevel::Good, "{}", one.name);
        }
    }
    let dark_text = suggested_backgrounds(&[Rgb::BLACK]);
    assert!(dark_text.iter().any(|one| one.color == Rgb::WHITE));
    assert!(suggested_backgrounds(&[Rgb::BLACK, Rgb::WHITE]).is_empty());
}

#[test]
fn new_text_colors_change_nothing_else() {
    let black = ordo_black();
    let colors = TextColors::uniform(rgb("#123456"));
    let changed = black.settings().with_colors(colors);
    assert_eq!(changed.colors(), colors);
    assert_eq!(
        changed.with_colors(black.settings().colors()),
        *black.settings()
    );
}

#[test]
fn a_picture_background_changes_one_value_at_a_time() {
    let picture = Background::Image {
        asset: asset(1),
        focal: FocalPoint::new(50, 50).unwrap(),
        overlay: None,
        fallback: Rgb::BLACK,
    };
    let moved = picture.with_focal(FocalPoint::new(10, 90).unwrap());
    let darkened = moved.with_darkening(40);
    let shaded = darkened.with_fallback(Rgb::WHITE);
    assert_eq!(
        shaded,
        Background::Image {
            asset: asset(1),
            focal: FocalPoint::new(10, 90).unwrap(),
            overlay: Some(Overlay::new(Rgb::BLACK, 40).unwrap()),
            fallback: Rgb::WHITE,
        }
    );
    assert_eq!(darkened.darkening(), 40);
    assert_eq!(darkened.with_darkening(0), moved);
    assert_eq!(moved.with_darkening(200).darkening(), 100);

    // A color it already had stays, whatever the strength.
    let tinted = Background::Image {
        asset: asset(1),
        focal: FocalPoint::new(50, 50).unwrap(),
        overlay: Some(Overlay::new(Rgb::WHITE, 10).unwrap()),
        fallback: Rgb::BLACK,
    };
    let Background::Image { overlay, .. } = tinted.with_darkening(60) else {
        panic!("still a picture");
    };
    assert_eq!(overlay, Some(Overlay::new(Rgb::WHITE, 60).unwrap()));
    assert_eq!(tinted.with_darkening(0).darkening(), 0);
    assert_eq!(
        tinted.with_darkening(0).with_darkening(60),
        tinted.with_darkening(60),
        "the color is not lost on the way through 0"
    );

    let solid = Background::Solid(Rgb::BLACK);
    assert_eq!(
        solid.with_fallback(Rgb::WHITE),
        Background::Solid(Rgb::WHITE)
    );
    assert_eq!(solid.with_darkening(50), solid);
    assert_eq!(solid.with_focal(FocalPoint::new(1, 1).unwrap()), solid);
}
