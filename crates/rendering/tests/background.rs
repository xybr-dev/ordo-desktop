//! T3.2b: Theme colors, background image, fallback, and contrast on the
//! canonical path.

use std::collections::HashMap;
use std::sync::Arc;

use domain::identity::{EntityId, ManagedAssetId, RevisionId, ThemeId};
use domain::themes::{
    Background, ContrastLevel, DegradedCause, FocalPoint, Overlay, Rgb, RoleStyles, TextColors,
    TextRole, Theme, ThemeFinding, ThemeSettings, contrast_ratio, ordo_black,
};
use rendering::{
    BackgroundPaint, BackgroundSource, BehindText, DecodedImage, DecodedImageError, Frame,
    MAXIMUM_IMAGE_PIXELS, NoBackgrounds, RasterizedFrame, ResolvedTheme, TargetDensity,
    TemplateContent, TemplateKind, ThemeResolution, contrast_finding, rasterize, render_template,
    resolve_theme,
};

const RED: Rgb = Rgb { r: 200, g: 0, b: 0 };
const BLUE: Rgb = Rgb { r: 0, g: 0, b: 200 };
const GREEN: Rgb = Rgb { r: 0, g: 90, b: 0 };

struct Source(Result<DecodedImage, DegradedCause>);

impl BackgroundSource for Source {
    fn load(&self, _: ManagedAssetId) -> Result<Arc<DecodedImage>, DegradedCause> {
        self.0.clone().map(Arc::new)
    }
}

fn entity(byte: u8) -> EntityId {
    EntityId::from_random_bytes([byte; 16])
}

fn asset() -> ManagedAssetId {
    ManagedAssetId::from_entity(entity(3))
}

fn theme_id() -> ThemeId {
    ThemeId::from_entity(entity(1))
}

/// A parish Theme that is Ordo Black apart from its two colors.
fn theme(text: Rgb, background: Background) -> Theme {
    let black = ordo_black();
    let settings = black.settings();
    let style = |role| settings.style(role).clone();
    let roles = RoleStyles {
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
        TextColors::uniform(text),
        background,
        settings.layout(),
        settings.safe_area(),
    )
    .expect("valid settings");
    Theme::new(
        theme_id(),
        "Custom",
        settings,
        RevisionId::from_entity(entity(2)),
    )
    .expect("a parish Theme")
}

fn picture(focal: (u8, u8), overlay: Option<(Rgb, u8)>, fallback: Rgb) -> Background {
    Background::Image {
        asset: asset(),
        focal: FocalPoint::new(focal.0, focal.1).expect("percent"),
        overlay: overlay.map(|(color, opacity)| Overlay::new(color, opacity).expect("percent")),
        fallback,
    }
}

