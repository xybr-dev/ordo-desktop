//! The item and details panes: what they show, what they save, the check
//! against a Celebration and where they go at narrower widths.

use std::time::Duration;

use domain::{
    identity::ResponseEntryId,
    mass_planning::{ConditionalRule, MassTemplate, ReadingRole, RuleMode},
};
use gpui::{Pixels, Size};
use ui::environment::InterfaceScale;

use super::*;
use crate::shell::SAVE_GUARD_TITLE;

fn content(shell: &Entity<ShellView>, cx: &mut VisualTestContext) -> MassTemplate {
    stored(shell, "Misa", cx)
}

/// The item called `title`, as stored.
fn item(shell: &Entity<ShellView>, title: &str, cx: &mut VisualTestContext) -> TemplateItem {
    let template = content(shell, cx);
    let sections = template.sections().sections().iter();
    let mut items = sections.flat_map(|section| section.items());
    let found = items.find(|item| item.title() == title);
    found.cloned().unwrap_or_else(|| panic!("no {title}"))
}

fn rule(mode: RuleMode, days: &[LiturgicalDay], seasons: &[Season]) -> Requirement {
    let days = days.iter().copied();
    let rule = ConditionalRule::new(mode, days, seasons.iter().copied()).expect("rule");
    Requirement::Conditional(rule)
}

/// **Silence** is omitted in Advent, and **Gospel** is included only on
/// Sunday.
fn conditional() -> MassTemplateDraft {
    let mut draft = draft("Misa", "Cebuano");
    let section = draft.sections.sections()[0].id();
    let items = draft.sections.section(section).expect("section").items();
    let changed: Vec<TemplateItem> = items
        .iter()
        .filter_map(|item| {
            let requirement = match item.title() {
                "Silence" => rule(RuleMode::OmitOn, &[], &[Season::Advent]),
                "Gospel" => rule(RuleMode::IncludeOnlyOn, &[LiturgicalDay::Sunday], &[]),
                _ => return None,
            };
            let kind = item.kind().clone();
            Some(TemplateItem::new(item.id(), item.title(), requirement, kind).expect("item"))
        })
        .collect();
    for item in changed {
        draft.sections.replace_item(item).expect("replaced");
    }
    draft
}

fn parish_editor<'a>(
    cx: &'a mut TestAppContext,
    tag: &str,
    drafts: Vec<MassTemplateDraft>,
) -> (
    PathBuf,
    StorageSlot,
    Entity<ShellView>,
    &'a mut VisualTestContext,
) {
    let (dir, slot, shell, vcx) = parish(cx, tag, drafts);
    // Tall enough that nothing in the details pane needs scrolling to.
    vcx.simulate_resize(size(px(1920.0), px(1400.0)));
    open_editor(vcx);
    (dir, slot, shell, vcx)
}

fn open_editor(cx: &mut VisualTestContext) {
    click(cx, "template-edit-Misa");
    settle(cx);
    assert!(present(cx, "template-editor"));
}

fn pick(cx: &mut VisualTestContext, selector: &'static str) {
    click(cx, selector);
    settle(cx);
}

/// Waits for the save's own reply.
fn wait_saved(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(1100));
    wait(cx, |cx| {
        cx.update(|window, _| window.refresh());
        present(cx, "template-save-state-Saved")
    });
    settle(cx);
}

/// Replaces what a field holds, which leaves it pending.
fn type_over(cx: &mut VisualTestContext, field: &'static str, text: &str) {
    pick(cx, field);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(text);
    cx.run_until_parked();
}

/// Moves the keyboard off a field.
fn blur(cx: &mut VisualTestContext) {
    pick(cx, "outline-section-Before Mass");
}

/// Nothing was saved: gives a save that had started the time to land first.
fn assert_unsaved(shell: &Entity<ShellView>, revision: RevisionId, cx: &mut VisualTestContext) {
    assert!(present(cx, "template-save-state-Saved"));
    cx.executor().advance_clock(Duration::from_millis(1100));
    std::thread::sleep(Duration::from_millis(500));
    settle(cx);
    assert!(present(cx, "template-save-state-Saved"));
    assert_eq!(content(shell, cx).revision(), revision);
}

fn purpose(shell: &Entity<ShellView>, cx: &mut VisualTestContext) -> Option<String> {
    content(shell, cx).details().purpose.clone()
}

