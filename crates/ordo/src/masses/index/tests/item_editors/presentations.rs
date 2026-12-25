//! The editor of a General Presentation item (T3.9d): its source, its Slides,
//! the Theme they are drawn in and the private delivery context.

use domain::{
    identity::{GeneralPresentationId, ManagedAssetId, PresentationSlideId, ThemeId},
    reusable_content::{PresentationContent, PresentationSlide, SlideContent},
    themes::{
        Background, Lettering, Rgb, RoleStyle, RoleStyles, TextColors, TextRole, ThemeSettings,
        ordo_black,
    },
};
use storage::{AssetUpload, GeneralPresentationContent, NewTheme};

use super::*;
use crate::{library::general_presentations::editor::Slot as SlideText, themes::tests::png};

const SEEN: &str = "item-shows-The congregation sees the Slides, never the delivery context or a \
                    picture\u{2019}s description.";
const RETURN: &str = "button-Return to the Library\u{2019}s version";
const LONG: &str = "Supercalifragilisticexpialidocious";

fn text_slide(body: &str) -> PresentationSlide {
    PresentationSlide {
        id: PresentationSlideId::from_entity(fresh_entity()),
        auto_play_seconds: None,
        content: SlideContent::Text {
            header: None,
            body: body.to_owned(),
            footer: None,
        },
    }
}

fn image_slide() -> PresentationSlide {
    PresentationSlide {
        id: PresentationSlideId::from_entity(fresh_entity()),
        auto_play_seconds: None,
        content: SlideContent::Image {
            image: None,
            header: None,
            caption: Some("Fiesta".to_owned()),
            description: Some("The church".to_owned()),
        },
    }
}

fn content_of(slides: Vec<PresentationSlide>) -> PresentationContent {
    PresentationContent {
        slides,
        ..PresentationContent::default()
    }
}

fn presentation_entry(
    parish: &mut Parish<'_>,
    name: &str,
    slides: Vec<PresentationSlide>,
) -> (GeneralPresentationId, RevisionId) {
    let state = GeneralPresentationContent {
        name: name.to_owned(),
        content: content_of(slides),
    };
    let made = parish
        .slot
        .with(|storage| storage.create_general_presentation(state))
        .expect("open");
    let entry = parish.cx.foreground_executor().block_test(made);
    let entry = entry.expect("entry").entry;
    (entry.id(), entry.revision())
}

/// Gives the image Slide `slide` of the entry a picture, and answers the
/// entry's new revision and the picture.
fn store_picture(
    parish: &mut Parish<'_>,
    (id, revision): (GeneralPresentationId, RevisionId),
    slide: PresentationSlideId,
) -> (RevisionId, ManagedAssetId) {
    let read = parish.slot.with(|storage| storage.general_presentation(id));
    let read = parish
        .cx
        .foreground_executor()
        .block_test(read.expect("open"));
    let content = read.expect("entry").entry.content().clone();
    let upload = AssetUpload {
        bytes: png(),
        media_type: "image/png".to_owned(),
    };
    let session = HistorySessionId::from_entity(fresh_entity());
    let saved = parish
        .slot
        .with(|storage| {
            storage.save_general_presentation_picture(id, content, slide, upload, session, revision)
        })
        .expect("open");
    let saved = parish.cx.foreground_executor().block_test(saved);
    let entry = saved.expect("saved").entry;
    let held = entry.content().slides.iter().find(|held| held.id == slide);
    let Some(SlideContent::Image {
        image: Some(image), ..
    }) = held.map(|held| &held.content)
    else {
        panic!("no picture");
    };
    (entry.revision(), *image)
}

fn presentation_item(
    title: &str,
    requirement: Requirement,
    entry: Option<GeneralPresentationId>,
) -> PlanItem {
    let content = ItemContent::GeneralPresentation {
        context: None,
        source: entry.map_or(EntrySource::Unset, EntrySource::Linked),
    };
    item_of(title, requirement, content)
}

/// The entries of [`announcing`].
struct Announced {
    week: Week,
    notices: GeneralPresentationId,
    welcome: GeneralPresentationId,
    picture: ManagedAssetId,
}

