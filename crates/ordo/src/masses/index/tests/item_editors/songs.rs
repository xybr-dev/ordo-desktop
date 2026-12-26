//! The editor of a Song item (T3.9e): the picker, the identification Cue and
//! the way to the Library.

use domain::{
    identity::{ArrangementId, HistorySessionId, OccurrenceId, SectionId, SongId},
    mass_planning::{ChosenSong, Identification, OnLocalContent, SongContent, SongCopy},
    revisions::RevisionEntity,
    song_library::{
        ArrangementDetails, ArrangementLyrics, OccurrenceDraft, SectionDraft, SongDraft,
        SongLibrary,
    },
};

use gpui::{AppContext as _, Modifiers};

use super::{
    presentations::{set_mass_theme, stored_theme},
    *,
};
use crate::{history::slides::SlideFrames, masses::planner::Planner, themes::tests::large};

const CHOOSE: &str = "button-Choose \u{201c}Awit\u{201d}";
const CHANGE: &str = "button-Change to \u{201c}Awit\u{201d}";
const PICKER: &str = "Change Song or Arrangement";
const BUTTON: &str = "button-Change song or arrangement";
const SEES_BOTH: &str =
    "item-shows-The congregation sees the title Cue and then the words, section by section.";
const CHANGED: &str =
    "song-note-The Library\u{2019}s Arrangement changed after this copy was made.";
const GONE: &str = "item-shows-This Song\u{2019}s words are no longer in the Library, so the \
                    congregation can\u{2019}t be shown them.";
const ASKED: &str = "Discard this Mass\u{2019}s words?";

fn words(text: &str) -> ArrangementLyrics {
    let verse = SectionId::from_entity(fresh_entity());
    let again = || OccurrenceDraft::new(OccurrenceId::from_entity(fresh_entity()), verse);
    ArrangementLyrics {
        sections: vec![SectionDraft::labeled(verse, "Verse 1", text)],
        sequence: vec![again(), again()],
    }
}

/// A Song with one Arrangement in `language`, which sings its verse twice.
fn song(parish: &mut Parish<'_>, title: &str, language: &str) -> (SongId, ArrangementId) {
    let draft = SongDraft::titled(title);
    let made = parish
        .library
        .update(parish.cx, |store, cx| store.create_song(draft, cx));
    let executor = parish.cx.foreground_executor().clone();
    let song = executor.block_test(made).expect("song");
    let details = ArrangementDetails {
        languages: vec![language.to_owned()],
        ..ArrangementDetails::default()
    };
    let made = parish.library.update(parish.cx, |store, cx| {
        store.create_arrangement(song, details, cx)
    });
    let arrangement = executor.block_test(made).expect("arrangement");
    save_words(parish, arrangement, "Ania kami");
    (song, arrangement)
}

/// Saves the Library's words of `arrangement`, as a visit of its own.
fn save_words(parish: &mut Parish<'_>, arrangement: ArrangementId, text: &str) {
    let session = HistorySessionId::from_entity(fresh_entity());
    let saved = parish.library.update(parish.cx, |store, cx| {
        store.save_arrangement_lyrics(arrangement, words(text), session, cx)
    });
    let executor = parish.cx.foreground_executor();
    executor.block_test(saved).expect("lyrics");
}

fn song_in(stored: &MassPlanContent, id: MassItemId) -> SongContent {
    match stored.sections.item(id).expect("item").content() {
        ItemContent::Song(content) => content.clone(),
        other => panic!("not a Song: {other:?}"),
    }
}

fn chosen(stored: &MassPlanContent, id: MassItemId) -> Option<ArrangementId> {
    song_in(stored, id)
        .song
        .as_ref()
        .and_then(ChosenSong::arrangement)
}

/// The 06:00 Mass also holding a Song written for it, and one in the Library.
fn written_here(parish: &mut Parish<'_>) -> (Week, ArrangementId) {
    let week = linked(parish);
    let content = ItemContent::Song(SongContent {
        moment: None,
        identification: Identification {
            title: Some("Ug ako".to_owned()),
            ..Identification::default()
        },
        song: Some(ChosenSong::Own(words("Ug ako usab"))),
    });
    let own = item_of("Communion", Requirement::Required, content);
    add_to_plan(parish, week.early, vec![own], None);
    let (_, arrangement) = song(parish, "Awit", "Cebuano");
    (week, arrangement)
}

/// The 06:00 Mass also holding "Communion" with `content`.
fn communion(parish: &mut Parish<'_>, week: &Week, content: SongContent) {
    let content = ItemContent::Song(content);
    let sung = item_of("Communion", Requirement::Required, content);
    add_to_plan(parish, week.early, vec![sung], None);
}

/// "Communion" singing "Awit", and "Balaan" also in the Library.
fn two_songs(parish: &mut Parish<'_>) -> (Week, ArrangementId, ArrangementId) {
    let week = linked(parish);
    let (_, first) = song(parish, "Awit", "Cebuano");
    let (_, second) = song(parish, "Balaan", "Cebuano");
    let content = SongContent {
        song: Some(ChosenSong::library(first)),
        ..SongContent::default()
    };
    communion(parish, &week, content);
    (week, first, second)
}

fn save_typed(page: &mut Opened<'_>) {
    page.vcx
        .executor()
        .advance_clock(Duration::from_millis(1100));
    settle(page.vcx);
}

