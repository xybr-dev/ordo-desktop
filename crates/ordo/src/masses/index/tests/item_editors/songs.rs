//! The editor of a Song item (T3.9e): the picker, the identification Cue and
//! the way to the Library.

use domain::{
    identity::{ArrangementId, HistorySessionId, OccurrenceId, SectionId, SongId},
    mass_planning::{ChosenSong, Identification, SongContent, SongCopy},
    revisions::RevisionEntity,
    song_library::{
        ArrangementDetails, ArrangementLyrics, OccurrenceDraft, SectionDraft, SongDraft,
        SongLibrary,
    },
};

use super::*;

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
