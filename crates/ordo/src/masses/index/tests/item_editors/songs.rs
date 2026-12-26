//! The editor of a Song item (T3.9e): the picker, the identification Cue and
//! the way to the Library.

use domain::{
    identity::{ArrangementId, HistorySessionId, OccurrenceId, SectionId, SongId},
    mass_planning::{ChosenSong, Identification, SongContent},
    song_library::{
        ArrangementDetails, ArrangementLyrics, OccurrenceDraft, SectionDraft, SongDraft,
    },
};

use super::*;

const CHOOSE: &str = "button-Choose this arrangement";
const CHANGE: &str = "button-Change to this arrangement";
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
    let session = HistorySessionId::from_entity(fresh_entity());
    let saved = parish.library.update(parish.cx, |store, cx| {
        store.save_arrangement_lyrics(arrangement, words("Ania kami"), session, cx)
    });
    executor.block_test(saved).expect("lyrics");
    (song, arrangement)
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
        "item-shows-The congregation sees the title Cue and then the words, section by section.",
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
        let content = ItemContent::Song(SongContent {
            song: Some(ChosenSong::library(arrangement)),
            ..SongContent::default()
        });
        let sung = item_of("Communion", Requirement::Required, content);
        add_to_plan(parish, week.early, vec![sung], None);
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
