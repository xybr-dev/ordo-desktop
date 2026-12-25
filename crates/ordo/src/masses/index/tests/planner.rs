//! The Mass Planner: editing the outline, saving, leaving and what may be
//! edited (T3.8b).

use domain::{
    identity::{ExchangeId, MassItemId, MassPlanId},
    mass_planning::{
        EntrySource, Evaluation, Inclusion, ItemContent, LinkedEntry, Outcome, PlanItem,
        PlanItemParts, PlanRecord, Reason, Requirement,
    },
    private_text::PrivateText,
    projected_header::HeaderChoice,
    reusable_content::{Exchange, LiturgicalRole, Response, ResponseContent, ResponseSpeaker},
};
use gpui::{Modifiers, MouseButton, TestAppContext, px, size};
use storage::{MassPlanContent, ResponseEntryContent};
use ui::environment::{EnvironmentChange, InterfaceScale};

use super::{forms::shown, forms::surface, forms::typed, forms::wait_for, *};
use crate::{
    masses::editing::StructureEditor as _,
    shell::{SAVE_GUARD_TITLE, rail::Destination},
    songs::choirs::tests::click,
};

pub(super) fn opened(page: &mut Opened<'_>) -> Option<MassPlanId> {
    let masses = page.masses();
    masses.read_with(page.vcx, |masses, _| masses.opened())
}

pub(super) fn open_early(page: &mut Opened<'_>) {
    page.click("mass-row-All Saints-06:00");
    page.press("enter");
}

pub(super) fn content(page: &mut Opened<'_>, plan: MassPlanId) -> MassPlanContent {
    let read = page.slot.with(|storage| storage.mass_plan(plan));
    let read = page
        .vcx
        .foreground_executor()
        .block_test(read.expect("open"));
    MassPlanContent::from(&read.expect("plan").plan)
}

pub(super) fn revisions(page: &mut Opened<'_>, plan: MassPlanId) -> usize {
    let read = page.slot.with(|storage| storage.mass_plan_history(plan));
    let read = page
        .vcx
        .foreground_executor()
        .block_test(read.expect("open"));
    read.expect("history").len()
}

/// The names of the first section's items.
fn titles(content: &MassPlanContent) -> Vec<String> {
    let items = content.sections.sections()[0].items();
    items
        .iter()
        .map(|item| item.title().for_operator().to_owned())
        .collect()
}