/// The 06:00 Mass with two items that follow the entry **Notices**, the second
/// optional, one with nothing chosen, and one that follows **Welcome**, which
/// has a picture Slide.
fn announcing(parish: &mut Parish<'_>) -> Announced {
    let week = week(parish);
    let slides = vec![text_slide("Good morning."), text_slide("Thank you.")];
    let notices = presentation_entry(parish, "Notices", slides);
    let pictured = image_slide();
    let pictured_id = pictured.id;
    let slides = vec![text_slide("Welcome."), pictured];
    let welcome = presentation_entry(parish, "Welcome", slides);
    let (revision, picture) = store_picture(parish, welcome, pictured_id);
    let items = vec![
        presentation_item("Notices", Requirement::Always, Some(notices.0)),
        presentation_item("Again", Requirement::Optional, Some(notices.0)),
        presentation_item("Blank", Requirement::Always, None),
    ];
    let bound = (LinkedEntry::Presentation(notices.0), notices.1);
    add_to_plan(parish, week.early, items, Some(bound));
    let items = vec![presentation_item(
        "Welcome",
        Requirement::Always,
        Some(welcome.0),
    )];
    let bound = (LinkedEntry::Presentation(welcome.0), revision);
    add_to_plan(parish, week.early, items, Some(bound));
    Announced {
        week,
        notices: notices.0,
        welcome: welcome.0,
        picture,
    }
}

/// What the Library holds of the entry `id`.
fn entry_in(page: &mut Opened<'_>, id: GeneralPresentationId) -> (RevisionId, PresentationContent) {
    let read = page.slot.with(|storage| storage.general_presentation(id));
    let read = page
        .vcx
        .foreground_executor()
        .block_test(read.expect("open"));
    let entry = read.expect("entry").entry;
    (entry.revision(), entry.content().clone())
}

type Presented = (
    Option<PrivateText>,
    EntrySource<GeneralPresentationId, PresentationContent>,
);

fn presented(stored: &MassPlanContent, id: MassItemId) -> Presented {
    match stored.sections.item(id).expect("item").content() {
        ItemContent::GeneralPresentation { context, source } => (context.clone(), source.clone()),
        other => panic!("not a General Presentation: {other:?}"),
    }
}

/// The Slides the item holds itself.
fn own_slides(stored: &MassPlanContent, id: MassItemId) -> Vec<PresentationSlide> {
    let (_, source) = presented(stored, id);
    source.content().expect("its own content").slides.clone()
}

/// The words of each text Slide the item holds itself; an image Slide is "image".
fn bodies(stored: &MassPlanContent, id: MassItemId) -> Vec<String> {
    let slides = own_slides(stored, id).into_iter();
    let said = slides.map(|slide| match slide.content {
        SlideContent::Text { body, .. } => body,
        SlideContent::Image { .. } => "image".to_owned(),
    });
    said.collect()
}

fn holds_own(stored: &MassPlanContent, id: MassItemId) -> bool {
    presented(stored, id).1.content().is_some()
}

#[gpui::test]
fn customizing_slides_touches_neither_the_library_nor_another_item(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "slides-customize", announcing);
    let plan = shelf.week.early;
    let library = entry_in(&mut page, shelf.notices);
    let again = item(&mut page, plan, "Again");
    let notices = item(&mut page, plan, "Notices");
    let id = notices.id();
    let line = Slot::Slide(id, SlideText::Body(library.1.slides[0].id));
    select(&mut page, "outline-item-Notices");
    assert!(page.present("source-From the Library: Notices"));
    wait_for(&mut page, "item-shown-Good morning.");
    wait_for(&mut page, "reusable-slide-1-1");
    assert!(!page.present("reusable-trouble-1-1"));
    assert!(page.present(SEEN));
    assert!(drawn(&mut page, line).is_none());
    assert!(!page.present("button-Add text Slide"));

    page.click("button-Customize for this Mass");
    wait_stored(&mut page, plan, |stored| holds_own(stored, id));
    wait_saved(&mut page);
    retype(&mut page, line, "Good evening.");
    let stored = wait_stored(&mut page, plan, |stored| {
        bodies(stored, id) == ["Good evening.", "Thank you."]
    });
    assert_eq!(entry_in(&mut page, shelf.notices), library);
    assert_eq!(stored.sections.item(again.id()), Some(&again));

    // The typing is one step of Undo, and the copy another.
    wait_saved(&mut page);
    page.click("outline-item-Again");
    page.press("ctrl-z");
    wait_stored(&mut page, plan, |stored| {
        bodies(stored, id) == ["Good morning.", "Thank you."]
    });
    wait_saved(&mut page);
    page.press("ctrl-z");
    wait_stored(&mut page, plan, |stored| {
        stored.sections.item(id) == Some(&notices)
    });
    page.close();
}

