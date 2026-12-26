//! The Mass Theme chooser and the review of Theme Overrides (T3.11a).

use std::sync::Arc;

use domain::{
    identity::{ExchangeId, PresentationSlideId},
    mass_planning::{
        EntrySource, Evaluation, Inclusion, ItemContent, Outcome, PlanItem, PlanItemParts, Reason,
        TitleAppearance,
    },
    private_text::PrivateText,
    projected_header::HeaderChoice,
    reusable_content::{
        Exchange, LiturgicalRole, PresentationContent, PresentationSlide, Response,
        ResponseContent, ResponseSpeaker, SlideContent,
    },
    themes::{
        Background, Lettering, Rgb, RoleStyle, RoleStyles, TextColors, TextRole, ThemeSettings,
        ordo_black,
    },
};
use rendering::{BackgroundPaint, Frame};
use ui::environment::InterfaceScale;

use super::{
    forms::{surface, wait_for},
    inspector::{Seen, theme, wait_seen},
    planner::{
        add_to_plan, content, lay_out, open_early, revisions, save_elsewhere, wait_presenting,
        wait_quit, wait_saved,
    },
    *,
};
use crate::{
    masses::{
        readiness::Fault,
        theme_chooser::{DISCARD_TITLE, TITLE, ThemeChooser},
    },
    shell::rail::Destination,
};

const PARISH: &str = "button-Parish\u{2019}s Theme: Ordo Black";
pub(super) const REVIEW: &str = "Theme Overrides";
pub(super) const BACK: &str = "button-Back to Mass Theme";
pub(super) const APPLY_FEAST: &str = "button-Apply \u{201c}Feast\u{201d}";
pub(super) const APPLY_AND_CLEAR_ONE: &str =
    "button-Apply \u{201c}Feast\u{201d} and clear 1 item Theme";
/// The rows of [`themed`]: the Parish's Theme, Ordo Black, Advent, Feast.
pub(super) const ROW_FEAST: &str = "radio-mass-theme-3";
const LONG: &str = "Supercalifragilisticexpialidocious";

pub(super) fn color(hex: &str) -> Rgb {
    Rgb::parse(hex).expect("color")
}

pub(super) fn advent_blue() -> Rgb {
    color("#203040")
}

pub(super) fn feast_green() -> Rgb {
    color("#204020")
}

pub(super) fn on(background: Rgb) -> ThemeSettings {
    let black = ordo_black();
    let settings = black.settings();
    settings.with_background(Background::Solid(background))
}

pub(super) fn restored(title: &str, own: Option<ThemeId>, content: ItemContent) -> PlanItem {
    PlanItem::restore(PlanItemParts {
        id: MassItemId::from_entity(fresh_entity()),
        title: PrivateText::from(title),
        own_title: true,
        // A response is always part of the Mass.
        requirement: match &content {
            ItemContent::Response { .. } => Requirement::Always,
            _ => Requirement::Required,
        },
        inclusion: Inclusion::new(Evaluation {
            outcome: Outcome::Included,
            reason: Reason::Unconditional,
        }),
        theme: own,
        needs_review: false,
        content,
    })
    .expect("item")
}

/// An item of one Slide that says `body`.
pub(super) fn told(title: &str, own: Option<ThemeId>, body: &str) -> PlanItem {
    let slide = PresentationSlide {
        id: PresentationSlideId::from_entity(fresh_entity()),
        auto_play_seconds: None,
        content: SlideContent::Text {
            header: None,
            body: body.to_owned(),
            footer: None,
        },
    };
    let content = ItemContent::GeneralPresentation {
        context: None,
        source: EntrySource::Own(PresentationContent {
            slides: vec![slide],
            ..PresentationContent::default()
        }),
    };
    restored(title, own, content)
}

fn answered(title: &str, text: &str) -> PlanItem {
    let exchange = Exchange {
        id: ExchangeId::from_entity(fresh_entity()),
        prompt: None,
        response: Response {
            speaker: ResponseSpeaker::All,
            text: text.to_owned(),
        },
    };
    let content = ItemContent::Response {
        header: HeaderChoice::Inherit,
        chosen: false,
        source: EntrySource::Own(ResponseContent {
            role: LiturgicalRole::Greeting,
            language: "Cebuano".to_owned(),
            header: HeaderChoice::Inherit,
            exchanges: vec![exchange],
        }),
    };
    restored(title, None, content)
}

pub(super) struct Themed {
    pub plan: MassPlanId,
    pub advent: ThemeId,
    pub feast: ThemeId,
}

/// The 06:00 Mass in the Parish's Theme with **Yano**, which follows it, and
/// two items with a Theme of their own: **Pista** in Feast, **Larawan** in
/// Advent.
pub(super) fn themed(parish: &mut Parish<'_>) -> Themed {
    let week = week(parish);
    let advent = theme(parish, "Advent", on(advent_blue()), None);
    let feast = theme(parish, "Feast", on(feast_green()), None);
    let items = vec![
        told("Yano", None, "Amen"),
        told("Pista", Some(feast), "Viva"),
        told("Larawan", Some(advent), "Tan-awa"),
    ];
    add_to_plan(parish, week.early, items, None);
    Themed {
        plan: week.early,
        advent,
        feast,
    }
}