#[track_caller]
pub(super) fn wait_titles(page: &mut Opened<'_>, plan: MassPlanId, expected: &[&str]) {
    let mut seen = Vec::new();
    for _ in 0..200 {
        page.vcx.executor().advance_clock(Duration::from_millis(60));
        page.vcx.run_until_parked();
        seen = titles(&content(page, plan));
        if seen == expected {
            settle(page.vcx);
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("expected {expected:?}, stored {seen:?}");
}

/// Waits until the header says everything is saved.
#[track_caller]
pub(super) fn wait_saved(page: &mut Opened<'_>) {
    page.vcx
        .executor()
        .advance_clock(Duration::from_millis(1100));
    for _ in 0..200 {
        settle(page.vcx);
        if page.present("plan-save-state-Saved") {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("never saved; toasts: {:?}", page.toasts());
}

/// Waits until Quit has gone through, which follows the save's own answer.
#[track_caller]
pub(super) fn wait_quit(page: &mut Opened<'_>) {
    for _ in 0..200 {
        page.vcx.run_until_parked();
        let shell = page.shell.clone();
        if shell.read_with(page.vcx, |shell, _| shell.quit_confirmed()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("never quit");
}

/// Adds to the first section of `plan` a linked response, marked for review.
fn link_response(parish: &mut Parish<'_>, plan: MassPlanId) {
    let exchange = Exchange {
        id: ExchangeId::from_entity(fresh_entity()),
        prompt: None,
        response: Response {
            speaker: ResponseSpeaker::All,
            text: "Amen.".to_owned(),
        },
    };
    let entry = ResponseEntryContent {
        name: "Amen".to_owned(),
        content: ResponseContent {
            role: LiturgicalRole::Greeting,
            language: "Cebuano".to_owned(),
            header: HeaderChoice::Inherit,
            exchanges: vec![exchange],
        },
    };
    let made = parish
        .slot
        .with(|storage| storage.create_response_entry(entry))
        .expect("open");
    let entry = parish.cx.foreground_executor().block_test(made);
    let entry = entry.expect("entry").entry;
    let item = PlanItem::restore(PlanItemParts {
        id: MassItemId::from_entity(fresh_entity()),
        title: PrivateText::from("Amen"),
        own_title: false,
        requirement: Requirement::Always,
        inclusion: Inclusion::new(Evaluation {
            outcome: Outcome::Included,
            reason: Reason::Unconditional,
        }),
        theme: None,
        needs_review: true,
        content: ItemContent::Response {
            header: HeaderChoice::Inherit,
            chosen: false,
            source: EntrySource::Linked(entry.id()),
        },
    })
    .expect("item");
    let bound = (LinkedEntry::Response(entry.id()), entry.revision());
    add_to_plan(parish, plan, vec![item], Some(bound));
}

/// Saves `plan` with `items` added at the end of its first section.
pub(super) fn add_to_plan(
    parish: &mut Parish<'_>,
    plan: MassPlanId,
    items: Vec<PlanItem>,
    binding: Option<(LinkedEntry, RevisionId)>,
) {
    let read = parish.slot.with(|storage| storage.mass_plan(plan));
    let read = parish
        .cx
        .foreground_executor()
        .block_test(read.expect("open"));
    let record = read.expect("plan");
    let mut content = MassPlanContent::from(&record.plan);
    for item in items {
        let section = content.sections.sections()[0].id();
        let end = content.sections.sections()[0].items().len();
        content
            .sections
            .add_item(section, end, item)
            .expect("added");
    }
    content.bindings.extend(binding);
    let session = HistorySessionId::from_entity(fresh_entity());
    let parent = record.plan.revision();
    let saved = parish
        .slot
        .with(|storage| storage.save_mass_plan(plan, content, session, parent));
    let saved = parish
        .cx
        .foreground_executor()
        .block_test(saved.expect("open"));
    saved.expect("saved");
}

/// [`week`], the 06:00 Mass holding an Entrance Song and a linked response.
pub(super) fn linked(parish: &mut Parish<'_>) -> Week {
    let week = week(parish);
    link_response(parish, week.early);
    week
}

const BOTH: [&str; 2] = ["Entrance Song", "Amen"];
const AMEN: &str = "outline-item-Amen";
const SONG: &str = "outline-item-Entrance Song";

/// Types a new name for the response and leaves the field open.
fn rename_amen(page: &mut Opened<'_>, name: &str) {
    page.click(AMEN);
    page.press("f2");
    typed(page, name);
}

#[gpui::test]
fn moving_removing_and_undo_keep_an_items_content_mark_and_binding(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "planner-keep", linked);
    let before = content(&mut page, week.early);
    let amen = before.sections.sections()[0].items()[1].clone();
    open_early(&mut page);

    page.click(AMEN);
    assert!(page.present("plan-about-item"));
    assert!(!page.present("masses-plan-details"));
    page.press("alt-up");
    wait_titles(&mut page, week.early, &["Amen", "Entrance Song"]);
    let moved = content(&mut page, week.early);
    assert_eq!(moved.sections.sections()[0].items()[0], amen);
    assert_eq!(moved.bindings, before.bindings);

    wait_saved(&mut page);
    page.press("delete");
    wait_titles(&mut page, week.early, &["Entrance Song"]);
    assert!(content(&mut page, week.early).bindings.is_empty());

    wait_saved(&mut page);
    page.press("ctrl-z");
    wait_titles(&mut page, week.early, &["Amen", "Entrance Song"]);
    let back = content(&mut page, week.early);
    assert_eq!(back.sections.sections()[0].items()[0], amen);
    assert_eq!(back.bindings, before.bindings);
    page.close();
}

#[gpui::test]
fn two_quick_edits_make_two_revisions_in_order(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "planner-quick", linked);
    let first = revisions(&mut page, week.early);
    open_early(&mut page);
    let gate = page.source.hold_writes();

    page.click(AMEN);
    page.press("delete");
    page.click(SONG);
    page.press("delete");
    wait_titles(&mut page, week.early, &["Entrance Song"]);
    drop(gate);

    wait_titles(&mut page, week.early, &[]);
    wait_saved(&mut page);
    assert_eq!(revisions(&mut page, week.early), first + 2);
    page.close();
}

#[gpui::test]
fn a_mass_changed_elsewhere_is_not_overwritten(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "planner-stale", linked);
    open_early(&mut page);
    let mut other = content(&mut page, week.early);
    other.details.presider = Some("Fr. Elsewhere".to_owned());
    let read = page.slot.with(|storage| storage.mass_plan(week.early));
    let read = page
        .vcx
        .foreground_executor()
        .block_test(read.expect("open"));
    let parent = read.expect("plan").plan.revision();
    let session = HistorySessionId::from_entity(fresh_entity());
    let saved = page
        .slot
        .with(|storage| storage.save_mass_plan(week.early, other.clone(), session, parent));
    let saved = page
        .vcx
        .foreground_executor()
        .block_test(saved.expect("open"));
    saved.expect("saved");

    page.click(AMEN);
    page.press("delete");
    wait_for(&mut page, "plan-conflict");

    assert_eq!(content(&mut page, week.early), other);
    page.press("alt-left");
    assert_eq!(surface(&mut page).as_deref(), Some(SAVE_GUARD_TITLE));
    assert!(!page.present("button-Retry save"));
    page.click("button-Keep editing");
    present_mass(&mut page);
    assert!(
        page.toasts()
            .iter()
            .any(|toast| toast.contains("Reload it or leave it"))
    );
    page.click("button-Reload Mass");
    assert!(!page.present("plan-conflict"));
    assert!(page.present(AMEN));
    page.close();
}

#[gpui::test]
fn a_failed_save_blocks_leaving_until_it_is_retried(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "planner-failed", linked);
    open_early(&mut page);
    page.source.fail_writes.set(true);
    page.click(AMEN);
    page.press("delete");
    wait_for(&mut page, "plan-save-state-Couldn't save");

    page.click(SONG);
    page.press("delete");
    let said = "Retry the save before changing the outline.".to_owned();
    assert!(page.toasts().contains(&said));
    for leave in ["masses-plan-back", "button-Library"] {
        page.click(leave);
        assert_eq!(
            surface(&mut page).as_deref(),
            Some(SAVE_GUARD_TITLE),
            "{leave}"
        );
        page.click("button-Keep editing");
        assert_eq!(opened(&mut page), Some(week.early), "{leave}");
    }

    page.source.fail_writes.set(false);
    page.click("plan-retry");
    wait_saved(&mut page);
    assert_eq!(titles(&content(&mut page, week.early)), ["Entrance Song"]);
    page.press("alt-left");
    assert_eq!(opened(&mut page), None);
    page.close();
}

#[gpui::test]
fn each_way_out_writes_a_pending_name_first(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "planner-leave", linked);
    let shell = page.shell.clone();
    let mut was = "Amen".to_owned();
    for (name, leave) in [
        ("Back", "masses-plan-back"),
        ("Keys", "alt-left"),
        ("Away", "button-Library"),
    ] {
        open_early(&mut page);
        page.click(format!("outline-item-{was}").as_str());
        page.press("f2");
        typed(&mut page, name);
        match leave {
            "alt-left" => page.press(leave),
            _ => page.click(leave),
        }
        wait_titles(&mut page, week.early, &["Entrance Song", name]);
        was = name.to_owned();
        if leave == "button-Library" {
            let destination = shell.read_with(page.vcx, |shell, _| shell.destination());
            assert_eq!(destination, Destination::Library);
            page.click("button-Masses");
        }
        assert_eq!(opened(&mut page), None, "{leave}");
    }

    // Quit: nothing settles once the window may have closed.
    open_early(&mut page);
    page.click(format!("outline-item-{was}").as_str());
    page.press("f2");
    typed(&mut page, "Quit");
    page.vcx
        .update(|window, cx| shell.update(cx, |shell, cx| shell.allow_close(window, cx)));
    settle(page.vcx);
    click(page.vcx, "button-Quit");
    wait_quit(&mut page);
    let stored = titles(&content(&mut page, week.early));
    assert_eq!(stored, ["Entrance Song", "Quit"]);
    page.close();
}

#[gpui::test]
fn present_writes_a_pending_name_first_and_stops_when_it_cannot(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "planner-present", linked);
    let shell = page.shell.clone();
    open_early(&mut page);
    page.source.fail_writes.set(true);
    rename_amen(&mut page, "Unsaved");
    page.vcx
        .update(|window, cx| shell.update(cx, |shell, cx| shell.enter_presenter(window, cx)));
    settle(page.vcx);
    let presenting = shell.read_with(page.vcx, |shell, _| shell.presenter_mode().is_presenter());
    assert!(!presenting);
    assert!(
        page.toasts()
            .iter()
            .any(|toast| toast.starts_with("Couldn\u{2019}t save this Mass"))
    );
    assert_eq!(titles(&content(&mut page, week.early)), BOTH);

    page.source.fail_writes.set(false);
    page.click("plan-retry");
    wait_saved(&mut page);
    page.click("outline-item-Unsaved");
    page.press("f2");
    typed(&mut page, "Saved");
    page.vcx
        .update(|window, cx| shell.update(cx, |shell, cx| shell.enter_presenter(window, cx)));
    wait_titles(&mut page, week.early, &["Entrance Song", "Saved"]);
    wait_presenting(&mut page);
    page.close();
}

