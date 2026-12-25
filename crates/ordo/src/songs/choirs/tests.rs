//! Behavior of the Choirs workspace through the shell that hosts it. Tests
//! that write run over a real store in a temporary directory; the rest read a
//! `LibraryStore::with_library` store, whose empty slot also stands in for a
//! storage that cannot be reached.

use std::{path::PathBuf, time::Duration};

use domain::{
    identity::{ArrangementId, ChoirId, EntityId, SongId, Timestamp},
    song_library::{ArrangementDraft, ChoirDraft, Evidence, SectionDraft, SongDraft, SongLibrary},
};
use gpui::{
    AppContext as _, Entity, Focusable, Modifiers, TestAppContext, VisualTestContext, px, size,
};
use storage::{NewArrangement, NewChoir, NewSection, NewSong, Storage, StorageConfig};

use super::{ChoirsWorkspace, Offer, offer};
use crate::{
    BUILD_IDENTITY,
    edit_session::SaveState,
    shell::{ShellView, rail::Destination},
    songs::{LibraryState, LibraryStore, StorageSlot},
};

pub(crate) fn entity(n: u16) -> EntityId {
    let [low, high] = n.to_le_bytes();
    let mut bytes = [high; 16];
    bytes[0] = low;
    EntityId::from_random_bytes(bytes)
}

pub(crate) fn at() -> Timestamp {
    Timestamp::from_millis(1_760_000_000_000)
}

/// What the in-memory library below holds.
pub(crate) struct Memory {
    pub library: SongLibrary,
    pub koro: ChoirId,
    pub old: ChoirId,
}

/// Three Choirs (one archived) and three Arrangements over two Songs, two of
/// them naming "Koro Sto. Niño" alone and one shared with "Youth Choir".
pub(crate) fn memory() -> Memory {
    let mut library = SongLibrary::new();
    let koro = ChoirId::from_entity(entity(1));
    let youth = ChoirId::from_entity(entity(2));
    let old = ChoirId::from_entity(entity(3));
    for (id, name) in [
        (koro, "Koro Sto. Niño"),
        (youth, "Youth Choir"),
        (old, "Old Choir"),
    ] {
        library
            .create_choir(id, at(), ChoirDraft::named(name))
            .expect("choir");
    }
    library.archive_choir(old, at()).expect("archive");
    let mut song = |n: u16, title: &str| {
        let id = SongId::from_entity(entity(n));
        library
            .create_song(id, at(), SongDraft::titled(title))
            .expect("song");
        id
    };
    let panis = song(10, "Panis Angelicus");
    let ave = song(11, "Ave Maria");
    let mut arrangement = |n: u16, song, title: &str, language: &str, choirs: Vec<ChoirId>| {
        let section = domain::identity::SectionId::from_entity(entity(n + 1));
        library
            .create_arrangement(
                ArrangementId::from_entity(entity(n)),
                song,
                at(),
                ArrangementDraft {
                    title: Some(title.to_owned()),
                    languages: vec![language.to_owned()],
                    rendition_attribution: None,
                    notes: None,
                    occasions: Vec::new(),
                    sections: vec![SectionDraft::labeled(section, "Verse 1", "Lyric line")],
                    sequence: vec![domain::song_library::OccurrenceDraft::new(
                        domain::identity::OccurrenceId::from_entity(entity(n + 2)),
                        section,
                    )],
                },
                choirs,
            )
            .expect("arrangement");
    };
    arrangement(20, panis, "Latin SATB", "Latin", vec![koro]);
    arrangement(30, panis, "Cebuano", "Cebuano", vec![koro, youth]);
    arrangement(40, ave, "Ave Maria SATB", "Latin", vec![koro]);
    Memory { library, koro, old }
}

/// A shell on Library over `store`, sized like a projector-side laptop.
pub(crate) fn open_store(
    cx: &mut TestAppContext,
    store: Entity<LibraryStore>,
) -> (Entity<ShellView>, &mut VisualTestContext) {
    cx.update(crate::init_ui).expect("ui");
    let (shell, cx) = cx.add_window_view(|window, cx| {
        let mut shell = ShellView::new(BUILD_IDENTITY, window, cx);
        shell.set_library_store(store, window, cx);
        shell.open(Destination::Library, window, cx);
        window.activate_window();
        let focus = shell.focus_handle(cx);
        window.focus(&focus, cx);
        shell
    });
    cx.simulate_resize(size(px(1920.0), px(1080.0)));
    cx.run_until_parked();
    (shell, cx)
}

/// A shell over `library` with the Choirs view showing.
fn open_choirs(
    cx: &mut TestAppContext,
    library: SongLibrary,
) -> (Entity<ShellView>, &mut VisualTestContext) {
    let store = cx.new(|cx| LibraryStore::with_library(library, cx));
    let (shell, cx) = open_store(cx, store);
    click(cx, "tab-3");
    (shell, cx)
}