#[gpui::test]
fn marking_a_song_changes_nothing_until_it_is_chosen(cx: &mut TestAppContext) {
    let (mut page, (week, arrangement)) = open(cx, "item-song-choose", |parish| {
        let week = linked(parish);
        let (_, arrangement) = song(parish, "Awit", "Cebuano");
        (week, arrangement)
    });
    let id = item(&mut page, week.early, "Entrance Song").id();
    select(&mut page, SONG);
    page.click("button-Choose a Song");
    wait_for(&mut page, "song-offer-0");
    page.click("song-offer-0");
    assert_eq!(chosen(&content(&mut page, week.early), id), None);

    page.click(CHOOSE);
    wait_stored(&mut page, week.early, |stored| {
        chosen(stored, id) == Some(arrangement)
    });
    for shown in [
        "song-From the Library-Awit",
        "song-card-Title Cue",
        "song-card-1. Verse 1",
        "song-card-2. Verse 1",
        SEES_BOTH,
    ] {
        assert!(page.present(shown), "{shown}");
    }

    later(&mut page);
    page.press("ctrl-z");
    wait_stored(&mut page, week.early, |stored| chosen(stored, id).is_none());
    page.close();
}

#[gpui::test]
fn a_chip_that_hides_every_match_says_so_and_can_be_cleared(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "item-song-chips", |parish| {
        let week = linked(parish);
        song(parish, "Hymn", "English");
        week
    });
    select(&mut page, SONG);
    page.click("button-Choose a Song");
    wait_for(&mut page, "song-offer-0");
    page.click("song-only-language");
    assert!(page.present("song-none-\u{201c}Cebuano only\u{201d} hides 1 matching Arrangement."));
    assert!(!page.present("song-offer-0"));

    page.click("button-Show every language");
    assert!(page.present("song-offer-0"));
    page.close();
}

#[gpui::test]
fn a_title_for_this_mass_is_saved_and_blank_shows_the_songs(cx: &mut TestAppContext) {
    let (mut page, (week, _)) = open(cx, "item-song-title", written_here);
    let id = item(&mut page, week.early, "Communion").id();
    select(&mut page, "outline-item-Communion");
    retype(&mut page, Slot::SongCredits(id), "Fr. Mateo");
    page.vcx
        .executor()
        .advance_clock(Duration::from_millis(1100));
    wait_stored(&mut page, week.early, |stored| {
        song_in(stored, id).identification.credits.as_deref() == Some("Fr. Mateo")
    });

    retype(&mut page, Slot::SongCredits(id), " ");
    page.vcx
        .executor()
        .advance_clock(Duration::from_millis(1100));
    wait_stored(&mut page, week.early, |stored| {
        song_in(stored, id).identification.credits.is_none()
    });
    page.close();
}

#[gpui::test]
fn another_song_over_words_of_this_mass_asks_first(cx: &mut TestAppContext) {
    let (mut page, (week, arrangement)) = open(cx, "item-song-own", written_here);
    let id = item(&mut page, week.early, "Communion").id();
    select(&mut page, "outline-item-Communion");
    assert!(page.present("song-Written for this Mass only-Ug ako"));
    page.click("button-Change song or arrangement");
    wait_for(&mut page, "song-offer-0");
    page.click("song-offer-0");

    page.click(CHANGE);
    assert_eq!(surface(&mut page).as_deref(), Some(ASKED));
    page.click("button-Keep them");
    later(&mut page);
    assert_eq!(chosen(&content(&mut page, week.early), id), None);

    page.click(CHANGE);
    page.click("button-Discard and continue");
    wait_stored(&mut page, week.early, |stored| {
        chosen(stored, id) == Some(arrangement)
    });
    later(&mut page);
    assert_eq!(surface(&mut page), None);
    page.close();
}

#[gpui::test]
fn open_in_library_shows_the_song_and_the_mass_keeps_the_way_back(cx: &mut TestAppContext) {
    let (mut page, (week, song)) = open(cx, "item-song-open", |parish| {
        let week = linked(parish);
        let (song, arrangement) = song(parish, "Awit", "Cebuano");
        let content = SongContent {
            song: Some(ChosenSong::library(arrangement)),
            ..SongContent::default()
        };
        communion(parish, &week, content);
        (week, song)
    });
    select(&mut page, "outline-item-Communion");
    page.click("button-Open in Library");
    let shell = page.shell.clone();
    let selected = shell.read_with(page.vcx, |shell, cx| shell.songs().read(cx).selected());
    assert_eq!(selected, Some(song));

    go(&mut page, Destination::Masses);
    assert_eq!(opened(&mut page), Some(week.early));
    wait_for(&mut page, "button-Open in Library");
    page.close();
}

