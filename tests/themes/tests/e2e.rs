//! T3.2 end-to-end acceptance: the specimens under Ordo Black and under a
//! parish Theme whose background image is damaged.
//!
//! The goldens in `tests/fixtures/themes/` change only when a reviewer runs
//! `ORDO_UPDATE_FIXTURES=1 cargo test -p themes-tests` and reviews the diff.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::PathBuf;

use domain::identity::{EntityId, ManagedAssetId, RevisionId, ThemeId};
use domain::presentation::ThemeKind;
use domain::themes::{
    Background, DegradedCause, FocalPoint, Rgb, RoleStyles, TextRole, Theme, ThemeError,
    ThemeFinding, ThemeSettings, distinct_findings, ordo_black,
};
use rendering::{
    BackgroundPaint, BackgroundSource, DecodedImage, Diagnostics, Frame, InstalledFaces,
    NoBackgrounds, SPECIMEN_IMAGE_ID, TargetDensity, TemplateContent, TemplateKind, rasterize,
    render_template, resolve_theme, specimens,
};

const FALLBACK: Rgb = Rgb {
    r: 40,
    g: 20,
    b: 60,
};
const PICTURE_WIDTH: u32 = 16;
const PICTURE_HEIGHT: u32 = 9;

/// Raw picture bytes, decoded the way a real source decodes a file.
struct StoredPicture(Vec<u8>);

impl BackgroundSource for StoredPicture {
    fn load(&self, _: ManagedAssetId) -> Result<DecodedImage, DegradedCause> {
        DecodedImage::new(PICTURE_WIDTH, PICTURE_HEIGHT, self.0.clone())
            .map_err(|_| DegradedCause::Corrupt)
    }
}

fn entity(byte: u8) -> EntityId {
    EntityId::from_random_bytes([byte; 16])
}

fn theme_id() -> ThemeId {
    ThemeId::from_entity(entity(1))
}

fn asset_id() -> ManagedAssetId {
    ManagedAssetId::from_entity(entity(3))
}

/// A parish Theme that is Ordo Black apart from its background.
fn parish_theme(background: Background) -> Theme {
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
        settings.colors(),
        background,
        settings.layout(),
        settings.safe_area(),
    )
    .expect("valid settings");
    Theme::new(
        theme_id(),
        "Parish picture",
        settings,
        RevisionId::from_entity(entity(2)),
    )
    .expect("a parish Theme")
}

fn picture_background() -> Background {
    Background::Image {
        asset: asset_id(),
        focal: FocalPoint::new(50, 50).expect("percentages"),
        overlay: None,
        fallback: FALLBACK,
    }
}

fn whole_picture() -> Vec<u8> {
    [200, 180, 40, 255].repeat((PICTURE_WIDTH * PICTURE_HEIGHT) as usize)
}

fn draw(content: &TemplateContent, theme: &Theme, source: &dyn BackgroundSource) -> Drawn {
    let resolution = resolve_theme(theme, source, &InstalledFaces::default());
    let (frame, diagnostics) =
        render_template(content, &resolution.theme, TargetDensity::SCALE_100)
            .expect("the specimen composes");
    Drawn {
        frame,
        diagnostics,
        findings: resolution.findings,
    }
}

struct Drawn {
    frame: Frame,
    diagnostics: Diagnostics,
    findings: Vec<ThemeFinding>,
}

/// The foreground picture of the image specimen, as PNG bytes.
fn foreground_images() -> HashMap<String, Vec<u8>> {
    let black = specimens()
        .into_iter()
        .next()
        .expect("at least one specimen");
    let small = TargetDensity::from_percent(10).expect("a density");
    let frame = draw(&black.content, &ordo_black(), &NoBackgrounds).frame;
    let png = rasterize(&frame, small, &HashMap::new())
        .expect("a text frame rasterizes")
        .encode_png()
        .expect("PNG bytes");
    HashMap::from([(SPECIMEN_IMAGE_ID.to_owned(), png)])
}

fn goldens_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fixtures/themes")
}

fn golden_text(drawn: &Drawn) -> String {
    let mut out = drawn.frame.serialize();
    out.push_str(&format!("warnings {}\n", drawn.diagnostics.warnings.len()));
    for warning in &drawn.diagnostics.warnings {
        out.push_str(&format!("warning {warning}\n"));
    }
    out
}

#[test]
fn the_specimens_cover_every_canonical_kind() {
    let listed: Vec<_> = specimens()
        .into_iter()
        .map(|specimen| {
            let labeled = specimen.content.header.is_some();
            (specimen.name, specimen.content.kind, labeled)
        })
        .collect();
    assert_eq!(
        listed,
        [
            ("celebration-title", TemplateKind::CelebrationTitle, true),
            (
                "song-identification",
                TemplateKind::SongIdentification,
                false
            ),
            ("lyrics-with-label", TemplateKind::Lyrics, true),
            ("lyrics-without-label", TemplateKind::Lyrics, false),
            ("response", TemplateKind::Response, true),
            (
                "reading-identification",
                TemplateKind::ReadingIdentification,
                false
            ),
            ("reading-passage", TemplateKind::ReadingPassage, false),
            ("psalm", TemplateKind::Psalm, true),
            ("general-text", TemplateKind::GeneralText, true),
            ("general-image", TemplateKind::GeneralImage, true),
        ]
    );
}