#[gpui::test]
fn slides_written_for_this_mass_are_added_timed_moved_and_removed(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "slides-written", announcing);
    let plan = shelf.week.early;
    let id = item(&mut page, plan, "Blank").id();
    select(&mut page, "outline-item-Blank");
    assert!(page.present("source-Nothing chosen yet."));
    assert!(page.present("item-shows-Nothing is chosen, so the congregation has nothing to see."));

    page.click("button-Write for this Mass only");
    let stored = wait_stored(&mut page, plan, |stored| holds_own(stored, id));
    assert!(page.present("source-Written for this Mass only."));
    assert!(page.present("item-shows-There is no Slide for the congregation to see yet."));
    let first = own_slides(&stored, id)[0].id;
    assert!(holds_keyboard(
        &mut page,
        Slot::Slide(id, SlideText::Body(first))
    ));
    typed(&mut page, "One");
    wait_stored(&mut page, plan, |stored| bodies(stored, id) == ["One"]);
    wait_saved(&mut page);

    page.click("button-Add text Slide");
    let stored = wait_stored(&mut page, plan, |stored| own_slides(stored, id).len() == 2);
    let second = own_slides(&stored, id)[1].id;
    let slot = |text| Slot::Slide(id, text);
    assert!(holds_keyboard(&mut page, slot(SlideText::Body(second))));
    typed(&mut page, "Two");
    retype(&mut page, slot(SlideText::Header(second)), "Notice");
    retype(&mut page, slot(SlideText::Footer(second)), "Parish office");
    retype(&mut page, slot(SlideText::SlideTime(second)), "20");
    let written = PresentationSlide {
        id: second,
        auto_play_seconds: Some(20),
        content: SlideContent::Text {
            header: Some("Notice".to_owned()),
            body: "Two".to_owned(),
            footer: Some("Parish office".to_owned()),
        },
    };
    wait_stored(&mut page, plan, |stored| {
        own_slides(stored, id)[1] == written
    });
    wait_saved(&mut page);

    // What is no time is said, and the last one stored stays.
    retype(&mut page, slot(SlideText::SlideTime(second)), "0");
    assert!(page.present("slide-time-2-refused"));
    page.click("outline-item-Blank");
    assert!(!page.present("slide-time-2-refused"));
    shows(&mut page, slot(SlideText::SlideTime(second)), "20");
    wait_saved(&mut page);
    assert_eq!(own_slides(&content(&mut page, plan), id)[1], written);

    // Buttons are found by their label: the last row's is the one found.
    page.click("button-Move up");
    wait_stored(&mut page, plan, |stored| {
        bodies(stored, id) == ["Two", "One"]
    });
    wait_saved(&mut page);
    page.click("button-Remove");
    page.wait_toast("Removed Slide 2.");
    wait_stored(&mut page, plan, |stored| bodies(stored, id) == ["Two"]);
    page.click("button-Undo");
    wait_stored(&mut page, plan, |stored| {
        bodies(stored, id) == ["Two", "One"]
    });
    page.close();
}

