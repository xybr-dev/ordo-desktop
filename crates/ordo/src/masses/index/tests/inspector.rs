//! The Inspector of the planner's selected item, walked Cue by Cue (T3.12a).

use std::sync::Arc;

use domain::{
    identity::{
        ExchangeId, ManagedAssetId, MassItemId, MassPlanId, PresentationSlideId, PsalmVerseId,
        SequenceCueId, ThemeId,
    },
    mass_planning::{
        ChosenSong, CueContent, EntrySource, Evaluation, Inclusion, ItemContent, Outcome, PlanItem,
        PlanItemParts, PsalmContent, PsalmVerse, ReadingContent, ReadingExchanges, Reason,
        Requirement, SequenceCue, SongContent,
    },
    private_text::PrivateText,
    projected_header::HeaderChoice,
    reusable_content::{
        Exchange, LiturgicalRole, PresentationContent, PresentationSlide, Prompt, PromptSpeaker,
        Response, ResponseContent, ResponseSpeaker, SlideContent,
    },
    themes::{Background, FocalPoint, Rgb, ThemeSettings, ordo_black},
};
use gpui::{Entity, ForegroundExecutor, TestAppContext, px, size};
use rendering::Frame;
use storage::{AssetUpload, NewArrangement, NewSection, NewSong, NewTheme};
use ui::environment::{EnvironmentChange, InterfaceScale};

use super::{
    planner::{add_to_plan, content, open_early, save_elsewhere, wait_saved},
    *,
};
use crate::masses::{
    editing::StructureEditor as _,
    inspector::{Inspector, Scope},
    item_editors::{ReadingText, Slot},
    readiness::Fault,
};

mod fix;
mod rows;

pub(super) const NEXT: &str = "button-Next Cue";
const PREVIOUS: &str = "button-Previous Cue";
/// Marks every word that is the operator's alone.
const PRIVATE: &str = "lihim";