#[gpui::test]
fn another_song_over_a_typed_title_asks_and_one_undo_brings_it_back(cx: &mut TestAppContext) {
    let (mut page, (week, first, second)) = open(cx, "item-song-typed", two_songs);
    let id = item(&mut page, week.early, "Communion").id();
    select(&mut page, "outline-item-Communion");
    retype(&mut page, Slot::SongTitle(id), "Ug ako");
    save_typed(&mut page);
    wait_stored(&mut page, week.early, |stored| {
        song_in(stored, id).identification.title.is_some()
    });
    page.click(BUTTON);
    wait_for(&mut page, "song-offer-1");
    page.click("song-offer-1");
    page.click("button-Change to \u{201c}Balaan\u{201d}");
    assert_eq!(surface(&mut page).as_deref(), Some(ASKED));
    page.click("button-Keep them");
    later(&mut page);
    let kept = song_in(&content(&mut page, week.early), id);
    assert_eq!(kept.identification.title.as_deref(), Some("Ug ako"));
    assert_eq!(chosen(&content(&mut page, week.early), id), Some(first));

    page.click("button-Change to \u{201c}Balaan\u{201d}");
    page.click("button-Discard and continue");
    wait_stored(&mut page, week.early, |stored| {
        chosen(stored, id) == Some(second)
    });
    later(&mut page);
    assert_eq!(surface(&mut page), None);
    page.press("ctrl-z");
    wait_stored(&mut page, week.early, |stored| {
        let said = song_in(stored, id).identification.title;
        chosen(stored, id) == Some(first) && said.as_deref() == Some("Ug ako")
    });
    page.close();
}

#[gpui::test]
fn a_refused_save_keeps_the_picker_and_its_mark(cx: &mut TestAppContext) {
    let (mut page, (week, first, _)) = open(cx, "item-song-refused", two_songs);
    let id = item(&mut page, week.early, "Communion").id();
    select(&mut page, "outline-item-Communion");
    page.source.fail_writes.set(true);
    retype(&mut page, Slot::Name(id), "Communion song");
    save_typed(&mut page);
    wait_for(&mut page, "plan-save-state-Couldn't save");

    page.click(BUTTON);
    wait_for(&mut page, "song-offer-1");
    page.click("song-offer-1");
    page.click("button-Change to \u{201c}Balaan\u{201d}");
    later(&mut page);
    assert_eq!(surface(&mut page).as_deref(), Some(PICKER));
    assert!(page.present("button-Change to \u{201c}Balaan\u{201d}"));
    assert_eq!(chosen(&content(&mut page, week.early), id), Some(first));
    page.source.fail_writes.set(false);
    page.close();
}

#[gpui::test]
fn a_mark_filtered_away_is_not_taken(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "item-song-filtered", |parish| {
        let week = linked(parish);
        song(parish, "Awit", "Cebuano");
        song(parish, "Hymn", "English");
        week
    });
    let id = item(&mut page, week.early, "Entrance Song").id();
    select(&mut page, SONG);
    page.click("button-Choose a Song");
    wait_for(&mut page, "song-offer-1");
    page.click("song-offer-1");
    assert!(page.present("button-Choose \u{201c}Hymn\u{201d}"));

    page.click("song-only-language");
    assert!(!page.present("button-Choose \u{201c}Hymn\u{201d}"));
    page.click("button-Choose this arrangement");
    later(&mut page);
    assert_eq!(chosen(&content(&mut page, week.early), id), None);
    assert_eq!(surface(&mut page).as_deref(), Some("Choose a Song"));
    page.close();
}

#[gpui::test]
fn enter_in_the_search_takes_the_marked_song(cx: &mut TestAppContext) {
    let (mut page, (week, arrangement)) = open(cx, "item-song-enter", |parish| {
        let week = linked(parish);
        let (_, arrangement) = song(parish, "Awit", "Cebuano");
        (week, arrangement)
    });
    let id = item(&mut page, week.early, "Entrance Song").id();
    select(&mut page, SONG);
    page.click("button-Choose a Song");
    wait_for(&mut page, "song-offer-0");
    page.press("down");
    page.press("enter");
    wait_stored(&mut page, week.early, |stored| {
        chosen(stored, id) == Some(arrangement)
    });
    later(&mut page);
    assert_eq!(surface(&mut page), None);
    page.close();
}

#[gpui::test]
fn the_songs_own_title_stands_in_an_empty_title_field(cx: &mut TestAppContext) {
    let (mut page, (week, ..)) = open(cx, "item-song-hint", two_songs);
    let id = item(&mut page, week.early, "Communion").id();
    select(&mut page, "outline-item-Communion");
    let Input::Line(field) = input(&mut page, Slot::SongTitle(id)) else {
        panic!("a title is one line");
    };
    let hint = page.vcx.update(|_, cx| field.placeholder(cx));
    assert_eq!(&*hint, "Awit");
    page.close();
}

#[gpui::test]
fn a_copy_says_when_the_librarys_arrangement_changed(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "item-song-copy", |parish| {
        let week = linked(parish);
        let (_, arrangement) = song(parish, "Awit", "Cebuano");
        let entity = RevisionEntity::Arrangement(arrangement);
        let read = parish.slot.with(|storage| storage.latest_revision(entity));
        let executor = parish.cx.foreground_executor();
        let base = executor.block_test(read.expect("open"));
        let copy = SongCopy {
            base: base.expect("revision"),
            lyrics: words("Ania kami karon"),
        };
        save_words(parish, arrangement, "Ania kami gihapon");
        let content = SongContent {
            song: Some(ChosenSong::Library {
                arrangement,
                copy: Some(copy),
            }),
            ..SongContent::default()
        };
        communion(parish, &week, content);
        week
    });
    select(&mut page, "outline-item-Communion");
    wait_for(&mut page, CHANGED);
    assert!(page.present(SEES_BOTH));
    page.close();
}

