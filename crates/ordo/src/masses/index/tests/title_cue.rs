//! The Celebration title Cue in the planner, and the counts on its sections
//! (T3.8d).

use domain::{
    identity::{HistorySessionId, MassPlanId},
    mass_planning::{TitleAppearance, TitleCue},
    themes::{Background, Rgb, ordo_black},
};
use gpui::TestAppContext;
use storage::MassPlanContent;

use super::{
    forms::{surface, typed, wait_for},
    inspector::{theme, wait_seen},
    planner::{
        content, drag, linked, open_early, opened, revisions, wait_presenting, wait_quit,
        wait_saved, wait_titles,
    },
    *,
};
use crate::{
    library::binding::Input,
    shell::{SAVE_GUARD_TITLE, rail::Destination},
    songs::choirs::tests::click,
};

const LEAD: &str = "outline-lead";
const PICKED: &str = "outline-selected-lead";
const SHOWN: &str = "title-shown-on";
const HIDDEN: &str = "title-shown-off";
const FIRST: &str = "outline-section-Before Mass";
const SONG: &str = "outline-item-Entrance Song";
const AMEN: &str = "outline-item-Amen";

#[track_caller]
fn top(page: &mut Opened<'_>, selector: &'static str) -> gpui::Pixels {
    page.vcx.debug_bounds(selector).expect(selector).top()
}

/// Waits until the stored title Cue satisfies `done`.
#[track_caller]
fn wait_cue_stored(
    page: &mut Opened<'_>,
    plan: MassPlanId,
    done: impl Fn(&TitleCue) -> bool,
) -> MassPlanContent {
    let mut seen = None;
    for _ in 0..200 {
        page.vcx.executor().advance_clock(Duration::from_millis(60));
        page.vcx.run_until_parked();
        let stored = content(page, plan);
        if done(&stored.title_cue) {
            settle(page.vcx);
            return stored;
        }
        seen = Some(stored.title_cue);
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("never stored; saw {seen:?}");
}

fn title_input(page: &mut Opened<'_>) -> Input {
    let masses = page.masses();
    masses.read_with(page.vcx, |masses, cx| {
        let planner = masses.planner().expect("planner");
        planner.read(cx).title_input().expect("drawn")
    })
}

/// Replaces what the title field holds by typing.
fn retype(page: &mut Opened<'_>, text: &str) {
    let input = title_input(page);
    page.vcx.update(|window, cx| input.focus(window, cx));
    settle(page.vcx);
    page.press("ctrl-a");
    typed(page, text);
}

/// Saves `content` without telling the page.
fn save_unseen(page: &mut Opened<'_>, plan: MassPlanId, content: MassPlanContent) {
    let read = page.slot.with(|storage| storage.mass_plan(plan));
    let read = page
        .vcx
        .foreground_executor()
        .block_test(read.expect("open"));
    let parent = read.expect("plan").plan.revision();
    let session = HistorySessionId::from_entity(fresh_entity());
    let saved = page
        .slot
        .with(|storage| storage.save_mass_plan(plan, content, session, parent));
    let saved = page
        .vcx
        .foreground_executor()
        .block_test(saved.expect("open"));
    saved.expect("saved");
}

/// [`linked`], the title Cue of the 06:00 Mass in a Theme of its own.
fn themed(parish: &mut Parish<'_>) -> Week {
    let week = linked(parish);
    let settings = ordo_black()
        .settings()
        .with_background(Background::Solid(Rgb::BLACK));
    let feast = theme(parish, "Feast", settings, None);
    let read = parish.slot.with(|storage| storage.mass_plan(week.early));
    let read = parish
        .cx
        .foreground_executor()
        .block_test(read.expect("open"));
    let record = read.expect("plan");
    let mut content = MassPlanContent::from(&record.plan);
    content.title_cue.appearance = TitleAppearance::Theme(feast);
    let session = HistorySessionId::from_entity(fresh_entity());
    let parent = record.plan.revision();
    let saved = parish
        .slot
        .with(|storage| storage.save_mass_plan(week.early, content, session, parent));
    let saved = parish
        .cx
        .foreground_executor()
        .block_test(saved.expect("open"));
    saved.expect("saved");
    week
}

#[gpui::test]
fn the_title_cue_row_comes_first_and_can_only_be_picked(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "title-row", linked);
    let before = revisions(&mut page, week.early);
    open_early(&mut page);
    // A Mass opens on its first section, below the row.
    assert!(page.present("outline-selected-Before Mass"));
    assert!(!page.present(PICKED));
    assert!(top(&mut page, LEAD) < top(&mut page, FIRST));
    assert!(!page.present("button-Actions for Celebration title"));
    assert!(!page.present("outline-grip-Celebration title"));

    page.click(LEAD);
    assert!(page.present(PICKED));
    assert!(page.present(SHOWN));
    assert!(!page.present("outline-lead-off"));
    wait_for(&mut page, "inspector-position-Cue 1 of 1");

    page.click(FIRST);
    page.press("up");
    page.press("enter");
    assert!(page.present(PICKED));
    page.click(SONG);
    page.press("home");
    page.press("space");
    assert!(page.present(PICKED));

    page.press("f2");
    assert!(!page.present("outline-name-field"));
    page.press("delete");
    page.press("alt-down");
    drag(&mut page, SONG, LEAD);
    drag(&mut page, LEAD, AMEN);
    wait_saved(&mut page);
    assert_eq!(revisions(&mut page, week.early), before);
    assert!(top(&mut page, LEAD) < top(&mut page, FIRST));
    page.close();
}