#[gpui::test]
fn a_past_mass_is_read_only_until_edit_past_plan(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "planner-past", week);
    page.tab(1);
    page.click("mass-row-Thirtieth Sunday-07:00");
    page.press("enter");
    let plan = opened(&mut page).expect("open");
    assert!(page.present("masses-plan-past"));
    assert!(!page.present("button-Add"));
    // Read only, and still showing what is selected.
    page.click("outline-section-Before Mass");
    assert!(page.present("outline-selected-Before Mass"));

    page.click("button-Edit past plan");
    assert!(!page.present("button-Edit past plan"));
    page.click("button-Add");
    page.click("choice-5");
    wait_titles(&mut page, plan, &["Hold"]);
    page.close();
}

#[gpui::test]
fn an_archived_mass_is_read_only_also_when_archived_while_open(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "planner-archived", linked);
    open_early(&mut page);
    assert!(page.present("button-Add"));
    let before = revisions(&mut page, week.early);

    let archived = page.slot.archive(PlanRecord::Plan(week.early));
    page.vcx
        .foreground_executor()
        .block_test(archived)
        .expect("archived");
    page.reload();

    assert!(page.present("masses-plan-archived"));
    assert!(!page.present("button-Add"));
    assert!(!page.present("button-Edit past plan"));
    page.click(AMEN);
    page.press("delete");
    wait_saved(&mut page);
    assert_eq!(revisions(&mut page, week.early), before);
    page.close();
}