#[gpui::test]
fn an_arrangement_the_library_lacks_shows_no_title_cue_and_says_why(cx: &mut TestAppContext) {
    let (mut page, library) = open(cx, "item-song-missing", |parish| {
        let week = linked(parish);
        let (_, arrangement) = song(parish, "Awit", "Cebuano");
        let content = SongContent {
            song: Some(ChosenSong::library(arrangement)),
            ..SongContent::default()
        };
        communion(parish, &week, content);
        parish.library.clone()
    });
    select(&mut page, "outline-item-Communion");
    wait_for(&mut page, SEES_BOTH);
    library.update(page.vcx, |store, cx| {
        store.replace_library(SongLibrary::new(), cx);
    });
    settle(page.vcx);
    assert!(page.present(GONE));
    assert!(!page.present("song-card-Title Cue"));
    page.close();
}

#[gpui::test]
fn rows_stay_in_view_and_still_on_a_laptop_at_200_per_cent(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "item-song-narrow", |parish| {
        let week = linked(parish);
        song(parish, "Awit", "Cebuano");
        week
    });
    select(&mut page, SONG);
    page.click("button-Choose a Song");
    wait_for(&mut page, "song-offer-0");
    narrow(&mut page);

    let row = page.vcx.debug_bounds("song-offer-0").expect("a row");
    let body = page.vcx.debug_bounds("overlay-body-Choose a Song");
    let body = body.expect("the picker");
    let search = page.vcx.debug_bounds("song-picker-search");
    let seen = row.top() >= body.top() && row.bottom() <= body.bottom();
    assert!(seen, "{row:?} in {body:?}, search {search:?}");
    page.click("song-offer-0");
    let still = page.vcx.debug_bounds("song-offer-0").expect("a row");
    let button = page.vcx.debug_bounds("button-Choose \u{201c}Awit\u{201d}");
    assert_eq!(still, row);
    assert!(
        button.is_some(),
        "the row was not marked: {row:?} in {body:?}"
    );
    page.close();
}

const CUSTOMIZE: &str = "button-Customize for this Mass";
const RETURN: &str = "button-Return to library arrangement";
const RETURNING: &str = "Return to library arrangement?";

/// The lyrics the item holds itself.
fn held(stored: &MassPlanContent, id: MassItemId) -> Option<ArrangementLyrics> {
    song_in(stored, id).song?.lyrics().cloned()
}

/// Selects "Communion", which sings "Awit", and copies it for this Mass.
fn copied(page: &mut Opened<'_>, week: &Week) -> (MassItemId, ArrangementLyrics) {
    let id = item(page, week.early, "Communion").id();
    select(page, "outline-item-Communion");
    page.click(CUSTOMIZE);
    let stored = wait_stored(page, week.early, |stored| held(stored, id).is_some());
    let lyrics = held(&stored, id).expect("a copy");
    later(page);
    (id, lyrics)
}

/// What the Library has of `arrangement`.
fn in_library(
    page: &mut Opened<'_>,
    library: &Entity<LibraryStore>,
    arrangement: ArrangementId,
) -> ArrangementLyrics {
    library.read_with(page.vcx, |store, _| {
        let found = store.library().arrangement(arrangement);
        found.expect("arrangement").lyrics()
    })
}

#[gpui::test]
fn a_customized_song_changes_its_words_everywhere_and_not_in_the_library(cx: &mut TestAppContext) {
    let (mut page, (week, first, store)) = open(cx, "item-song-customize", |parish| {
        let (week, first, _) = two_songs(parish);
        (week, first, parish.library.clone())
    });
    let library = in_library(&mut page, &store, first);
    let (id, copy) = copied(&mut page, &week);
    assert_eq!(copy, library);
    assert!(page.present("song-Copied for this Mass, from the Library-Awit"));
    assert!(!page.present(CUSTOMIZE));
    assert!(page.present("song-shared-1-Sung 2 times. A change to these words changes them all."));
    assert!(page.present("song-shared-2-The same words as 1. Verse 1."));

    let verse = copy.sections[0].id;
    retype(&mut page, Slot::Words(id, verse), "Ania kami karon");
    save_typed(&mut page);
    let stored = wait_stored(&mut page, week.early, |stored| {
        held(stored, id).is_some_and(|held| held.sections[0].lyrics == "Ania kami karon")
    });
    let changed = held(&stored, id).expect("a copy");
    assert_eq!(changed.sections.len(), 1);
    assert_eq!(changed.sequence, copy.sequence);
    assert_eq!(in_library(&mut page, &store, first), library);

    page.click("outline-item-Communion");
    page.press("ctrl-z");
    wait_stored(&mut page, week.early, |stored| {
        held(stored, id).as_ref() == Some(&copy)
    });
    shows(&mut page, Slot::Words(id, verse), "Ania kami");
    page.close();
}

#[gpui::test]
fn an_arrangement_that_changed_after_it_was_shown_is_not_copied(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "item-song-stale", |parish| {
        let (week, first, _) = two_songs(parish);
        let shown = parish
            .library
            .read_with(parish.cx, |store, _| store.library().clone());
        save_words(parish, first, "Ania kami gihapon");
        // The pane still shows what the Library had.
        parish.library.update(parish.cx, |store, cx| {
            store.replace_library(shown, cx);
        });
        week
    });
    let id = item(&mut page, week.early, "Communion").id();
    select(&mut page, "outline-item-Communion");
    page.click(CUSTOMIZE);
    page.wait_toast(
        "Not copied: the Library\u{2019}s arrangement changed after it was shown. Check it and try \
         again.",
    );
    assert_eq!(held(&content(&mut page, week.early), id), None);
    page.close();
}