#[gpui::test]
fn the_switch_and_the_title_each_save_once_and_undo_in_one_step(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "title-edit", themed);
    let was = content(&mut page, week.early);
    let first = revisions(&mut page, week.early);
    open_early(&mut page);
    page.click(LEAD);

    page.click(SHOWN);
    let off = wait_cue_stored(&mut page, week.early, |cue| !cue.enabled);
    wait_saved(&mut page);
    assert_eq!(off.title_cue.appearance, was.title_cue.appearance);
    assert_eq!(off.sections, was.sections);
    assert_eq!(revisions(&mut page, week.early), first + 1);
    assert!(page.present(HIDDEN));
    assert!(page.present("outline-lead-off"));
    wait_for(
        &mut page,
        "inspector-none-The Celebration title is turned off, so it has no Cue.",
    );
    page.press("ctrl-z");
    wait_cue_stored(&mut page, week.early, |cue| cue.enabled);
    wait_saved(&mut page);
    assert_eq!(revisions(&mut page, week.early), first + 2);
    assert!(page.present(SHOWN));

    retype(&mut page, "Tanan Santos");
    let named = wait_cue_stored(&mut page, week.early, |cue| {
        cue.title.as_deref() == Some("Tanan Santos")
    });
    wait_saved(&mut page);
    assert_eq!(named.title_cue.appearance, was.title_cue.appearance);
    assert_eq!(named.sections, was.sections);
    assert_eq!(revisions(&mut page, week.early), first + 3);
    wait_seen(&mut page, |found| found.3.contains("Tanan"));
    page.click(LEAD);
    page.press("ctrl-z");
    wait_cue_stored(&mut page, week.early, |cue| cue.title.is_none());
    wait_saved(&mut page);

    // Blank is no title of its own, which shows the Celebration's.
    retype(&mut page, "Kalag");
    wait_cue_stored(&mut page, week.early, |cue| cue.title.is_some());
    wait_saved(&mut page);
    retype(&mut page, "   ");
    wait_cue_stored(&mut page, week.early, |cue| cue.title.is_none());
    wait_seen(&mut page, |found| found.3.contains("Saints"));
    page.close();
}

#[gpui::test]
fn a_past_or_archived_mass_shows_the_title_cue_without_controls(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "title-read", linked);
    page.tab(1);
    page.click("mass-row-Thirtieth Sunday-07:00");
    page.press("enter");
    page.click(LEAD);
    assert!(page.present("title-read-Thirtieth Sunday"));
    assert!(!page.present(SHOWN));
    page.click("button-Edit past plan");
    assert!(page.present(SHOWN));

    page.press("alt-left");
    page.tab(0);
    open_early(&mut page);
    let archived = page.slot.archive(PlanRecord::Plan(week.early));
    page.vcx
        .foreground_executor()
        .block_test(archived)
        .expect("archived");
    page.reload();
    page.click(LEAD);
    assert!(page.present("title-read-All Saints"));
    assert!(!page.present(SHOWN));
    page.close();
}