/// Stores what `change` makes of the plan, as from another session.
fn change_plan(
    slot: &StorageSlot,
    executor: &gpui::ForegroundExecutor,
    plan: MassPlanId,
    change: impl FnOnce(&mut MassPlanContent),
) -> MassPlanContent {
    let read = slot.with(|storage| storage.mass_plan(plan)).expect("open");
    let record = executor.block_test(read).expect("plan");
    let mut content = MassPlanContent::from(&record.plan);
    change(&mut content);
    let session = HistorySessionId::from_entity(fresh_entity());
    let parent = record.plan.revision();
    let saved = slot
        .with(|storage| storage.save_mass_plan(plan, content.clone(), session, parent))
        .expect("open");
    executor.block_test(saved).expect("saved");
    content
}

/// The Theme of the item called `title` in what is stored.
pub(super) fn own_theme(stored: &MassPlanContent, title: &str) -> Option<ThemeId> {
    let mut items = stored.sections.sections().iter().flat_map(|at| at.items());
    let found = items.find(|item| item.title().for_operator() == title);
    found.unwrap_or_else(|| panic!("no item {title}")).theme()
}

pub(super) fn chooser(page: &mut Opened<'_>) -> Entity<ThemeChooser> {
    let masses = page.masses();
    let held = masses.read_with(page.vcx, |masses, cx| {
        let planner = masses.planner().expect("planner");
        planner.read(cx).theme_chooser.clone()
    });
    held.expect("the chooser is up")
}