/// Clicks what `selector` names. A page that is reading storage again may not
/// draw it yet, so it is given time to appear: up to half a minute, as a busy
/// build machine can take many seconds to open a parish.
#[track_caller]
pub(crate) fn click(cx: &mut VisualTestContext, selector: &'static str) {
    for _ in 0..1200 {
        if present(cx, selector) {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} should be on screen"));
    cx.simulate_click(bounds.center(), Modifiers::default());
    cx.run_until_parked();
}

pub(crate) fn present(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    cx.debug_bounds(selector).is_some()
}

fn workspace(shell: &Entity<ShellView>, cx: &mut VisualTestContext) -> Entity<ChoirsWorkspace> {
    shell.read_with(cx, |shell, _| shell.choirs().clone())
}

/// Lets the storage worker thread and the foreground catch up until `done`.
#[track_caller]
pub(crate) fn wait(
    cx: &mut VisualTestContext,
    mut done: impl FnMut(&mut VisualTestContext) -> bool,
) {
    for _ in 0..400 {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("the condition never became true");
}

/// A fresh, empty parish folder for one test.
pub(crate) fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ordo-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

/// Opens the real store over `dir` and waits for it to finish loading.
pub(crate) fn open_parish(
    cx: &mut TestAppContext,
    dir: &std::path::Path,
) -> (StorageSlot, Entity<LibraryStore>) {
    let slot = StorageSlot::new();
    let store = cx.new(|cx| LibraryStore::open(dir.to_path_buf(), slot.clone(), cx));
    for _ in 0..400 {
        cx.run_until_parked();
        if store.read_with(cx, |store, _| *store.state() != LibraryState::Loading) {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    store.read_with(cx, |store, _| {
        assert_eq!(store.state(), &LibraryState::Ready)
    });
    (slot, store)
}

/// The Choirs and Song a seeded temporary parish holds.
pub(crate) struct Seeded {
    pub koro: ChoirId,
    pub youth: ChoirId,
    pub old: ChoirId,
}

/// Seeds "Koro Sto. Niño", "Youth Choir" and an archived "Old Choir", plus a
/// Panis Angelicus Arrangement naming the first two.
pub(crate) async fn seed_choirs(storage: &Storage) -> Seeded {
    let named = |name: &str| NewChoir {
        name: name.to_owned(),
        short_label: None,
        languages: Vec::new(),
        notes: None,
    };
    let koro = storage
        .create_choir(named("Koro Sto. Niño"))
        .await
        .expect("choir")
        .id;
    let youth = storage
        .create_choir(named("Youth Choir"))
        .await
        .expect("choir")
        .id;
    let old = storage
        .create_choir(named("Old Choir"))
        .await
        .expect("choir")
        .id;
    storage.archive_choir(old).await.expect("archive");
    let song = storage
        .create_song(NewSong {
            title: "Panis Angelicus".to_owned(),
            aliases: Vec::new(),
            original_attribution: None,
            provenance: None,
            rights_notes: None,
            liturgical_moments: Vec::new(),
            occasions: Vec::new(),
        })
        .await
        .expect("song")
        .id;
    storage
        .create_arrangement(NewArrangement {
            song,
            title: Some("Cebuano".to_owned()),
            notes: None,
            languages: vec!["Cebuano".to_owned()],
            choirs: vec![koro, youth],
            rendition_attribution: None,
            occasions: Vec::new(),
            sections: vec![NewSection {
                label: Some("Verse 1".to_owned()),
                lyrics: "Tinapay sa langit".to_owned(),
            }],
            sequence: vec![0],
        })
        .await
        .expect("arrangement");
    Seeded { koro, youth, old }
}

/// A seeded temporary parish, opened for a test.
fn seeded_parish(
    cx: &mut TestAppContext,
    tag: &str,
) -> (PathBuf, StorageSlot, Entity<LibraryStore>, Seeded) {
    cx.executor().allow_parking();
    let dir = temp_dir(tag);
    let seed = Storage::spawn(StorageConfig::in_directory(&dir));
    let ids = cx.foreground_executor().block_test(seed_choirs(&seed));
    cx.foreground_executor().block_test(seed.shutdown());
    let (slot, store) = open_parish(cx, &dir);
    (dir, slot, store, ids)
}

fn finish(cx: &mut VisualTestContext, slot: &StorageSlot, dir: &std::path::Path) {
    let outcome = cx.foreground_executor().block_test(slot.shutdown());
    assert_eq!(outcome, Some(storage::ShutdownOutcome::Clean));
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui::test]
fn ac8_enter_adds_a_name_only_choir_selects_it_and_it_persists(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = temp_dir("choirs-create");
    let (slot, store) = open_parish(cx, &dir);
    let (shell, vcx) = open_store(cx, store.clone());
    click(vcx, "tab-3");
    let ws = workspace(&shell, vcx);
    // No Choirs yet: the empty list text and the optional-choirs points.
    assert!(present(vcx, "choirs-empty") && present(vcx, "choirs-detail-intro"));
    click(vcx, "choirs-add");
    assert!(present(vcx, "choir-quick-create"));
    vcx.simulate_input("Koro Sto. Niño");
    vcx.run_until_parked();
    vcx.simulate_keystrokes("enter");
    wait(vcx, |cx| ws.read_with(cx, |ws, _| ws.selected().is_some()));
    let id = ws.read_with(vcx, |ws, _| ws.selected()).expect("selected");
    store.read_with(vcx, |store, _| {
        let choirs: Vec<_> = store.library().choirs().collect();
        assert_eq!(choirs.len(), 1, "exactly one Choir was created");
        let choir = store.library().choir(id).expect("the new Choir");
        assert_eq!(choir.name(), "Koro Sto. Niño");
        assert_eq!(choir.short_label(), None);
        assert!(choir.languages().is_empty() && choir.notes().is_none());
    });
    ws.read_with(vcx, |ws, _| assert!(ws.quick_create().is_none()));
    assert!(present(vcx, "choir-name"), "the detail names the new Choir");

    // It is on disk: a second handle over the same folder reads it back.
    let outcome = vcx.foreground_executor().block_test(slot.shutdown());
    assert_eq!(outcome, Some(storage::ShutdownOutcome::Clean));
    let again = Storage::spawn(StorageConfig::in_directory(&dir));
    let stored = vcx
        .foreground_executor()
        .block_test(again.choirs())
        .expect("choirs");
    assert_eq!(stored.len(), 1);
    assert_eq!(
        (stored[0].id, stored[0].name.as_str()),
        (id, "Koro Sto. Niño")
    );
    vcx.foreground_executor().block_test(again.shutdown());
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn ac8_escape_cancels_the_inline_add_without_creating(cx: &mut TestAppContext) {
    let (_shell, vcx) = open_choirs(cx, memory().library);
    click(vcx, "choirs-add");
    vcx.simulate_input("Nobody");
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    assert!(!present(vcx, "choir-quick-create"));
}

#[gpui::test]
fn ac8_details_save_after_one_idle_second_and_on_blur(cx: &mut TestAppContext) {
    let (dir, slot, store, ids) = seeded_parish(cx, "choirs-details");
    let (shell, vcx) = open_store(cx, store.clone());
    click(vcx, "tab-3");
    let ws = workspace(&shell, vcx);
    click(vcx, "choirs-row-0");
    ws.read_with(vcx, |ws, _| assert_eq!(ws.selected(), Some(ids.koro)));

    click(vcx, "choir-short-label");
    vcx.simulate_input("KSR");
    vcx.run_until_parked();
    ws.read_with(vcx, |ws, _| {
        assert_eq!(ws.save_state(), SaveState::Saving);
        assert_eq!(ws.save_state().label(), "Saving\u{2026}");
    });
    assert!(present(vcx, "choirs-save-state"));
    store.read_with(vcx, |store, _| {
        assert_eq!(
            store
                .library()
                .choir(ids.koro)
                .expect("choir")
                .short_label(),
            None
        );
    });
    // One idle second makes it due.
    vcx.executor().advance_clock(Duration::from_millis(1100));
    wait(vcx, |cx| {
        ws.read_with(cx, |ws, _| ws.save_state() == SaveState::Saved)
    });
    store.read_with(vcx, |store, _| {
        assert_eq!(
            store
                .library()
                .choir(ids.koro)
                .expect("choir")
                .short_label(),
            Some("KSR")
        );
    });
    assert_eq!(ws.read_with(vcx, |ws, _| ws.save_state().label()), "Saved");

    // Leaving the field writes at once, without waiting a second.
    click(vcx, "choir-notes");
    vcx.simulate_input("Bring folders");
    vcx.run_until_parked();
    click(vcx, "choir-short-label");
    wait(vcx, |cx| {
        store.read_with(cx, |store, _| {
            store.library().choir(ids.koro).expect("choir").notes() == Some("Bring folders")
        })
    });
    wait(vcx, |cx| {
        ws.read_with(cx, |ws, _| ws.save_state() == SaveState::Saved)
    });
    finish(vcx, &slot, &dir);
}

#[gpui::test]
fn ac8_rename_reaches_the_songs_evidence(cx: &mut TestAppContext) {
    let (dir, slot, store, ids) = seeded_parish(cx, "choirs-rename");
    let (shell, vcx) = open_store(cx, store.clone());
    click(vcx, "tab-3");
    let ws = workspace(&shell, vcx);
    click(vcx, "choirs-row-0");
    click(vcx, "choir-name");
    ws.read_with(vcx, |ws, cx| {
        assert_eq!(ws.name_field().value(cx).as_ref(), "Koro Sto. Niño")
    });
    vcx.simulate_keystrokes("ctrl-a");
    vcx.simulate_input("Koro Santo Niño");
    vcx.simulate_keystrokes("enter");
    wait(vcx, |cx| {
        store.read_with(cx, |store, _| {
            store.library().choir(ids.koro).expect("choir").name() == "Koro Santo Niño"
        })
    });
    // The Songs search finds the Arrangement by the new name, and says so.
    let songs = shell.read_with(vcx, |shell, _| shell.songs().clone());
    vcx.update(|window, cx| {
        songs.update(cx, |songs, cx| {
            songs.search_field().set_value("Santo", window, cx);
            songs.refresh(cx);
        });
    });
    vcx.run_until_parked();
    songs.read_with(vcx, |songs, _| {
        let hit = songs.hits().first().expect("a hit by the new Choir name");
        assert!(matches!(
            hit.evidence.first(),
            Some(Evidence::Choir { name, .. }) if name == "Koro Santo Niño"
        ));
    });
    finish(vcx, &slot, &dir);
}

#[gpui::test]
fn ac8_show_archived_hides_shows_and_restore_brings_a_choir_back(cx: &mut TestAppContext) {
    let (dir, slot, store, ids) = seeded_parish(cx, "choirs-archived");
    let (shell, vcx) = open_store(cx, store.clone());
    click(vcx, "tab-3");
    let ws = workspace(&shell, vcx);
    ws.read_with(vcx, |ws, _| assert!(!ws.show_archived()));
    assert!(present(vcx, "choirs-row-1") && !present(vcx, "choirs-row-2"));
    assert!(!present(vcx, "row-Old Choir"));

    click(vcx, "button-Show archived");
    assert!(present(vcx, "row-Old Choir") && present(vcx, "choirs-row-2"));
    click(vcx, "row-Old Choir");
    ws.read_with(vcx, |ws, _| assert_eq!(ws.selected(), Some(ids.old)));
    assert!(present(vcx, "choirs-archived-notice") && present(vcx, "button-Restore"));
    assert!(!present(vcx, "button-Archive"));

    click(vcx, "button-Restore");
    wait(vcx, |cx| {
        store.read_with(cx, |store, _| {
            !store.library().choir(ids.old).expect("choir").is_archived()
        })
    });
    assert!(present(vcx, "button-Archive") && !present(vcx, "choirs-archived-notice"));
    finish(vcx, &slot, &dir);
}

#[gpui::test]
fn ac8_quick_create_offers_select_for_a_matching_name_even_when_archived(cx: &mut TestAppContext) {
    let memory = memory();
    let library = memory.library.clone();
    // The comparison alone: case, spacing and archived state.
    assert_eq!(
        offer(&library, "koro  STO. niño"),
        Some(Offer::Select {
            id: memory.koro,
            name: "Koro Sto. Niño".to_owned(),
            archived: false
        })
    );
    assert_eq!(
        offer(&library, "  OLD   choir "),
        Some(Offer::Select {
            id: memory.old,
            name: "Old Choir".to_owned(),
            archived: true
        })
    );
    assert_eq!(
        offer(&library, "New Choir"),
        Some(Offer::Add {
            name: "New Choir".to_owned()
        })
    );
    assert_eq!(offer(&library, "   "), None);

    // Through the list's field: Select, never a second Choir.
    let (shell, vcx) = open_choirs(cx, library);
    let ws = workspace(&shell, vcx);
    click(vcx, "choirs-add");
    vcx.simulate_input("koro  STO. niño");
    vcx.run_until_parked();
    assert!(present(vcx, "button-Select Koro Sto. Niño"));
    assert!(!present(vcx, "button-Add koro  STO. niño"));
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    ws.read_with(vcx, |ws, cx| {
        assert_eq!(ws.selected(), Some(memory.koro));
        let count = ws.store().read(cx).library().choirs().count();
        assert_eq!(count, 3, "nothing was created");
    });

    // An archived match offers Select too, and says it is archived.
    click(vcx, "choirs-add");
    vcx.simulate_input("old choir");
    vcx.run_until_parked();
    assert!(present(vcx, "button-Select Old Choir"));
    let quick = ws
        .read_with(vcx, |ws, _| ws.quick_create().cloned())
        .expect("open");
    quick.read_with(vcx, |quick, cx| {
        assert!(matches!(
            quick.current_offer(cx),
            Some(Offer::Select { archived: true, .. })
        ));
    });
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    ws.read_with(vcx, |ws, cx| {
        assert_eq!(ws.selected(), Some(memory.old));
        assert_eq!(ws.store().read(cx).library().choirs().count(), 3);
    });
}

#[gpui::test]
fn ac8_no_choirs_state_explains_that_choirs_are_optional(cx: &mut TestAppContext) {
    let (_shell, vcx) = open_choirs(cx, SongLibrary::new());
    assert!(present(vcx, "choirs-empty"), "the list says there are none");
    assert!(
        present(vcx, "choirs-detail-intro"),
        "the detail gives the three points"
    );
    assert!(
        present(vcx, "button-Add choir"),
        "Add choir is the primary action"
    );
    assert!(
        !present(vcx, "choirs-toolbar"),
        "no archived toggle without Choirs"
    );
}

#[gpui::test]
fn ac8_repertoire_rows_open_the_overview_and_back_keeps_the_selection(cx: &mut TestAppContext) {
    let memory = memory();
    let (shell, vcx) = open_choirs(cx, memory.library);
    let ws = workspace(&shell, vcx);
    click(vcx, "choirs-row-0");
    ws.read_with(vcx, |ws, _| assert_eq!(ws.selected(), Some(memory.koro)));
    // Three active Arrangements across two Songs, in Song title order.
    assert!(present(vcx, "choir-repertoire-row-0"));
    assert!(present(vcx, "choir-repertoire-row-2"));
    assert!(!present(vcx, "choir-repertoire-row-3"));
    assert!(present(vcx, "choir-repertoire-table"));

    click(vcx, "arrangement-open-0");
    assert!(present(vcx, "focused-editor") && present(vcx, "arrangement-lyrics"));
    click(vcx, "button-Back to Choirs");
    assert!(!present(vcx, "focused-editor") && present(vcx, "choirs-detail"));
    ws.read_with(vcx, |ws, _| assert_eq!(ws.selected(), Some(memory.koro)));
    assert!(present(vcx, "choir-repertoire-row-2"));
}

#[gpui::test]
fn ac8_a_narrow_pane_groups_arrangements_into_song_cards(cx: &mut TestAppContext) {
    let (_shell, vcx) = open_choirs(cx, memory().library);
    click(vcx, "choirs-row-0");
    assert!(present(vcx, "choir-repertoire-table") && !present(vcx, "choir-repertoire-cards"));
    vcx.simulate_resize(size(px(1100.0), px(800.0)));
    vcx.update(|window, _| window.refresh());
    vcx.run_until_parked();
    assert!(present(vcx, "choir-repertoire-cards"));
    assert!(
        present(vcx, "choir-repertoire-card-1"),
        "two Songs, two cards"
    );
    assert!(!present(vcx, "choir-repertoire-card-2"));
    assert!(
        present(vcx, "choir-repertoire-row-2"),
        "every Arrangement stays reachable"
    );
}

#[gpui::test]
fn ac8_a_storage_failure_leaves_memory_unchanged_and_says_couldnt_save(cx: &mut TestAppContext) {
    let memory = memory();
    let before = memory.library.clone();
    let (shell, vcx) = open_choirs(cx, memory.library);
    let ws = workspace(&shell, vcx);
    let store = ws.read_with(vcx, |ws, _| ws.store().clone());

    // Create: the quick-create stays open and nothing was added.
    click(vcx, "choirs-add");
    vcx.simulate_input("Brand New");
    vcx.run_until_parked();
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    ws.read_with(vcx, |ws, _| assert!(ws.quick_create().is_some()));
    store.read_with(vcx, |store, _| assert_eq!(store.library(), &before));
    // The refusal names its reason.
    let task = store.update(vcx, |store, cx| {
        store.create_choir(ChoirDraft::named("Brand New"), cx)
    });
    let outcome = vcx.foreground_executor().block_test(task);
    assert_eq!(outcome, Err("The parish store is not open.".into()));

    // Edit: typing a label then leaving the field reports it and keeps the
    // library as it was.
    click(vcx, "button-Cancel");
    click(vcx, "choirs-row-0");
    click(vcx, "choir-short-label");
    vcx.simulate_input("KSR");
    click(vcx, "choir-notes");
    ws.read_with(vcx, |ws, _| {
        assert_eq!(ws.save_state(), SaveState::CouldntSave);
        assert_eq!(ws.save_state().label(), "Couldn't save");
    });
    assert!(present(vcx, "choirs-save-state"));
    store.read_with(vcx, |store, _| assert_eq!(store.library(), &before));
}

/// Swaps the storage the slot holds: the old worker is stopped and a new one
/// is spawned over `config`.
fn swap_storage(cx: &mut VisualTestContext, slot: &StorageSlot, config: StorageConfig) {
    let outcome = cx.foreground_executor().block_test(slot.shutdown());
    assert_eq!(outcome, Some(storage::ShutdownOutcome::Clean));
    slot.put(Storage::spawn(config));
}

/// A storage whose folder is a plain file, so it opens nothing and every
/// request is answered with an error by the real storage worker.
fn broken_storage(dir: &std::path::Path) -> StorageConfig {
    let file = dir.join("not-a-folder");
    std::fs::write(&file, b"x").expect("file");
    StorageConfig::in_directory(&file)
}

/// Stops the slot's worker and reads the Choirs back through a second handle.
fn on_disk(
    cx: &mut VisualTestContext,
    slot: &StorageSlot,
    dir: &std::path::Path,
) -> Vec<storage::ChoirRecord> {
    let outcome = cx.foreground_executor().block_test(slot.shutdown());
    assert_eq!(outcome, Some(storage::ShutdownOutcome::Clean));
    let again = Storage::spawn(StorageConfig::in_directory(dir));
    let stored = cx
        .foreground_executor()
        .block_test(again.choirs())
        .expect("choirs");
    cx.foreground_executor().block_test(again.shutdown());
    let _ = std::fs::remove_dir_all(dir);
    stored
}

/// Opens Koro's short label, types `KS`, submits that save and, while it is
/// still unanswered, types `R`. Returns the workspace.
fn type_during_a_save(
    shell: &Entity<ShellView>,
    vcx: &mut VisualTestContext,
) -> Entity<ChoirsWorkspace> {
    click(vcx, "tab-3");
    let ws = workspace(shell, vcx);
    click(vcx, "choirs-row-0");
    click(vcx, "choir-short-label");
    vcx.simulate_input("KS");
    ws.update(vcx, |ws, cx| ws.flush(cx));
    // Typed without letting the executor run, so the save stays unanswered.
    let field = ws.read_with(vcx, |ws, _| ws.short_label_field().clone());
    vcx.update(|window, cx| field.set_value("KSR", window, cx));
    ws.update(vcx, |ws, cx| ws.edited(cx));
    ws.read_with(vcx, |ws, _| {
        assert_eq!(ws.outstanding, 1, "the first save is still unanswered");
        assert!(ws.coalescer.is_pending(), "the newer text is waiting");
    });
    ws
}

#[gpui::test]
fn ac8_text_typed_during_a_save_survives_a_selection_change(cx: &mut TestAppContext) {
    let (dir, slot, store, ids) = seeded_parish(cx, "choirs-depart-select");
    let (shell, vcx) = open_store(cx, store.clone());
    let ws = type_during_a_save(&shell, vcx);
    ws.update(vcx, |ws, cx| ws.select(ids.youth, cx));
    wait(vcx, |cx| {
        ws.read_with(cx, |ws, _| ws.outstanding == 0)
            && store.read_with(cx, |store, _| {
                store
                    .library()
                    .choir(ids.koro)
                    .expect("choir")
                    .short_label()
                    == Some("KSR")
            })
    });
    ws.read_with(vcx, |ws, _| {
        assert_eq!(ws.selected(), Some(ids.youth));
        assert_eq!(ws.save_state(), SaveState::Saved);
    });
    let stored = on_disk(vcx, &slot, &dir);
    let koro = stored
        .iter()
        .find(|choir| choir.id == ids.koro)
        .expect("koro");
    assert_eq!(koro.short_label.as_deref(), Some("KSR"));
}

#[gpui::test]
fn ac8_text_typed_during_a_save_is_written_before_an_archive(cx: &mut TestAppContext) {
    let (dir, slot, store, ids) = seeded_parish(cx, "choirs-depart-archive");
    let (shell, vcx) = open_store(cx, store.clone());
    let ws = type_during_a_save(&shell, vcx);
    ws.update(vcx, |ws, cx| ws.archive_selected(cx));
    wait(vcx, |cx| {
        ws.read_with(cx, |ws, _| ws.outstanding == 0)
            && store.read_with(cx, |store, _| {
                store
                    .library()
                    .choir(ids.koro)
                    .expect("choir")
                    .is_archived()
            })
    });
    store.read_with(vcx, |store, _| {
        let koro = store.library().choir(ids.koro).expect("choir");
        assert_eq!(koro.short_label(), Some("KSR"));
    });
    ws.read_with(vcx, |ws, _| assert!(ws.message.is_none(), "no refusal"));
    let stored = on_disk(vcx, &slot, &dir);
    let koro = stored
        .iter()
        .find(|choir| choir.id == ids.koro)
        .expect("koro");
    assert_eq!(koro.short_label.as_deref(), Some("KSR"));
    assert!(koro.archived_at.is_some());
}

#[gpui::test]
fn ac8_a_failed_edit_is_retried_when_the_selection_changes(cx: &mut TestAppContext) {
    let (dir, slot, store, ids) = seeded_parish(cx, "choirs-retry");
    let (shell, vcx) = open_store(cx, store.clone());
    swap_storage(vcx, &slot, broken_storage(&dir));
    click(vcx, "tab-3");
    let ws = workspace(&shell, vcx);
    click(vcx, "choirs-row-0");
    click(vcx, "choir-short-label");
    vcx.simulate_input("KSR");
    click(vcx, "choir-notes");
    wait(vcx, |cx| {
        ws.read_with(cx, |ws, _| ws.save_state() == SaveState::CouldntSave)
    });

    // The storage comes back; leaving the Choir retries the failed edit.
    swap_storage(vcx, &slot, StorageConfig::in_directory(&dir));
    ws.update(vcx, |ws, cx| ws.select(ids.youth, cx));
    wait(vcx, |cx| {
        store.read_with(cx, |store, _| {
            store
                .library()
                .choir(ids.koro)
                .expect("choir")
                .short_label()
                == Some("KSR")
        })
    });
    ws.read_with(vcx, |ws, _| assert_eq!(ws.save_state(), SaveState::Saved));
    let stored = on_disk(vcx, &slot, &dir);
    let koro = stored
        .iter()
        .find(|choir| choir.id == ids.koro)
        .expect("koro");
    assert_eq!(koro.short_label.as_deref(), Some("KSR"));
}

#[gpui::test]
fn ac8_a_failing_storage_write_leaves_memory_unchanged_and_says_couldnt_save(
    cx: &mut TestAppContext,
) {
    let (dir, slot, store, ids) = seeded_parish(cx, "choirs-write-fails");
    let (shell, vcx) = open_store(cx, store.clone());
    let before = store.read_with(vcx, |store, _| store.library().clone());
    swap_storage(vcx, &slot, broken_storage(&dir));
    click(vcx, "tab-3");
    let ws = workspace(&shell, vcx);

    // The storage worker itself answers with an error, not an empty slot.
    let task = store.update(vcx, |store, cx| {
        store.create_choir(ChoirDraft::named("Brand New"), cx)
    });
    let outcome = vcx.foreground_executor().block_test(task);
    let message = outcome.expect_err("the write fails");
    // Operator wording, never the driver's text.
    assert_eq!(
        message.as_ref(),
        "The change couldn't be written to the parish database."
    );
    store.read_with(vcx, |store, _| assert_eq!(store.library(), &before));

    // A typed edit fails the same way, and leaving the Choir retries it and
    // says Couldn't save again.
    click(vcx, "choirs-row-0");
    click(vcx, "choir-short-label");
    vcx.simulate_input("KSR");
    click(vcx, "choir-notes");
    wait(vcx, |cx| {
        ws.read_with(cx, |ws, _| ws.save_state() == SaveState::CouldntSave)
    });
    ws.update(vcx, |ws, cx| ws.select(ids.youth, cx));
    wait(vcx, |cx| ws.read_with(cx, |ws, _| ws.outstanding == 0));
    ws.read_with(vcx, |ws, _| {
        assert_eq!(ws.save_state(), SaveState::CouldntSave);
        assert_eq!(ws.save_state().label(), "Couldn't save");
    });
    store.read_with(vcx, |store, _| assert_eq!(store.library(), &before));
    finish(vcx, &slot, &dir);
}

#[gpui::test]
fn ac8_the_store_refuses_a_duplicate_name_even_for_an_archived_choir(cx: &mut TestAppContext) {
    let (dir, slot, store, ids) = seeded_parish(cx, "choirs-duplicate");
    let (_shell, vcx) = open_store(cx, store.clone());
    for typed in ["koro  sto. niño", "OLD CHOIR"] {
        let task = store.update(vcx, |store, cx| {
            store.create_choir(ChoirDraft::named(typed), cx)
        });
        let outcome = vcx.foreground_executor().block_test(task);
        let message = outcome.expect_err("a duplicate is refused");
        assert!(message.contains("already exists"), "{message}");
    }
    store.read_with(vcx, |store, _| {
        assert_eq!(store.library().choirs().count(), 3);
        assert!(store.library().choir(ids.old).expect("old").is_archived());
    });
    finish(vcx, &slot, &dir);
}

#[gpui::test]
fn ac8_selecting_an_archived_match_turns_show_archived_on(cx: &mut TestAppContext) {
    let (dir, slot, store, ids) = seeded_parish(cx, "choirs-archived-match");
    let (shell, vcx) = open_store(cx, store);
    click(vcx, "tab-3");
    let ws = workspace(&shell, vcx);
    ws.read_with(vcx, |ws, _| assert!(!ws.show_archived()));
    click(vcx, "choirs-add");
    vcx.simulate_input("old choir");
    vcx.run_until_parked();
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    ws.read_with(vcx, |ws, _| {
        assert_eq!(ws.selected(), Some(ids.old));
        assert!(
            ws.show_archived(),
            "the selected Choir is visible in the list"
        );
    });
    assert!(present(vcx, "choirs-row-2"));
    finish(vcx, &slot, &dir);
}

/// A real key-down and key-up for each key, as an operator's press is: a
/// focused Button clicks on the key-up.
fn press(cx: &mut VisualTestContext, keys: &str) {
    for key in keys.split_whitespace() {
        let keystroke = gpui::Keystroke::parse(key).expect("key");
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
        cx.run_until_parked();
    }
}

/// Lets any submitted write reach the worker and come back.
fn settle(cx: &mut VisualTestContext) {
    for _ in 0..20 {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn name_of(store: &Entity<LibraryStore>, id: ChoirId, cx: &mut VisualTestContext) -> String {
    store.read_with(cx, |store, _| {
        store.library().choir(id).expect("choir").name().to_owned()
    })
}

fn notes_of(
    store: &Entity<LibraryStore>,
    id: ChoirId,
    cx: &mut VisualTestContext,
) -> Option<String> {
    store.read_with(cx, |store, _| {
        store
            .library()
            .choir(id)
            .expect("choir")
            .notes()
            .map(str::to_owned)
    })
}

/// Opens the inline rename of the selected Choir and replaces the name.
fn retype_name(cx: &mut VisualTestContext, typed: &str) {
    click(cx, "choir-name");
    cx.simulate_keystrokes("ctrl-a backspace");
    cx.simulate_input(typed);
    cx.run_until_parked();
}

fn type_notes(cx: &mut VisualTestContext, ws: &Entity<ChoirsWorkspace>, text: &str) {
    click(cx, "choir-notes");
    cx.simulate_input(text);
    cx.executor().advance_clock(Duration::from_millis(1100));
    wait(cx, |cx| {
        ws.read_with(cx, |ws, _| ws.save_state() == SaveState::Saved)
    });
}

#[gpui::test]
fn enter_on_the_focused_cancel_button_creates_nothing(cx: &mut TestAppContext) {
    let (dir, slot, store, _ids) = seeded_parish(cx, "choirs-enter-cancel");
    let (shell, vcx) = open_store(cx, store.clone());
    click(vcx, "tab-3");
    let ws = workspace(&shell, vcx);
    click(vcx, "choirs-add");
    vcx.simulate_input("Nobody");
    vcx.run_until_parked();
    // The name field, then Add, then Cancel.
    press(vcx, "tab tab enter");
    settle(vcx);
    ws.read_with(vcx, |ws, cx| {
        assert!(ws.quick_create().is_none(), "Cancel closed the block");
        assert_eq!(ws.selected(), None);
        assert_eq!(ws.store().read(cx).library().choirs().count(), 3);
    });
    finish(vcx, &slot, &dir);
}

#[gpui::test]
fn a_blank_name_keeps_the_stored_one_and_later_details_still_save(cx: &mut TestAppContext) {
    let (dir, slot, store, ids) = seeded_parish(cx, "choirs-blank-name");
    let (shell, vcx) = open_store(cx, store.clone());
    click(vcx, "tab-3");
    let ws = workspace(&shell, vcx);
    click(vcx, "choirs-row-0");
    retype_name(vcx, "");
    type_notes(vcx, &ws, "Bring folders");
    assert_eq!(name_of(&store, ids.koro, vcx), "Koro Sto. Niño");
    assert_eq!(
        notes_of(&store, ids.koro, vcx).as_deref(),
        Some("Bring folders")
    );
    click(vcx, "choir-name");
    ws.read_with(vcx, |ws, cx| {
        assert_eq!(ws.name_field().value(cx).as_ref(), "Koro Sto. Niño")
    });
    finish(vcx, &slot, &dir);
}

#[gpui::test]
fn a_name_is_not_saved_while_typed_and_escape_restores_it(cx: &mut TestAppContext) {
    let (dir, slot, store, ids) = seeded_parish(cx, "choirs-name-escape");
    let (shell, vcx) = open_store(cx, store.clone());
    click(vcx, "tab-3");
    let ws = workspace(&shell, vcx);
    click(vcx, "choirs-row-0");
    retype_name(vcx, "Yout");
    vcx.executor().advance_clock(Duration::from_millis(3000));
    settle(vcx);
    assert_eq!(name_of(&store, ids.koro, vcx), "Koro Sto. Niño");
    press(vcx, "escape");
    settle(vcx);
    assert_eq!(name_of(&store, ids.koro, vcx), "Koro Sto. Niño");
    ws.read_with(vcx, |ws, cx| {
        assert_eq!(ws.name_field().value(cx).as_ref(), "Koro Sto. Niño");
        assert_eq!(ws.save_state(), SaveState::Saved);
    });
    finish(vcx, &slot, &dir);
}

#[gpui::test]
fn renaming_to_another_choirs_name_is_refused_with_a_reason(cx: &mut TestAppContext) {
    let (dir, slot, store, ids) = seeded_parish(cx, "choirs-name-taken");
    let (shell, vcx) = open_store(cx, store.clone());
    click(vcx, "tab-3");
    let ws = workspace(&shell, vcx);
    click(vcx, "choirs-row-0");
    // Archived Choirs count too, and case and spacing are ignored.
    retype_name(vcx, "OLD   choir");
    press(vcx, "enter");
    settle(vcx);
    assert_eq!(name_of(&store, ids.koro, vcx), "Koro Sto. Niño");
    assert!(present(vcx, "choirs-message"), "the refusal says why");
    type_notes(vcx, &ws, "Still editable");
    assert_eq!(
        notes_of(&store, ids.koro, vcx).as_deref(),
        Some("Still editable")
    );
    // Leaving for another Choir in mid-rename still says why, once.
    retype_name(vcx, "youth choir");
    click(vcx, "choirs-row-1");
    settle(vcx);
    assert_eq!(name_of(&store, ids.koro, vcx), "Koro Sto. Niño");
    assert!(present(vcx, "choirs-message"), "the refusal is still shown");
    click(vcx, "choirs-row-0");
    assert!(!present(vcx, "choirs-message"));
    // The store refuses it for any caller, not only this view.
    let refused = store.update(vcx, |store, cx| {
        store.edit_choir(ids.koro, ChoirDraft::named("youth choir"), cx)
    });
    let refused = vcx.foreground_executor().block_test(refused);
    assert!(refused.is_err_and(|why| why.contains("Youth Choir")));
    finish(vcx, &slot, &dir);
}

#[gpui::test]
fn a_typed_name_is_saved_when_the_field_loses_focus(cx: &mut TestAppContext) {
    let (dir, slot, store, ids) = seeded_parish(cx, "choirs-name-blur");
    let (shell, vcx) = open_store(cx, store.clone());
    click(vcx, "tab-3");
    click(vcx, "choirs-row-0");
    retype_name(vcx, "Koro Uno");
    click(vcx, "choir-notes");
    wait(vcx, |cx| name_of(&store, ids.koro, cx) == "Koro Uno");
    // Choosing another Choir leaves the field too.
    retype_name(vcx, "Koro Dos");
    click(vcx, "choirs-row-1");
    wait(vcx, |cx| name_of(&store, ids.koro, cx) == "Koro Dos");
    assert_eq!(name_of(&store, ids.youth, vcx), "Youth Choir");
    let _ = shell;
    finish(vcx, &slot, &dir);
}

#[gpui::test]
fn a_choir_that_already_shares_its_name_stays_editable(cx: &mut TestAppContext) {
    let mut library = memory().library;
    let twin = ChoirId::from_entity(entity(4));
    library
        .create_choir(twin, at(), ChoirDraft::named("youth choir"))
        .expect("choir");
    let store = cx.new(|cx| LibraryStore::with_library(library, cx));
    let edit = store.update(cx, |store, cx| {
        store.edit_choir(
            twin,
            ChoirDraft {
                notes: Some("x".to_owned()),
                ..ChoirDraft::named("youth choir")
            },
            cx,
        )
    });
    // This store has nowhere to write: reaching storage means it was accepted.
    let outcome = cx.foreground_executor().block_test(edit);
    assert!(outcome.is_err_and(|why| !why.contains("already exists")));
}

#[gpui::test]
fn a_choir_is_renamed_by_keyboard_and_focus_returns_to_the_name(cx: &mut TestAppContext) {
    let (dir, slot, store, ids) = seeded_parish(cx, "choirs-name-keyboard");
    let (shell, vcx) = open_store(cx, store.clone());
    click(vcx, "tab-3");
    click(vcx, "choirs-row-1");
    // From the last row the next stop is the name.
    press(vcx, "tab enter");
    assert!(present(vcx, "choir-name-field"));
    vcx.simulate_keystrokes("ctrl-a");
    vcx.simulate_input("Youth Schola");
    press(vcx, "enter");
    wait(vcx, |cx| name_of(&store, ids.youth, cx) == "Youth Schola");
    assert!(!present(vcx, "choir-name-field"));
    press(vcx, "enter");
    assert!(
        present(vcx, "choir-name-field"),
        "focus came back to the name"
    );
    let _ = shell;
    finish(vcx, &slot, &dir);
}

#[gpui::test]
fn closing_add_choir_keeps_focus_on_the_button_or_the_new_row(cx: &mut TestAppContext) {
    let (dir, slot, store, ids) = seeded_parish(cx, "choirs-add-focus");
    let (shell, vcx) = open_store(cx, store.clone());
    click(vcx, "tab-3");
    let ws = workspace(&shell, vcx);
    click(vcx, "choirs-add");
    press(vcx, "escape");
    assert!(!present(vcx, "choir-quick-create"));
    press(vcx, "enter");
    assert!(present(vcx, "choir-quick-create"), "focus is on Add choir");
    vcx.simulate_input("Zeta Choir");
    press(vcx, "enter");
    wait(vcx, |cx| ws.read_with(cx, |ws, _| ws.selected().is_some()));
    // The new row, last in the list, holds focus: Up reaches its neighbour.
    press(vcx, "up enter");
    ws.read_with(vcx, |ws, _| assert_eq!(ws.selected(), Some(ids.youth)));
    finish(vcx, &slot, &dir);
}

#[gpui::test]
fn a_refused_save_says_why(cx: &mut TestAppContext) {
    // This store has nowhere to write, so every save is refused.
    let (shell, vcx) = open_choirs(cx, memory().library);
    let ws = workspace(&shell, vcx);
    click(vcx, "choirs-row-0");
    click(vcx, "choir-short-label");
    vcx.simulate_input("KSR");
    vcx.executor().advance_clock(Duration::from_millis(1100));
    vcx.run_until_parked();
    ws.read_with(vcx, |ws, _| {
        assert_eq!(ws.save_state(), SaveState::CouldntSave)
    });
    assert!(present(vcx, "choirs-message"));
}

#[gpui::test]
fn a_failed_choir_save_is_kept_and_holds_back_quit(cx: &mut TestAppContext) {
    let (shell, vcx) = open_choirs(cx, memory().library);
    let ws = workspace(&shell, vcx);
    click(vcx, "choirs-row-0");
    click(vcx, "choir-short-label");
    vcx.simulate_input("KSR");
    vcx.executor().advance_clock(Duration::from_millis(1100));
    vcx.run_until_parked();

    // Choosing another Choir and coming back keeps the unsaved text.
    click(vcx, "choirs-row-1");
    click(vcx, "choirs-row-0");
    ws.read_with(vcx, |ws, cx| {
        assert_eq!(ws.short_label_field().value(cx).as_ref(), "KSR");
        assert_eq!(ws.save_state(), SaveState::CouldntSave);
    });

    let quit = |shell: &Entity<ShellView>, vcx: &mut VisualTestContext| {
        let allowed = shell.update_in(vcx, |shell, window, cx| shell.allow_close(window, cx));
        assert!(!allowed, "the close always asks first");
        vcx.run_until_parked();
        click(vcx, "button-Quit");
        for _ in 0..3 {
            vcx.executor().advance_clock(Duration::from_secs(1));
            vcx.run_until_parked();
        }
    };
    quit(&shell, vcx);
    assert!(!shell.read_with(vcx, |shell, _| shell.quit_confirmed()));
    assert!(present(vcx, "button-Retry save") && present(vcx, "button-Keep editing"));
    click(vcx, "button-Retry save");
    vcx.run_until_parked();
    assert!(!shell.read_with(vcx, |shell, _| shell.quit_confirmed()));
    assert!(present(vcx, "button-Leave without saving"), "still failing");
    click(vcx, "button-Keep editing");
    for _ in 0..3 {
        vcx.executor().advance_clock(Duration::from_secs(1));
        vcx.run_until_parked();
    }
    quit(&shell, vcx);
    click(vcx, "button-Leave without saving");
    assert!(vcx.cx.windows().is_empty());
}

#[gpui::test]
fn reopening_a_failed_rename_shows_it_and_keeps_it_until_saved(cx: &mut TestAppContext) {
    let (dir, slot, store, ids) = seeded_parish(cx, "choirs-rename-kept");
    let (shell, vcx) = open_store(cx, store.clone());
    click(vcx, "tab-3");
    let ws = workspace(&shell, vcx);
    click(vcx, "choirs-row-0");
    let armed = slot
        .with(|storage| storage.inject_write_failure(1))
        .expect("storage is open");
    vcx.foreground_executor().block_test(armed).expect("armed");
    retype_name(vcx, "Koro Uno");
    press(vcx, "enter");
    wait(vcx, |cx| {
        ws.read_with(cx, |ws, _| ws.save_state() == SaveState::CouldntSave)
    });

    click(vcx, "choir-name");
    ws.read_with(vcx, |ws, cx| {
        assert_eq!(ws.name_field().value(cx).as_ref(), "Koro Uno");
    });
    click(vcx, "choir-notes");
    settle(vcx);
    ws.read_with(vcx, |ws, _| {
        assert!(ws.needs_flush(), "the quit guard stays");
        assert_eq!(ws.save_state(), SaveState::CouldntSave);
    });

    click(vcx, "button-Retry save");
    wait(vcx, |cx| name_of(&store, ids.koro, cx) == "Koro Uno");
    finish(vcx, &slot, &dir);
}

#[gpui::test]
fn leaving_an_untouched_name_field_never_rewrites_a_multiline_name(cx: &mut TestAppContext) {
    let mut library = memory().library;
    let twin = ChoirId::from_entity(entity(4));
    library
        .create_choir(twin, at(), ChoirDraft::named("Koro\nUno"))
        .expect("choir");
    // This store has nowhere to write: any attempted save would show.
    let (shell, vcx) = open_choirs(cx, library);
    let ws = workspace(&shell, vcx);
    ws.update(vcx, |ws, cx| ws.select(twin, cx));
    vcx.run_until_parked();
    click(vcx, "choir-name");
    click(vcx, "choir-notes");
    vcx.run_until_parked();
    ws.read_with(vcx, |ws, _| {
        assert_eq!(ws.save_state(), SaveState::Saved);
        assert!(!ws.needs_flush());
    });
}

#[gpui::test]
fn alt_tab_does_not_save_a_half_typed_choir_name(cx: &mut TestAppContext) {
    let (shell, vcx) = open_choirs(cx, memory().library);
    let ws = workspace(&shell, vcx);
    click(vcx, "choirs-row-0");
    vcx.update(|window, _| window.activate_window());
    vcx.run_until_parked();
    click(vcx, "choir-name");
    vcx.simulate_input(" Half");
    vcx.run_until_parked();

    vcx.deactivate_window();
    vcx.run_until_parked();
    assert!(
        present(vcx, "choir-name-field"),
        "the rename is still open after the window lost the keyboard"
    );
    ws.read_with(vcx, |ws, _| assert!(ws.renaming));

    // Really leaving the field still saves it.
    vcx.update(|window, _| window.activate_window());
    vcx.run_until_parked();
    click(vcx, "choir-notes");
    vcx.run_until_parked();
    ws.read_with(vcx, |ws, _| assert!(!ws.renaming));
}

#[gpui::test]
fn a_failed_choir_save_can_be_retried_from_the_workspace(cx: &mut TestAppContext) {
    let (dir, slot, store, _) = seeded_parish(cx, "choirs-retry-button");
    let (shell, vcx) = open_store(cx, store.clone());
    click(vcx, "tab-3");
    let ws = workspace(&shell, vcx);
    click(vcx, "choirs-row-0");
    assert!(!present(vcx, "button-Retry save"));
    let armed = slot
        .with(|storage| storage.inject_write_failure(1))
        .expect("storage is open");
    vcx.foreground_executor().block_test(armed).expect("armed");
    click(vcx, "choir-short-label");
    vcx.simulate_input("KSR");
    click(vcx, "choir-notes");
    wait(vcx, |cx| {
        ws.read_with(cx, |ws, _| ws.save_state() == SaveState::CouldntSave)
    });

    click(vcx, "button-Retry save");
    wait(vcx, |cx| {
        ws.read_with(cx, |ws, _| ws.save_state() == SaveState::Saved)
    });
    assert!(!present(vcx, "button-Retry save"));
    let stored = on_disk(vcx, &slot, &dir);
    assert!(
        stored
            .iter()
            .any(|choir| choir.short_label.as_deref() == Some("KSR"))
    );
}

#[gpui::test]
fn quit_with_lyrics_and_a_choir_unsaved_moves_on_to_name_the_choir(cx: &mut TestAppContext) {
    let (dir, slot, store, shell, id, vcx) =
        crate::songs::lyrics::tests::parish_full(cx, "quit-both-failed");
    let task = store.update(vcx, |store, cx| {
        store.create_choir(ChoirDraft::named("Koro Uno"), cx)
    });
    vcx.foreground_executor().block_test(task).expect("choir");
    click(vcx, "tab-3");
    let ws = workspace(&shell, vcx);
    click(vcx, "choirs-row-0");
    let selected = ws.read_with(vcx, |ws, _| ws.selected.expect("selected"));
    let name = store.read_with(vcx, |store, _| {
        store
            .library()
            .choir(selected)
            .expect("a choir")
            .name()
            .to_owned()
    });
    let editor = crate::songs::lyrics::tests::open_editor(&shell, id, vcx);
    swap_storage(vcx, &slot, broken_storage(&dir));
    ws.update(vcx, |ws, cx| {
        ws.submit(selected, ChoirDraft::named("Koro Uno"), None, false, cx);
    });
    let session = editor
        .read_with(vcx, |editor, _| editor.session().cloned())
        .expect("editable");
    session.update(vcx, |session, cx| {
        session.text_edited(|content| content.sections[0].lyrics = "Unsaved".into(), cx);
    });
    wait(vcx, |cx| {
        ws.read_with(cx, |ws, _| ws.save_state() == SaveState::CouldntSave)
    });
    let host = shell.read_with(vcx, |shell, _| shell.overlays().clone());

    shell.update_in(vcx, |shell, window, cx| shell.allow_close(window, cx));
    vcx.run_until_parked();
    click(vcx, "button-Quit");
    wait(vcx, |vcx| present(vcx, "button-Leave without saving"));
    let first = host.clone();
    let first = vcx
        .update(|_, cx| first.top_description(cx))
        .expect("dialog");
    assert!(
        !first.contains(&name),
        "the first dialog is about the lyrics"
    );
    click(vcx, "button-Leave without saving");
    wait(vcx, |vcx| present(vcx, "button-Leave without saving"));
    let second = vcx
        .update(|_, cx| host.top_description(cx))
        .expect("dialog");
    assert!(second.contains(&name), "{second}");
    finish(vcx, &slot, &dir);
}

#[gpui::test]
fn add_choir_cancel_stays_inside_the_list_pane(cx: &mut TestAppContext) {
    let (_shell, vcx) = open_choirs(cx, memory().library);
    click(vcx, "choirs-add");
    let inside = |vcx: &mut VisualTestContext| {
        let pane = vcx.debug_bounds("choirs-list-pane").expect("the pane");
        for part in ["button-Cancel", "control-unavailable", "choir-quick-action"] {
            if let Some(bounds) = vcx.debug_bounds(part) {
                assert!(
                    bounds.right() <= pane.right(),
                    "{part} {bounds:?} leaves {pane:?}"
                );
            }
        }
        assert!(present(vcx, "button-Cancel"));
    };
    inside(vcx);
    vcx.simulate_input("Koro sa Parokya ni San Isidro Labrador sa Ibabaw");
    vcx.run_until_parked();
    inside(vcx);
}

#[gpui::test]
fn a_refused_rename_does_not_also_say_saved(cx: &mut TestAppContext) {
    let (_shell, vcx) = open_choirs(cx, memory().library);
    click(vcx, "choirs-row-0");
    assert!(present(vcx, "choirs-save-state"));
    retype_name(vcx, "youth choir");
    press(vcx, "enter");
    settle(vcx);
    assert!(present(vcx, "choirs-message"));
    assert!(
        !present(vcx, "choirs-save-state"),
        "Saved beside Couldn't save"
    );
}

#[gpui::test]
fn an_unavailable_librarys_reason_stays_inside_the_choirs_pane(cx: &mut TestAppContext) {
    let store = cx.new(|cx| LibraryStore::unavailable("The parish database couldn't be read.", cx));
    let (_shell, vcx) = open_store(cx, store);
    click(vcx, "tab-3");
    let pane = vcx.debug_bounds("choirs-list-pane").expect("the pane");
    let reason = vcx.debug_bounds("control-unavailable").expect("the reason");
    assert!(reason.right() <= pane.right(), "{reason:?} leaves {pane:?}");
}

#[gpui::test]
fn a_library_that_cannot_open_says_so_in_plain_words(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = temp_dir("choirs-bad-folder");
    let bad = dir.join("inner").join("..").join("parish");
    let store = cx.new(|cx| LibraryStore::open(bad, StorageSlot::new(), cx));
    for _ in 0..400 {
        cx.run_until_parked();
        if store.read_with(cx, |store, _| *store.state() != LibraryState::Loading) {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    store.read_with(cx, |store, _| {
        assert_eq!(
            store.state(),
            &LibraryState::Unavailable(
                "Ordo can't use the folder set for the parish library.".into()
            )
        );
    });
    let _ = std::fs::remove_dir_all(&dir);
}