#[gpui::test]
fn one_occurrence_gets_words_of_its_own(cx: &mut TestAppContext) {
    let (mut page, (week, ..)) = open(cx, "item-song-fork", two_songs);
    let (id, copy) = copied(&mut page, &week);
    page.click("song-fork-2");
    let stored = wait_stored(&mut page, week.early, |stored| {
        held(stored, id).is_some_and(|held| held.sections.len() == 2)
    });
    let forked = held(&stored, id).expect("a copy");
    let (shared, own) = (forked.sequence[0].section, forked.sequence[1].section);
    assert_eq!(shared, copy.sections[0].id);
    assert_eq!(forked.sections[1].id, own);
    // The congregation sees the same label over both.
    assert_eq!(forked.sections[1].label.as_deref(), Some("Verse 1"));
    assert_eq!(forked.sections[1].lyrics, "Ania kami");
    assert!(page.present("song-row-2. Verse 1 (2)"));
    assert!(!page.present("song-fork-1"));
    assert!(holds_keyboard(&mut page, Slot::Words(id, own)));

    retype(&mut page, Slot::Words(id, own), "Ania na kami");
    save_typed(&mut page);
    let stored = wait_stored(&mut page, week.early, |stored| {
        held(stored, id).is_some_and(|held| held.sections[1].lyrics == "Ania na kami")
    });
    let edited = held(&stored, id).expect("a copy");
    assert_eq!(edited.sections[0].lyrics, "Ania kami");
    page.close();
}

#[gpui::test]
fn an_occurrence_is_moved_removed_and_sung_again_and_its_words_stay(cx: &mut TestAppContext) {
    let (mut page, (week, ..)) = open(cx, "item-song-order", two_songs);
    let (id, copy) = copied(&mut page, &week);
    let order = |stored: &MassPlanContent| -> Vec<OccurrenceId> {
        let held = held(stored, id).expect("a copy");
        held.sequence.iter().map(|held| held.id).collect()
    };
    let (one, two) = (copy.sequence[0].id, copy.sequence[1].id);
    // The buttons of the last row.
    page.click("button-Move up");
    wait_stored(&mut page, week.early, |stored| order(stored) == [two, one]);
    later(&mut page);
    page.click("button-Remove");
    wait_stored(&mut page, week.early, |stored| order(stored) == [two]);
    later(&mut page);
    page.click("button-Remove");
    let stored = wait_stored(&mut page, week.early, |stored| order(stored).is_empty());
    assert_eq!(held(&stored, id).expect("a copy").sections, copy.sections);
    assert!(page.present("song-nothing-sung"));
    assert!(page.present(
        "item-shows-The congregation sees the title Cue. There are no words to show yet."
    ));

    later(&mut page);
    page.click("button-Add Verse 1");
    wait_stored(&mut page, week.early, |stored| order(stored).len() == 1);
    assert!(page.present("song-row-1. Verse 1"));
    later(&mut page);
    page.press("ctrl-z");
    wait_stored(&mut page, week.early, |stored| order(stored).is_empty());
    page.close();
}

#[gpui::test]
fn returning_compares_first_keeps_the_typed_title_and_is_one_undo(cx: &mut TestAppContext) {
    let (mut page, (week, first, _)) = open(cx, "item-song-return", two_songs);
    let (id, copy) = copied(&mut page, &week);
    retype(&mut page, Slot::SongTitle(id), "Ug ako");
    save_typed(&mut page);
    let verse = copy.sections[0].id;
    retype(&mut page, Slot::Words(id, verse), "Ania kami karon");
    save_typed(&mut page);
    let changed = |stored: &MassPlanContent| {
        held(stored, id).is_some_and(|held| held.sections[0].lyrics == "Ania kami karon")
    };
    wait_stored(&mut page, week.early, changed);
    later(&mut page);

    page.click(RETURN);
    assert_eq!(surface(&mut page).as_deref(), Some(RETURNING));
    assert!(page.present("song-return-The sections differ. They are sung in the same order."));
    assert!(page.present("compare-current-line-0-0-changed"));
    assert!(page.present("compare-revision-line-0-0-changed"));
    page.click("tab-0");
    assert!(page.present("compare-current-Title-changed"));
    assert!(page.present("compare-current-Rendition attribution"));
    page.click("button-Cancel");
    later(&mut page);
    assert!(changed(&content(&mut page, week.early)));

    page.click(RETURN);
    page.click(RETURN);
    let stored = wait_stored(&mut page, week.early, |stored| held(stored, id).is_none());
    assert_eq!(chosen(&stored, id), Some(first));
    let title = song_in(&stored, id).identification.title;
    assert_eq!(title.as_deref(), Some("Ug ako"));
    later(&mut page);
    assert_eq!(surface(&mut page), None);
    assert!(page.present(CUSTOMIZE));

    page.press("ctrl-z");
    wait_stored(&mut page, week.early, changed);
    page.close();
}