/// Waits until the preview shows `word` on `background`.
#[track_caller]
pub(super) fn wait_preview(page: &mut Opened<'_>, word: &str, background: Rgb) -> Arc<Frame> {
    let chooser = chooser(page);
    let mut last = None;
    for _ in 0..200 {
        page.vcx.executor().advance_clock(Duration::from_millis(60));
        page.vcx.run_until_parked();
        let (seen, frame): (Option<Seen>, _) = chooser.read_with(page.vcx, |chooser, cx| {
            let preview = chooser.preview().read(cx);
            (preview.seen(), preview.drawn_frame())
        });
        let shown = seen.as_ref().is_some_and(|seen| seen.3.contains(word));
        if let Some(frame) = frame.filter(|_| shown)
            && *frame.paint() == BackgroundPaint::Solid(background)
        {
            settle(page.vcx);
            return frame;
        }
        last = seen;
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("never showed {word:?} on {background:?}; last {last:?}");
}

/// Waits until what is stored satisfies `done`.
#[track_caller]
pub(super) fn wait_stored(
    page: &mut Opened<'_>,
    plan: MassPlanId,
    done: impl Fn(&MassPlanContent) -> bool,
) -> MassPlanContent {
    for _ in 0..200 {
        page.vcx.executor().advance_clock(Duration::from_millis(60));
        page.vcx.run_until_parked();
        let stored = content(page, plan);
        if done(&stored) {
            settle(page.vcx);
            return stored;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("never stored; toasts: {:?}", page.toasts());
}

pub(super) fn on_top(page: &mut Opened<'_>, title: &str) -> bool {
    surface(page).as_deref() == Some(title)
}

fn button_focused(page: &mut Opened<'_>) -> bool {
    let masses = page.masses();
    page.vcx.update(|window, cx| {
        let planner = masses.read(cx).planner().expect("planner");
        planner.read(cx).theme_focus.is_focused(window)
    })
}

/// Opens the 06:00 Mass, selects **Yano** and opens the chooser.
pub(super) fn choose_theme(page: &mut Opened<'_>) {
    open_early(page);
    page.click("outline-item-Yano");
    page.click(PARISH);
    assert!(on_top(page, TITLE));
    wait_for(page, ROW_FEAST);
}

#[gpui::test]
fn a_theme_is_seen_on_this_masss_slides_and_changes_nothing_until_apply(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "theme-apply", themed);
    let before = content(&mut page, shelf.plan);
    let first = revisions(&mut page, shelf.plan);
    choose_theme(&mut page);
    wait_preview(&mut page, "Amen", Rgb::BLACK);

    page.click(ROW_FEAST);
    wait_preview(&mut page, "Amen", feast_green());
    assert_eq!(content(&mut page, shelf.plan), before);
    assert_eq!(revisions(&mut page, shelf.plan), first);

    page.click(APPLY_FEAST);
    let stored = wait_stored(&mut page, shelf.plan, |stored| {
        stored.details.theme == Some(shelf.feast)
    });
    assert_eq!(surface(&mut page), None);
    assert!(button_focused(&mut page));
    assert_eq!(stored.sections, before.sections);
    wait_saved(&mut page);
    assert_eq!(revisions(&mut page, shelf.plan), first + 1);
    assert!(page.present("plan-theme-Mass Theme: Feast"));

    page.click("outline-item-Yano");
    wait_seen(&mut page, |seen| seen.3.contains("Amen"));
    assert!(page.present("inspector-Theme-Feast"));
    page.close();
}

#[gpui::test]
fn every_theme_offered_gets_its_picture(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "theme-pictures", themed);
    choose_theme(&mut page);
    let chooser = chooser(&mut page);
    let mut pictured = (0, 0);
    for _ in 0..200 {
        settle(page.vcx);
        pictured = chooser.read_with(page.vcx, |chooser, _| chooser.pictured());
        if pictured == (4, 4) {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(pictured, (4, 4));

    // They go with the chooser.
    let held = chooser.downgrade();
    drop(chooser);
    page.press("escape");
    settle(page.vcx);
    assert!(held.upgrade().is_none());
    page.close();
}

#[gpui::test]
fn a_mass_with_nothing_to_show_is_previewed_with_the_sample(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "theme-sample", |parish| {
        let shelf = themed(parish);
        let executor = parish.cx.foreground_executor().clone();
        change_plan(&parish.slot, &executor, shelf.plan, |content| {
            content.title_cue.enabled = false;
            let items = content.sections.sections()[0].items().iter();
            let shown: Vec<_> = items.skip(1).map(|item| item.id()).collect();
            for id in shown {
                content.sections.remove_item(id).expect("removed");
            }
        });
    });
    open_early(&mut page);
    page.click(PARISH);
    wait_for(&mut page, ROW_FEAST);
    page.click(ROW_FEAST);

    wait_preview(&mut page, "Daygon", feast_green());
    page.close();
}

#[gpui::test]
fn the_theme_and_the_items_that_give_theirs_up_are_one_step_of_undo(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "theme-review", themed);
    let before = content(&mut page, shelf.plan);
    let first = revisions(&mut page, shelf.plan);
    choose_theme(&mut page);
    page.click(ROW_FEAST);
    assert!(page.present("theme-own-2-0"));

    page.click("button-Review");
    assert!(on_top(&mut page, REVIEW));
    assert!(page.present("theme-row-Pista-Feast \u{2192} Feast-Keeps its own Theme."));
    assert!(page.present("theme-row-Larawan-Advent \u{2192} Feast-Keeps its own Theme."));
    page.click("theme-toggle-Pista");
    page.click("theme-toggle-Larawan");
    assert!(page.present("theme-row-Pista-Feast \u{2192} Feast-Will follow the Mass Theme."));
    assert!(page.present("theme-row-Larawan-Advent \u{2192} Feast-Will follow the Mass Theme."));
    page.click("theme-toggle-Pista");
    assert!(page.present("theme-row-Pista-Feast \u{2192} Feast-Keeps its own Theme."));
    assert_eq!(content(&mut page, shelf.plan), before);

    // The chooser is as it was left.
    page.click(BACK);
    assert!(on_top(&mut page, TITLE));
    assert!(page.present("theme-own-2-1"));
    page.click(APPLY_AND_CLEAR_ONE);
    let stored = wait_stored(&mut page, shelf.plan, |stored| {
        stored.details.theme == Some(shelf.feast)
    });
    assert_eq!(own_theme(&stored, "Larawan"), None);
    assert_eq!(own_theme(&stored, "Pista"), Some(shelf.feast));
    wait_saved(&mut page);
    assert_eq!(revisions(&mut page, shelf.plan), first + 1);

    page.click("outline-item-Yano");
    page.press("ctrl-z");
    let back = wait_stored(&mut page, shelf.plan, |stored| {
        stored.details.theme.is_none()
    });
    assert_eq!(back, before);
    assert_eq!(own_theme(&back, "Larawan"), Some(shelf.advent));
    page.close();
}

#[gpui::test]
fn items_alone_can_give_up_their_themes_all_at_once(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "theme-all", themed);
    choose_theme(&mut page);
    page.click("button-Review");
    page.click("button-Use the Mass Theme for all");
    assert!(page.present("button-Keep every Theme"));
    page.click(BACK);

    page.click("button-Clear 2 item Themes");
    let stored = wait_stored(&mut page, shelf.plan, |stored| {
        own_theme(stored, "Pista").is_none()
    });
    assert_eq!(own_theme(&stored, "Larawan"), None);
    assert_eq!(stored.details.theme, None);
    page.close();
}