#[gpui::test]
fn the_item_pane_follows_the_selection_and_says_what_to_do_without_one(cx: &mut TestAppContext) {
    let (dir, slot, _, vcx) = parish_editor(cx, "pane-follows", vec![draft("Misa", "Cebuano")]);
    assert!(present(vcx, "item-section-Before Mass"));
    assert!(present(vcx, "details-name"));
    pick(vcx, "outline-item-Entrance Song");
    assert!(!present(vcx, "item-none"));
    for selector in [
        "item-name",
        "item-need-Required",
        "item-need-Optional",
        "item-need-Conditional",
        "item-moment",
    ] {
        assert!(present(vcx, selector), "{selector}");
    }
    assert!(!present(vcx, "item-need-Always"));
    pick(vcx, "outline-item-Gospel");
    assert!(present(vcx, "item-role"));
    assert!(!present(vcx, "item-moment"));
    pick(vcx, "outline-item-Silence");
    assert!(present(vcx, "item-need-Always"));
    assert!(present(vcx, "item-need-Conditional"));
    assert!(!present(vcx, "item-need-Required"));
    assert!(!present(vcx, "item-role"));
    pick(vcx, "outline-section-After Mass");
    assert!(present(vcx, "item-section-After Mass"));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_linked_response_is_shown_and_offers_no_other_source(cx: &mut TestAppContext) {
    let mut linked = draft("Misa", "Cebuano");
    let section = linked.sections.sections()[0].id();
    let id = MassItemId::from_entity(fresh_entity());
    let entry = ResponseEntryId::from_entity(fresh_entity());
    let kind = TemplateItemKind::ResponsePrayer { entry };
    let response = TemplateItem::new(id, "Greeting", Requirement::Always, kind).expect("item");
    linked
        .sections
        .add_item(section, 0, response)
        .expect("added");
    let (_, vcx) = over(cx, Fake::with(vec![linked]));
    open_editor(vcx);
    pick(vcx, "outline-item-Greeting");
    assert!(present(vcx, "item-name"));
    assert!(present(vcx, "item-need-Always"));
    assert!(present(vcx, "item-linked"));
    for selector in ["item-moment", "item-role"] {
        assert!(!present(vcx, selector), "{selector}");
    }
}

#[gpui::test]
fn choices_save_at_once_and_each_is_one_step_of_undo(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish_editor(cx, "pane-choices", vec![draft("Misa", "Cebuano")]);
    pick(vcx, "outline-item-Gospel");
    pick(vcx, "item-need-Required");
    wait_saved(vcx);
    assert_eq!(
        *item(&shell, "Gospel", vcx).requirement(),
        Requirement::Required
    );
    pick(vcx, "item-role-select");
    pick(vcx, "choice-0");
    wait_saved(vcx);
    let first = TemplateItemKind::ReadingSlot {
        role: ReadingRole::FirstReading,
        exchanges: Default::default(),
    };
    assert_eq!(*item(&shell, "Gospel", vcx).kind(), first);
    pick(vcx, "outline-item-Entrance Song");
    pick(vcx, "item-moment-select");
    pick(vcx, "choice-2");
    wait_saved(vcx);
    let communion = TemplateItemKind::SongSlot {
        moment: "Gloria".to_owned(),
    };
    assert_eq!(*item(&shell, "Entrance Song", vcx).kind(), communion);
    pick(vcx, "details-day-Sunday");
    wait_saved(vcx);
    assert!(
        content(&shell, vcx)
            .details()
            .days
            .contains(&LiturgicalDay::Sunday)
    );
    pick(vcx, "details-season-Lent");
    wait_saved(vcx);
    assert!(
        content(&shell, vcx)
            .details()
            .seasons
            .contains(&Season::Lent)
    );
    press(vcx, "ctrl-z");
    wait_saved(vcx);
    assert!(content(&shell, vcx).details().seasons.is_empty());
    assert!(
        content(&shell, vcx)
            .details()
            .days
            .contains(&LiturgicalDay::Sunday)
    );
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn conditional_starts_on_sunday_and_its_last_day_or_season_stays(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish_editor(cx, "pane-rule", vec![draft("Misa", "Cebuano")]);
    pick(vcx, "outline-item-Gospel");
    assert!(!present(vcx, "item-rule-days"));
    pick(vcx, "item-need-Conditional");
    wait_saved(vcx);
    let sunday = rule(RuleMode::IncludeOnlyOn, &[LiturgicalDay::Sunday], &[]);
    assert_eq!(*item(&shell, "Gospel", vcx).requirement(), sunday);
    assert!(present(vcx, "rule-result-0-Included: Sunday"));
    // All Saints is told apart by its own day, not only by what it isn't.
    assert!(present(vcx, "rule-result-3-Omitted: Solemnity, not Sunday"));
    let revision = content(&shell, vcx).revision();
    pick(vcx, "rule-day-Sunday");
    assert_unsaved(&shell, revision, vcx);
    assert_eq!(*item(&shell, "Gospel", vcx).requirement(), sunday);

    pick(vcx, "rule-season-Advent");
    wait_saved(vcx);
    pick(vcx, "rule-day-Sunday");
    wait_saved(vcx);
    let advent = rule(RuleMode::IncludeOnlyOn, &[], &[Season::Advent]);
    assert_eq!(*item(&shell, "Gospel", vcx).requirement(), advent);
    assert!(present(
        vcx,
        "rule-result-0-Omitted: Ordinary Time, not Advent"
    ));
    assert!(present(
        vcx,
        "rule-result-5-Unresolved \u{b7} The Celebration has no season"
    ));
    let revision = content(&shell, vcx).revision();
    pick(vcx, "rule-season-Advent");
    assert_unsaved(&shell, revision, vcx);
    assert_eq!(*item(&shell, "Gospel", vcx).requirement(), advent);

    pick(vcx, "rule-mode-Omit on");
    wait_saved(vcx);
    assert_eq!(
        *item(&shell, "Gospel", vcx).requirement(),
        rule(RuleMode::OmitOn, &[], &[Season::Advent])
    );
    assert!(present(vcx, "rule-result-1-Omitted: Advent"));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_chip_keeps_its_width_ticked_or_not(cx: &mut TestAppContext) {
    let (dir, slot, _, vcx) = parish_editor(cx, "pane-chip-width", vec![draft("Misa", "Cebuano")]);
    for chip in ["details-day-Sunday", "details-season-Lent"] {
        let before = vcx.debug_bounds(chip).expect(chip);
        pick(vcx, chip);
        assert_eq!(vcx.debug_bounds(chip).expect(chip), before, "{chip}");
    }
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn the_reason_the_last_day_stays_stands_under_the_row_of_chips(cx: &mut TestAppContext) {
    let (dir, slot, _, vcx) = parish_editor(cx, "pane-held-chip", vec![draft("Misa", "Cebuano")]);
    pick(vcx, "outline-item-Gospel");
    // Sunday is ticked and, being the only one, stays.
    pick(vcx, "item-need-Conditional");
    wait_saved(vcx);
    let held = vcx.debug_bounds("rule-day-Sunday").expect("Sunday");
    let reason = vcx.debug_bounds("control-unavailable").expect("a reason");
    for chip in [
        "rule-day-Sunday",
        "rule-day-Solemnity",
        "rule-day-Feast",
        "rule-day-Weekday",
    ] {
        let chip = vcx.debug_bounds(chip).expect(chip);
        assert!(reason.top() >= chip.bottom(), "{reason:?} beside {chip:?}");
    }

    pick(vcx, "rule-day-Feast");
    wait_saved(vcx);

    assert!(!present(vcx, "control-unavailable"));
    let free = vcx.debug_bounds("rule-day-Sunday").expect("Sunday");
    assert_eq!(free.size.width, held.size.width);
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_typing_session_is_one_step_of_undo_and_undo_updates_the_field(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish_editor(cx, "pane-typing", vec![draft("Misa", "Cebuano")]);
    for (field, text) in [
        ("details-purpose", "Sundays"),
        ("details-response-header", "Tubag"),
        ("details-psalm-header", "Salmo"),
    ] {
        type_over(vcx, field, text);
        blur(vcx);
        wait_saved(vcx);
    }
    let details = content(&shell, vcx).details().clone();
    assert_eq!(details.purpose.as_deref(), Some("Sundays"));
    assert_eq!(details.response_header.as_deref(), Some("Tubag"));
    assert_eq!(details.psalm_header.as_deref(), Some("Salmo"));
    for _ in 0..3 {
        press(vcx, "ctrl-z");
        wait_saved(vcx);
    }
    assert_eq!(*content(&shell, vcx).details(), TemplateDetails::default());
    // The field shows the undone text, so typing adds to nothing.
    pick(vcx, "details-purpose");
    vcx.simulate_input("x");
    blur(vcx);
    wait_saved(vcx);
    assert_eq!(purpose(&shell, vcx).as_deref(), Some("x"));
    // A blank text is no text.
    type_over(vcx, "details-purpose", "  ");
    blur(vcx);
    wait_saved(vcx);
    assert_eq!(purpose(&shell, vcx), None);
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_blank_or_taken_name_is_refused_and_the_old_one_stays(cx: &mut TestAppContext) {
    let drafts = vec![draft("Misa", "Cebuano"), draft("Other", "Cebuano")];
    let (dir, slot, shell, vcx) = parish_editor(cx, "pane-names", drafts);
    for typed in ["  other ", " "] {
        type_over(vcx, "details-name", typed);
        assert!(present(vcx, "details-name-refused"), "{typed:?}");
        blur(vcx);
        wait_saved(vcx);
        assert!(!present(vcx, "details-name-refused"));
        assert_eq!(content(&shell, vcx).name(), "Misa");
    }
    pick(vcx, "outline-item-Silence");
    type_over(vcx, "item-name", " ");
    assert!(present(vcx, "item-name-refused"));
    blur(vcx);
    wait_saved(vcx);
    assert_eq!(item(&shell, "Silence", vcx).title(), "Silence");
    type_over(vcx, "details-name", "Misa sa Buntag");
    blur(vcx);
    wait_saved(vcx);
    assert_eq!(
        stored(&shell, "Misa sa Buntag", vcx).name(),
        "Misa sa Buntag"
    );
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn the_fallback_is_chosen_as_in_the_list_and_leaves_the_revision_alone(cx: &mut TestAppContext) {
    let drafts = vec![draft("Other", "Cebuano"), draft("Misa", "Cebuano")];
    let (dir, slot, shell, vcx) = parish_editor(cx, "pane-fallback", drafts);
    let revision = content(&shell, vcx).revision();
    pick(vcx, "details-use-fallback");
    wait_toast(
        &shell,
        "Misa is the Cebuano fallback. Other no longer is.",
        vcx,
    );
    assert!(is_fallback(&shell, "Misa", vcx));
    assert_eq!(content(&shell, vcx).revision(), revision);
    assert!(present(vcx, "details-is-fallback"));
    // The toast's Undo is the list's.
    pick(vcx, "button-Undo");
    wait_toast(
        &shell,
        "Other is the Cebuano fallback. Misa no longer is.",
        vcx,
    );
    assert!(present(vcx, "details-use-fallback"));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_check_marks_what_the_rules_would_omit_and_saves_nothing(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish_editor(cx, "pane-check", vec![conditional()]);
    let before = content(&shell, vcx);
    let check = |cx: &mut VisualTestContext, at: usize| {
        pick(cx, "details-check-select");
        pick(cx, format!("choice-{at}").leak());
    };
    // Unang Domingo sa Adviento: Silence is omitted, Gospel is a Sunday's.
    check(vcx, 2);
    assert!(present(vcx, "template-checking"));
    assert!(present(vcx, "outline-struck-Silence"));
    assert!(present(vcx, "outline-mark-Silence"));
    assert!(!present(vcx, "outline-mark-Gospel"));
    // A weekday of Ordinary Time, chosen by keyboard: Gospel only.
    pick(vcx, "details-check-select");
    press(vcx, "end up enter");
    settle(vcx);
    assert!(present(vcx, "outline-struck-Gospel"));
    assert!(!present(vcx, "outline-mark-Silence"));
    // With no season, Silence can't be told, and is not struck through.
    pick(vcx, "details-check-select");
    press(vcx, "end enter");
    settle(vcx);
    assert!(present(vcx, "outline-mark-Silence"));
    assert!(!present(vcx, "outline-struck-Silence"));
    pick(vcx, "button-Close check");
    assert!(!present(vcx, "template-checking"));
    assert!(!present(vcx, "outline-mark-Silence"));
    check(vcx, 2);
    check(vcx, 0);
    assert!(!present(vcx, "outline-mark-Silence"));
    assert_unsaved(&shell, before.revision(), vcx);
    assert_eq!(content(&shell, vcx), before);
    close(vcx, &slot, &dir);
}

const DESK: Size<Pixels> = Size {
    width: px(1366.0),
    height: px(768.0),
};

/// The editor on 1366 by 768 after `zoom` steps of the Interface scale.
fn editor_on_desk<'a>(
    cx: &'a mut TestAppContext,
    tag: &str,
    zoom: &str,
) -> (
    PathBuf,
    StorageSlot,
    Entity<ShellView>,
    &'a mut VisualTestContext,
) {
    let (dir, slot, shell, vcx) = parish(cx, tag, vec![conditional()]);
    vcx.simulate_resize(DESK);
    press(vcx, zoom);
    settle(vcx);
    open_editor(vcx);
    (dir, slot, shell, vcx)
}

fn inside(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not drawn"));
    assert!(bounds.right() <= DESK.width, "{selector}: {bounds:?}");
    assert!(bounds.left() >= px(0.0), "{selector}: {bounds:?}");
    assert!(bounds.top() < DESK.height, "{selector}: {bounds:?}");
}

/// The check chooser, on the second sample, ends inside `pane`.
fn chooser_inside(cx: &mut VisualTestContext, pane: &'static str) {
    let pane = cx.debug_bounds(pane).expect("drawn");
    let chooser = cx
        .debug_bounds("button-Unang Domingo sa Adviento \u{b7} Sun 29 Nov")
        .expect("the chooser shows the sample alone");
    assert!(
        chooser.right() <= pane.right() && chooser.left() >= pane.left(),
        "{chooser:?} leaves {pane:?}"
    );
}

#[gpui::test]
fn three_panes_fit_1366_by_768(cx: &mut TestAppContext) {
    let (dir, slot, _, vcx) = editor_on_desk(cx, "desk-100", "");
    pick(vcx, "outline-item-Gospel");
    for selector in [
        "outline",
        "template-item-pane",
        "template-details-pane",
        "item-name",
        "details-name",
    ] {
        inside(vcx, selector);
    }
    assert!(!present(vcx, "template-open-Outline"));
    assert!(!present(vcx, "template-open-Template details"));
    // Tab brings what is below the fold into view.
    let below = |cx: &mut VisualTestContext| {
        let chooser = cx.debug_bounds("details-check-select").expect("drawn");
        chooser.bottom() > DESK.height
    };
    assert!(below(vcx));
    pick(vcx, "details-name");
    for _ in 0..20 {
        if below(vcx) {
            press(vcx, "tab");
            settle(vcx);
        }
    }
    assert!(!below(vcx), "the keyboard never reached the check");
    // The longest name on it stays inside the pane, and inside the slideover
    // at 200% text.
    pick(vcx, "details-check-select");
    pick(vcx, "choice-2");
    chooser_inside(vcx, "template-details-pane");
    press(vcx, "ctrl-= ctrl-= ctrl-= ctrl-=");
    settle(vcx);
    pick(vcx, "template-open-Template details");
    chooser_inside(vcx, "overlay-body-Template details");
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn the_details_pane_gives_way_first_and_focus_returns_to_its_button(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = editor_on_desk(cx, "desk-150", "ctrl-= ctrl-=");
    inside(vcx, "outline");
    inside(vcx, "template-open-Template details");
    assert!(!present(vcx, "template-open-Outline"));
    assert!(!present(vcx, "details-name"));
    pick(vcx, "template-open-Template details");
    inside(vcx, "details-name");
    // Undo reaches the editor from the slideover.
    pick(vcx, "details-day-Sunday");
    wait_saved(vcx);
    press(vcx, "ctrl-z");
    wait_saved(vcx);
    assert!(content(&shell, vcx).details().days.is_empty());
    press(vcx, "escape");
    settle(vcx);
    assert!(!present(vcx, "details-name"));
    // The keyboard is back on the button that opened it.
    press(vcx, "enter");
    settle(vcx);
    assert!(present(vcx, "details-name"));
    // With room again, the pane takes its place and the slideover goes.
    vcx.simulate_resize(size(px(2400.0), px(1300.0)));
    settle(vcx);
    assert!(present(vcx, "template-details-pane"));
    assert!(!present(vcx, "template-open-Template details"));
    assert!(!present(vcx, "overlay-body-Template details"));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn at_200_percent_both_side_panes_are_slideovers_reached_by_keyboard(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = editor_on_desk(cx, "desk-200", "ctrl-= ctrl-= ctrl-= ctrl-=");
    inside(vcx, "template-open-Outline");
    inside(vcx, "template-open-Template details");
    inside(vcx, "template-item-pane");
    assert!(!present(vcx, "outline"));
    assert!(!present(vcx, "details-name"));
    // The editor opens with the keyboard on **Outline**.
    press(vcx, "enter");
    settle(vcx);
    inside(vcx, "outline");
    // Only the first rows are in view at this size. A section keeps the
    // slideover open.
    pick(vcx, "outline-section-Before Mass");
    // Esc ends a rename before it closes the slideover.
    press(vcx, "f2");
    settle(vcx);
    assert!(present(vcx, "outline-name-field"));
    press(vcx, "escape");
    settle(vcx);
    assert!(present(vcx, "outline"));
    assert!(!present(vcx, "outline-name-field"));
    press(vcx, "escape");
    settle(vcx);
    assert!(!present(vcx, "outline"));
    // An item closes it.
    pick(vcx, "template-open-Outline");
    pick(vcx, "outline-item-Entrance Song");
    assert!(!present(vcx, "outline"));
    inside(vcx, "item-name");
    pick(vcx, "template-open-Outline");
    press(vcx, "escape");
    settle(vcx);
    press(vcx, "enter");
    settle(vcx);
    assert!(present(vcx, "outline"), "focus came back to Outline");
    press(vcx, "escape");
    settle(vcx);
    pick(vcx, "template-open-Template details");
    inside(vcx, "details-name");
    type_over(vcx, "details-purpose", "Narrow");
    press(vcx, "escape");
    wait_saved(vcx);
    assert_eq!(purpose(&shell, vcx).as_deref(), Some("Narrow"));
    press(vcx, "enter");
    settle(vcx);
    assert!(
        present(vcx, "details-name"),
        "focus came back to the details"
    );
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn typing_in_either_pane_is_written_when_the_editor_is_left(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish_editor(cx, "pane-leave", vec![draft("Misa", "Cebuano")]);
    let mut name = "Silence".to_owned();
    for (at, leave) in ["template-back", "tab-0", "button-Library"]
        .into_iter()
        .enumerate()
    {
        for field in ["item-name", "details-purpose"] {
            if !present(vcx, "template-editor") {
                pick(vcx, "button-Masses");
                pick(vcx, "tab-3");
                open_editor(vcx);
            }
            let typed = format!("{field} {at}");
            pick(vcx, format!("outline-item-{name}").leak());
            type_over(vcx, field, &typed);
            click(vcx, leave);
            wait(vcx, |cx| {
                cx.update(|window, _| window.refresh());
                !present(cx, "template-editor")
            });
            settle(vcx);
            if field == "item-name" {
                name = typed.clone();
                assert_eq!(item(&shell, &name, vcx).title(), typed, "{leave}");
            } else {
                assert_eq!(purpose(&shell, vcx), Some(typed), "{leave}");
            }
        }
    }
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn typing_in_either_pane_is_written_when_ordo_closes(cx: &mut TestAppContext) {
    for field in ["item-name", "details-purpose"] {
        let tag = format!("pane-quit-{field}");
        let (dir, slot, shell, vcx) = parish_editor(cx, &tag, vec![draft("Misa", "Cebuano")]);
        pick(vcx, "outline-item-Silence");
        type_over(vcx, field, "Last");
        shell.update_in(vcx, |shell, window, cx| shell.allow_close(window, cx));
        wait(vcx, |cx| {
            cx.update(|window, _| window.refresh());
            present(cx, "button-Quit")
        });
        settle(vcx);
        click(vcx, "button-Quit");
        wait(vcx, |cx| {
            let read = slot.with(|storage| storage.mass_templates()).expect("open");
            let list = cx.foreground_executor().block_test(read).expect("read");
            let template = &list.templates[0].template;
            let sections = template.sections().sections().iter();
            let mut items = sections.flat_map(|section| section.items());
            items.any(|item| item.title() == "Last")
                || template.details().purpose.as_deref() == Some("Last")
        });
        close(vcx, &slot, &dir);
    }
}

#[gpui::test]
fn a_failed_save_of_a_pane_field_is_kept_and_leaving_asks(cx: &mut TestAppContext) {
    let fake = Fake::with(vec![draft("Misa", "Cebuano")]);
    let (shell, vcx) = over(cx, fake.clone());
    open_editor(vcx);
    fake.fail_writes.set(true);
    type_over(vcx, "details-purpose", "Kept");
    blur(vcx);
    vcx.executor().advance_clock(Duration::from_millis(1100));
    settle(vcx);
    assert!(present(vcx, "template-save-state-Couldn't save"));
    click(vcx, "template-back");
    settle(vcx);
    assert_eq!(dialog(&shell, vcx).as_deref(), Some(SAVE_GUARD_TITLE));
    fake.fail_writes.set(false);
    click(vcx, "button-Retry save");
    wait(vcx, |cx| {
        cx.update(|window, _| window.refresh());
        !present(cx, "template-editor")
    });
    settle(vcx);
    assert_eq!(purpose(&shell, vcx).as_deref(), Some("Kept"));
}

#[gpui::test]
fn escape_in_the_outline_slideover_closes_an_open_popup_and_nothing_else(cx: &mut TestAppContext) {
    let (dir, slot, _, vcx) = editor_on_desk(cx, "desk-esc", "ctrl-= ctrl-= ctrl-= ctrl-=");
    press(vcx, "enter");
    settle(vcx);
    pick(vcx, "button-Actions for Before Mass");
    assert!(present(vcx, "choice-0"));
    press(vcx, "escape");
    settle(vcx);
    assert!(!present(vcx, "choice-0"));
    assert!(present(vcx, "outline"), "the slideover stays");
    // The keyboard is back on the menu's button.
    press(vcx, "enter");
    settle(vcx);
    assert!(present(vcx, "choice-0"));
    press(vcx, "escape");
    settle(vcx);

    // **Add** scrolls to its place, so it comes after the first row's menu.
    pick(vcx, "button-Add");
    assert!(present(vcx, "choice-0"));
    press(vcx, "escape");
    settle(vcx);
    assert!(!present(vcx, "choice-0"));
    assert!(present(vcx, "outline"), "the slideover stays");
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn ctrl_z_still_works_after_a_fallback_and_a_closed_check(cx: &mut TestAppContext) {
    let drafts = vec![draft("Other", "Cebuano"), draft("Misa", "Cebuano")];
    let (dir, slot, shell, vcx) = parish_editor(cx, "pane-focus", drafts);
    let sunday = |shell: &Entity<ShellView>, cx: &mut VisualTestContext| {
        content(shell, cx)
            .details()
            .days
            .contains(&LiturgicalDay::Sunday)
    };

    pick(vcx, "details-day-Sunday");
    wait_saved(vcx);
    pick(vcx, "details-use-fallback");
    wait_toast(
        &shell,
        "Misa is the Cebuano fallback. Other no longer is.",
        vcx,
    );
    press(vcx, "ctrl-z");
    wait_saved(vcx);
    assert!(!sunday(&shell, vcx), "after the fallback");

    pick(vcx, "details-day-Sunday");
    wait_saved(vcx);
    pick(vcx, "details-check-select");
    pick(vcx, "choice-2");
    pick(vcx, "button-Close check");
    press(vcx, "ctrl-z");
    wait_saved(vcx);
    assert!(!sunday(&shell, vcx), "after closing the check");
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_toasts_undo_with_the_outline_hidden_leaves_the_keyboard_on_its_button(
    cx: &mut TestAppContext,
) {
    let (dir, slot, shell, vcx) = editor_on_desk(cx, "desk-undo", "ctrl-= ctrl-= ctrl-= ctrl-=");
    vcx.simulate_resize(size(px(1366.0), px(1600.0)));
    settle(vcx);
    pick(vcx, "template-open-Outline");
    pick(vcx, "outline-item-Gospel");
    pick(vcx, "item-need-Required");
    wait_saved(vcx);
    // Picking an item would close the slideover, so it goes from its menu.
    pick(vcx, "template-open-Outline");
    pick(vcx, "button-Actions for Silence");
    pick(vcx, "choice-3");
    wait_saved(vcx);
    press(vcx, "escape");
    settle(vcx);
    pick(vcx, "button-Undo");
    wait_saved(vcx);
    assert_eq!(item(&shell, "Silence", vcx).title(), "Silence");
    press(vcx, "ctrl-z");
    wait_saved(vcx);
    assert_eq!(
        *item(&shell, "Gospel", vcx).requirement(),
        rule(RuleMode::IncludeOnlyOn, &[LiturgicalDay::Sunday], &[])
    );
    press(vcx, "enter");
    settle(vcx);
    assert!(present(vcx, "outline"), "the keyboard is on Outline");
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn ctrl_z_works_as_soon_as_a_slideover_opens(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = editor_on_desk(cx, "desk-at-once", "ctrl-= ctrl-=");
    for open in ["template-open-Template details", "template-open-Outline"] {
        pick(vcx, "outline-item-Entrance Song");
        if open == "template-open-Outline" {
            press(vcx, "ctrl-= ctrl-=");
            settle(vcx);
        }
        pick(vcx, "item-need-Optional");
        wait_saved(vcx);
        pick(vcx, open);
        press(vcx, "ctrl-z");
        wait_saved(vcx);
        assert_eq!(
            *item(&shell, "Entrance Song", vcx).requirement(),
            Requirement::Required,
            "{open}"
        );
        press(vcx, "escape");
        settle(vcx);
    }
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn reopening_a_slideover_at_once_draws_its_pane_once(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = editor_on_desk(cx, "desk-reopen", "ctrl-= ctrl-=");
    pick(vcx, "template-open-Template details");
    // Closed and opened again while the first surface is still leaving.
    press(vcx, "escape");
    press(vcx, "enter");
    let editor = library(&shell, vcx).read_with(vcx, |library, _| library.editor.clone());
    let editor = editor.expect("open");
    let draws = |cx: &mut VisualTestContext| editor.read_with(cx, |editor, _| editor.side_draws());
    let before = draws(vcx);
    vcx.update(|window, _| window.refresh());
    vcx.run_until_parked();
    assert_eq!(draws(vcx) - before, 1);
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn typing_in_one_item_is_not_written_to_the_next_one_selected(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish_editor(cx, "pane-two", vec![draft("Misa", "Cebuano")]);
    let gospel = item(&shell, "Gospel", vcx);
    pick(vcx, "outline-item-Entrance Song");
    type_over(vcx, "item-name", "Opening");
    pick(vcx, "outline-item-Gospel");
    wait_saved(vcx);
    assert_eq!(item(&shell, "Opening", vcx).title(), "Opening");
    assert_eq!(item(&shell, "Gospel", vcx), gospel);
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn typing_survives_a_resize_across_each_layout(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish_editor(cx, "pane-resize", vec![draft("Misa", "Cebuano")]);
    let resize = |cx: &mut VisualTestContext, width: f32| {
        cx.simulate_resize(size(px(width), px(1400.0)));
        settle(cx);
        (
            present(cx, "template-open-Outline"),
            present(cx, "template-open-Template details"),
        )
    };
    type_over(vcx, "details-purpose", "Three");
    assert_eq!(resize(vcx, 1000.0), (false, true), "two panes");
    wait_saved(vcx);
    assert_eq!(purpose(&shell, vcx).as_deref(), Some("Three"));

    pick(vcx, "outline-item-Silence");
    type_over(vcx, "item-name", "Quiet");
    assert_eq!(resize(vcx, 700.0), (true, true), "one pane");
    // The field is still there and still takes typing.
    vcx.simulate_input(" time");
    assert_eq!(resize(vcx, 1920.0), (false, false), "three panes");
    wait_saved(vcx);
    assert_eq!(item(&shell, "Quiet time", vcx).title(), "Quiet time");
    assert_eq!(purpose(&shell, vcx).as_deref(), Some("Three"));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn conditional_brings_back_the_rule_built_earlier_in_the_visit(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish_editor(cx, "pane-rebuild", vec![draft("Misa", "Cebuano")]);
    pick(vcx, "outline-item-Gospel");
    for chip in [
        "item-need-Conditional",
        "rule-season-Advent",
        "item-need-Required",
        "item-need-Conditional",
    ] {
        pick(vcx, chip);
        wait_saved(vcx);
    }
    assert_eq!(
        *item(&shell, "Gospel", vcx).requirement(),
        rule(
            RuleMode::IncludeOnlyOn,
            &[LiturgicalDay::Sunday],
            &[Season::Advent]
        )
    );
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_choice_refused_after_a_failed_save_says_to_retry_first(cx: &mut TestAppContext) {
    let fake = Fake::with(vec![draft("Misa", "Cebuano")]);
    let (shell, vcx) = over(cx, fake.clone());
    open_editor(vcx);
    fake.fail_writes.set(true);
    type_over(vcx, "details-purpose", "Kept");
    blur(vcx);
    vcx.executor().advance_clock(Duration::from_millis(1100));
    settle(vcx);
    pick(vcx, "details-day-Sunday");
    let told = toasts(&shell, vcx);
    let why = "Retry the save before changing anything else.";
    assert!(told.iter().any(|toast| toast == why), "{told:?}");
}

#[gpui::test]
fn the_fallback_toast_uses_the_name_just_typed(cx: &mut TestAppContext) {
    let drafts = vec![draft("Other", "Cebuano"), draft("Misa", "Cebuano")];
    let (dir, slot, shell, vcx) = parish_editor(cx, "pane-renamed", drafts);
    type_over(vcx, "details-name", "Renamed");
    pick(vcx, "details-use-fallback");
    wait_toast(
        &shell,
        "Renamed is the Cebuano fallback. Other no longer is.",
        vcx,
    );
    wait_saved(vcx);
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn each_chooser_shows_its_value_alone_under_its_label(cx: &mut TestAppContext) {
    let (dir, slot, _, vcx) = parish_editor(cx, "pane-values", vec![draft("Misa", "Cebuano")]);
    pick(vcx, "outline-item-Entrance Song");
    assert!(present(vcx, "button-Entrance"));
    pick(vcx, "outline-item-Gospel");
    assert!(present(vcx, "button-Gospel"));
    pick(vcx, "details-check-select");
    pick(vcx, "choice-3");
    assert!(present(
        vcx,
        "button-Ikatulong Domingo sa Kwaresma \u{b7} Sun 28 Feb"
    ));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn the_editor_says_at_every_width_which_plans_a_change_reaches(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish_editor(cx, "pane-banner", vec![draft("Misa", "Cebuano")]);
    for width in [1920.0, 1000.0, 700.0] {
        vcx.simulate_resize(size(px(width), px(1400.0)));
        settle(vcx);
        assert!(present(vcx, "template-applies"), "{width}");
    }
    // A conflict is said beside it, not instead of it.
    vcx.simulate_resize(size(px(1920.0), px(1400.0)));
    settle(vcx);
    let held = content(&shell, vcx);
    let mut newer = MassTemplateContent::from(&held);
    newer.details.purpose = Some("Changed elsewhere".to_owned());
    let write = slot
        .with(|storage| {
            let session = HistorySessionId::from_entity(fresh_entity());
            storage.save_mass_template(held.id(), newer, session, held.revision())
        })
        .expect("open");
    vcx.foreground_executor().block_test(write).expect("saved");
    pick(vcx, "details-day-Sunday");
    wait(vcx, |cx| {
        cx.update(|window, _| window.refresh());
        present(cx, "template-conflict")
    });
    settle(vcx);
    assert!(present(vcx, "template-applies"));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_hold_is_said_to_be_black_until_the_operator_moves_on(cx: &mut TestAppContext) {
    let (dir, slot, _, vcx) = parish_editor(cx, "pane-hold", vec![draft("Misa", "Cebuano")]);
    pick(vcx, "outline-item-Silence");
    assert!(present(
        vcx,
        "item-hold-Program is black until the operator moves on. Nothing is projected."
    ));
    close(vcx, &slot, &dir);
}

fn interface_scale(shell: &Entity<ShellView>, cx: &mut VisualTestContext) -> InterfaceScale {
    shell.read_with(cx, |shell, _| shell.environment().preferences().scale)
}

#[gpui::test]
fn a_pane_button_that_goes_as_the_window_widens_hands_the_keyboard_to_its_pane(
    cx: &mut TestAppContext,
) {
    let (dir, slot, shell, vcx) = editor_on_desk(cx, "desk-widen", "");
    let editor = library(&shell, vcx).read_with(vcx, |library, _| library.editor.clone());
    let editor = editor.expect("open");
    for (width, open, pane) in [
        (1000.0, "template-open-Template details", 1),
        (700.0, "template-open-Outline", 0),
    ] {
        vcx.simulate_resize(size(px(width), px(1400.0)));
        settle(vcx);
        // Opened and closed again, which leaves the keyboard on the button.
        pick(vcx, open);
        press(vcx, "escape");
        settle(vcx);
        vcx.simulate_resize(size(px(1920.0), px(1400.0)));
        settle(vcx);
        assert!(!present(vcx, open));
        let held = vcx.update(|window, cx| editor.read(cx).panes_focused(window));
        assert!(held[pane], "{open}: {held:?}");
        press(vcx, "ctrl-=");
        settle(vcx);
        assert_eq!(
            interface_scale(&shell, vcx),
            InterfaceScale::Percent125,
            "{open}"
        );
        press(vcx, "ctrl-0");
        settle(vcx);
    }
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn the_shells_keys_outlive_the_control_that_had_the_keyboard(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish_editor(cx, "pane-gone", vec![draft("Misa", "Cebuano")]);
    pick(vcx, "outline-section-After Mass");
    pick(vcx, "button-Add");
    pick(vcx, "choice-1");
    wait_saved(vcx);
    press(vcx, "enter");
    wait_saved(vcx);
    pick(vcx, "item-need-Optional");
    wait_saved(vcx);
    // The second step back takes the item, and the chip with it.
    press(vcx, "ctrl-z");
    wait_saved(vcx);
    press(vcx, "ctrl-z");
    wait_saved(vcx);
    assert!(present(vcx, "item-none"));
    press(vcx, "ctrl-=");
    settle(vcx);
    assert_eq!(interface_scale(&shell, vcx), InterfaceScale::Percent125);
    close(vcx, &slot, &dir);
}

/// The region that holds the keyboard.
#[track_caller]
fn assert_region(shell: &Entity<ShellView>, expected: &str, cx: &mut VisualTestContext) {
    let held = cx.update(|window, cx| shell.read(cx).focused_region(window, cx));
    assert_eq!(
        held.as_deref(),
        Some(expected),
        "the region with the keyboard"
    );
}

/// A window, its text size, and whether the outline and the details have a
/// place in it: both target sizes, and a very narrow one.
const LAYOUTS: [(f32, f32, &str, bool, bool); 6] = [
    (1366.0, 768.0, "", true, true),
    (1366.0, 768.0, "ctrl-= ctrl-= ctrl-= ctrl-=", false, false),
    (1920.0, 1080.0, "", true, true),
    (1920.0, 1080.0, "ctrl-= ctrl-=", true, true),
    (1920.0, 1080.0, "ctrl-= ctrl-= ctrl-= ctrl-=", true, false),
    (640.0, 768.0, "", false, false),
];

#[gpui::test]
fn f6_goes_through_the_panes_that_are_on_screen_at_each_layout(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "pane-regions", vec![conditional()]);
    open_editor(vcx);
    for (width, height, zoom, outline, details) in LAYOUTS {
        vcx.simulate_resize(size(px(width), px(height)));
        press(vcx, "ctrl-0");
        press(vcx, zoom);
        settle(vcx);
        let shown = (
            !present(vcx, "template-open-Outline"),
            !present(vcx, "template-open-Template details"),
        );
        assert_eq!(shown, (outline, details), "at {width} and \"{zoom}\"");
        let mut order = vec![
            "Editor actions",
            "Main editor",
            "Global navigation",
            "Workspace actions",
        ];
        if details {
            order.insert(2, "Inspector");
        }
        if outline {
            order.insert(1, "Primary list");
        }
        // From a field of the middle pane, which every layout has.
        if outline {
            pick(vcx, "outline-item-Gospel");
        }
        pick(vcx, "item-name");
        assert_region(&shell, "Main editor", vcx);
        let start = order.iter().position(|name| *name == "Main editor");
        let start = start.expect("the middle pane");
        for step in 1..=order.len() {
            press(vcx, "f6");
            settle(vcx);
            assert_region(&shell, order[(start + step) % order.len()], vcx);
        }
        for step in 1..=order.len() {
            press(vcx, "shift-f6");
            settle(vcx);
            let at = (start + order.len() - step) % order.len();
            assert_region(&shell, order[at], vcx);
        }
    }
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn each_slideover_comes_from_its_own_side_and_a_press_outside_returns_to_its_button(
    cx: &mut TestAppContext,
) {
    let (dir, slot, _, vcx) = parish(cx, "pane-sides", vec![conditional()]);
    open_editor(vcx);
    vcx.simulate_resize(size(px(1366.0), px(768.0)));
    for (width, height, zoom, outline, details) in LAYOUTS {
        if outline && details {
            continue;
        }
        vcx.simulate_resize(size(px(width), px(height)));
        press(vcx, "ctrl-0");
        press(vcx, zoom);
        settle(vcx);
        for (open, body, from_left, fixed) in [
            ("template-open-Outline", "overlay-Outline", true, outline),
            (
                "template-open-Template details",
                "overlay-Template details",
                false,
                details,
            ),
        ] {
            if fixed {
                continue;
            }
            pick(vcx, open);
            let pane = vcx.debug_bounds(body).expect("open");
            let (before, after) = (pane.left(), px(width) - pane.right());
            assert_eq!(before < after, from_left, "{body}: {pane:?}");
            let outside = match from_left {
                true => px(width) - px(5.0),
                false => px(5.0),
            };
            vcx.simulate_click(
                gpui::point(outside, px(height / 2.0)),
                gpui::Modifiers::default(),
            );
            settle(vcx);
            assert!(!present(vcx, body), "{body} stays");
            // The keyboard is back on the button that opened it.
            press(vcx, "enter");
            settle(vcx);
            assert!(present(vcx, body), "{body} did not come back");
            press(vcx, "escape");
            settle(vcx);
        }
    }
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn picking_an_item_in_the_outline_slideover_puts_the_keyboard_on_the_item(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = editor_on_desk(cx, "desk-pick", "ctrl-= ctrl-= ctrl-= ctrl-=");
    pick(vcx, "template-open-Outline");
    pick(vcx, "outline-section-Before Mass");
    assert!(present(vcx, "outline"), "a section keeps it open");
    // By the keyboard: down to the first item, then Enter.
    press(vcx, "down");
    settle(vcx);
    // **Delete** removes the row's item and picks nothing.
    press(vcx, "delete");
    wait_saved(vcx);
    assert!(!present(vcx, "outline-item-Entrance Song"));
    assert!(present(vcx, "outline"), "removing keeps it open");
    press(vcx, "ctrl-z");
    wait_saved(vcx);
    // Up to the section, down to the item again, then **Enter**.
    settle(vcx);
    press(vcx, "home");
    settle(vcx);
    press(vcx, "down");
    settle(vcx);
    press(vcx, "enter");
    settle(vcx);
    assert!(!present(vcx, "outline"));
    assert!(present(vcx, "item-name"));
    assert_region(&shell, "Main editor", vcx);
    pick(vcx, "template-open-Outline");
    pick(vcx, "outline-item-Gospel");
    assert!(!present(vcx, "outline"));
    assert_region(&shell, "Main editor", vcx);
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_change_of_text_size_keeps_what_was_typed_and_the_keyboard(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish_editor(cx, "pane-text", vec![draft("Misa", "Cebuano")]);
    pick(vcx, "outline-item-Silence");
    type_over(vcx, "item-name", "Quiet");
    press(vcx, "ctrl-= ctrl-= ctrl-= ctrl-=");
    settle(vcx);
    assert!(present(vcx, "template-open-Template details"));
    // The field still takes typing.
    vcx.simulate_input(" time");
    press(vcx, "ctrl-0");
    settle(vcx);
    blur(vcx);
    wait_saved(vcx);
    assert_eq!(item(&shell, "Quiet time", vcx).title(), "Quiet time");
    close(vcx, &slot, &dir);
}

/// A mouse press and release at `at`, the `count`th click of a run.
fn mouse(cx: &mut VisualTestContext, at: gpui::Point<Pixels>, count: usize) {
    cx.simulate_event(gpui::MouseDownEvent {
        button: gpui::MouseButton::Left,
        position: at,
        modifiers: gpui::Modifiers::default(),
        click_count: count,
        first_mouse: false,
    });
    cx.simulate_event(gpui::MouseUpEvent {
        button: gpui::MouseButton::Left,
        position: at,
        modifiers: gpui::Modifiers::default(),
        click_count: count,
    });
    cx.run_until_parked();
}

#[gpui::test]
fn a_double_click_in_the_outline_slideover_starts_no_rename(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = editor_on_desk(cx, "desk-double", "ctrl-= ctrl-= ctrl-= ctrl-=");
    // Tall enough for the item pane's choices at this size.
    vcx.simulate_resize(size(px(1366.0), px(1600.0)));
    settle(vcx);
    pick(vcx, "template-open-Outline");
    pick(vcx, "outline-item-Entrance Song");
    pick(vcx, "item-need-Optional");
    wait_saved(vcx);
    pick(vcx, "template-open-Outline");
    let row = vcx.debug_bounds("outline-item-Gospel").expect("drawn");
    // The second click comes while the slideover is still leaving.
    mouse(vcx, row.center(), 1);
    mouse(vcx, row.center(), 2);
    settle(vcx);
    assert!(!present(vcx, "outline"));
    assert!(!present(vcx, "outline-name-field"));
    assert_region(&shell, "Main editor", vcx);
    press(vcx, "ctrl-z");
    wait_saved(vcx);
    assert_eq!(
        *item(&shell, "Entrance Song", vcx).requirement(),
        Requirement::Required
    );
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn typing_and_renaming_in_a_slideover_go_on_when_the_pane_gets_its_place(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = editor_on_desk(cx, "desk-grow", "ctrl-= ctrl-= ctrl-= ctrl-=");
    pick(vcx, "template-open-Template details");
    eprintln!(
        "DBG 1 pick(vcx, template-open-Template details); {:?} focus {:?}",
        purpose(&shell, vcx),
        vcx.update(|w, cx| w.focused(cx))
    );
    type_over(vcx, "details-purpose", "Wider");
    eprintln!(
        "DBG 2 type_over(vcx, details-purpose, Wider); {:?} focus {:?}",
        purpose(&shell, vcx),
        vcx.update(|w, cx| w.focused(cx))
    );
    vcx.simulate_resize(size(px(2400.0), px(1300.0)));
    settle(vcx);
    eprintln!(
        "DBG 3 settle(vcx); {:?} focus {:?}",
        purpose(&shell, vcx),
        vcx.update(|w, cx| w.focused(cx))
    );
    assert!(present(vcx, "template-details-pane"));
    vcx.simulate_input(" still");
    eprintln!(
        "DBG 4 vcx.simulate_input( still); {:?} focus {:?}",
        purpose(&shell, vcx),
        vcx.update(|w, cx| w.focused(cx))
    );
    // And when it is the text that gets smaller.
    vcx.simulate_resize(DESK);
    settle(vcx);
    eprintln!(
        "DBG 5 settle(vcx); {:?} focus {:?}",
        purpose(&shell, vcx),
        vcx.update(|w, cx| w.focused(cx))
    );
    pick(vcx, "template-open-Outline");
    eprintln!(
        "DBG 6 pick(vcx, template-open-Outline); {:?} focus {:?}",
        purpose(&shell, vcx),
        vcx.update(|w, cx| w.focused(cx))
    );
    pick(vcx, "outline-section-Before Mass");
    eprintln!(
        "DBG 7 pick(vcx, outline-section-Before Mass); {:?} focus {:?}",
        purpose(&shell, vcx),
        vcx.update(|w, cx| w.focused(cx))
    );
    press(vcx, "f2");
    eprintln!(
        "DBG 8 press(vcx, f2); {:?} focus {:?}",
        purpose(&shell, vcx),
        vcx.update(|w, cx| w.focused(cx))
    );
    settle(vcx);
    eprintln!(
        "DBG 9 settle(vcx); {:?} focus {:?}",
        purpose(&shell, vcx),
        vcx.update(|w, cx| w.focused(cx))
    );
    vcx.simulate_input("Prelude");
    eprintln!(
        "DBG 10 vcx.simulate_input(Prelude); {:?} focus {:?}",
        purpose(&shell, vcx),
        vcx.update(|w, cx| w.focused(cx))
    );
    press(vcx, "ctrl-0");
    eprintln!(
        "DBG 11 press(vcx, ctrl-0); {:?} focus {:?}",
        purpose(&shell, vcx),
        vcx.update(|w, cx| w.focused(cx))
    );
    settle(vcx);
    eprintln!(
        "DBG 12 settle(vcx); {:?} focus {:?}",
        purpose(&shell, vcx),
        vcx.update(|w, cx| w.focused(cx))
    );
    assert!(!present(vcx, "template-open-Outline"));
    vcx.simulate_input(" rites");
    eprintln!(
        "DBG 13 vcx.simulate_input( rites); {:?} focus {:?}",
        purpose(&shell, vcx),
        vcx.update(|w, cx| w.focused(cx))
    );
    press(vcx, "enter");
    eprintln!(
        "DBG 14 press(vcx, enter); {:?} focus {:?}",
        purpose(&shell, vcx),
        vcx.update(|w, cx| w.focused(cx))
    );
    wait_saved(vcx);
    assert_eq!(purpose(&shell, vcx).as_deref(), Some("Wider still"));
    let template = content(&shell, vcx);
    let first = template.sections().sections()[0].label().to_owned();
    assert_eq!(first, "Prelude rites");
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_resize_under_a_dialog_leaves_the_keyboard_on_it(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = editor_on_desk(cx, "desk-over", "ctrl-= ctrl-= ctrl-= ctrl-=");
    pick(vcx, "template-open-Template details");
    eprintln!(
        "DBG2 1 pick(vcx, template-open-Template details); {:?} quit {}",
        vcx.update(|w, cx| w.focused(cx)),
        present(vcx, "button-Quit")
    );
    type_over(vcx, "details-purpose", "Under");
    eprintln!(
        "DBG2 2 type_over(vcx, details-purpose, Under); {:?} quit {}",
        vcx.update(|w, cx| w.focused(cx)),
        present(vcx, "button-Quit")
    );
    shell.update_in(vcx, |shell, window, cx| shell.allow_close(window, cx));
    wait(vcx, |cx| {
        cx.update(|window, _| window.refresh());
        present(cx, "button-Quit")
    });
    settle(vcx);
    eprintln!(
        "DBG2 3 settle(vcx); {:?} quit {}",
        vcx.update(|w, cx| w.focused(cx)),
        present(vcx, "button-Quit")
    );
    vcx.simulate_resize(size(px(2400.0), px(1300.0)));
    eprintln!(
        "DBG2 4 vcx.simulate_resize(size(px(2400.0), px(1300.0))); {:?} quit {}",
        vcx.update(|w, cx| w.focused(cx)),
        present(vcx, "button-Quit")
    );
    settle(vcx);
    eprintln!(
        "DBG2 5 settle(vcx); {:?} quit {}",
        vcx.update(|w, cx| w.focused(cx)),
        present(vcx, "button-Quit")
    );
    assert!(present(vcx, "button-Quit"));
    // Escape reaches the dialog, and the field has the keyboard again.
    press(vcx, "escape");
    eprintln!(
        "DBG2 6 press(vcx, escape); {:?} quit {}",
        vcx.update(|w, cx| w.focused(cx)),
        present(vcx, "button-Quit")
    );
    settle(vcx);
    eprintln!(
        "DBG2 7 settle(vcx); {:?} quit {}",
        vcx.update(|w, cx| w.focused(cx)),
        present(vcx, "button-Quit")
    );
    assert!(!present(vcx, "button-Quit"));
    vcx.simulate_input(" it");
    eprintln!(
        "DBG2 8 vcx.simulate_input( it); {:?} quit {}",
        vcx.update(|w, cx| w.focused(cx)),
        present(vcx, "button-Quit")
    );
    pick(vcx, "outline-section-Before Mass");
    eprintln!(
        "DBG2 9 pick(vcx, outline-section-Before Mass); {:?} quit {}",
        vcx.update(|w, cx| w.focused(cx)),
        present(vcx, "button-Quit")
    );
    wait_saved(vcx);
    assert_eq!(purpose(&shell, vcx).as_deref(), Some("Under it"));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_resize_with_a_rows_menu_open_leaves_the_keys_working(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = editor_on_desk(cx, "desk-menu", "ctrl-= ctrl-= ctrl-= ctrl-=");
    pick(vcx, "template-open-Outline");
    pick(vcx, "button-Actions for Before Mass");
    vcx.simulate_resize(size(px(2400.0), px(1300.0)));
    settle(vcx);
    press(vcx, "escape");
    settle(vcx);
    press(vcx, "ctrl-0");
    settle(vcx);
    assert_eq!(interface_scale(&shell, vcx), InterfaceScale::Percent100);
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn the_details_keep_their_scroll_while_they_have_no_place(cx: &mut TestAppContext) {
    let (dir, slot, _, vcx) = editor_on_desk(cx, "desk-scroll", "");
    pick(vcx, "details-name");
    let chooser = |cx: &mut VisualTestContext| {
        let chooser = cx.debug_bounds("details-check-select").expect("drawn");
        chooser.top()
    };
    for _ in 0..20 {
        if chooser(vcx) >= DESK.height {
            press(vcx, "tab");
            settle(vcx);
        }
    }
    let scrolled = chooser(vcx);
    assert!(
        scrolled < DESK.height,
        "the keyboard never reached the check"
    );
    vcx.simulate_resize(size(px(1000.0), DESK.height));
    settle(vcx);
    assert!(present(vcx, "template-open-Template details"));
    vcx.simulate_resize(DESK);
    settle(vcx);
    assert_eq!(chooser(vcx), scrolled);
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn the_presenter_opens_and_closes_over_a_slideover(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = editor_on_desk(cx, "desk-present", "ctrl-= ctrl-= ctrl-= ctrl-=");
    pick(vcx, "template-open-Template details");
    let presenting = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, _| shell.presenter_mode().is_presenter())
    };
    vcx.dispatch_action(crate::shell::EnterPresenter);
    wait(vcx, presenting);
    settle(vcx);
    assert!(!present(vcx, "details-name"), "not over the Presenter");
    vcx.dispatch_action(crate::shell::LeavePresenter);
    wait(vcx, |cx| !presenting(cx));
    settle(vcx);
    assert!(present(vcx, "details-name"), "it is as it was left");
    press(vcx, "escape");
    settle(vcx);
    assert!(!present(vcx, "details-name"));
    close(vcx, &slot, &dir);
}