#[gpui::test]
fn the_delivery_context_stays_with_the_item_whatever_its_source(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "slides-context", announcing);
    let plan = shelf.week.early;
    let entry = shelf.notices;
    let library = entry_in(&mut page, entry);
    let id = item(&mut page, plan, "Notices").id();
    let said = Slot::Context(id);
    let kept = |stored: &MassPlanContent| {
        presented(stored, id).0 == Some(PrivateText::from("Read slowly"))
    };
    select(&mut page, "outline-item-Notices");
    wait_for(&mut page, "item-shown-Good morning.");
    assert!(page.present("presentation-private"));
    retype(&mut page, said, "Read slowly");
    let stored = wait_stored(&mut page, plan, kept);
    assert_eq!(presented(&stored, id).1, EntrySource::Linked(entry));
    wait_saved(&mut page);

    page.click("button-Customize for this Mass");
    wait_stored(&mut page, plan, |stored| {
        holds_own(stored, id) && kept(stored)
    });
    wait_saved(&mut page);
    page.click(RETURN);
    wait_stored(&mut page, plan, |stored| {
        !holds_own(stored, id) && kept(stored)
    });
    shows(&mut page, said, "Read slowly");
    assert_eq!(entry_in(&mut page, entry), library);
    wait_saved(&mut page);

    focus(&mut page, said);
    page.press("ctrl-a");
    page.press("backspace");
    wait_stored(&mut page, plan, |stored| presented(stored, id).0.is_none());
    page.close();
}

#[gpui::test]
fn returning_changed_slides_asks_first_and_undo_brings_them_back(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "slides-return", announcing);
    let plan = shelf.week.early;
    let id = item(&mut page, plan, "Notices").id();
    let first = entry_in(&mut page, shelf.notices).1.slides[0].id;
    select(&mut page, "outline-item-Notices");
    wait_for(&mut page, "item-shown-Good morning.");
    page.click("button-Customize for this Mass");
    wait_saved(&mut page);
    retype(&mut page, Slot::Slide(id, SlideText::Body(first)), "Mine");
    wait_saved(&mut page);

    page.click(RETURN);
    later(&mut page);
    assert_eq!(
        surface(&mut page).as_deref(),
        Some("Discard this Mass\u{2019}s words?")
    );
    page.click("button-Discard and continue");
    page.wait_toast("Returned to the Library\u{2019}s version.");
    wait_stored(&mut page, plan, |stored| !holds_own(stored, id));
    page.click("button-Undo");
    wait_stored(&mut page, plan, |stored| holds_own(stored, id));
    assert_eq!(
        bodies(&content(&mut page, plan), id),
        ["Mine", "Thank you."]
    );
    page.close();
}

#[gpui::test]
fn a_copied_picture_slide_is_shown_reworded_and_moved(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "slides-picture", announcing);
    let plan = shelf.week.early;
    let library = entry_in(&mut page, shelf.welcome);
    let pictured = library.1.slides[1].id;
    let id = item(&mut page, plan, "Welcome").id();
    select(&mut page, "outline-item-Welcome");
    wait_for(&mut page, "reusable-slide-2-1");
    page.click("button-Customize for this Mass");
    wait_stored(&mut page, plan, |stored| holds_own(stored, id));
    wait_saved(&mut page);
    let slot = |text| Slot::Slide(id, text);
    retype(&mut page, slot(SlideText::Caption(pictured)), "Town fiesta");
    retype(
        &mut page,
        slot(SlideText::Description(pictured)),
        "The plaza",
    );
    let reworded = SlideContent::Image {
        image: Some(shelf.picture),
        header: None,
        caption: Some("Town fiesta".to_owned()),
        description: Some("The plaza".to_owned()),
    };
    wait_stored(&mut page, plan, |stored| {
        own_slides(stored, id)[1].content == reworded
    });
    wait_saved(&mut page);
    page.click("button-Move up");
    wait_stored(&mut page, plan, |stored| {
        bodies(stored, id) == ["image", "Welcome."]
    });
    assert!(!page.present("button-Add image Slide"));
    assert_eq!(entry_in(&mut page, shelf.welcome), library);
    page.close();
}

/// Selects the item with a picture Slide after `spoil` had its way with the
/// picture's file, and checks that the Slide says so and stays.
fn spoiled_picture(cx: &mut TestAppContext, tag: &str, spoil: fn(&std::path::Path)) {
    let (mut page, shelf) = open(cx, tag, announcing);
    let plan = shelf.week.early;
    let before = content(&mut page, plan);
    spoil(&page.dir.join("assets").join(shelf.picture.to_string()));
    select(&mut page, "outline-item-Welcome");
    wait_for(&mut page, "reusable-picture-trouble-2");
    assert_eq!(content(&mut page, plan), before);
    page.close();
}