#[gpui::test]
fn a_new_mass_opens_in_its_planner(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "planner-new", week);
    page.click("add-mass-All Saints");
    typed(&mut page, "8:30");
    shown(&mut page);
    page.click("button-Create Mass plan");
    page.wait_toast(&format!("Added the 08:30 Mass of {SAINTS}."));

    let made = opened(&mut page).expect("its page");
    assert!(page.present("button-Add"));
    page.click("masses-plan-back");
    assert_eq!(page.focused(), Some(Key::Plan(made)));
    page.close();
}

/// A window, its text size, and whether the outline and the Inspector have a
/// place in it.
pub(super) const LAYOUTS: [(f32, f32, InterfaceScale, bool, bool); 4] = [
    (1366.0, 768.0, InterfaceScale::Percent100, true, true),
    (1366.0, 768.0, InterfaceScale::Percent200, false, false),
    (1920.0, 1080.0, InterfaceScale::Percent100, true, true),
    (1920.0, 1080.0, InterfaceScale::Percent200, true, false),
];

/// Sets one of [`LAYOUTS`].
pub(super) fn lay_out(page: &mut Opened<'_>, width: f32, height: f32, scale: InterfaceScale) {
    page.vcx.simulate_resize(size(px(width), px(height)));
    let shell = page.shell.clone();
    shell.update(page.vcx, |shell, cx| {
        shell.change_from_settings(EnvironmentChange::SetScale(scale), cx);
    });
    settle(page.vcx);
}

/// Checks that F6 goes once round the planner's regions, in reading order,
/// with those of the panes that have a place.
#[track_caller]
pub(super) fn goes_round_the_regions(page: &mut Opened<'_>, outline: bool, inspector: bool) {
    let shell = page.shell.clone();
    let mut order = vec!["Workspace actions", "Main editor", "Global navigation"];
    if inspector {
        order.insert(2, "Inspector");
    }
    if outline {
        order.insert(1, "Primary list");
    }
    let mut held = Vec::new();
    for _ in 0..order.len() {
        page.press("f6");
        let region = page
            .vcx
            .update(|window, cx| shell.read(cx).focused_region(window, cx));
        held.push(region.map(|region| region.to_string()).unwrap_or_default());
    }
    let start = held.iter().position(|region| region == order[0]);
    held.rotate_left(start.unwrap_or(0));
    assert_eq!(held, order);
}