#[gpui::test]
fn each_way_out_writes_a_pending_title_first(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "title-leave", linked);
    let shell = page.shell.clone();
    for (name, leave) in [
        ("Back", "masses-plan-back"),
        ("Keys", "alt-left"),
        ("Away", "button-Library"),
    ] {
        open_early(&mut page);
        page.click(LEAD);
        retype(&mut page, name);
        match leave {
            "alt-left" => page.press(leave),
            _ => page.click(leave),
        }
        wait_cue_stored(&mut page, week.early, |cue| {
            cue.title.as_deref() == Some(name)
        });
        if leave == "button-Library" {
            let destination = shell.read_with(page.vcx, |shell, _| shell.destination());
            assert_eq!(destination, Destination::Library);
            page.click("button-Masses");
        }
        assert_eq!(opened(&mut page), None, "{leave}");
    }

    // Quit: nothing settles once the window may have closed.
    open_early(&mut page);
    page.click(LEAD);
    retype(&mut page, "Quit");
    page.vcx
        .update(|window, cx| shell.update(cx, |shell, cx| shell.allow_close(window, cx)));
    settle(page.vcx);
    click(page.vcx, "button-Quit");
    wait_quit(&mut page);
    let stored = content(&mut page, week.early).title_cue.title;
    assert_eq!(stored.as_deref(), Some("Quit"));
    page.close();
}

#[gpui::test]
fn a_title_that_cannot_be_saved_stops_leaving_and_presenting(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "title-failed", linked);
    let shell = page.shell.clone();
    open_early(&mut page);
    page.click(LEAD);
    page.source.fail_writes.set(true);
    retype(&mut page, "Unsaved");

    page.press("alt-left");
    wait_for(&mut page, "plan-save-state-Couldn't save");
    assert_eq!(surface(&mut page).as_deref(), Some(SAVE_GUARD_TITLE));
    page.click("button-Keep editing");
    page.vcx
        .update(|window, cx| shell.update(cx, |shell, cx| shell.enter_presenter(window, cx)));
    settle(page.vcx);
    assert!(shell.read_with(page.vcx, |shell, _| !shell.presenter_mode().is_presenter()));
    assert_eq!(content(&mut page, week.early).title_cue.title, None);

    page.source.fail_writes.set(false);
    page.click("plan-retry");
    wait_saved(&mut page);
    retype(&mut page, "Saved");
    page.vcx
        .update(|window, cx| shell.update(cx, |shell, cx| shell.enter_presenter(window, cx)));
    wait_cue_stored(&mut page, week.early, |cue| {
        cue.title.as_deref() == Some("Saved")
    });
    wait_presenting(&mut page);
    page.close();
}

#[gpui::test]
fn a_title_typed_over_a_change_made_elsewhere_overwrites_nothing(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "title-stale", linked);
    open_early(&mut page);
    page.click(LEAD);
    let mut other = content(&mut page, week.early);
    other.details.presider = Some("Fr. Elsewhere".to_owned());
    save_unseen(&mut page, week.early, other.clone());

    retype(&mut page, "Mine");
    wait_for(&mut page, "plan-conflict");
    assert_eq!(content(&mut page, week.early), other);
    page.press("alt-left");
    assert_eq!(surface(&mut page).as_deref(), Some(SAVE_GUARD_TITLE));
    page.click("button-Leave without saving");
    assert_eq!(opened(&mut page), None);
    assert_eq!(content(&mut page, week.early), other);
    page.close();
}

#[gpui::test]
fn add_below_the_title_cue_puts_the_item_first_in_the_first_section(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "title-add", linked);
    open_early(&mut page);
    page.click(LEAD);

    page.click("button-Add");
    assert!(page.present("selection-heading-At the start of Before Mass"));
    let place = top(&mut page, "outline-place");
    assert!(top(&mut page, FIRST) < place && place < top(&mut page, SONG));
    page.click("choice-5");
    wait_titles(&mut page, week.early, &["Hold", "Entrance Song", "Amen"]);
    assert!(page.present("outline-selected-Hold"));
    page.close();
}

#[gpui::test]
fn a_section_counts_its_items_and_those_that_need_attention(cx: &mut TestAppContext) {
    // The Song slot is empty and the response is marked for review.
    let (mut page, _) = open(cx, "title-counts", linked);
    open_early(&mut page);
    assert!(page.present("outline-items-Before Mass-2"));
    assert!(page.present("outline-attention-Before Mass-2"));
    assert!(page.present("outline-items-After Mass-0"));
    assert!(!page.present("outline-attention-After Mass-0"));

    page.click(AMEN);
    page.click("button-Mark as reviewed");
    wait_for(&mut page, "outline-attention-Before Mass-1");
    wait_saved(&mut page);
    page.press("ctrl-z");
    wait_for(&mut page, "outline-attention-Before Mass-2");
    wait_saved(&mut page);
    page.click(SONG);
    page.press("delete");
    wait_for(&mut page, "outline-items-Before Mass-1");
    assert!(page.present("outline-attention-Before Mass-1"));
    page.close();
}