#[test]
fn ordo_black_renders_every_specimen_as_its_golden_with_no_parish_theme() {
    let bless = std::env::var_os("ORDO_UPDATE_FIXTURES").is_some();
    let images = foreground_images();
    let mut expected_files = BTreeSet::new();
    for specimen in specimens() {
        let drawn = draw(&specimen.content, &ordo_black(), &NoBackgrounds);
        assert_eq!(drawn.findings, [], "{}", specimen.name);
        assert_eq!(drawn.diagnostics.findings, [], "{}", specimen.name);
        rasterize(&drawn.frame, TargetDensity::SCALE_100, &images)
            .unwrap_or_else(|error| panic!("{} rasterizes: {error}", specimen.name));

        let file = format!("{}.txt", specimen.name);
        let path = goldens_dir().join(&file);
        let actual = golden_text(&drawn);
        if bless {
            fs::create_dir_all(goldens_dir()).expect("goldens dir is writable");
            fs::write(&path, &actual).expect("golden is writable");
        }
        let expected = fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("golden {file} must be readable: {error}"));
        let drift = actual
            .lines()
            .zip(expected.lines())
            .find(|(actual, expected)| actual != expected);
        assert!(
            actual == expected,
            "{file} drifted, first change: {drift:?}"
        );
        expected_files.insert(file);
    }
    let committed: BTreeSet<String> = fs::read_dir(goldens_dir())
        .expect("goldens dir exists")
        .map(|entry| {
            entry
                .expect("readable entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(committed, expected_files, "a golden has no specimen");
}

#[test]
fn a_damaged_theme_image_gives_complete_fallback_frames_and_one_degraded_finding() {
    let pictured = parish_theme(picture_background());
    let solid = parish_theme(Background::Solid(FALLBACK));
    let mut damaged = whole_picture();
    damaged.truncate(damaged.len() / 2);
    let damaged = StoredPicture(damaged);
    let images = foreground_images();

    // The intact picture is drawn, so the damage is what causes the fallback.
    let intact = draw(
        &specimens()[2].content,
        &pictured,
        &StoredPicture(whole_picture()),
    );
    assert!(matches!(intact.frame.paint(), BackgroundPaint::Plate(_)));

    let mut findings = Vec::new();
    for specimen in specimens() {
        let drawn = draw(&specimen.content, &pictured, &damaged);
        let expected = draw(&specimen.content, &solid, &NoBackgrounds);
        assert_eq!(
            drawn.frame.paint(),
            &BackgroundPaint::Solid(FALLBACK),
            "{}",
            specimen.name
        );
        assert_eq!(drawn.frame, expected.frame, "{}", specimen.name);
        let pixels = rasterize(&drawn.frame, TargetDensity::SCALE_100, &images)
            .expect("the fallback frame rasterizes");
        assert_eq!(&pixels.rgba()[..4], &[40, 20, 60, 255], "{}", specimen.name);
        assert!(
            pixels
                == rasterize(&expected.frame, TargetDensity::SCALE_100, &images)
                    .expect("the solid frame rasterizes"),
            "{} differs from the solid fallback frame",
            specimen.name
        );
        findings.extend(drawn.findings);
    }

    assert_eq!(
        distinct_findings(findings),
        [ThemeFinding::Degraded {
            theme: theme_id(),
            asset: asset_id(),
            cause: DegradedCause::Corrupt,
        }]
    );
}

#[test]
fn ordo_black_can_be_selected_and_duplicated_but_not_changed_or_removed() {
    let mut black = ordo_black();
    let selected = black.clone();
    let revision = RevisionId::from_entity(entity(4));

    assert_eq!(selected.kind(), ThemeKind::Fallback);
    assert_eq!(
        resolve_theme(&selected, &NoBackgrounds, &InstalledFaces::default()).findings,
        []
    );
    let copy = black
        .duplicate(theme_id(), revision, "Parish black")
        .expect("Ordo Black duplicates");
    assert_eq!(copy.kind(), ThemeKind::Custom);
    assert_eq!(copy.settings(), black.settings());

    let settings = parish_theme(Background::Solid(FALLBACK)).settings().clone();
    assert_eq!(black.edit(settings, revision), Err(ThemeError::Protected));
    assert_eq!(black.rename("Mine", revision), Err(ThemeError::Protected));
    assert_eq!(black.check_archive(), Err(ThemeError::Protected));
    assert_eq!(black.check_delete(), Err(ThemeError::Protected));
    assert_eq!(black, selected);
}