#[gpui::test]
fn a_copy_of_an_arrangement_the_library_lacks_cannot_be_returned(cx: &mut TestAppContext) {
    let (mut page, (week, library)) = open(cx, "item-song-no-return", |parish| {
        let (week, ..) = two_songs(parish);
        (week, parish.library.clone())
    });
    let (id, copy) = copied(&mut page, &week);
    page.click(RETURN);
    library.update(page.vcx, |store, cx| {
        store.replace_library(SongLibrary::new(), cx);
    });
    settle(page.vcx);
    assert!(page.present("song-return-gone"));
    page.click(RETURN);
    page.click("button-Cancel");
    later(&mut page);
    assert_eq!(
        held(&content(&mut page, week.early), id).as_ref(),
        Some(&copy)
    );
    assert!(!page.present(RETURN));
    assert!(
        page.present("song-note-This Mass keeps its own copy, as there is nothing to return to.")
    );
    page.close();
}

#[gpui::test]
fn words_written_for_this_mass_are_edited_in_place(cx: &mut TestAppContext) {
    let (mut page, (week, _)) = open(cx, "item-song-own-words", written_here);
    let id = item(&mut page, week.early, "Communion").id();
    let before = held(&content(&mut page, week.early), id).expect("lyrics");
    select(&mut page, "outline-item-Communion");
    assert!(!page.present(RETURN));
    let verse = before.sections[0].id;
    retype(&mut page, Slot::Words(id, verse), "Ug kita usab");
    save_typed(&mut page);
    let stored = wait_stored(&mut page, week.early, |stored| {
        held(stored, id).is_some_and(|held| held.sections[0].lyrics == "Ug kita usab")
    });
    let song = song_in(&stored, id).song;
    assert!(matches!(song, Some(ChosenSong::Own(_))));
    page.close();
}

fn planner(page: &mut Opened<'_>) -> Entity<Planner> {
    let masses = page.masses();
    masses.read_with(page.vcx, |masses, _| {
        masses.planner().expect("open").clone()
    })
}

/// `copy` with `text` in its first section, sung as `order` says.
fn with_words(copy: &ArrangementLyrics, text: &str, order: &[usize]) -> ArrangementLyrics {
    let mut lyrics = copy.clone();
    lyrics.sections[0].lyrics = text.to_owned();
    lyrics.sequence = order.iter().map(|at| copy.sequence[*at].clone()).collect();
    lyrics
}

#[gpui::test]
fn words_just_typed_are_stored_with_the_action_pressed_next(cx: &mut TestAppContext) {
    let (mut page, (week, ..)) = open(cx, "item-song-typed-act", two_songs);
    let (id, copy) = copied(&mut page, &week);
    let verse = Slot::Words(id, copy.sections[0].id);
    // The buttons of the last row.
    retype(&mut page, verse, "Ania kami karon");
    page.click("button-Move up");
    let moved = with_words(&copy, "Ania kami karon", &[1, 0]);
    wait_stored(&mut page, week.early, |stored| {
        held(stored, id).as_ref() == Some(&moved)
    });
    later(&mut page);

    retype(&mut page, verse, "Ania kita");
    page.click("song-fork-2");
    let stored = wait_stored(&mut page, week.early, |stored| {
        held(stored, id).is_some_and(|held| held.sections.len() == 2)
    });
    let forked = held(&stored, id).expect("a copy");
    let texts = |lyrics: &ArrangementLyrics| -> Vec<String> {
        let sections = lyrics.sections.iter();
        sections.map(|section| section.lyrics.clone()).collect()
    };
    assert_eq!(texts(&forked), ["Ania kita", "Ania kita"]);
    later(&mut page);

    let own = Slot::Words(id, forked.sections[1].id);
    retype(&mut page, own, "Ania na kita");
    page.click("button-Remove");
    let stored = wait_stored(&mut page, week.early, |stored| {
        held(stored, id).is_some_and(|held| held.sequence.len() == 1)
    });
    let left = held(&stored, id).expect("a copy");
    assert_eq!(texts(&left), ["Ania kita", "Ania na kita"]);
    assert_eq!(left.sequence[0], forked.sequence[0]);
    page.close();
}

#[gpui::test]
fn words_just_typed_are_kept_when_another_item_is_selected(cx: &mut TestAppContext) {
    let (mut page, (week, ..)) = open(cx, "item-song-typed-leave", two_songs);
    let (id, copy) = copied(&mut page, &week);
    let verse = Slot::Words(id, copy.sections[0].id);
    retype(&mut page, verse, "Ania kami karon");
    page.click(AMEN);
    let typed = with_words(&copy, "Ania kami karon", &[0, 1]);
    wait_stored(&mut page, week.early, |stored| {
        held(stored, id).as_ref() == Some(&typed)
    });
    page.click("outline-item-Communion");
    shows(&mut page, verse, "Ania kami karon");
    page.close();
}

#[gpui::test]
fn a_blank_line_typed_makes_two_slides_and_is_stored_as_typed(cx: &mut TestAppContext) {
    let (mut page, (week, ..)) = open(cx, "item-song-blank-line", two_songs);
    let (id, copy) = copied(&mut page, &week);
    assert!(!page.present("reusable-slide-1-2"));
    retype(&mut page, Slot::Words(id, copy.sections[0].id), "Ania kami");
    page.press("enter enter");
    typed(&mut page, "Karon na");
    save_typed(&mut page);
    let divided = with_words(&copy, "Ania kami\n\nKaron na", &[0, 1]);
    wait_stored(&mut page, week.early, |stored| {
        held(stored, id).as_ref() == Some(&divided)
    });
    wait_for(&mut page, "reusable-slide-1-2");
    assert!(!page.present("reusable-slide-1-3"));
    page.close();
}