#[gpui::test]
fn closing_asks_only_when_something_is_staged(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "theme-close", themed);
    let first = revisions(&mut page, shelf.plan);
    choose_theme(&mut page);
    page.press("escape");
    assert_eq!(surface(&mut page), None);
    assert!(button_focused(&mut page));

    page.click(PARISH);
    page.click(ROW_FEAST);
    page.press("escape");
    assert!(on_top(&mut page, DISCARD_TITLE));
    // Enter keeps what was chosen.
    page.press("enter");
    assert!(on_top(&mut page, TITLE));
    assert!(page.present(APPLY_FEAST));

    // Back to the Theme the Mass has: nothing is staged.
    page.click("radio-mass-theme-0");
    page.press("escape");
    assert_eq!(surface(&mut page), None);

    // Leaving Masses asks as well, and goes on after Discard.
    page.click(PARISH);
    page.click(ROW_FEAST);
    let shell = page.shell.clone();
    page.vcx.update(|window, cx| {
        shell.update(cx, |shell, cx| shell.open(Destination::Library, window, cx));
    });
    settle(page.vcx);
    assert!(on_top(&mut page, DISCARD_TITLE));
    page.click("button-Discard");
    assert_eq!(surface(&mut page), None);
    let destination = shell.read_with(page.vcx, |shell, _| shell.destination());
    assert_eq!(destination, Destination::Library);
    assert_eq!(revisions(&mut page, shelf.plan), first);
    page.close();
}

#[gpui::test]
fn what_is_staged_outlives_a_change_made_elsewhere(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "theme-elsewhere", themed);
    choose_theme(&mut page);
    page.click(ROW_FEAST);
    page.click("button-Review");
    page.click("button-Use the Mass Theme for all");
    page.click(BACK);
    assert!(page.present("theme-own-2-2"));

    let mut other = content(&mut page, shelf.plan);
    other.details.presider = Some("Fr. Elsewhere".to_owned());
    let mut items = other.sections.sections()[0].items().iter();
    let gone = items.find(|item| item.title().for_operator() == "Larawan");
    let gone = gone.expect("Larawan").id();
    other.sections.remove_item(gone).expect("removed");
    save_elsewhere(&mut page, shelf.plan, other);

    assert!(on_top(&mut page, TITLE));
    assert!(page.present("theme-own-1-1"));
    assert!(page.present("theme-dropped"));
    page.click(APPLY_AND_CLEAR_ONE);
    let stored = wait_stored(&mut page, shelf.plan, |stored| {
        stored.details.theme == Some(shelf.feast)
    });
    assert_eq!(stored.details.presider.as_deref(), Some("Fr. Elsewhere"));
    assert_eq!(own_theme(&stored, "Pista"), None);
    page.close();
}

#[gpui::test]
fn a_mass_changed_elsewhere_is_not_overwritten_by_apply(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "theme-stale", themed);
    choose_theme(&mut page);
    page.click(ROW_FEAST);
    let executor = page.vcx.foreground_executor().clone();
    let other = change_plan(&page.slot, &executor, shelf.plan, |content| {
        content.details.presider = Some("Fr. Elsewhere".to_owned());
    });

    page.click(APPLY_FEAST);
    wait_for(&mut page, "plan-conflict");
    assert_eq!(content(&mut page, shelf.plan), other);
    assert!(page.present("plan-theme-Mass Theme: Feast"));
    page.close();
}

#[gpui::test]
fn a_save_that_fails_keeps_the_choice_for_the_retry(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "theme-failed", themed);
    choose_theme(&mut page);
    page.click(ROW_FEAST);
    page.source.fail_writes.set(true);
    page.click(APPLY_FEAST);
    wait_for(&mut page, "plan-save-state-Couldn't save");
    assert_eq!(content(&mut page, shelf.plan).details.theme, None);
    assert!(page.present("plan-theme-Mass Theme: Feast"));

    page.source.fail_writes.set(false);
    page.click("plan-retry");
    wait_stored(&mut page, shelf.plan, |stored| {
        stored.details.theme == Some(shelf.feast)
    });
    page.close();
}

#[gpui::test]
fn an_archived_theme_stays_with_its_mass_and_is_not_offered_to_others(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "theme-archived", |parish| {
        let shelf = themed(parish);
        let old = theme(parish, "Old", on(advent_blue()), None);
        let older = theme(parish, "Older", on(advent_blue()), None);
        let executor = parish.cx.foreground_executor().clone();
        change_plan(&parish.slot, &executor, shelf.plan, |content| {
            content.details.theme = Some(old);
        });
        for id in [old, older] {
            let archived = parish.slot.with(|storage| storage.archive_theme(id));
            let archived = executor.block_test(archived.expect("open"));
            archived.expect("archived");
        }
    });
    open_early(&mut page);
    page.click("outline-item-Yano");
    page.click("button-Mass Theme: Old (archived)");
    // The Parish's, its own, Ordo Black, Advent and Feast.
    wait_for(&mut page, "radio-mass-theme-4");
    assert!(!page.present("radio-mass-theme-5"));
    wait_preview(&mut page, "Amen", advent_blue());

    page.click("radio-mass-theme-0");
    assert!(page.present("button-Use the Parish\u{2019}s Theme"));
    wait_preview(&mut page, "Amen", Rgb::BLACK);
    page.close();
}