#[gpui::test]
fn f6_goes_through_the_planners_regions_at_each_layout(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "planner-layouts", linked);
    open_early(&mut page);
    for (width, height, scale, outline, inspector) in LAYOUTS {
        lay_out(&mut page, width, height, scale);
        let drawn = (
            !page.present("plan-open-Outline"),
            !page.present("plan-open-Inspector"),
        );
        assert_eq!(drawn, (outline, inspector), "at {width} and {scale:?}");
        assert!(page.present("plan-middle"), "at {width} and {scale:?}");
        goes_round_the_regions(&mut page, outline, inspector);
    }
    page.close();
}

fn present_mass(page: &mut Opened<'_>) {
    let shell = page.shell.clone();
    page.vcx
        .update(|window, cx| shell.update(cx, |shell, cx| shell.enter_presenter(window, cx)));
    settle(page.vcx);
}

#[track_caller]
pub(super) fn wait_presenting(page: &mut Opened<'_>) {
    let shell = page.shell.clone();
    for _ in 0..200 {
        page.vcx.run_until_parked();
        if shell.read_with(page.vcx, |shell, _| shell.presenter_mode().is_presenter()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("never presented; toasts: {:?}", page.toasts());
}

#[gpui::test]
fn a_second_press_while_the_save_is_on_its_way_presents_once(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "planner-twice", linked);
    open_early(&mut page);
    let gate = page.source.hold_writes();
    page.click(AMEN);
    page.press("delete");

    present_mass(&mut page);
    present_mass(&mut page);
    let shell = page.shell.clone();
    assert!(shell.read_with(page.vcx, |shell, _| !shell.presenter_mode().is_presenter()));
    drop(gate);

    wait_presenting(&mut page);
    assert_eq!(titles(&content(&mut page, week.early)), ["Entrance Song"]);
    page.close();
}

#[gpui::test]
fn an_edit_made_while_the_presenter_loads_is_saved_first(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "planner-loading", linked);
    open_early(&mut page);
    page.click(AMEN);
    page.press("delete");
    wait_titles(&mut page, week.early, &["Entrance Song"]);
    wait_saved(&mut page);
    let shell = page.shell.clone();
    let masses = page.masses();

    // In one update, so that the snapshot has not been read yet.
    page.vcx.update(|window, cx| {
        shell.update(cx, |shell, cx| shell.enter_presenter(window, cx));
        let planner = masses.read(cx).planner().cloned().expect("a planner");
        planner.update(cx, |planner, cx| planner.undo(cx));
    });

    wait_presenting(&mut page);
    assert_eq!(titles(&content(&mut page, week.early)), BOTH);
    page.close();
}

#[gpui::test]
fn the_structure_toasts_undo_takes_back_only_the_latest_change(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "planner-toast", linked);
    open_early(&mut page);
    page.click(AMEN);
    page.press("delete");
    wait_titles(&mut page, week.early, &["Entrance Song"]);
    page.click("button-Undo");
    wait_titles(&mut page, week.early, &BOTH);

    wait_saved(&mut page);
    page.click(AMEN);
    page.press("delete");
    page.click(SONG);
    page.press("f2");
    typed(&mut page, "Hymn");
    page.press("enter");
    wait_titles(&mut page, week.early, &["Hymn"]);
    page.click("button-Undo");
    let said = "Nothing was undone: the Mass has changed since. \
                Ctrl+Z takes back the latest change.";
    assert!(page.toasts().iter().any(|toast| toast == said));
    assert_eq!(titles(&content(&mut page, week.early)), ["Hymn"]);
    page.close();
}

/// Makes an empty 08:30 Mass, which opens in its planner.
fn create(page: &mut Opened<'_>) -> MassPlanId {
    page.click("add-mass-All Saints");
    typed(page, "8:30");
    shown(page);
    page.click("button-Create Mass plan");
    page.wait_toast(&format!("Added the 08:30 Mass of {SAINTS}."));
    opened(page).expect("its page")
}

fn rename_first_section(page: &mut Opened<'_>, name: &str) {
    page.click("outline-section-Before Mass");
    page.press("f2");
    typed(page, name);
    page.press("enter");
}

