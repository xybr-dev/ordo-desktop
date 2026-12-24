//! The item and details panes: what they show, what they save, the check
//! against a Celebration and where they go at narrower widths.

use std::time::Duration;

use domain::{
    identity::ResponseEntryId,
    mass_planning::{ConditionalRule, MassTemplate, ReadingRole, RuleMode},
};
use gpui::{Pixels, Size};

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

fn purpose(shell: &Entity<ShellView>, cx: &mut VisualTestContext) -> Option<String> {
    content(shell, cx).details().purpose.clone()
}

#[gpui::test]
fn the_item_pane_follows_the_selection_and_says_what_to_do_without_one(cx: &mut TestAppContext) {
    let (dir, slot, _, vcx) = parish_editor(cx, "pane-follows", vec![draft("Misa", "Cebuano")]);
    assert!(present(vcx, "item-none"));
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
    assert!(present(vcx, "item-none"));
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
    assert!(present(vcx, "rule-result-3-Omitted: not Sunday"));
    pick(vcx, "rule-day-Sunday");
    settle(vcx);
    assert_eq!(*item(&shell, "Gospel", vcx).requirement(), sunday);

    pick(vcx, "rule-season-Advent");
    wait_saved(vcx);
    pick(vcx, "rule-day-Sunday");
    wait_saved(vcx);
    let advent = rule(RuleMode::IncludeOnlyOn, &[], &[Season::Advent]);
    assert_eq!(*item(&shell, "Gospel", vcx).requirement(), advent);
    assert!(present(
        vcx,
        "rule-result-5-Unresolved \u{b7} The Celebration has no season"
    ));
    pick(vcx, "rule-season-Advent");
    settle(vcx);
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
    // Only the first rows are in view at this size.
    pick(vcx, "outline-item-Entrance Song");
    // Esc ends a rename before it closes the slideover.
    press(vcx, "f2");
    settle(vcx);
    press(vcx, "escape");
    settle(vcx);
    assert!(present(vcx, "outline"));
    assert!(!present(vcx, "outline-rename"));
    press(vcx, "escape");
    settle(vcx);
    assert!(!present(vcx, "outline"));
    inside(vcx, "item-name");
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