#[gpui::test]
fn two_items_are_customized_while_both_reads_run(cx: &mut TestAppContext) {
    let (mut page, (week, first, store)) = open(cx, "item-song-two-copies", |parish| {
        let (week, first, _) = two_songs(parish);
        let content = ItemContent::Song(SongContent {
            song: Some(ChosenSong::library(first)),
            ..SongContent::default()
        });
        let sung = item_of("Offertory", Requirement::Required, content);
        add_to_plan(parish, week.early, vec![sung], None);
        (week, first, parish.library.clone())
    });
    let ids = ["Communion", "Offertory"].map(|title| item(&mut page, week.early, title).id());
    select(&mut page, "outline-item-Communion");
    let shown = in_library(&mut page, &store, first);
    let planner = planner(&mut page);
    page.vcx.update(|window, cx| {
        planner.update(cx, |planner, cx| {
            for id in ids {
                planner.customize_song(id, first, shown.clone(), window, cx);
            }
        });
    });
    wait_stored(&mut page, week.early, |stored| {
        ids.iter()
            .all(|id| held(stored, *id).as_ref() == Some(&shown))
    });
    assert!(page.toasts().is_empty());
    page.close();
}

#[gpui::test]
fn an_item_given_another_song_before_the_read_ends_is_not_copied(cx: &mut TestAppContext) {
    let (mut page, (week, first, second, store)) = open(cx, "item-song-late-read", |parish| {
        let (week, first, second) = two_songs(parish);
        (week, first, second, parish.library.clone())
    });
    let id = item(&mut page, week.early, "Communion").id();
    select(&mut page, "outline-item-Communion");
    let shown = in_library(&mut page, &store, first);
    let planner = planner(&mut page);
    page.vcx.update(|window, cx| {
        planner.update(cx, |planner, cx| {
            planner.customize_song(id, first, shown, window, cx);
            let now = planner.draft().session.read(cx).content().clone();
            let other = planner.named(
                &now,
                |plans, plan, next| {
                    let local = OnLocalContent::Discard;
                    plans.choose_arrangement(plan, next, id, Some(second), local)
                },
                cx,
            );
            assert!(planner.commit(other.expect("another Song"), "", cx));
        });
    });
    let said = "Not copied: this item or its Mass changed in the meantime. Check it and try again.";
    page.wait_toast(said);
    assert_eq!(page.toasts(), [said]);
    let stored = wait_stored(&mut page, week.early, |stored| {
        chosen(stored, id) == Some(second)
    });
    assert_eq!(held(&stored, id), None);
    page.close();
}

#[gpui::test]
fn a_copy_after_a_failed_save_is_refused_in_one_toast(cx: &mut TestAppContext) {
    let (mut page, (week, ..)) = open(cx, "item-song-copy-unsaved", two_songs);
    let id = item(&mut page, week.early, "Communion").id();
    select(&mut page, "outline-item-Communion");
    page.source.fail_writes.set(true);
    retype(&mut page, Slot::SongTitle(id), "Ug ako");
    save_typed(&mut page);
    wait_for(&mut page, "plan-save-state-Couldn't save");
    later(&mut page);
    let before = page.toasts().len();
    page.click(CUSTOMIZE);
    page.wait_toast("Not copied: the last change couldn\u{2019}t be saved. Retry the save first.");
    assert_eq!(page.toasts().len(), before + 1);
    page.source.fail_writes.set(false);
    page.close();
}

#[gpui::test]
fn words_of_their_own_that_say_the_same_do_not_differ(cx: &mut TestAppContext) {
    let (mut page, (week, ..)) = open(cx, "item-song-fork-return", two_songs);
    let (id, _) = copied(&mut page, &week);
    page.click("song-fork-2");
    let stored = wait_stored(&mut page, week.early, |stored| {
        held(stored, id).is_some_and(|held| held.sections.len() == 2)
    });
    let own = held(&stored, id).expect("a copy").sections[1].id;
    later(&mut page);

    page.click(RETURN);
    assert!(page.present("song-return-Nothing differs: this Mass sings what the Library has."));
    assert!(page.present("compare-current-line-1-0"));
    assert!(!page.present("compare-current-line-1-0-changed"));
    page.click("tab-2");
    assert!(page.present("compare-current-seq-1"));
    assert!(!page.present("compare-current-seq-1-changed"));
    page.click("button-Cancel");
    later(&mut page);

    retype(&mut page, Slot::Words(id, own), "Ania na kami");
    save_typed(&mut page);
    wait_stored(&mut page, week.early, |stored| {
        held(stored, id).is_some_and(|held| held.sections[1].lyrics == "Ania na kami")
    });
    page.click(RETURN);
    assert!(page.present("song-return-The sections differ. They are sung in the same order."));
    assert!(!page.present("compare-current-line-0-0-changed"));
    assert!(page.present("compare-current-line-1-0-changed"));
    page.click("tab-2");
    assert!(!page.present("compare-current-seq-0-changed"));
    assert!(page.present("compare-current-seq-1-changed"));
    page.click(RETURN);
    wait_stored(&mut page, week.early, |stored| held(stored, id).is_none());
    page.close();
}