#[gpui::test]
fn a_picture_missing_from_storage_is_said_and_its_slide_stays(cx: &mut TestAppContext) {
    spoiled_picture(cx, "slides-missing", |file| {
        std::fs::remove_file(file).expect("removed");
    });
}

#[gpui::test]
fn a_damaged_picture_is_said_and_its_slide_stays(cx: &mut TestAppContext) {
    spoiled_picture(cx, "slides-damaged", |file| {
        std::fs::write(file, b"junk").expect("damaged");
    });
}

#[gpui::test]
fn an_item_left_out_says_the_congregation_sees_nothing_of_it(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "slides-omitted", announcing);
    select(&mut page, "outline-item-Again");
    wait_for(&mut page, SEEN);
    page.click("item-Omit");
    wait_for(
        &mut page,
        "item-shows-It is left out of this Mass, so the congregation sees nothing of it.",
    );
    assert!(!page.present(SEEN));
    page.close();
}

/// Ordo Black with general text far too large for a long word.
fn huge_text() -> ThemeSettings {
    let black = ordo_black();
    let style = |role| black.settings().style(role).clone();
    let roles = RoleStyles {
        lyrics: style(TextRole::Lyrics),
        response: style(TextRole::Response),
        psalm: style(TextRole::Psalm),
        reading_passage: style(TextRole::ReadingPassage),
        general_text: RoleStyle::new(vec![200], Lettering::atkinson(400)).expect("sizes"),
        title: style(TextRole::Title),
        song_title: style(TextRole::SongTitle),
        subtitle: style(TextRole::Subtitle),
        meta: style(TextRole::Meta),
        label: style(TextRole::Label),
        citation: style(TextRole::Citation),
    };
    ThemeSettings::new(
        roles,
        TextColors::uniform(Rgb::WHITE),
        Background::Solid(Rgb::BLACK),
        black.settings().layout(),
        black.settings().safe_area(),
    )
    .expect("valid settings")
}

fn feast_theme(parish: &mut Parish<'_>) -> ThemeId {
    let theme = NewTheme {
        name: "Feast".to_owned(),
        settings: huge_text(),
        background: None,
    };
    let made = parish
        .slot
        .with(|storage| storage.create_theme(theme))
        .expect("open");
    let made = parish.cx.foreground_executor().block_test(made);
    made.expect("Theme").theme.id()
}

/// The 06:00 Mass with an item of one long word, and a Theme of its own when
/// `own`.
fn long_word(parish: &mut Parish<'_>, own: bool) -> Week {
    let week = week(parish);
    let (long, revision) = presentation_entry(parish, "Long", vec![text_slide(LONG)]);
    let items = vec![presentation_item("Long", Requirement::Always, Some(long))];
    let bound = (LinkedEntry::Presentation(long), revision);
    add_to_plan(parish, week.early, items, Some(bound));
    if !own {
        return week;
    }
    let theme = feast_theme(parish);
    let read = parish.slot.with(|storage| storage.mass_plan(week.early));
    let read = parish
        .cx
        .foreground_executor()
        .block_test(read.expect("open"));
    let record = read.expect("plan");
    let mut content = MassPlanContent::from(&record.plan);
    content.details.theme = Some(theme);
    let session = HistorySessionId::from_entity(fresh_entity());
    let parent = record.plan.revision();
    let saved = parish
        .slot
        .with(|storage| storage.save_mass_plan(week.early, content, session, parent))
        .expect("open");
    let saved = parish.cx.foreground_executor().block_test(saved);
    saved.expect("saved");
    week
}

#[gpui::test]
fn a_long_word_fits_in_the_parishs_theme(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "slides-parish-theme", |parish| long_word(parish, false));
    select(&mut page, "outline-item-Long");
    wait_for(&mut page, "reusable-slide-1-1");
    assert!(!page.present("reusable-trouble-1-1"));
    page.close();
}