/// Where the walk is, of how many, the Cue's kind and what stands in the
/// frame's place.
pub(super) type Seen = (usize, usize, &'static str, String);

pub(super) fn inspector(page: &mut Opened<'_>) -> Entity<Inspector> {
    let masses = page.masses();
    masses.read_with(page.vcx, |masses, cx| {
        let planner = masses.planner().expect("planner");
        planner.read(cx).inspector.clone()
    })
}

fn seen(page: &mut Opened<'_>) -> Option<Seen> {
    let inspector = inspector(page);
    inspector.read_with(page.vcx, |inspector, _| inspector.seen())
}

#[track_caller]
pub(super) fn wait_seen(page: &mut Opened<'_>, done: impl Fn(&Seen) -> bool) -> Seen {
    let mut last = None;
    for _ in 0..200 {
        page.vcx.executor().advance_clock(Duration::from_millis(60));
        page.vcx.run_until_parked();
        last = seen(page);
        let found = last.clone();
        if let Some(found) = found.filter(|found| found.3 != "loading" && done(found)) {
            settle(page.vcx);
            return found;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("never showed; last saw {last:?}");
}

#[track_caller]
fn wait_cue(page: &mut Opened<'_>, at: usize) -> Seen {
    wait_seen(page, |found| found.0 == at)
}

/// Selects the item called `title` and walks it to its end.
#[track_caller]
fn walk(page: &mut Opened<'_>, title: &str) -> Vec<(&'static str, String)> {
    page.click(&format!("outline-item-{title}"));
    let (_, count, kind, screen) = wait_cue(page, 1);
    let mut walked = vec![(kind, screen)];
    for at in 2..=count {
        page.click(NEXT);
        let (_, _, kind, screen) = wait_cue(page, at);
        walked.push((kind, screen));
    }
    walked
}

fn kinds(walked: &[(&'static str, String)]) -> Vec<&'static str> {
    walked.iter().map(|(kind, _)| *kind).collect()
}

#[track_caller]
fn assert_frame(walked: &[(&'static str, String)], at: usize, word: &str) {
    let screen = &walked[at].1;
    assert!(
        screen.starts_with("slide: ") && screen.contains(word),
        "Cue {} shows {screen:?}, not {word:?}",
        at + 1
    );
}

fn item_id() -> MassItemId {
    MassItemId::from_entity(fresh_entity())
}

fn item(id: MassItemId, title: &str, content: ItemContent) -> PlanItem {
    PlanItem::added(id, PrivateText::from(title), content).expect("item")
}

fn restored(
    title: &str,
    requirement: Requirement,
    theme: Option<ThemeId>,
    content: ItemContent,
) -> PlanItem {
    PlanItem::restore(PlanItemParts {
        id: item_id(),
        title: PrivateText::from(title),
        own_title: true,
        requirement,
        inclusion: Inclusion::new(Evaluation {
            outcome: Outcome::Included,
            reason: Reason::Unconditional,
        }),
        theme,
        needs_review: false,
        content,
    })
    .expect("item")
}

fn exchange(prompt: Option<(PromptSpeaker, &str)>, response: &str) -> Exchange {
    Exchange {
        id: ExchangeId::from_entity(fresh_entity()),
        prompt: prompt.map(|(speaker, text)| Prompt {
            speaker,
            text: text.into(),
        }),
        response: Response {
            speaker: ResponseSpeaker::All,
            text: response.to_owned(),
        },
    }
}

/// A Library Song of two sections.
fn song(slot: &StorageSlot, executor: &ForegroundExecutor) -> ItemContent {
    let song = NewSong {
        title: "Panginoon".to_owned(),
        aliases: Vec::new(),
        original_attribution: None,
        provenance: None,
        rights_notes: None,
        liturgical_moments: Vec::new(),
        occasions: Vec::new(),
    };
    let made = slot
        .with(|storage| storage.create_song(song))
        .expect("open");
    let song = executor.block_test(made);
    let section = |lyrics: &str| NewSection {
        label: None,
        lyrics: lyrics.to_owned(),
    };
    let arrangement = NewArrangement {
        song: song.expect("Song").id,
        title: None,
        languages: vec!["Cebuano".to_owned()],
        choirs: Vec::new(),
        rendition_attribution: None,
        occasions: Vec::new(),
        notes: None,
        sections: vec![section("Kaluoy kami"), section("Himaya kanimo")],
        sequence: vec![0, 1],
    };
    let made = slot
        .with(|storage| storage.create_arrangement(arrangement))
        .expect("open");
    let arrangement = executor.block_test(made);
    ItemContent::Song(SongContent {
        song: Some(ChosenSong::library(arrangement.expect("Arrangement").id)),
        ..SongContent::default()
    })
}

/// A Psalm whose two verses the Cantor reads without their being shown.
fn psalm() -> ItemContent {
    let verse = |text: &str| PsalmVerse {
        id: PsalmVerseId::from_entity(fresh_entity()),
        text: text.into(),
    };
    ItemContent::Psalm {
        header: HeaderChoice::Inherit,
        psalm: PsalmContent {
            reference: Some("Salmo 23".to_owned()),
            refrain: Some("Magbalantay".to_owned()),
            verses: vec![verse("lihim usa"), verse("lihim duha")],
            projected: false,
        },
    }
}

/// A Reading whose passage is read without being shown.
fn reading() -> ItemContent {
    ItemContent::Reading {
        role: None,
        own_exchanges: true,
        reading: ReadingContent {
            title: Some("Pagbasa".to_owned()),
            reference: Some("Is 1:1".to_owned()),
            text: Some("lihim tudling".into()),
            projected: false,
            acclamation: None,
            exchanges: ReadingExchanges {
                opening: Vec::new(),
                closing: vec![exchange(None, "Salamat")],
            },
        },
    }
}

fn prompted() -> ItemContent {
    let asked = Some((PromptSpeaker::Lector, "lihim pangutana"));
    ItemContent::Response {
        header: HeaderChoice::Inherit,
        chosen: false,
        source: EntrySource::Own(ResponseContent {
            role: LiturgicalRole::Greeting,
            language: "Cebuano".to_owned(),
            header: HeaderChoice::Inherit,
            exchanges: vec![exchange(asked, "Amen.")],
        }),
    }
}

fn sequence() -> ItemContent {
    let label = |text: &str| Some(PrivateText::from(text));
    let cues = [
        CueContent::Slide(SlideContent::Text {
            header: None,
            body: "Tingog".to_owned(),
            footer: None,
        }),
        CueContent::Wait {
            label: label("lihim hulat"),
        },
        CueContent::Prompt(Prompt {
            speaker: PromptSpeaker::Priest,
            text: "lihim ampo".into(),
        }),
        CueContent::Hold {
            label: label("lihim hunong"),
        },
        CueContent::Wait {
            label: label("lihim paghulat"),
        },
        CueContent::Blackout {
            label: label("lihim ngitngit"),
        },
    ];
    let cue = |content| SequenceCue {
        id: SequenceCueId::from_entity(fresh_entity()),
        content,
    };
    ItemContent::CustomSequence(cues.into_iter().map(cue).collect())
}

fn told(body: &str) -> ItemContent {
    let slide = PresentationSlide {
        id: PresentationSlideId::from_entity(fresh_entity()),
        auto_play_seconds: None,
        content: SlideContent::Text {
            header: None,
            body: body.to_owned(),
            footer: None,
        },
    };
    ItemContent::GeneralPresentation {
        context: Some("lihim konteksto".into()),
        source: EntrySource::Own(PresentationContent {
            slides: vec![slide],
            ..PresentationContent::default()
        }),
    }
}

struct Items {
    plan: MassPlanId,
    song: MassItemId,
    psalm: MassItemId,
    reading: MassItemId,
}

/// The week, the 06:00 Mass also holding one item of every kind. Every item's
/// own name is the operator's.
fn every_kind(parish: &mut Parish<'_>) -> Items {
    let week = week(parish);
    let items = Items {
        plan: week.early,
        song: item_id(),
        psalm: item_id(),
        reading: item_id(),
    };
    let sung = song(&parish.slot, parish.cx.foreground_executor());
    let added = vec![
        item(items.song, "lihim Awit", sung),
        item(items.psalm, "lihim Salmo", psalm()),
        item(items.reading, "lihim Basa", reading()),
        item(item_id(), "lihim Tubag", prompted()),
        item(item_id(), "lihim Hanay", sequence()),
        item(item_id(), "lihim Pahibalo", told("Kasal")),
        item(item_id(), "lihim Undang", ItemContent::Hold),
        item(item_id(), "lihim Itom", ItemContent::Blackout),
    ];
    add_to_plan(parish, week.early, added, None);
    items
}

#[gpui::test]
fn every_kind_of_item_is_walked_and_no_frame_holds_the_operators_words(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "inspector-kinds", every_kind);
    open_early(&mut page);
    let mut frames = Vec::new();

    let sung = walk(&mut page, "lihim Awit");
    assert_eq!(kinds(&sung), ["Song title", "Lyrics", "Lyrics"]);
    assert_frame(&sung, 0, "Panginoon");
    assert_frame(&sung, 1, "Kaluoy");
    assert_frame(&sung, 2, "Himaya");
    assert!(page.present("inspector-Congregation sees-This slide"));
    assert!(page.present("inspector-Slide-Fits"));
    frames.extend(sung);

    let verses = walk(&mut page, "lihim Salmo");
    assert_eq!(
        kinds(&verses),
        ["Refrain", "Wait", "Refrain", "Wait", "Refrain"]
    );
    assert_frame(&verses, 0, "Magbalantay");
    assert_eq!(verses[1].1, verses[0].1, "a verse leaves the refrain up");
    frames.extend(verses);

    let read = walk(&mut page, "lihim Basa");
    assert_eq!(kinds(&read), ["Reading title", "Wait", "Response"]);
    assert_frame(&read, 0, "Pagbasa");
    assert_eq!(read[1].1, read[0].1);
    assert_frame(&read, 2, "Salamat");
    page.click(PREVIOUS);
    wait_cue(&mut page, 2);
    assert!(page.present("inspector-private-Read without being shown-lihim tudling"));
    assert!(page.present("inspector-Congregation sees-Unchanged"));
    frames.extend(read);

    let answered = walk(&mut page, "lihim Tubag");
    assert_eq!(kinds(&answered), ["Private prompt", "Response"]);
    assert_eq!(answered[0].1, "black");
    assert_frame(&answered, 1, "Amen");
    page.click(PREVIOUS);
    wait_cue(&mut page, 1);
    assert!(page.present("inspector-private-Lector-lihim pangutana"));
    assert!(page.present("inspector-operator-only"));
    assert!(page.present("inspector-frame-black"));
    frames.extend(answered);

    let custom = walk(&mut page, "lihim Hanay");
    assert_eq!(
        kinds(&custom),
        [
            "Slide",
            "Wait",
            "Private prompt",
            "Hold",
            "Wait",
            "Blackout"
        ]
    );
    assert_frame(&custom, 0, "Tingog");
    assert_eq!(custom[1].1, custom[0].1, "a Wait leaves the Slide up");
    for (kind, screen) in &custom[2..] {
        assert_eq!(screen, "black", "{kind}");
    }
    assert!(page.present("inspector-private-Blackout-lihim ngitngit"));
    assert!(page.present("inspector-Cue-Blackout"));
    frames.extend(custom);

    let told = walk(&mut page, "lihim Pahibalo");
    assert_eq!(kinds(&told), ["Slide"]);
    assert_frame(&told, 0, "Kasal");
    assert!(page.present("inspector-private-Delivery context-lihim konteksto"));
    frames.extend(told);

    for (title, kind) in [("lihim Undang", "Hold"), ("lihim Itom", "Blackout")] {
        let stopped = walk(&mut page, title);
        assert_eq!(stopped, [(kind, "black".to_owned())]);
        assert!(page.present(&format!("inspector-private-{kind}-{title}")));
        assert!(page.present("inspector-Congregation sees-Black"));
    }

    for (kind, screen) in frames {
        let held = screen.to_lowercase().contains(PRIVATE);
        assert!(!held, "the {kind} frame reads {screen:?}");
    }
    page.close();
}

#[gpui::test]
fn what_cannot_be_shown_says_why_in_words(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "inspector-why", |parish| {
        let week = week(parish);
        let nothing = ItemContent::Song(SongContent::default());
        let optional = restored("Pangatulo", Requirement::Optional, None, nothing);
        add_to_plan(parish, week.early, vec![optional], None);
    });
    open_early(&mut page);

    page.click("outline-item-Entrance Song");
    let (_, count, kind, screen) = wait_cue(&mut page, 1);
    let why = "Nothing was chosen or written yet.";
    assert_eq!((count, kind), (1, "Unavailable"));
    assert_eq!(screen, format!("cannot: {why}"));
    assert!(page.present(&format!("inspector-frame-words-{why}")));
    assert!(!page.present("inspector-frame-black"));
    assert!(page.present("inspector-Congregation sees-Can\u{2019}t be shown"));

    page.click("outline-item-Pangatulo");
    let none = "It is optional and nothing is chosen, so it has no Cues.";
    wait_for_selector(&mut page, &format!("inspector-none-{none}"));
    assert!(!page.present(NEXT));
    page.close();
}

#[track_caller]
fn wait_for_selector(page: &mut Opened<'_>, selector: &str) {
    for _ in 0..200 {
        page.vcx.run_until_parked();
        if page.present(selector) {
            settle(page.vcx);
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!(
        "{selector} never showed; the Inspector is at {:?}",
        seen(page)
    );
}

fn region(page: &mut Opened<'_>) -> String {
    let shell = page.shell.clone();
    let held = page
        .vcx
        .update(|window, cx| shell.read(cx).focused_region(window, cx));
    held.map(|region| region.to_string()).unwrap_or_default()
}

#[track_caller]
fn go_to_region(page: &mut Opened<'_>, name: &str) {
    for _ in 0..8 {
        if region(page) == name {
            return;
        }
        page.press("f6");
    }
    panic!("F6 never reached {name}; it is at {}", region(page));
}

fn focused_button(page: &mut Opened<'_>) -> Option<&'static str> {
    let inspector = inspector(page);
    page.vcx
        .update(|window, cx| inspector.read(cx).focused_button(window))
}

fn announced(page: &mut Opened<'_>) -> Option<String> {
    let inspector = inspector(page);
    inspector.read_with(page.vcx, |inspector, _| {
        inspector.announced().map(str::to_owned)
    })
}

#[gpui::test]
fn by_keyboard_the_walk_stops_at_both_ends_and_says_where_it_is(cx: &mut TestAppContext) {
    let (mut page, plan) = open(cx, "inspector-keys", |parish| {
        let week = week(parish);
        let added = vec![item(item_id(), "Salmo", psalm())];
        add_to_plan(parish, week.early, added, None);
        week.early
    });
    let first = content(&mut page, plan).sections.sections()[0].id();
    open_early(&mut page);
    go_to_region(&mut page, "Primary list");
    // The pane's own buttons come first, then the first section's header.
    let masses = page.masses();
    for _ in 0..8 {
        let on_row = page.vcx.update(|window, cx| {
            let planner = masses.read(cx).planner().expect("planner");
            planner.read(cx).row_focused(first.entity(), window, cx)
        });
        if on_row {
            break;
        }
        page.press("tab");
    }
    page.press("down down enter");
    wait_cue(&mut page, 1);
    go_to_region(&mut page, "Inspector");
    for _ in 0..6 {
        if focused_button(&mut page).is_some() {
            break;
        }
        page.press("tab");
    }
    assert_eq!(focused_button(&mut page), Some("Next Cue"));

    page.press("enter");
    wait_cue(&mut page, 2);
    assert_eq!(announced(&mut page).as_deref(), Some("Cue 2 of 5: Wait"));
    for at in 3..=5 {
        page.press("enter");
        wait_cue(&mut page, at);
    }
    assert_eq!(focused_button(&mut page), Some("Previous Cue"));
    assert!(page.present("inspector-position-Cue 5 of 5"));
    for at in (1..5).rev() {
        page.press("space");
        wait_cue(&mut page, at);
    }
    assert_eq!(focused_button(&mut page), Some("Next Cue"));
    assert_eq!(announced(&mut page).as_deref(), Some("Cue 1 of 5: Refrain"));
    page.close();
}

#[track_caller]
fn retype(page: &mut Opened<'_>, slot: Slot, text: &str) {
    let masses = page.masses();
    let input = masses.read_with(page.vcx, |masses, cx| {
        let planner = masses.planner().expect("planner");
        planner.read(cx).editors.input_of(slot)
    });
    let input = input.unwrap_or_else(|| panic!("{slot:?} is not drawn"));
    page.vcx.update(|window, cx| input.focus(window, cx));
    settle(page.vcx);
    page.press("ctrl-a");
    page.vcx.simulate_input(text);
    settle(page.vcx);
}

#[gpui::test]
fn an_edit_keeps_the_cue_and_another_item_starts_at_its_first(cx: &mut TestAppContext) {
    let (mut page, items) = open(cx, "inspector-edit", every_kind);
    open_early(&mut page);
    page.click("outline-item-lihim Basa");
    wait_cue(&mut page, 1);
    page.click(NEXT);
    wait_cue(&mut page, 2);

    // Typing goes to the Cue of what is typed.
    let title = Slot::Reading(items.reading, ReadingText::Title);
    retype(&mut page, title, "Ebanghelyo");
    wait_seen(&mut page, |(at, _, _, screen)| {
        *at == 1 && screen.contains("Ebanghelyo")
    });
    // An edit that is not typing leaves the selection where it is.
    page.vcx.simulate_resize(size(px(1920.0), px(2400.0)));
    settle(page.vcx);
    page.click(NEXT);
    let (_, count, ..) = wait_cue(&mut page, 2);
    page.click("button-Add closing exchange");
    let added = wait_seen(&mut page, |(_, now, ..)| *now == count + 1);
    assert_eq!((added.0, added.2), (2, "Wait"));
    let passage = Slot::Reading(items.reading, ReadingText::Passage);
    retype(&mut page, passage, "lihim bag-o");
    wait_for_selector(
        &mut page,
        "inspector-private-Read without being shown-lihim bag-o",
    );
    assert_eq!(wait_cue(&mut page, 2).2, "Wait");

    // Undo is refused while the passage is being saved.
    wait_saved(&mut page);
    let masses = page.masses();
    page.vcx.update(|_, cx| {
        let planner = masses.read(cx).planner().cloned().expect("a planner");
        planner.update(cx, |planner, cx| planner.undo(cx));
    });
    wait_for_selector(
        &mut page,
        "inspector-private-Read without being shown-lihim tudling",
    );
    wait_seen(&mut page, |(at, _, _, screen)| {
        *at == 2 && screen.contains("Ebanghelyo")
    });

    page.click("outline-item-lihim Salmo");
    assert_eq!(wait_cue(&mut page, 1).2, "Refrain");
    page.click("outline-item-lihim Basa");
    assert_eq!(wait_cue(&mut page, 1).2, "Reading title");
    page.close();
}

#[gpui::test]
fn an_answer_for_another_item_is_dropped_and_the_title_cue_is_its_own_walk(
    cx: &mut TestAppContext,
) {
    let (mut page, items) = open(cx, "inspector-late", every_kind);
    open_early(&mut page);
    let readiness = page
        .shell
        .read_with(page.vcx, |shell, _| shell.readiness().clone());
    let plans = readiness.read_with(page.vcx, |store, _| {
        store.snapshot().expect("read").plans.clone()
    });
    let plans = Arc::new(plans);
    let inspector = inspector(&mut page);
    let plan = items.plan;
    let ask = |page: &mut Opened<'_>, scope: Scope| {
        inspector.update(page.vcx, |inspector, cx| {
            inspector.show(plan, Some((scope, plans.clone())), cx);
        });
    };

    ask(&mut page, Scope::Item(items.song));
    // The first task gets as far as starting its listing.
    assert!(page.vcx.executor().tick(), "nothing was taken up");
    ask(&mut page, Scope::Item(items.psalm));

    let (_, count, kind, _) = wait_cue(&mut page, 1);
    assert_eq!((count, kind), (5, "Refrain"));

    ask(&mut page, Scope::Title);
    let (_, count, kind, screen) = wait_cue(&mut page, 1);
    assert_eq!((count, kind), (1, "Celebration title"));
    assert!(screen.contains("Saints"), "{screen}");
    page.close();
}

#[gpui::test]
fn the_walk_is_in_reach_in_a_small_window_and_at_double_text_size(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "inspector-small", every_kind);
    open_early(&mut page);
    page.click("outline-item-lihim Basa");
    wait_cue(&mut page, 1);
    page.click(NEXT);
    wait_cue(&mut page, 2);
    let shell = page.shell.clone();

    for (scale, slid) in [
        (InterfaceScale::Percent100, false),
        (InterfaceScale::Percent200, true),
    ] {
        page.vcx.simulate_resize(size(px(1366.0), px(768.0)));
        shell.update(page.vcx, |shell, cx| {
            shell.change_from_settings(EnvironmentChange::SetScale(scale), cx);
        });
        settle(page.vcx);
        assert_eq!(page.present("plan-open-Inspector"), slid, "{scale:?}");
        if slid {
            page.click("plan-open-Inspector");
        }
        let (at, ..) = wait_seen(&mut page, |_| true);
        for selector in [NEXT, PREVIOUS, "inspector-frame-slide"] {
            let bounds = page.vcx.debug_bounds(selector);
            let bounds = bounds.unwrap_or_else(|| panic!("no {selector} at {scale:?}"));
            assert!(
                bounds.right() <= px(1366.0) && bounds.bottom() <= px(768.0),
                "{selector} is off the window at {scale:?}: {bounds:?}"
            );
        }
        page.click(NEXT);
        wait_cue(&mut page, at + 1);
        page.click(PREVIOUS);
        wait_cue(&mut page, at);

        // What is under the frame is reached with the keys that scroll.
        if !slid {
            go_to_region(&mut page, "Inspector");
        }
        for _ in 0..8 {
            if focused_button(&mut page).is_some() {
                break;
            }
            page.press("tab");
        }
        assert!(focused_button(&mut page).is_some(), "{scale:?}");
        let view = match slid {
            true => "overlay-body-Inspector",
            false => "plan-details-pane",
        };
        let private = "inspector-private-Read without being shown-lihim tudling";
        scroll_to(&mut page, private, view);
        scroll_to(&mut page, "inspector-Theme-Ordo Black", view);
    }
    page.close();
}

/// Scrolls with the keys until `selector` stands wholly inside `view`.
#[track_caller]
fn scroll_to(page: &mut Opened<'_>, selector: &'static str, view: &'static str) {
    page.press("home");
    let mut last = None;
    for _ in 0..40 {
        let view = page.vcx.debug_bounds(view).expect("the pane");
        last = page.vcx.debug_bounds(selector);
        if last.is_some_and(|found| found.top() >= view.top() && found.bottom() <= view.bottom()) {
            return;
        }
        page.press("down");
    }
    panic!("{selector} is out of reach, at {last:?}");
}

pub(super) fn theme(
    parish: &mut Parish<'_>,
    name: &str,
    settings: ThemeSettings,
    background: Option<AssetUpload>,
) -> ThemeId {
    let theme = NewTheme {
        name: name.to_owned(),
        settings,
        background,
    };
    let made = parish
        .slot
        .with(|storage| storage.create_theme(theme))
        .expect("open");
    let made = parish.cx.foreground_executor().block_test(made);
    made.expect("Theme").theme.id()
}

fn png() -> Vec<u8> {
    let picture = image::RgbaImage::from_pixel(1920, 1080, image::Rgba([0, 0, 0, 255]));
    let mut bytes = std::io::Cursor::new(Vec::new());
    picture
        .write_to(&mut bytes, image::ImageFormat::Png)
        .expect("png");
    bytes.into_inner()
}

/// The frame of the first Cue of the item called `title`.
#[track_caller]
fn frame_of(page: &mut Opened<'_>, title: &str) -> Arc<Frame> {
    page.click(&format!("outline-item-{title}"));
    wait_cue(page, 1);
    let inspector = inspector(page);
    let frame = inspector.read_with(page.vcx, |inspector, _| inspector.drawn_frame());
    frame.expect("a frame")
}

fn break_source(page: &mut Opened<'_>, fault: Fault) {
    let readiness = page
        .shell
        .read_with(page.vcx, |shell, _| shell.readiness().clone());
    readiness.update(page.vcx, |store, cx| store.break_source(fault, cx));
    settle(page.vcx);
}

#[gpui::test]
fn an_item_is_drawn_in_its_own_theme_and_says_when_its_picture_is_gone(cx: &mut TestAppContext) {
    let (mut page, ()) = open(cx, "inspector-theme", |parish| {
        let week = week(parish);
        let blue = Rgb::parse("#203040").expect("color");
        let solid = ordo_black()
            .settings()
            .with_background(Background::Solid(blue));
        let solid = theme(parish, "Feast", solid, None);
        let pictured = ordo_black().settings().with_background(Background::Image {
            asset: ManagedAssetId::from_entity(fresh_entity()),
            focal: FocalPoint::new(50, 50).expect("focal"),
            overlay: None,
            fallback: Rgb::BLACK,
        });
        let upload = AssetUpload {
            bytes: png(),
            media_type: "image/png".to_owned(),
        };
        let pictured = theme(parish, "Pictured", pictured, Some(upload));
        let own = |title, theme| restored(title, Requirement::Required, Some(theme), told("Amen"));
        let added = vec![
            item(item_id(), "Yano", told("Amen")),
            own("Pista", solid),
            own("Larawan", pictured),
        ];
        add_to_plan(parish, week.early, added, None);
    });
    open_early(&mut page);
    let warning = "inspector-Warning-Its background picture can\u{2019}t be used.";

    let usual = frame_of(&mut page, "Yano");
    let own = frame_of(&mut page, "Pista");
    assert_ne!(usual, own);
    assert!(page.present("inspector-Theme-Feast \u{b7} item override"));

    frame_of(&mut page, "Larawan");
    assert!(!page.present(warning));
    break_source(&mut page, Fault::Pictures);
    wait_for_selector(&mut page, warning);
    page.close();
}

#[gpui::test]
fn a_text_too_tall_for_one_slide_is_walked_piece_by_piece(cx: &mut TestAppContext) {
    let (mut page, ()) = open(cx, "inspector-tall", |parish| {
        let week = week(parish);
        let said: Vec<String> = (0..90).map(|n| format!("Pulong{n} sa Ginoo.")).collect();
        let added = vec![item(item_id(), "Taas", told(&said.join(" ")))];
        add_to_plan(parish, week.early, added, None);
    });
    open_early(&mut page);

    let pieces = walk(&mut page, "Taas");

    assert!(pieces.len() > 1, "{pieces:?}");
    assert!(
        pieces.iter().all(|(kind, _)| *kind == "Slide"),
        "{pieces:?}"
    );
    assert_frame(&pieces, 0, "Pulong0");
    assert_frame(&pieces, pieces.len() - 1, "Pulong89");
    for pair in pieces.windows(2) {
        assert_ne!(pair[0].1, pair[1].1);
    }
    assert!(page.present("inspector-Slide-Fits"));
    page.close();
}

#[gpui::test]
fn what_the_records_never_gave_is_said_to_be_unreadable(cx: &mut TestAppContext) {
    let (mut page, plan) = open(cx, "inspector-unread", |parish| week(parish).early);
    open_early(&mut page);
    break_source(&mut page, Fault::Records);
    // A Song chosen elsewhere, which what was last read knows nothing of.
    let sung = song(&page.slot, page.vcx.foreground_executor());
    let mut other = content(&mut page, plan);
    let section = other.sections.sections()[0].id();
    let added = item(item_id(), "Bag-o", sung);
    other.sections.add_item(section, 0, added).expect("added");
    save_elsewhere(&mut page, plan, other);
    wait_for_selector(&mut page, "outline-item-Bag-o");

    page.click("outline-item-Bag-o");

    wait_for_selector(
        &mut page,
        "inspector-frame-words-The parish records can\u{2019}t be read.",
    );
    assert!(page.present("inspector-Congregation sees-Not known"));
    page.close();
}