#[gpui::test]
fn a_damaged_or_lost_theme_is_said_and_drawn_in_ordo_black(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "theme-lost", |parish| {
        let shelf = themed(parish);
        let executor = parish.cx.foreground_executor().clone();
        change_plan(&parish.slot, &executor, shelf.plan, |content| {
            content.details.theme = Some(shelf.feast);
        });
        shelf
    });
    let readiness = page
        .shell
        .read_with(page.vcx, |shell, _| shell.readiness().clone());
    open_early(&mut page);
    page.click("outline-item-Yano");
    readiness.update(page.vcx, |store, cx| {
        store.break_source(Fault::DamagedTheme(shelf.feast), cx);
    });
    wait_for(
        &mut page,
        "plan-theme-Mass Theme: Theme that can\u{2019}t be read",
    );
    page.click("button-Mass Theme: Theme that can\u{2019}t be read");
    wait_preview(&mut page, "Amen", Rgb::BLACK);
    page.click("button-Review");
    assert!(page.present(
        "theme-row-Larawan-Advent \u{2192} Theme that can\u{2019}t be read-Keeps its own Theme."
    ));

    readiness.update(page.vcx, |store, cx| {
        store.break_source(Fault::LostTheme(shelf.feast), cx);
    });
    wait_for(
        &mut page,
        "theme-row-Larawan-Advent \u{2192} Theme that no longer exists-Keeps its own Theme.",
    );
    page.close();
}

/// Ordo Black with Slides and responses far too large for a long word.
fn huge() -> ThemeSettings {
    let black = ordo_black();
    let style = |role| black.settings().style(role).clone();
    let large = || RoleStyle::new(vec![200], Lettering::atkinson(400)).expect("sizes");
    let roles = RoleStyles {
        lyrics: style(TextRole::Lyrics),
        response: large(),
        psalm: style(TextRole::Psalm),
        reading_passage: style(TextRole::ReadingPassage),
        general_text: large(),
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

#[gpui::test]
fn the_small_slides_and_readiness_follow_the_new_theme(cx: &mut TestAppContext) {
    let (mut page, plan) = open(cx, "theme-follows", |parish| {
        let plan = week(parish).early;
        theme(parish, "Huge", huge(), None);
        let items = vec![told("Yano", None, LONG), answered("Tubag", LONG)];
        add_to_plan(parish, plan, items, None);
        plan
    });
    let trouble = "reusable-trouble-1-1";
    let before = page.causes(Key::Plan(plan));
    open_early(&mut page);
    page.vcx.simulate_resize(size(px(1920.0), px(2400.0)));
    settle(page.vcx);
    for item in ["outline-item-Tubag", "outline-item-Yano"] {
        page.click(item);
        wait_for(&mut page, "reusable-slide-1-1");
        assert!(!page.present(trouble), "{item}");
    }

    page.click(PARISH);
    wait_for(&mut page, "radio-mass-theme-2");
    page.click("radio-mass-theme-2");
    page.click("button-Apply \u{201c}Huge\u{201d}");
    wait_for(&mut page, trouble);
    page.click("outline-item-Tubag");
    wait_for(&mut page, trouble);
    wait_saved(&mut page);
    let mut after = before.clone();
    for _ in 0..200 {
        after = page.causes(Key::Plan(plan));
        if after != before {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_ne!(after, before);
    page.close();
}

/// Presses Tab, then `key`, until `done`.
#[track_caller]
fn tab_until(page: &mut Opened<'_>, key: &str, done: impl Fn(&mut Opened<'_>) -> bool) {
    for _ in 0..20 {
        page.press("tab");
        page.press(key);
        if done(page) {
            return;
        }
    }
    panic!("{key} never did it");
}

#[gpui::test]
fn the_keyboard_alone_chooses_reviews_and_applies(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "theme-keys", themed);
    open_early(&mut page);
    page.click("outline-item-Yano");
    let masses = page.masses();
    page.vcx.update(|window, cx| {
        let planner = masses.read(cx).planner().expect("planner");
        let button = planner.read(cx).theme_focus.clone();
        button.focus(window, cx);
    });
    page.press("enter");
    assert!(on_top(&mut page, TITLE));
    wait_for(&mut page, ROW_FEAST);

    let black = "button-Apply \u{201c}Ordo Black\u{201d}";
    tab_until(&mut page, "down", |page| page.present(black));
    page.press("shift-tab");
    page.press("enter");
    assert!(on_top(&mut page, REVIEW));
    // Back returns to the button that opened the review.
    page.press("escape");
    assert!(on_top(&mut page, TITLE));
    assert!(page.present(black));
    page.press("enter");
    assert!(on_top(&mut page, REVIEW));
    page.press("escape");

    // Past the Themes and the way to the Theme Editor.
    page.press("tab tab");
    tab_until(&mut page, "enter", |page| surface(page).is_none());
    assert!(button_focused(&mut page));
    wait_stored(&mut page, shelf.plan, |stored| {
        stored.details.theme == Some(ordo_black().id())
    });
    page.close();
}

#[gpui::test]
fn the_chooser_works_in_a_small_window_with_the_largest_text(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "theme-small", themed);
    let inside = |page: &mut Opened<'_>, selector: &'static str| {
        let bounds = page.vcx.debug_bounds(selector);
        let bounds = bounds.unwrap_or_else(|| panic!("no {selector}"));
        assert!(
            bounds.left() >= px(0.0)
                && bounds.top() >= px(0.0)
                && bounds.right() <= px(1366.0)
                && bounds.bottom() <= px(768.0),
            "{selector} is off the window: {bounds:?}"
        );
    };
    open_early(&mut page);
    lay_out(&mut page, 1366.0, 768.0, InterfaceScale::Percent200);
    inside(&mut page, PARISH);
    page.click(PARISH);
    wait_for(&mut page, ROW_FEAST);
    inside(&mut page, "button-Review");
    page.click("button-Review");
    inside(&mut page, BACK);
    page.click(BACK);

    let feast = |page: &mut Opened<'_>| page.present(APPLY_FEAST);
    tab_until(&mut page, "down", |page| {
        page.present("button-Apply \u{201c}Ordo Black\u{201d}")
    });
    page.press("down");
    page.press("down");
    assert!(feast(&mut page));
    // The row chosen by the keys is scrolled into view.
    inside(&mut page, ROW_FEAST);
    inside(&mut page, APPLY_FEAST);
    page.click(APPLY_FEAST);
    wait_stored(&mut page, shelf.plan, |stored| {
        stored.details.theme == Some(shelf.feast)
    });
    page.close();
}

/// [`themed`] with twelve more Themes, the Mass in the last of them.
fn many_themes(parish: &mut Parish<'_>) -> Themed {
    let shelf = themed(parish);
    let mut last = shelf.feast;
    for number in 1..=12 {
        last = theme(
            parish,
            &format!("Tema {number:02}"),
            on(advent_blue()),
            None,
        );
    }
    let executor = parish.cx.foreground_executor().clone();
    change_plan(&parish.slot, &executor, shelf.plan, |content| {
        content.details.theme = Some(last);
    });
    shelf
}

#[track_caller]
fn assert_within(page: &mut Opened<'_>, part: &'static str, whole: &'static str) {
    let whole_bounds = page.vcx.debug_bounds(whole).expect(whole);
    let bounds = page.vcx.debug_bounds(part).expect(part);
    assert!(
        bounds.top() >= whole_bounds.top()
            && bounds.bottom() <= whole_bounds.bottom()
            && bounds.left() >= whole_bounds.left()
            && bounds.right() <= whole_bounds.right(),
        "{part} at {bounds:?} is cut by {whole} at {whole_bounds:?}"
    );
}

#[gpui::test]
fn the_preview_stays_in_view_beside_the_last_of_many_themes(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "theme-many", many_themes);
    open_early(&mut page);
    page.click("outline-item-Yano");
    // The Parish's, Ordo Black, Advent, Feast and the twelve.
    let (first, last) = ("radio-mass-theme-0", "radio-mass-theme-15");
    for scale in [InterfaceScale::Percent100, InterfaceScale::Percent200] {
        lay_out(&mut page, 1366.0, 768.0, scale);
        page.click("button-Mass Theme: Tema 12");
        wait_for(&mut page, last);
        wait_preview(&mut page, "Amen", advent_blue());
        // The Theme the Mass has is in view at once.
        assert_within(&mut page, last, "theme-list");
        assert_within(&mut page, "theme-preview", "overlay-body-Mass Theme");
        assert_within(&mut page, "inspector-frame-slide", "theme-preview");

        let chosen = "button-Use the Parish\u{2019}s Theme";
        tab_until(&mut page, "home", |page| page.present(chosen));
        assert_within(&mut page, first, "theme-list");
        page.press("end");
        assert_within(&mut page, last, "theme-list");
        assert_within(&mut page, "theme-preview", "overlay-body-Mass Theme");
        page.press("escape");
        assert_eq!(surface(&mut page), None);
    }
    page.close();
}