#[gpui::test]
fn slides_are_drawn_in_the_masss_theme(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "slides-theme", |parish| long_word(parish, true));
    select(&mut page, "outline-item-Long");
    // The same word, too wide at the size of the Mass's Theme.
    wait_for(&mut page, "reusable-trouble-1-1");
    assert!(!page.present("presentation-theme-unread"));
    page.close();
}

#[gpui::test]
fn a_failed_save_keeps_the_slide_words_and_present_writes_them(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "slides-failed", announcing);
    let plan = shelf.week.early;
    let id = item(&mut page, plan, "Blank").id();
    let shell = page.shell.clone();
    select(&mut page, "outline-item-Blank");
    page.click("button-Write for this Mass only");
    let stored = wait_stored(&mut page, plan, |stored| holds_own(stored, id));
    let line = Slot::Slide(id, SlideText::Body(own_slides(&stored, id)[0].id));
    wait_saved(&mut page);

    page.source.fail_writes.set(true);
    retype(&mut page, line, "Kept");
    page.vcx
        .executor()
        .advance_clock(Duration::from_millis(1100));
    wait_for(&mut page, "plan-save-state-Couldn't save");
    page.click("outline-item-Again");
    page.click("outline-item-Blank");
    shows(&mut page, line, "Kept");

    page.source.fail_writes.set(false);
    page.click("plan-retry");
    wait_saved(&mut page);
    assert_eq!(bodies(&content(&mut page, plan), id), ["Kept"]);

    retype(&mut page, line, "Now");
    page.vcx
        .update(|window, cx| shell.update(cx, |shell, cx| shell.enter_presenter(window, cx)));
    wait_stored(&mut page, plan, |stored| bodies(stored, id) == ["Now"]);
    wait_presenting(&mut page);
    page.close();
}

#[gpui::test]
fn quit_writes_a_delivery_context_just_typed(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "slides-quit", announcing);
    let plan = shelf.week.early;
    let id = item(&mut page, plan, "Notices").id();
    let shell = page.shell.clone();
    select(&mut page, "outline-item-Notices");
    focus(&mut page, Slot::Context(id));
    typed(&mut page, "Last");
    page.vcx
        .update(|window, cx| shell.update(cx, |shell, cx| shell.allow_close(window, cx)));
    settle(page.vcx);
    click(page.vcx, "button-Quit");
    wait_quit(&mut page);
    let context = presented(&content(&mut page, plan), id).0;
    assert_eq!(context, Some(PrivateText::from("Last")));
    page.close();
}

#[gpui::test]
fn a_past_mass_shows_its_slides_and_context_without_fields(cx: &mut TestAppContext) {
    let slide = text_slide("Old words");
    let line = slide.id;
    let (mut page, ()) = open(cx, "slides-past", |parish| {
        let feast = parish.celebration("Past Feast", "2026-10-21");
        let plan = parish.plan(&feast, at("07:00"));
        let content = ItemContent::GeneralPresentation {
            context: Some(PrivateText::from("Say softly")),
            source: EntrySource::Own(content_of(vec![slide])),
        };
        let items = vec![item_of("Notices", Requirement::Required, content)];
        add_to_plan(parish, plan, items, None);
    });
    page.tab(1);
    page.click("mass-row-Past Feast-07:00");
    page.press("enter");
    let plan = opened(&mut page).expect("open");
    let id = item(&mut page, plan, "Notices").id();
    page.vcx.simulate_resize(size(px(1920.0), px(2400.0)));
    settle(page.vcx);
    page.click("outline-item-Notices");

    assert!(page.present("item-shown-Old words"));
    assert!(page.present("item-shown-Say softly"));
    assert!(!page.present("button-Add text Slide"));
    assert!(!page.present("button-Remove"));
    assert!(drawn(&mut page, Slot::Context(id)).is_none());
    assert!(drawn(&mut page, Slot::Slide(id, SlideText::Body(line))).is_none());
    page.close();
}