/// Edits a new Mass, with the save failing or not, then presses the Undo of
/// its creation.
fn undo_after_an_edit(cx: &mut TestAppContext, tag: &str, failed: bool) {
    let (mut page, _) = open(cx, tag, week);
    let made = create(&mut page);
    page.source.fail_writes.set(failed);
    rename_first_section(&mut page, "Gathering");
    wait_for(
        &mut page,
        match failed {
            true => "plan-save-state-Couldn't save",
            false => "plan-save-state-Saved",
        },
    );

    page.click("button-Undo");

    page.wait_toast(&format!(
        "Nothing was undone to the 08:30 Mass of {SAINTS}. \
         What was made has been changed since."
    ));
    assert_eq!(opened(&mut page), Some(made));
    page.close();
}

#[gpui::test]
fn undo_of_a_new_mass_is_refused_after_a_saved_edit(cx: &mut TestAppContext) {
    undo_after_an_edit(cx, "planner-made-saved", false);
}

#[gpui::test]
fn undo_of_a_new_mass_is_refused_after_a_failed_edit(cx: &mut TestAppContext) {
    undo_after_an_edit(cx, "planner-made-failed", true);
}

/// Saves `content` behind the page's back and reads the records again.
pub(super) fn save_elsewhere(page: &mut Opened<'_>, plan: MassPlanId, content: MassPlanContent) {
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
    page.reload();
}

#[gpui::test]
fn the_page_follows_a_change_made_elsewhere_while_saved(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "planner-follows", linked);
    open_early(&mut page);
    let mut other = content(&mut page, week.early);
    let amen = other.sections.sections()[0].items()[1].id();
    other.sections.remove_item(amen).expect("removed");
    other.bindings.clear();

    save_elsewhere(&mut page, week.early, other);

    assert!(!page.present(AMEN));
    assert!(!page.present("plan-conflict"));
    page.click(SONG);
    page.press("delete");
    wait_titles(&mut page, week.early, &[]);
    page.close();
}

#[gpui::test]
fn quit_waits_for_a_failed_save_and_goes_on_after_a_retry(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "planner-quit-failed", linked);
    let shell = page.shell.clone();
    open_early(&mut page);
    page.source.fail_writes.set(true);
    page.click(AMEN);
    page.press("delete");
    wait_for(&mut page, "plan-save-state-Couldn't save");

    page.vcx
        .update(|window, cx| shell.update(cx, |shell, cx| shell.allow_close(window, cx)));
    settle(page.vcx);
    page.click("button-Quit");
    assert_eq!(surface(&mut page).as_deref(), Some(SAVE_GUARD_TITLE));
    assert!(shell.read_with(page.vcx, |shell, _| !shell.quit_confirmed()));

    page.source.fail_writes.set(false);
    click(page.vcx, "button-Retry save");
    wait_quit(&mut page);
    assert_eq!(titles(&content(&mut page, week.early)), ["Entrance Song"]);
    page.close();
}

#[gpui::test]
fn quit_over_the_save_question_adds_no_second_one(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "planner-quit-asked", linked);
    let shell = page.shell.clone();
    open_early(&mut page);
    page.source.fail_writes.set(true);
    page.click(AMEN);
    page.press("delete");
    wait_for(&mut page, "plan-save-state-Couldn't save");
    page.click("masses-plan-back");

    page.vcx
        .update(|window, cx| shell.update(cx, |shell, cx| shell.allow_close(window, cx)));
    settle(page.vcx);
    page.click("button-Quit");
    assert_eq!(surface(&mut page).as_deref(), Some(SAVE_GUARD_TITLE));

    page.click("button-Leave without saving");
    assert_eq!(surface(&mut page), None);
    assert_eq!(opened(&mut page), None);
    assert!(shell.read_with(page.vcx, |shell, _| !shell.quit_confirmed()));
    page.close();
}

#[gpui::test]
fn a_mass_that_becomes_past_while_open_stays_editable(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "planner-midnight", linked);
    page.clock.set(moment(11, 1, 23, 59));
    // A new source and clock start the wait from that time.
    let (source, clock) = (page.source.clone(), page.clock.clone());
    let shell = page.shell.clone();
    page.vcx.update(|window, cx| {
        shell.update(cx, |shell, cx| shell.set_masses(source, clock, window, cx));
    });
    page.wait_ready();
    open_early(&mut page);
    assert!(!page.present("masses-plan-past"));

    page.clock.set(moment(11, 2, 0, 0));
    page.vcx.executor().advance_clock(Duration::from_secs(62));
    settle(page.vcx);

    assert!(page.present("masses-plan-past"));
    assert!(page.present("button-Add"));
    assert!(!page.present("button-Edit past plan"));
    page.close();
}

