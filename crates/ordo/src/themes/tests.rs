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
use gpui::TestAppContext;
use rendering::{ResolvedTheme, TemplateContent, TemplateKind};
use storage::{AssetUpload, ManagedAssetRecord, NewTheme, StorageError, ThemeRecord};

use super::{
    compose, install, parish_theme, refresh,
    runtime::{Picture, StoreFuture, ThemeSource, install_source},
};
use crate::{
    performance::hot_path,
    songs::{
        StorageSlot,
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

fn png() -> Vec<u8> {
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
        let picture = self.picture.clone();
        Box::pin(async move { Ok(picture) })
    }
}

/// A stored Theme record, told apart by `n`.
fn record(settings: ThemeSettings, n: u8, with_picture: bool) -> ThemeRecord {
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