fn image(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> DecodedImage {
    let rgba = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .flat_map(|(x, y)| pixel(x, y))
        .collect();
    DecodedImage::new(width, height, rgba).expect("a valid image")
}

fn opaque(color: Rgb) -> [u8; 4] {
    [color.r, color.g, color.b, 255]
}

fn resolve(background: Background, source: DecodedImage) -> ThemeResolution {
    resolve_theme(&theme(Rgb::WHITE, background), &Source(Ok(source)))
}

fn draw(content: &TemplateContent, theme: &ResolvedTheme) -> Frame {
    render_template(content, theme, TargetDensity::SCALE_100)
        .expect("the slide composes")
        .0
}

fn slide(kind: TemplateKind, body: &str) -> TemplateContent {
    TemplateContent {
        kind,
        header: None,
        body: body.to_owned(),
        footer: None,
        image: None,
    }
}

fn lyrics() -> TemplateContent {
    slide(TemplateKind::Lyrics, "Amahan namo")
}

fn raster(frame: &Frame, percent: u16) -> RasterizedFrame {
    let density = TargetDensity::from_percent(percent).expect("a density");
    rasterize(frame, density, &HashMap::new()).expect("the frame rasterizes")
}

fn pixel(raster: &RasterizedFrame, x: u32, y: u32) -> [u8; 4] {
    let at = ((y * raster.width() + x) * 4) as usize;
    raster.rgba()[at..at + 4].try_into().expect("four bytes")
}

/// The composed background of a resolution, read back through a frame with
/// no text.
fn plate_of(resolution: &ThemeResolution) -> RasterizedFrame {
    raster(
        &draw(&slide(TemplateKind::GeneralText, ""), &resolution.theme),
        100,
    )
}

fn every_pixel_is(raster: &RasterizedFrame, expected: [u8; 4]) -> bool {
    raster.rgba().chunks_exact(4).all(|pixel| pixel == expected)
}

#[test]
fn a_decoded_image_refuses_zero_sizes_wrong_lengths_and_too_many_pixels() {
    for (width, height) in [(0, 1), (1, 0)] {
        assert_eq!(
            DecodedImage::new(width, height, Vec::new()),
            Err(DecodedImageError::Empty)
        );
    }
    assert_eq!(
        DecodedImage::new(2, 1, vec![0; 7]),
        Err(DecodedImageError::WrongLength {
            expected: 8,
            actual: 7
        })
    );
    let width = u32::try_from(MAXIMUM_IMAGE_PIXELS + 1).expect("fits");
    assert_eq!(
        DecodedImage::new(width, 1, Vec::new()),
        Err(DecodedImageError::TooLarge { width, height: 1 })
    );
}

#[test]
fn ordo_black_needs_no_background_source() {
    let resolution = resolve_theme(&ordo_black(), &NoBackgrounds);
    assert_eq!(resolution.theme, ResolvedTheme::default());
    assert!(resolution.findings.is_empty());
}

#[test]
fn a_solid_theme_paints_its_colors_at_every_density() {
    let resolved = resolve_theme(&theme(GREEN, Background::Solid(BLUE)), &NoBackgrounds).theme;
    let frame = draw(&lyrics(), &resolved);
    for percent in [50, 100] {
        let raster = raster(&frame, percent);
        assert_eq!(pixel(&raster, 0, 0), opaque(BLUE));
        assert!(raster.rgba().chunks_exact(4).any(|p| p == opaque(GREEN)));
    }
}

#[test]
fn white_text_on_solid_black_adds_nothing_to_the_serialized_frame() {
    let resolved = resolve_theme(
        &theme(Rgb::WHITE, Background::Solid(Rgb::BLACK)),
        &NoBackgrounds,
    )
    .theme;
    let serialized = draw(&lyrics(), &resolved).serialize();
    assert!(!serialized.contains("text-color"));
    assert!(!serialized.contains("paint "));
}

#[test]
fn a_different_paint_is_serialized() {
    let resolved = resolve_theme(&theme(GREEN, Background::Solid(BLUE)), &NoBackgrounds).theme;
    let serialized = draw(&lyrics(), &resolved).serialize();
    assert!(serialized.contains("\ntext-color #005a00\n"));
    assert!(serialized.contains("\npaint solid #0000c8\n"));
}

#[test]
fn a_plate_keeps_the_fallback_color_for_surfaces_that_have_no_picture_yet() {
    let resolution = resolve(
        picture((50, 50), None, GREEN),
        image(4, 4, |_, _| opaque(RED)),
    );
    let frame = draw(&lyrics(), &resolution.theme);
    let BackgroundPaint::Plate(plate) = frame.paint() else {
        panic!("a usable picture paints a plate");
    };
    assert_eq!(plate.fallback(), GREEN);
}

#[test]
fn a_plate_serializes_as_a_digest_that_follows_its_pixels() {
    let line = |color| {
        let source = image(16, 9, |_, _| opaque(color));
        let resolved = resolve(picture((50, 50), None, Rgb::BLACK), source).theme;
        draw(&lyrics(), &resolved)
            .serialize()
            .lines()
            .find(|line| line.starts_with("paint plate "))
            .expect("a plate line")
            .to_owned()
    };
    assert_eq!(line(RED), line(RED));
    assert_ne!(line(RED), line(BLUE));
    assert!(line(RED).len() < 64);
}

#[test]
fn two_resolutions_of_one_theme_are_equal() {
    let resolved = || {
        let source = image(30, 20, |x, y| [x as u8 * 8, y as u8 * 12, 7, 200]);
        resolve(picture((10, 90), Some((RED, 30)), BLUE), source)
    };
    assert_eq!(resolved(), resolved());
}

#[test]
fn a_missing_or_corrupt_background_draws_like_a_solid_fallback_theme() {
    let solid = resolve_theme(&theme(Rgb::WHITE, Background::Solid(GREEN)), &NoBackgrounds).theme;
    for cause in [DegradedCause::Missing, DegradedCause::Corrupt] {
        let damaged = resolve_theme(
            &theme(Rgb::WHITE, picture((0, 0), Some((RED, 50)), GREEN)),
            &Source(Err(cause)),
        );
        assert_eq!(
            damaged.findings,
            [ThemeFinding::Degraded {
                theme: theme_id(),
                asset: asset(),
                cause
            }]
        );
        for kind in [TemplateKind::Lyrics, TemplateKind::Black] {
            let (expected, actual) = (
                draw(&lyrics_of(kind), &solid),
                draw(&lyrics_of(kind), &damaged.theme),
            );
            assert_eq!(expected, actual);
            assert_eq!(expected.serialize(), actual.serialize());
            assert_eq!(raster(&expected, 100).rgba(), raster(&actual, 100).rgba());
        }
    }
}

fn lyrics_of(kind: TemplateKind) -> TemplateContent {
    slide(kind, "Amahan namo")
}

#[test]
fn a_good_image_reports_the_domain_advisories() {
    let findings = |width, height| {
        let source = image(width, height, |_, _| opaque(RED));
        resolve(picture((50, 50), None, Rgb::BLACK), source).findings
    };
    assert!(findings(1920, 1080).is_empty());
    assert_eq!(
        findings(100, 400),
        domain::themes::image_findings(100, 400).expect("a size")
    );
}

#[test]
fn any_image_shape_covers_the_whole_canvas() {
    for (width, height) in [(1, 1), (100, 400), (400, 100), (16, 9), (1920, 1080)] {
        let source = image(width, height, |_, _| opaque(RED));
        let resolved = resolve(picture((50, 50), None, BLUE), source);
        assert!(
            every_pixel_is(&plate_of(&resolved), opaque(RED)),
            "{width}x{height}"
        );
    }
}

#[test]
fn an_image_of_canvas_size_is_painted_unchanged() {
    let source = |x: u32, y: u32| [(x % 251) as u8, (y % 241) as u8, 9, 255];
    let resolved = resolve(picture((0, 100), None, BLUE), image(1920, 1080, source));
    let plate = plate_of(&resolved);
    for (x, y) in [(0, 0), (1, 0), (977, 533), (1919, 1079)] {
        assert_eq!(pixel(&plate, x, y), source(x, y));
    }
}

#[test]
fn each_focal_corner_keeps_the_matching_region() {
    // A panorama is cropped left and right, a portrait top and bottom.
    for (x, y) in [(0, 0), (100, 0), (0, 100), (100, 100)] {
        let panorama = image(400, 100, |at, _| opaque(if at < 200 { RED } else { BLUE }));
        let resolved = resolve(picture((x, y), None, GREEN), panorama);
        let expected = if x == 0 { RED } else { BLUE };
        assert!(
            every_pixel_is(&plate_of(&resolved), opaque(expected)),
            "{x},{y}"
        );

        let portrait = image(100, 400, |_, at| opaque(if at < 200 { RED } else { BLUE }));
        let resolved = resolve(picture((x, y), None, GREEN), portrait);
        let expected = if y == 0 { RED } else { BLUE };
        assert!(
            every_pixel_is(&plate_of(&resolved), opaque(expected)),
            "{x},{y}"
        );
    }
}

#[test]
fn an_overlay_tints_the_image_by_its_opacity() {
    let plate = |overlay| {
        let source = image(16, 9, |_, _| opaque(RED));
        plate_of(&resolve(picture((50, 50), overlay, GREEN), source))
    };
    assert_eq!(plate(Some((BLUE, 0))), plate(None));
    assert!(every_pixel_is(&plate(Some((BLUE, 100))), opaque(BLUE)));
    assert!(every_pixel_is(&plate(Some((BLUE, 50))), [100, 0, 100, 255]));
}

#[test]
fn transparent_pixels_show_the_fallback_color() {
    let plate = |alpha| {
        let source = image(16, 9, |_, _| [200, 0, 0, alpha]);
        plate_of(&resolve(picture((50, 50), None, BLUE), source))
    };
    assert!(every_pixel_is(&plate(0), opaque(BLUE)));
    assert!(every_pixel_is(&plate(51), [40, 0, 160, 255]));

    // The hidden color of a transparent pixel never bleeds into its neighbor.
    let checker = image(4, 4, |x, y| {
        if (x + y) % 2 == 0 {
            [255, 255, 255, 0]
        } else {
            opaque(BLUE)
        }
    });
    let plate = plate_of(&resolve(picture((50, 50), None, BLUE), checker));
    assert!(every_pixel_is(&plate, opaque(BLUE)));
}

#[test]
fn the_plate_is_scaled_to_the_target_density() {
    let source = image(1920, 1080, |x, _| opaque(if x < 960 { RED } else { BLUE }));
    let resolved = resolve(picture((50, 50), None, GREEN), source);
    let frame = draw(&slide(TemplateKind::GeneralText, ""), &resolved.theme);
    for percent in [50_u16, 200] {
        let scaled = raster(&frame, percent);
        let (width, height) = (scaled.width(), scaled.height());
        assert_eq!(width, 1920 * u32::from(percent) / 100);
        assert_eq!(pixel(&scaled, 0, 0), opaque(RED));
        assert_eq!(pixel(&scaled, width - 1, height - 1), opaque(BLUE));
    }
}

#[test]
fn the_black_slide_is_pure_black_under_a_bright_theme() {
    let source = image(16, 9, |_, _| opaque(Rgb::WHITE));
    let bright = resolve_theme(
        &theme(RED, picture((50, 50), None, Rgb::WHITE)),
        &Source(Ok(source)),
    )
    .theme;
    let black = slide(TemplateKind::Black, "");
    let frame = draw(&black, &bright);
    assert_eq!(frame.paint(), &BackgroundPaint::Solid(Rgb::BLACK));
    assert_eq!(frame, draw(&black, &ResolvedTheme::default()));
    assert!(every_pixel_is(&raster(&frame, 100), [0, 0, 0, 255]));
    assert_eq!(contrast_finding(&frame), None);
}

#[test]
fn solid_colors_are_judged_by_their_contrast() {
    let finding = |text, background| {
        let theme = theme(text, Background::Solid(background));
        let resolved = resolve_theme(&theme, &NoBackgrounds).theme;
        contrast_finding(&draw(&lyrics(), &resolved))
    };
    assert_eq!(finding(Rgb::WHITE, Rgb::BLACK), None);
    assert_eq!(
        finding(BLUE, BLUE),
        Some(ThemeFinding::LowContrast {
            ratio: 1.0,
            level: ContrastLevel::TooLow
        })
    );
}

#[test]
fn a_frame_without_text_has_no_contrast_finding() {
    let theme = theme(BLUE, Background::Solid(BLUE));
    let resolved = resolve_theme(&theme, &NoBackgrounds).theme;
    let frame = draw(&slide(TemplateKind::GeneralText, ""), &resolved);
    assert_eq!(contrast_finding(&frame), None);
}

#[test]
fn any_text_color_can_be_judged_against_what_is_behind_a_frames_text() {
    let theme = theme(BLUE, Background::Solid(BLUE));
    let resolved = resolve_theme(&theme, &NoBackgrounds).theme;
    let frame = draw(&lyrics(), &resolved);
    let behind = BehindText::of(&frame).expect("text");
    assert_eq!(behind.worst_contrast(BLUE), 1.0);
    assert_eq!(
        behind.worst_contrast(Rgb::WHITE),
        contrast_ratio(Rgb::WHITE, BLUE)
    );
    let empty = draw(&slide(TemplateKind::GeneralText, ""), &resolved);
    assert!(BehindText::of(&empty).is_none());
}

#[test]
fn a_color_judged_over_a_picture_matches_the_finding_for_text_drawn_in_it() {
    // Grays from black to white under the text, so a gray ink falls among them.
    let source = image(1920, 1080, |x, y| {
        let gray = u8::try_from((x + y) % 256).expect("a byte");
        opaque(Rgb {
            r: gray,
            g: gray,
            b: gray,
        })
    });
    let background = picture((50, 50), None, Rgb::BLACK);
    let resolved = resolve(background.clone(), source.clone()).theme;
    let behind = BehindText::of(&draw(&lyrics(), &resolved)).expect("text");

    for ink in [Rgb::BLACK, BLUE, GREEN, RED, Rgb::WHITE] {
        let drawn = resolve_theme(&theme(ink, background.clone()), &Source(Ok(source.clone())));
        let finding = contrast_finding(&draw(&lyrics(), &drawn.theme));
        let Some(ThemeFinding::LowContrast { ratio, .. }) = finding else {
            panic!("{ink} reads badly on some gray: {finding:?}");
        };
        assert_eq!(behind.worst_contrast(ink), ratio, "{ink}");
    }
}

#[test]
fn a_bright_patch_counts_only_when_it_is_under_text() {
    let line = draw(&lyrics(), &ResolvedTheme::default()).body_lines()[0].clone();
    let under = (
        u32::try_from(line.x + line.width / 2).expect("on canvas"),
        u32::try_from(line.y).expect("on canvas") + line.height / 2,
    );
    let finding = |patch: (u32, u32)| {
        let source = image(1920, 1080, |x, y| {
            opaque(if (x, y) == patch {
                Rgb::WHITE
            } else {
                Rgb::BLACK
            })
        });
        let resolved = resolve(picture((50, 50), None, Rgb::BLACK), source);
        contrast_finding(&draw(&lyrics(), &resolved.theme))
    };
    assert_eq!(
        finding(under),
        Some(ThemeFinding::LowContrast {
            ratio: 1.0,
            level: ContrastLevel::TooLow
        })
    );
    assert_eq!(finding((0, 1079)), None);
}

/// Ordo Black's white text over a full-size dark picture that is white inside
/// each of `patches`, given as x, y, width, height.
fn patched(content: &TemplateContent, patches: &[(i32, i32, i32, i32)]) -> Frame {
    let picture_of = image(1920, 1080, |x, y| {
        let (x, y) = (x as i32, y as i32);
        let inside = patches
            .iter()
            .any(|&(px, py, w, h)| x >= px && x < px + w && y >= py && y < py + h);
        opaque(if inside { Rgb::WHITE } else { Rgb::BLACK })
    });
    let resolution = resolve(picture((50, 50), None, Rgb::BLACK), picture_of);
    draw(content, &resolution.theme)
}

fn too_low(frame: &Frame) -> bool {
    matches!(
        contrast_finding(frame),
        Some(ThemeFinding::LowContrast {
            level: ContrastLevel::TooLow,
            ..
        })
    )
}

#[test]
fn a_bright_strip_under_a_descender_or_beside_a_line_is_judged() {
    let clean = patched(&lyrics(), &[]);
    assert_eq!(contrast_finding(&clean), None);
    let line = &clean.body_lines()[0];
    let pad = (line.size / 8) as i32;
    let (bottom, height) = (line.y + line.height as i32, line.height as i32);
    for patch in [
        (line.x, bottom, line.width, pad),
        (line.x - pad, line.y, pad, height),
        (line.x + line.width, line.y, pad, height),
    ] {
        assert!(too_low(&patched(&lyrics(), &[patch])), "{patch:?}");
    }
}

#[test]
fn a_header_and_a_footer_are_judged_like_the_body() {
    let content = TemplateContent {
        header: Some("Announcements".to_owned()),
        footer: Some("Parish office".to_owned()),
        ..slide(TemplateKind::GeneralText, "Choir practice")
    };
    let clean = patched(&content, &[]);
    assert_eq!(contrast_finding(&clean), None);
    for line in [&clean.header_lines()[0], &clean.footer_lines()[0]] {
        let patch = (line.x, line.y, line.width, line.height as i32);
        assert!(too_low(&patched(&content, &[patch])), "{}", line.text);
    }
}

#[test]
fn the_fallback_color_that_shows_first_is_judged_with_the_picture() {
    let resolution = resolve(
        picture((50, 50), None, Rgb::WHITE),
        image(1920, 1080, |_, _| opaque(Rgb::BLACK)),
    );
    assert!(too_low(&draw(&lyrics(), &resolution.theme)));
}

#[test]
fn a_much_larger_picture_is_averaged_down_rather_than_sampled() {
    // Three source pixels per canvas pixel, the middle one black: reading only
    // near the middle would miss the white on both sides of it.
    let striped = image(5760, 3240, |x, _| {
        opaque(if x % 3 == 1 { Rgb::BLACK } else { Rgb::WHITE })
    });
    let resolution = resolve(picture((50, 50), None, Rgb::BLACK), striped);
    assert!(every_pixel_is(&plate_of(&resolution), [170, 170, 170, 255]));
}

#[test]
fn a_bright_strip_just_above_a_line_is_judged() {
    let line = patched(&lyrics(), &[]).body_lines()[0].clone();
    let pad = (line.size / 8) as i32;
    let patch = (line.x, line.y - pad, line.width, pad);
    assert!(too_low(&patched(&lyrics(), &[patch])));
}

#[test]
fn the_highest_ink_of_a_tall_or_stacked_accent_is_judged() {
    for body in ["\u{1EAA}", "A\u{302}\u{303}\u{301}\u{301}\u{301}"] {
        let content = slide(TemplateKind::Lyrics, body);
        let clean = patched(&content, &[]);
        let drawn = raster(&clean, 100);
        let top = (0..drawn.height())
            .find(|&y| (0..drawn.width()).any(|x| pixel(&drawn, x, y)[0] > 128))
            .expect("the text leaves ink") as i32;
        let line = &clean.body_lines()[0];
        let patch = (line.x - 40, top, line.width + 80, 1);
        assert!(
            too_low(&patched(&content, &[patch])),
            "{body:?}: ink from row {top}, line box from {}",
            line.y
        );
    }
}

#[test]
fn equal_plates_are_one_allocation_and_different_ones_are_not() {
    let plate = |color, fallback| {
        let resolution = resolve(
            picture((50, 50), None, fallback),
            image(4, 4, |_, _| opaque(color)),
        );
        match draw(&lyrics(), &resolution.theme).paint() {
            BackgroundPaint::Plate(plate) => Arc::clone(plate),
            BackgroundPaint::Solid(_) => panic!("a usable picture paints a plate"),
        }
    };
    let first = plate(RED, GREEN);
    assert!(Arc::ptr_eq(&first, &plate(RED, GREEN)));
    assert!(!Arc::ptr_eq(&first, &plate(BLUE, GREEN)));
    assert!(!Arc::ptr_eq(&first, &plate(RED, BLUE)));
}

#[test]
fn a_bright_patch_under_an_italic_initials_overhang_is_judged() {
    let content = TemplateContent {
        footer: Some("Amen".to_owned()),
        ..slide(TemplateKind::ReadingIdentification, "J")
    };
    let clean = patched(&content, &[]);
    let line = clean.body_lines()[0].clone();
    let pad = (line.size / 8) as i32;
    let drawn = raster(&clean, 100);
    // Rows above the reference's own margin.
    let rows = line.y as u32..(line.y + line.height as i32) as u32;
    let left = (0..drawn.width())
        .find(|&x| rows.clone().any(|y| pixel(&drawn, x, y)[0] > 64))
        .expect("the source leaves ink") as i32;
    assert!(
        left < line.x - pad,
        "the initial overhangs by more than the old margin: ink at {left}, line at {}",
        line.x
    );
    let patch = (left, line.y, line.x - pad - left, line.height as i32);
    assert!(too_low(&patched(&content, &[patch])), "{patch:?}");
}