/// Drags the row at `from` onto the row at `to`.
pub(super) fn drag(page: &mut Opened<'_>, from: &'static str, to: &'static str) {
    let start = page.vcx.debug_bounds(from).expect("drawn").center();
    let end = page.vcx.debug_bounds(to).expect("drawn").center();
    let held = Some(MouseButton::Left);
    page.vcx
        .simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    let nudged = start + gpui::point(px(12.0), px(12.0));
    page.vcx
        .simulate_mouse_move(nudged, held, Modifiers::default());
    page.vcx
        .simulate_mouse_move(end, held, Modifiers::default());
    settle(page.vcx);
    page.vcx
        .simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    settle(page.vcx);
}

#[gpui::test]
fn an_archived_celebrations_mass_takes_no_edit_by_key_or_drag(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "planner-held", linked);
    open_early(&mut page);
    let before = revisions(&mut page, week.early);
    let archived = page.slot.archive(PlanRecord::Celebration(week.all_saints));
    page.vcx
        .foreground_executor()
        .block_test(archived)
        .expect("archived");
    page.reload();
    assert!(page.present("masses-plan-archived"));
    assert!(!page.present("button-Add"));
    assert!(!page.present("button-Edit past plan"));

    page.click(AMEN);
    assert!(page.present("outline-selected-Amen"));
    page.press("f2");
    assert!(!page.present("outline-name-field"));
    page.press("alt-up");
    drag(&mut page, AMEN, SONG);
    wait_saved(&mut page);

    assert_eq!(revisions(&mut page, week.early), before);
    assert_eq!(titles(&content(&mut page, week.early)), BOTH);
    page.close();
}

/// [`week`], the 06:00 Mass holding far more items than fit a window.
fn long(parish: &mut Parish<'_>) -> Week {
    let week = week(parish);
    let read = parish.slot.with(|storage| storage.mass_plan(week.early));
    let read = parish
        .cx
        .foreground_executor()
        .block_test(read.expect("open"));
    let record = read.expect("plan");
    let mut content = MassPlanContent::from(&record.plan);
    let section = content.sections.sections()[0].id();
    for _ in 0..100 {
        let id = MassItemId::from_entity(fresh_entity());
        let item = PlanItem::added(id, PrivateText::from("Hold"), ItemContent::Hold);
        content
            .sections
            .add_item(section, 0, item.expect("item"))
            .expect("added");
    }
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
fn the_middle_pane_scrolls_by_keyboard(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "planner-scroll", long);
    open_early(&mut page);
    let top = |page: &mut Opened<'_>| {
        let middle = page.vcx.debug_bounds("plan-middle");
        middle.expect("drawn").top()
    };
    let start = top(&mut page);
    page.click("plan-item-pane");

    for key in ["down", "pagedown", "end"] {
        let before = top(&mut page);
        page.press(key);
        assert!(top(&mut page) < before, "{key}");
    }
    for key in ["up", "pageup"] {
        let before = top(&mut page);
        page.press(key);
        assert!(top(&mut page) > before, "{key}");
    }
    page.press("home");
    assert_eq!(top(&mut page), start);
    page.close();
}

#[gpui::test]
fn the_copied_dialog_keeps_the_keyboard_at_double_size(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "planner-copied", week);
    page.choose(&format!("the 06:00 Mass of {SAINTS}"), 2);
    typed(&mut page, "7 am");
    page.vcx.simulate_resize(size(px(1366.0), px(768.0)));
    page.shell.update(page.vcx, |shell, cx| {
        shell.change_from_settings(EnvironmentChange::SetScale(InterfaceScale::Percent200), cx);
    });
    settle(page.vcx);
    page.press("enter");
    wait_for(&mut page, "masses-copied");

    // Escape reaches the dialog, not the page under it.
    page.press("escape");

    assert_eq!(surface(&mut page), None);
    assert!(opened(&mut page).is_some());
    page.press("alt-left");
    assert_eq!(opened(&mut page), None);
    page.close();
}