#[gpui::test]
fn only_the_themes_in_view_or_near_it_have_a_picture(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "theme-near", many_themes);
    open_early(&mut page);
    lay_out(&mut page, 1366.0, 768.0, InterfaceScale::Percent200);
    page.click("button-Mass Theme: Tema 12");
    wait_for(&mut page, "radio-mass-theme-15");
    let chooser = chooser(&mut page);
    for _ in 0..40 {
        settle(page.vcx);
        std::thread::sleep(Duration::from_millis(25));
    }
    let (pictured, rows) = chooser.read_with(page.vcx, |chooser, _| chooser.pictured());
    assert_eq!(rows, 16);
    assert!(pictured > 0 && pictured < rows, "{pictured} of {rows}");
    page.close();
}

#[gpui::test]
fn a_long_theme_name_is_cut_and_leaves_the_header_as_it_is(cx: &mut TestAppContext) {
    let name = "Mahaba nga ngalan sa tema alang sa kapistahan";
    let (mut page, _) = open(cx, "theme-long-name", |parish| {
        let shelf = themed(parish);
        let long = theme(parish, name, on(feast_green()), None);
        let executor = parish.cx.foreground_executor().clone();
        change_plan(&parish.slot, &executor, shelf.plan, |content| {
            content.details.theme = Some(long);
        });
    });
    open_early(&mut page);
    lay_out(&mut page, 1366.0, 768.0, InterfaceScale::Percent100);
    page.click("outline-item-Yano");
    let top = |page: &mut Opened<'_>| page.vcx.debug_bounds("plan-middle").expect("drawn").top();
    let before = top(&mut page);
    let button: &'static str = format!("button-Mass Theme: {name}").leak();
    let bounds = page.vcx.debug_bounds(button).expect("the button");
    assert!(bounds.size.width <= px(240.5), "{bounds:?}");

    page.click(button);
    wait_for(&mut page, "radio-mass-theme-1");
    page.click("radio-mass-theme-1");
    page.click("button-Apply \u{201c}Ordo Black\u{201d}");
    wait_saved(&mut page);
    assert!(page.present("plan-theme-Mass Theme: Ordo Black"));
    assert_eq!(top(&mut page), before);
    page.close();
}