#[gpui::test]
fn slides_and_context_are_written_by_keyboard_at_200_per_cent(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "slides-keys", announcing);
    let plan = shelf.week.early;
    let id = item(&mut page, plan, "Blank").id();
    select(&mut page, "outline-item-Blank");
    narrow(&mut page);

    focus(&mut page, Slot::Name(id));
    page.press("tab");
    page.press("tab");
    page.press("enter");
    let stored = wait_stored(&mut page, plan, |stored| holds_own(stored, id));
    let line = Slot::Slide(id, SlideText::Body(own_slides(&stored, id)[0].id));
    assert!(holds_keyboard(&mut page, line));
    typed(&mut page, "Hello");
    in_view(&mut page, "slide-text-1");

    let said = Slot::Context(id);
    for _ in 0..12 {
        if holds_keyboard(&mut page, said) {
            break;
        }
        page.press("tab");
    }
    assert!(holds_keyboard(&mut page, said));
    typed(&mut page, "Quietly");
    in_view(&mut page, "presentation-context");
    wait_stored(&mut page, plan, |stored| {
        bodies(stored, id) == ["Hello"]
            && presented(stored, id).0 == Some(PrivateText::from("Quietly"))
    });
    page.close();
}

/// [`announcing`], the Library holding a newer version of **Notices** than the
/// Mass shows.
fn outdated_slides(parish: &mut Parish<'_>) -> (Announced, RevisionId) {
    let shelf = announcing(parish);
    let id = shelf.notices;
    let read = parish.slot.with(|storage| storage.general_presentation(id));
    let read = parish
        .cx
        .foreground_executor()
        .block_test(read.expect("open"));
    let entry = read.expect("entry").entry;
    let content = content_of(vec![text_slide("Good day.")]);
    let session = HistorySessionId::from_entity(fresh_entity());
    let saved = parish
        .slot
        .with(|storage| storage.save_general_presentation(id, content, session, entry.revision()))
        .expect("open");
    let saved = parish.cx.foreground_executor().block_test(saved);
    (shelf, saved.expect("saved").entry.revision())
}

#[gpui::test]
fn a_general_presentation_is_chosen_from_the_library(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "slides-choose", announcing);
    let plan = shelf.week.early;
    let id = item(&mut page, plan, "Blank").id();
    select(&mut page, "outline-item-Blank");

    page.click("button-Choose from the Library");
    wait_for(&mut page, "source-pick-row-1");
    assert!(!page.present("source-pick-row-2"));
    page.click("source-pick-row-0");
    let stored = wait_stored(&mut page, plan, |stored| {
        matches!(presented(stored, id).1, EntrySource::Linked(_))
    });
    let EntrySource::Linked(chosen) = presented(&stored, id).1 else {
        panic!("not linked");
    };
    assert!([shelf.notices, shelf.welcome].contains(&chosen));
    let followed = LinkedEntry::Presentation(chosen);
    assert!(stored.bindings.contains_key(&followed));
    wait_for(&mut page, "slide-1");
    page.close();
}

#[gpui::test]
fn newer_slides_are_taken_only_when_asked(cx: &mut TestAppContext) {
    let (mut page, (shelf, newer)) = open(cx, "slides-newer", outdated_slides);
    let plan = shelf.week.early;
    let followed = LinkedEntry::Presentation(shelf.notices);
    let old = content(&mut page, plan).bindings.get(&followed).copied();
    select(&mut page, "outline-item-Notices");
    wait_for(&mut page, "item-shown-Good morning.");
    assert_eq!(
        content(&mut page, plan).bindings.get(&followed).copied(),
        old
    );

    page.click("button-Use the Library\u{2019}s newer version");
    wait_stored(&mut page, plan, |stored| {
        stored.bindings.get(&followed) == Some(&newer)
    });
    wait_for(&mut page, "item-shown-Good day.");
    page.close();
}

#[gpui::test]
fn open_in_library_shows_the_slides_and_back_returns_to_the_item(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "slides-library", announcing);
    let plan = shelf.week.early;
    let again = item(&mut page, plan, "Again").id();
    select(&mut page, "outline-item-Again");
    wait_for(&mut page, "button-Open in Library");
    page.click("button-Open in Library");
    wait_for(&mut page, "reusable-detail");

    go(&mut page, Destination::Masses);
    wait_for(&mut page, "source-From the Library: Notices");
    assert_eq!(opened(&mut page), Some(plan));
    shows(&mut page, Slot::Name(again), "Again");
    page.close();
}
