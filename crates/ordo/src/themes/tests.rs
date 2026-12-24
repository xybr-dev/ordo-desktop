//! Behaviour of the parish default Theme over a real parish store, with a
//! test double where the order of answers or the picture bytes matter.

use std::{cell::RefCell, collections::VecDeque, io::Cursor, path::Path, rc::Rc, time::Duration};

use domain::{
    identity::{EntityId, ManagedAssetId, RevisionId, ThemeId},
    themes::{
        Background, DegradedCause, FocalPoint, Lettering, Rgb, RoleStyle, RoleStyles, TextColors,
        TextRole, Theme, ThemeFinding, ThemeSettings, ordo_black,
    },
};
use gpui::{AppContext as _, TestAppContext};
use rendering::{ResolvedTheme, TemplateContent, TemplateKind};
use storage::{AssetUpload, ManagedAssetRecord, NewTheme, StorageError, ThemeRecord};

use super::{
    compose, follow, install, parish_theme, refresh,
    runtime::{Picture, StoreFuture, ThemeSource, decode_within, install_source, publish_now},
};
use crate::{
    history::slides::SlideFrames,
    performance::hot_path,
    songs::{
        LibraryState, LibraryStore, StorageSlot,
        choirs::tests::{open_parish, temp_dir},
        lyrics::tests::{at, entity},
    },
};

const GREEN: Rgb = Rgb {
    r: 0x1b,
    g: 0x6e,
    b: 0x3a,
};

/// Ordo Black's settings with `lyrics` sizes and `background`.
pub(crate) fn settings(lyrics: &[u32], background: Background) -> ThemeSettings {
    let black = ordo_black();
    let style = |role| black.settings().style(role).clone();
    let roles = RoleStyles {
        lyrics: RoleStyle::new(lyrics.to_vec(), Lettering::atkinson(800)).expect("sizes"),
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
    ThemeSettings::new(
        roles,
        TextColors::uniform(GREEN),
        background,
        black.settings().layout(),
        black.settings().safe_area(),
    )
    .expect("valid settings")
}

/// Lyrics so large that a long line no longer fits.
pub(crate) fn large() -> ThemeSettings {
    settings(&[150], Background::Solid(Rgb::BLACK))
}

/// A picture Theme. Storage replaces the asset with the uploaded one.
fn pictured() -> ThemeSettings {
    settings(
        &[96, 64],
        Background::Image {
            asset: ManagedAssetId::from_entity(EntityId::from_random_bytes([3; 16])),
            focal: FocalPoint::new(50, 50).expect("percent"),
            overlay: None,
            fallback: GREEN,
        },
    )
}

pub(crate) fn png() -> Vec<u8> {
    encoded(image::ImageFormat::Png)
}

/// A small busy picture, so cutting its file short loses pixels.
fn encoded(format: image::ImageFormat) -> Vec<u8> {
    let pixels = image::RgbImage::from_fn(64, 36, |x, y| {
        image::Rgb([(x * 37 + y) as u8, (y * 91 + x) as u8, (x * y) as u8])
    });
    let mut bytes = Vec::new();
    pixels
        .write_to(&mut Cursor::new(&mut bytes), format)
        .expect("encoded");
    bytes
}

/// A PNG that only claims to be larger than any picture Ordo reads.
fn oversized() -> Vec<u8> {
    let mut bytes = png();
    bytes[16..20].copy_from_slice(&20_000u32.to_be_bytes());
    bytes[20..24].copy_from_slice(&20_000u32.to_be_bytes());
    // The header chunk carries its own checksum.
    let checksum = crc32(&bytes[12..29]).to_be_bytes();
    bytes[29..33].copy_from_slice(&checksum);
    bytes
}

fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |crc, _| {
            (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg())
        })
    })
}

/// Stores a Theme and makes it the parish default.
pub(crate) fn store_default(
    cx: &mut TestAppContext,
    slot: &StorageSlot,
    settings: ThemeSettings,
    picture: Option<Vec<u8>>,
) -> ThemeRecord {
    let created = slot
        .with(|storage| {
            storage.create_theme(NewTheme {
                name: "Parish".to_owned(),
                settings,
                background: picture.map(|bytes| AssetUpload {
                    bytes,
                    media_type: "image/png".to_owned(),
                }),
            })
        })
        .expect("open");
    let record = cx
        .foreground_executor()
        .block_test(created)
        .expect("created");
    let set = slot
        .with(|storage| storage.set_default_theme(Some(record.theme.id())))
        .expect("open");
    cx.foreground_executor().block_test(set).expect("default");
    record
}