#[gpui::test]
fn the_last_of_two_quick_choices_is_the_one_previewed(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "theme-quick", themed);
    choose_theme(&mut page);
    for row in [ROW_FEAST, "radio-mass-theme-2"] {
        click(page.vcx, row);
    }
    wait_preview(&mut page, "Amen", advent_blue());
    std::thread::sleep(Duration::from_millis(100));
    settle(page.vcx);
    wait_preview(&mut page, "Amen", advent_blue());
    page.close();
}

#[gpui::test]
fn the_preview_names_its_item_and_says_when_it_starts_elsewhere(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "theme-place", themed);
    choose_theme(&mut page);
    wait_preview(&mut page, "Amen", Rgb::BLACK);
    assert!(page.present("inspector-position-Yano"));
    assert!(!page.present("theme-elsewhere"));
    page.press("escape");

    page.click("outline-item-Pista");
    page.click(PARISH);
    wait_for(&mut page, "theme-elsewhere");
    // Once it follows the Mass, the preview has it too.
    page.click("button-Review");
    page.click("theme-toggle-Pista");
    page.click(BACK);
    assert!(!page.present("theme-elsewhere"));
    page.close();
}

#[gpui::test]
fn the_title_gives_up_its_theme_as_the_items_do(cx: &mut TestAppContext) {
    let (mut page, plan) = open(cx, "theme-title", |parish| {
        let plan = week(parish).early;
        let advent = theme(parish, "Advent", on(advent_blue()), None);
        add_to_plan(parish, plan, vec![told("Yano", None, "Amen")], None);
        let executor = parish.cx.foreground_executor().clone();
        change_plan(&parish.slot, &executor, plan, |content| {
            content.title_cue.appearance = TitleAppearance::Theme(advent);
        });
        plan
    });
    open_early(&mut page);
    page.click("outline-item-Yano");
    page.click(PARISH);
    wait_for(&mut page, "theme-own-1-0");
    page.click("button-Review");
    assert!(
        page.present("theme-row-Celebration title-Advent \u{2192} Ordo Black-Keeps its own Theme.")
    );
    page.click("theme-toggle-Celebration title");
    page.click(BACK);
    page.click("button-Clear the title\u{2019}s Theme");
    wait_stored(&mut page, plan, |stored| {
        stored.title_cue.appearance == TitleAppearance::Inherit
    });
    page.close();
}

#[gpui::test]
fn an_item_given_another_theme_elsewhere_keeps_that_one(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "theme-item-elsewhere", themed);
    choose_theme(&mut page);
    page.click(ROW_FEAST);
    page.click("button-Review");
    page.click("button-Use the Mass Theme for all");
    page.click(BACK);

    let mut other = content(&mut page, shelf.plan);
    let items = other.sections.sections()[0].items().iter();
    let mut found = items.filter(|item| item.title().for_operator() == "Larawan");
    let was = found.next().expect("Larawan").clone();
    let changed = PlanItem::restore(PlanItemParts {
        id: was.id(),
        title: was.title().clone(),
        own_title: true,
        requirement: Requirement::Required,
        inclusion: Inclusion::new(Evaluation {
            outcome: Outcome::Included,
            reason: Reason::Unconditional,
        }),
        theme: Some(shelf.feast),
        needs_review: false,
        content: was.content().clone(),
    });
    let changed = changed.expect("item");
    other.sections.replace_item(changed).expect("replaced");
    save_elsewhere(&mut page, shelf.plan, other);

    assert!(page.present("theme-own-2-1"));
    assert!(page.present("theme-dropped"));
    page.click(APPLY_AND_CLEAR_ONE);
    let stored = wait_stored(&mut page, shelf.plan, |stored| {
        stored.details.theme == Some(shelf.feast)
    });
    assert_eq!(own_theme(&stored, "Pista"), None);
    assert_eq!(own_theme(&stored, "Larawan"), Some(shelf.feast));
    page.close();
}

#[gpui::test]
fn a_past_mass_offers_its_theme_only_after_edit_past_plan(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "theme-past", themed);
    page.tab(1);
    page.click("mass-row-Thirtieth Sunday-07:00");
    page.press("enter");
    page.click(PARISH);
    assert_eq!(surface(&mut page), None);

    page.click("button-Edit past plan");
    page.click(PARISH);
    assert!(on_top(&mut page, TITLE));
    page.close();
}