#[gpui::test]
fn the_comparisons_slides_are_drawn_in_the_masss_theme(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "item-song-return-theme", |parish| {
        let (week, ..) = two_songs(parish);
        let theme = stored_theme(parish, "Large", large());
        set_mass_theme(parish, week.early, theme);
        week
    });
    copied(&mut page, &week);
    let key = (Some("Verse 1".to_owned()), "Ania kami".to_owned());
    let parish = page.vcx.update(|_, cx| cx.new(SlideFrames::new));
    parish.update(page.vcx, |frames, cx| frames.request(vec![key.clone()], cx));
    page.click(RETURN);
    page.click("tab-3");
    let planner = planner(&mut page);
    let frames = planner.read_with(page.vcx, |planner, cx| planner.compared_frames(cx));
    let frames = frames.expect("a comparison");
    let mut drawn = [None, None];
    for _ in 0..200 {
        settle(page.vcx);
        drawn = [&frames, &parish]
            .map(|frames| frames.read_with(page.vcx, |frames, _| frames.drawn(&key)));
        if drawn.iter().all(Option::is_some) {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let [own, parish] = drawn.map(|frame| frame.expect("composed"));
    assert_ne!(own, parish);
    page.close();
}

#[gpui::test]
fn a_second_press_on_return_changes_nothing_more(cx: &mut TestAppContext) {
    let (mut page, (week, first, _)) = open(cx, "item-song-return-twice", two_songs);
    let (id, copy) = copied(&mut page, &week);
    page.click(RETURN);
    let button = page.vcx.debug_bounds(RETURN).expect("the slideover");
    for _ in 0..2 {
        let at = button.center();
        page.vcx.simulate_click(at, Modifiers::default());
    }
    let stored = wait_stored(&mut page, week.early, |stored| held(stored, id).is_none());
    assert_eq!(chosen(&stored, id), Some(first));
    let done = "This Mass follows the Library\u{2019}s arrangement again.";
    assert!(page.toasts().iter().all(|toast| toast == done));
    later(&mut page);
    assert_eq!(surface(&mut page), None);
    page.press("ctrl-z");
    wait_stored(&mut page, week.early, |stored| {
        held(stored, id).as_ref() == Some(&copy)
    });
    page.close();
}

#[gpui::test]
fn the_open_comparison_follows_the_librarys_words(cx: &mut TestAppContext) {
    let (mut page, (week, first, store)) = open(cx, "item-song-return-live", |parish| {
        let (week, first, _) = two_songs(parish);
        (week, first, parish.library.clone())
    });
    let (id, _) = copied(&mut page, &week);
    page.click(RETURN);
    assert!(page.present("song-return-Nothing differs: this Mass sings what the Library has."));
    let session = HistorySessionId::from_entity(fresh_entity());
    let saved = store.update(page.vcx, |store, cx| {
        store.save_arrangement_lyrics(first, words("Ania kami gihapon"), session, cx)
    });
    let executor = page.vcx.foreground_executor().clone();
    executor.block_test(saved).expect("lyrics");
    wait_for(
        &mut page,
        "song-return-The sections differ. They are sung in the same order.",
    );
    assert!(page.present("compare-revision-line-0-0-changed"));

    page.click(RETURN);
    wait_stored(&mut page, week.early, |stored| held(stored, id).is_none());
    let library = in_library(&mut page, &store, first);
    assert_eq!(library.sections[0].lyrics, "Ania kami gihapon");
    page.close();
}

#[gpui::test]
fn another_song_over_a_customized_copy_asks_first(cx: &mut TestAppContext) {
    let (mut page, (week, _, second)) = open(cx, "item-song-copy-asks", two_songs);
    let (id, copy) = copied(&mut page, &week);
    page.click(BUTTON);
    wait_for(&mut page, "song-offer-1");
    page.click("song-offer-1");
    page.click("button-Change to \u{201c}Balaan\u{201d}");
    assert_eq!(surface(&mut page).as_deref(), Some(ASKED));
    page.click("button-Keep them");
    later(&mut page);
    let kept = held(&content(&mut page, week.early), id);
    assert_eq!(kept.as_ref(), Some(&copy));

    page.click("button-Change to \u{201c}Balaan\u{201d}");
    page.click("button-Discard and continue");
    let stored = wait_stored(&mut page, week.early, |stored| {
        chosen(stored, id) == Some(second)
    });
    assert_eq!(held(&stored, id), None);
    page.close();
}

#[gpui::test]
fn an_occurrence_is_moved_there_and_back_by_keyboard_only(cx: &mut TestAppContext) {
    let (mut page, (week, ..)) = open(cx, "item-song-keys", two_songs);
    let (id, copy) = copied(&mut page, &week);
    focus(&mut page, Slot::Words(id, copy.sections[0].id));
    // Edit this occurrence only, then Move down: the first can't move up.
    page.press("tab tab enter");
    let moved = with_words(&copy, "Ania kami", &[1, 0]);
    wait_stored(&mut page, week.early, |stored| {
        held(stored, id).as_ref() == Some(&moved)
    });
    // At the end, Move up has the keyboard.
    page.press("enter");
    wait_stored(&mut page, week.early, |stored| {
        held(stored, id).as_ref() == Some(&copy)
    });
    page.close();
}