/// A parish with its Theme loader, over the real store.
fn parish(cx: &mut TestAppContext, tag: &str) -> (std::path::PathBuf, StorageSlot) {
    cx.executor().allow_parking();
    let dir = temp_dir(tag);
    let (slot, _store) = open_parish(cx, &dir);
    cx.update(|cx| install(slot.clone(), cx));
    (dir, slot)
}

fn close(cx: &mut TestAppContext, slot: &StorageSlot, dir: &Path) {
    cx.foreground_executor().block_test(slot.shutdown());
    let _ = std::fs::remove_dir_all(dir);
}

/// Runs a load to its end.
fn load(cx: &mut TestAppContext, done: impl Fn(&super::ParishTheme) -> bool) -> super::ParishTheme {
    cx.update(refresh);
    for _ in 0..400 {
        cx.run_until_parked();
        let now = cx.update(|cx| parish_theme(cx));
        if done(&now) {
            return now;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("the Theme did not load");
}

fn slide() -> TemplateContent {
    TemplateContent {
        kind: TemplateKind::Lyrics,
        header: None,
        body: "Ave Maria".to_owned(),
        footer: None,
        image: None,
    }
}

/// Publishes the large Theme at once.
pub(crate) fn publish_large(cx: &mut gpui::App) {
    publish_now(&theme(large(), 1), cx);
}

/// Publishes Ordo Black at once.
pub(crate) fn publish_black(cx: &mut gpui::App) {
    publish_now(&ordo_black(), cx);
}

/// Publishes the large Theme through a source of its own.
pub(crate) fn show_large_theme(cx: &mut gpui::App) {
    let (source, answers) = Gated::new(Err(DegradedCause::Missing));
    install_source(source, cx);
    refresh(cx);
    answers.send(Ok(Some(record(large(), 1, false))));
}

#[gpui::test]
fn a_fresh_parish_draws_with_ordo_black(cx: &mut TestAppContext) {
    let (dir, slot) = parish(cx, "theme-fresh");
    cx.update(refresh);
    for _ in 0..40 {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    let now = cx.update(|cx| parish_theme(cx));
    assert_eq!(**now.theme(), ResolvedTheme::default());
    assert_eq!((now.id(), now.generation()), (None, 0));
    assert!(now.error().is_none() && now.findings().is_empty());
    close(cx, &slot, &dir);
}

#[gpui::test]
fn a_stored_default_changes_the_composed_frame(cx: &mut TestAppContext) {
    let (dir, slot) = parish(cx, "theme-frame");
    let record = store_default(cx, &slot, large(), None);
    let now = load(cx, |now| now.generation() == 1);
    assert_eq!(now.id(), Some(record.theme.id()));
    assert_eq!(now.revision(), Some(record.theme.revision()));
    assert_ne!(
        compose(&slide(), now.theme())
            .expect("composed")
            .serialize(),
        compose(&slide(), &ResolvedTheme::default())
            .expect("composed")
            .serialize()
    );
    close(cx, &slot, &dir);
}

#[gpui::test]
fn loading_the_same_default_again_publishes_no_new_generation(cx: &mut TestAppContext) {
    let (dir, slot) = parish(cx, "theme-same");
    store_default(cx, &slot, pictured(), Some(png()));
    let first = load(cx, |now| now.generation() == 1);
    cx.update(refresh);
    for _ in 0..40 {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    let second = cx.update(|cx| parish_theme(cx));
    assert_eq!(second.generation(), 1);
    assert!(std::sync::Arc::ptr_eq(first.theme(), second.theme()));
    close(cx, &slot, &dir);
}

#[gpui::test]
fn the_picture_is_an_image_before_the_theme_is_published(cx: &mut TestAppContext) {
    let (dir, slot) = parish(cx, "theme-picture");
    for (format, turn) in [(image::ImageFormat::Png, 1), (image::ImageFormat::Jpeg, 2)] {
        store_default(cx, &slot, pictured(), Some(encoded(format)));
        let now = load(cx, |now| now.generation() == turn);
        assert!(
            now.findings()
                .iter()
                .all(|finding| !matches!(finding, ThemeFinding::Degraded { .. }))
        );
        let plate = now.theme().plate().expect("a plate").clone();
        assert!(
            cx.update(|cx| crate::plate_images::plate_image(&plate, cx))
                .is_some()
        );
    }
    close(cx, &slot, &dir);
}

fn degraded(now: &super::ParishTheme) -> Option<DegradedCause> {
    now.findings().iter().find_map(|finding| match finding {
        ThemeFinding::Degraded { cause, .. } => Some(*cause),
        _ => None,
    })
}

#[gpui::test]
fn an_absent_or_changed_picture_file_gives_the_fallback_color(cx: &mut TestAppContext) {
    for (tag, absent) in [("theme-absent", true), ("theme-changed", false)] {
        cx.update(|cx| cx.set_global(super::ParishTheme::default()));
        let (dir, slot) = parish(cx, tag);
        let record = store_default(cx, &slot, pictured(), Some(png()));
        let asset = record.background.expect("a picture").id;
        let file = std::fs::read_dir(dir.join("assets"))
            .expect("assets")
            .map(|entry| entry.expect("entry").path())
            .find(|path| path.to_string_lossy().contains(&asset.to_string()))
            .expect("the asset file");
        if absent {
            std::fs::remove_file(file).expect("removed");
        } else {
            std::fs::write(file, b"other bytes").expect("written");
        }
        let now = load(cx, |now| now.generation() == 1);
        assert!(now.theme().plate().is_none() && now.error().is_none());
        assert_eq!(
            degraded(&now),
            Some(if absent {
                DegradedCause::Missing
            } else {
                DegradedCause::Corrupt
            })
        );
        close(cx, &slot, &dir);
    }
}

#[gpui::test]
fn an_undecodable_or_oversized_picture_gives_the_fallback_color(cx: &mut TestAppContext) {
    let cut = |format| {
        let mut bytes = encoded(format);
        bytes.truncate(bytes.len() / 2);
        bytes
    };
    let cases = [
        ("a cut PNG", cut(image::ImageFormat::Png)),
        ("a cut JPEG", cut(image::ImageFormat::Jpeg)),
        ("not a picture", b"not a picture".to_vec()),
        ("too many pixels", oversized()),
    ];
    for (name, bytes) in cases {
        let (source, answers) = Gated::new(Ok(bytes));
        cx.update(|cx| install_source(source, cx));
        let before = cx.update(|cx| parish_theme(cx)).generation();
        cx.update(refresh);
        answers.send(Ok(Some(record(pictured(), 1, true))));
        cx.run_until_parked();
        let now = cx.update(|cx| parish_theme(cx));
        assert_eq!(now.generation(), before + 1, "{name}");
        assert!(now.theme().plate().is_none(), "{name}");
        assert_eq!(degraded(&now), Some(DegradedCause::Corrupt), "{name}");
        cx.update(|cx| cx.set_global(super::ParishTheme::default()));
    }
}

/// A source whose answers are given by the test, in any order.
struct Gated {
    picture: Picture,
    /// Why the picture cannot be read at all, when it cannot.
    unreadable: RefCell<Option<StorageError>>,
    waiting: RefCell<VecDeque<Answer>>,
}

type Answer = async_channel::Receiver<Result<Option<ThemeRecord>, StorageError>>;
type Sender = async_channel::Sender<Result<Option<ThemeRecord>, StorageError>>;

/// Makes and answers the requests of a [`Gated`] source.
struct Answers(Rc<Gated>, RefCell<VecDeque<Sender>>);

impl Gated {
    fn new(picture: Picture) -> (Rc<Self>, Answers) {
        let source = Rc::new(Self {
            picture,
            unreadable: RefCell::default(),
            waiting: RefCell::default(),
        });
        let answers = Answers(source.clone(), RefCell::default());
        answers.prepare();
        (source, answers)
    }
}

impl Answers {
    /// Makes ready the answer to one more request.
    fn prepare(&self) {
        let (sender, receiver) = async_channel::bounded(1);
        self.0.waiting.borrow_mut().push_back(receiver);
        self.1.borrow_mut().push_back(sender);
    }

    /// Answers the oldest request not yet answered. A request that was
    /// dropped no longer listens.
    fn send(&self, answer: Result<Option<ThemeRecord>, StorageError>) {
        let sender = self.1.borrow_mut().pop_front().expect("a request");
        let _ = sender.try_send(answer);
    }
}

impl ThemeSource for Gated {
    fn default_theme(&self) -> StoreFuture<Option<ThemeRecord>> {
        let answer = self.waiting.borrow_mut().pop_front().expect("prepared");
        Box::pin(async move { answer.recv().await.expect("answered") })
    }

    fn picture(&self, _: ManagedAssetId) -> StoreFuture<Picture> {
        let answer = match self.unreadable.borrow().clone() {
            Some(error) => Err(error),
            None => Ok(self.picture.clone()),
        };
        Box::pin(async move { answer })
    }
}

/// A stored Theme record, told apart by `n`.
pub(crate) fn record(settings: ThemeSettings, n: u8, with_picture: bool) -> ThemeRecord {
    let Background::Image { asset, .. } = *settings.background() else {
        return ThemeRecord {
            theme: theme(settings, n),
            background: None,
            created_at: at(),
            archived_at: None,
            is_parish_default: true,
        };
    };
    ThemeRecord {
        theme: theme(settings, n),
        background: with_picture.then(|| ManagedAssetRecord {
            id: asset,
            sha256: domain::presentation::ContentHash::from_bytes([0; 32]),
            byte_len: 1,
            media_type: "image/png".to_owned(),
            created_at: at(),
        }),
        created_at: at(),
        archived_at: None,
        is_parish_default: true,
    }
}

fn theme(settings: ThemeSettings, n: u8) -> Theme {
    Theme::new(
        ThemeId::from_entity(entity(n)),
        "Parish",
        settings,
        RevisionId::from_entity(entity(n)),
    )
    .expect("a parish Theme")
}

#[gpui::test]
fn the_newer_of_two_loads_stands_when_the_older_answers_last(cx: &mut TestAppContext) {
    let (source, answers) = Gated::new(Err(DegradedCause::Missing));
    cx.update(|cx| install_source(source, cx));
    cx.update(refresh);
    cx.run_until_parked();
    answers.prepare();
    cx.update(refresh);
    cx.run_until_parked();
    let older = answers.1.borrow_mut().pop_front().expect("the older");
    answers.send(Ok(Some(record(large(), 2, false))));
    cx.run_until_parked();
    let _ = older.try_send(Ok(Some(record(large(), 1, false))));
    cx.run_until_parked();
    let now = cx.update(|cx| parish_theme(cx));
    assert_eq!(now.id(), Some(ThemeId::from_entity(entity(2))));
    assert_eq!(now.generation(), 1);
}

#[gpui::test]
fn a_damaged_default_gives_ordo_black_and_keeps_the_error(cx: &mut TestAppContext) {
    let damage = StorageError::RevisionIntegrity {
        id: RevisionId::from_entity(entity(5)),
    };
    let (source, answers) = Gated::new(Err(DegradedCause::Missing));
    cx.update(|cx| install_source(source, cx));
    cx.update(refresh);
    answers.send(Err(damage.clone()));
    cx.run_until_parked();
    let now = cx.update(|cx| parish_theme(cx));
    assert_eq!(**now.theme(), ResolvedTheme::default());
    assert_eq!((now.id(), now.generation()), (None, 0));
    assert_eq!(now.error(), Some(&damage));
}

#[gpui::test]
fn a_failed_reload_keeps_the_loaded_theme(cx: &mut TestAppContext) {
    let (source, answers) = Gated::new(Err(DegradedCause::Missing));
    cx.update(|cx| install_source(source, cx));
    cx.update(refresh);
    answers.send(Ok(Some(record(large(), 1, false))));
    cx.run_until_parked();
    answers.prepare();
    cx.update(refresh);
    answers.send(Err(StorageError::Busy));
    cx.run_until_parked();
    let now = cx.update(|cx| parish_theme(cx));
    assert_eq!(now.id(), Some(ThemeId::from_entity(entity(1))));
    assert_eq!(now.generation(), 1);
    assert_eq!(now.error(), Some(&StorageError::Busy));
}

#[gpui::test]
fn asking_for_a_load_does_no_storage_or_decoding_at_once(cx: &mut TestAppContext) {
    let (dir, slot) = parish(cx, "theme-hot-path");
    store_default(cx, &slot, pictured(), Some(png()));
    hot_path::take_violations();
    cx.update(|cx| {
        let _scope = hot_path::enter();
        refresh(cx);
    });
    assert_eq!(hot_path::take_violations(), Vec::new());
    load(cx, |now| now.generation() == 1);
    close(cx, &slot, &dir);
}

/// Loads a pictured Theme whose picture file holds `bytes`.
fn show_picture(cx: &mut TestAppContext, bytes: Vec<u8>) -> super::ParishTheme {
    let (source, answers) = Gated::new(Ok(bytes));
    cx.update(|cx| {
        cx.set_global(super::ParishTheme::default());
        install_source(source, cx);
        refresh(cx);
    });
    answers.send(Ok(Some(record(pictured(), 1, true))));
    cx.run_until_parked();
    cx.update(|cx| parish_theme(cx))
}

/// `jpeg` with an APP1 segment holding `payload` right after its start.
fn with_app1(jpeg: &[u8], payload: &[u8]) -> Vec<u8> {
    let length = u16::try_from(payload.len() + 2).expect("a short segment");
    let mut bytes = jpeg[..2].to_vec();
    bytes.extend([0xFF, 0xE1]);
    bytes.extend(length.to_be_bytes());
    bytes.extend(payload);
    bytes.extend(&jpeg[2..]);
    bytes
}

#[gpui::test]
fn a_jpeg_with_more_bytes_after_its_end_marker_is_read(cx: &mut TestAppContext) {
    let mut bytes = encoded(image::ImageFormat::Jpeg);
    bytes.extend([b'x', 0xFF, 0xDA, b'x', b'x']);
    let now = show_picture(cx, bytes);
    assert_eq!(degraded(&now), None);
    assert!(now.theme().plate().is_some());
}

#[gpui::test]
fn a_cut_jpeg_with_a_whole_thumbnail_is_corrupt(cx: &mut TestAppContext) {
    let jpeg = encoded(image::ImageFormat::Jpeg);
    let mut bytes = with_app1(&jpeg, &jpeg);
    bytes.truncate(bytes.len() - jpeg.len() / 3);
    let now = show_picture(cx, bytes);
    assert_eq!(degraded(&now), Some(DegradedCause::Corrupt));
}

#[gpui::test]
fn a_rotated_jpeg_is_turned_upright(cx: &mut TestAppContext) {
    // Red on the left and blue on the right, to be turned a quarter clockwise.
    let pixels = image::RgbImage::from_fn(64, 36, |x, _| {
        image::Rgb(if x < 32 { [255, 0, 0] } else { [0, 0, 255] })
    });
    let mut jpeg = Vec::new();
    pixels
        .write_to(&mut Cursor::new(&mut jpeg), image::ImageFormat::Jpeg)
        .expect("encoded");
    // An EXIF block with one entry: orientation 6.
    let exif = b"Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
    let now = show_picture(cx, with_app1(&jpeg, exif));
    let plate = now.theme().plate().expect("a plate");
    let red_at = |x: usize, y: usize| plate.rgba()[(y * 1920 + x) * 4] > 128;
    assert!(red_at(100, 100) && red_at(1800, 100), "the top is red");
    assert!(
        !red_at(100, 980) && !red_at(1800, 980),
        "the bottom is blue"
    );
}

#[test]
fn a_picture_with_more_pixels_than_the_limit_is_refused() {
    assert!(decode_within(&png(), 64 * 36).is_ok());
    assert_eq!(
        decode_within(&png(), 64 * 36 - 1).err(),
        Some(DegradedCause::Corrupt)
    );
}

#[gpui::test]
fn a_picture_that_cannot_be_read_leaves_the_fallback_color_and_the_error(cx: &mut TestAppContext) {
    let (source, answers) = Gated::new(Ok(png()));
    *source.unreadable.borrow_mut() = Some(StorageError::Busy);
    cx.update(|cx| {
        install_source(source, cx);
        refresh(cx);
    });
    answers.send(Ok(Some(record(pictured(), 1, true))));
    cx.run_until_parked();
    let now = cx.update(|cx| parish_theme(cx));
    assert_eq!(now.id(), Some(ThemeId::from_entity(entity(1))));
    assert_eq!(now.generation(), 1);
    assert!(now.theme().plate().is_none());
    assert_eq!(degraded(&now), Some(DegradedCause::Missing));
    assert_eq!(now.error(), Some(&StorageError::Busy));
}

#[gpui::test]
fn a_default_that_looks_the_same_takes_its_identity_without_a_new_generation(
    cx: &mut TestAppContext,
) {
    let (source, answers) = Gated::new(Err(DegradedCause::Missing));
    cx.update(|cx| install_source(source, cx));
    cx.update(refresh);
    answers.send(Ok(Some(record(large(), 1, false))));
    cx.run_until_parked();
    let first = cx.update(|cx| parish_theme(cx));
    answers.prepare();
    cx.update(refresh);
    answers.send(Ok(Some(record(large(), 2, false))));
    cx.run_until_parked();
    let now = cx.update(|cx| parish_theme(cx));
    assert_eq!(now.id(), Some(ThemeId::from_entity(entity(2))));
    assert_eq!(now.revision(), Some(RevisionId::from_entity(entity(2))));
    assert_eq!(now.generation(), 1);
    assert!(std::sync::Arc::ptr_eq(first.theme(), now.theme()));
}

#[gpui::test]
fn the_image_of_a_picture_nothing_shows_is_released(cx: &mut TestAppContext) {
    // Equal plates are one allocation across the process, so this picture is
    // one no other test holds.
    let mut own = Vec::new();
    image::RgbImage::from_pixel(64, 36, image::Rgb([9, 201, 77]))
        .write_to(&mut Cursor::new(&mut own), image::ImageFormat::Png)
        .expect("encoded");
    let shown = show_picture(cx, own);
    assert!(shown.theme().plate().is_some());
    drop(shown);
    assert_eq!(cx.update(crate::plate_images::conversions_and_held).1, 1);
    let (source, answers) = Gated::new(Err(DegradedCause::Missing));
    cx.update(|cx| {
        install_source(source, cx);
        refresh(cx);
    });
    answers.send(Ok(Some(record(large(), 2, false))));
    cx.run_until_parked();
    assert_eq!(cx.update(crate::plate_images::conversions_and_held).1, 0);
}

/// A view that counts how often it is drawn.
struct Drawn {
    times: Rc<std::cell::Cell<usize>>,
    frames: Option<gpui::Entity<SlideFrames>>,
}

impl gpui::Render for Drawn {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        self.times.set(self.times.get() + 1);
        if let Some(frames) = &self.frames {
            frames.read(cx).held();
        }
        gpui::div()
    }
}

#[gpui::test]
fn a_theme_swap_draws_again_only_what_uses_the_theme(cx: &mut TestAppContext) {
    let frames = cx.new(SlideFrames::new);
    let mut open = |frames| {
        let times = Rc::new(std::cell::Cell::new(0));
        let view = Drawn {
            times: times.clone(),
            frames,
        };
        cx.add_window(|_, _| view);
        times
    };
    let bystander = open(None);
    let slides = open(Some(frames));
    cx.run_until_parked();
    let before = (bystander.get(), slides.get());
    cx.update(publish_large);
    cx.run_until_parked();
    assert_eq!(bystander.get(), before.0);
    assert!(slides.get() > before.1);
}

/// A parish folder whose default Theme is already stored.
fn stored_parish(cx: &mut TestAppContext, tag: &str) -> std::path::PathBuf {
    cx.executor().allow_parking();
    let dir = temp_dir(tag);
    let (slot, _store) = open_parish(cx, &dir);
    store_default(cx, &slot, large(), None);
    cx.foreground_executor().block_test(slot.shutdown());
    dir
}

/// Waits for the first load to be published.
fn wait_for_default(cx: &mut TestAppContext) {
    for _ in 0..400 {
        cx.run_until_parked();
        if cx.update(|cx| parish_theme(cx)).generation() == 1 {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("the default was not loaded");
}

#[gpui::test]
fn the_default_is_loaded_once_a_store_that_is_still_opening_is_ready(cx: &mut TestAppContext) {
    let dir = stored_parish(cx, "theme-follow");
    let slot = StorageSlot::new();
    let store = cx.new(|cx| LibraryStore::open(dir.clone(), slot.clone(), cx));
    cx.update(|cx| {
        assert_eq!(*store.read(cx).state(), LibraryState::Loading);
        install(slot.clone(), cx);
        follow(&store, cx);
    });
    wait_for_default(cx);
    close(cx, &slot, &dir);
}

#[gpui::test]
fn the_app_start_loads_the_parish_default(cx: &mut TestAppContext) {
    let dir = stored_parish(cx, "theme-app-start");
    let preferences = dir.join("preferences.json");
    let runtime = cx.update(|cx| {
        crate::open_runtime(
            cx,
            &preferences,
            Some(Ok(dir.clone())),
            crate::GpuiDisplaySource,
        )
        .expect("the runtime opens")
    });
    wait_for_default(cx);
    runtime
        .operator()
        .update(cx, |_, window, _| window.remove_window())
        .expect("the operator window is open");
    cx.run_until_parked();
    let _ = std::fs::remove_dir_all(dir);
}