#[gpui::test]
fn a_mass_archived_meanwhile_says_why_nothing_can_be_applied(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "theme-held", themed);
    choose_theme(&mut page);
    page.click(ROW_FEAST);
    let chooser = chooser(&mut page);
    let held = |page: &mut Opened<'_>| chooser.read_with(page.vcx, |chooser, cx| chooser.held(cx));
    assert_eq!(held(&mut page), None);

    let archived = page.slot.archive(PlanRecord::Plan(shelf.plan));
    let archived = page.vcx.foreground_executor().block_test(archived);
    archived.expect("archived");
    page.reload();

    let why = held(&mut page).expect("a reason");
    assert_eq!(
        why.as_ref(),
        "This Mass was archived, so it can\u{2019}t be changed."
    );
    page.click(APPLY_FEAST);
    settle(page.vcx);
    assert!(on_top(&mut page, TITLE));
    assert_eq!(content(&mut page, shelf.plan).details.theme, None);

    page.press("escape");
    page.click("button-Discard");
    page.click(PARISH);
    assert_eq!(surface(&mut page), None);
    page.close();
}

#[gpui::test]
fn presenting_with_something_staged_asks_first(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "theme-present", themed);
    choose_theme(&mut page);
    page.click(ROW_FEAST);
    let shell = page.shell.clone();
    page.vcx
        .update(|window, cx| shell.update(cx, |shell, cx| shell.enter_presenter(window, cx)));
    settle(page.vcx);
    assert!(on_top(&mut page, DISCARD_TITLE));
    let presenting = shell.read_with(page.vcx, |shell, _| shell.presenter_mode().is_presenter());
    assert!(!presenting);

    page.click("button-Discard");
    wait_presenting(&mut page);
    assert_eq!(content(&mut page, shelf.plan).details.theme, None);
    page.close();
}

#[gpui::test]
fn quit_says_what_is_staged_and_goes_on_without_it(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "theme-quit", themed);
    choose_theme(&mut page);
    let shell = page.shell.clone();
    let quit = |page: &mut Opened<'_>| {
        page.vcx
            .update(|window, cx| shell.update(cx, |shell, cx| shell.allow_close(window, cx)));
        settle(page.vcx);
        let said = shell.read_with(page.vcx, |shell, cx| shell.overlays().top_description(cx));
        said.expect("the question").to_string()
    };

    page.click(ROW_FEAST);
    assert_eq!(
        quit(&mut page),
        "The Theme you chose for this Mass isn\u{2019}t applied yet. Quitting discards it."
    );
    page.press("escape");
    page.click("button-Review");
    page.click("button-Use the Mass Theme for all");
    page.click(BACK);
    assert_eq!(
        quit(&mut page),
        "The change of Theme, with 2 item Themes cleared, isn\u{2019}t applied yet. Quitting \
         discards it."
    );
    page.press("escape");
    page.click("radio-mass-theme-0");
    assert_eq!(
        quit(&mut page),
        "Clearing 2 item Themes isn\u{2019}t applied yet. Quitting discards it."
    );
    click(page.vcx, "button-Quit without saving");
    wait_quit(&mut page);
    let stored = content(&mut page, shelf.plan);
    assert_eq!(own_theme(&stored, "Larawan"), Some(shelf.advent));
    page.close();
}

#[gpui::test]
fn themes_that_cannot_be_read_can_be_asked_for_again(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "theme-unread", themed);
    open_early(&mut page);
    let readiness = page
        .shell
        .read_with(page.vcx, |shell, _| shell.readiness().clone());
    let sound = readiness.update(page.vcx, |store, cx| {
        let sound = store.source();
        store.break_source(Fault::Records, cx);
        store.forget_records();
        sound
    });
    settle(page.vcx);
    page.click("button-Parish\u{2019}s Theme");
    wait_for(&mut page, "theme-unread");

    readiness.update(page.vcx, |store, _| store.replace_source(sound));
    page.click("button-Try again");
    wait_for(&mut page, ROW_FEAST);
    assert!(!page.present("theme-unread"));
    page.close();
}

#[gpui::test]
fn a_response_in_a_theme_that_cannot_be_read_says_so(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "theme-response-unread", |parish| {
        let shelf = themed(parish);
        add_to_plan(parish, shelf.plan, vec![answered("Tubag", "Amen.")], None);
        let executor = parish.cx.foreground_executor().clone();
        change_plan(&parish.slot, &executor, shelf.plan, |content| {
            content.details.theme = Some(shelf.feast);
        });
    });
    open_early(&mut page);
    page.vcx.simulate_resize(size(px(1920.0), px(2400.0)));
    settle(page.vcx);
    page.source.fail_themes.set(true);
    page.click("outline-item-Tubag");
    wait_for(&mut page, "presentation-theme-unread");
    page.close();
}
