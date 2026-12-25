//! A template's History, restoring a version, and the task's end to end run
//! over a real parish store.

use domain::{
    civil::{CivilDate, CivilTime},
    identity::{CelebrationId, MassPlanId},
    mass_planning::{
        CelebrationDetails, ConditionalRule, ItemContent, MassPlans, NewChoir, NewPlan, NewText,
        ParishDefaults, RuleMode, Schedule,
    },
};
use gpui::{Pixels, Size};
use storage::MassPlanContent;

use super::*;

const SONG_SLOT: usize = 0;
const READING_SLOT: usize = 1;
const HOLD: usize = 2;
/// The row of **History** in an active and in an archived row's menu.
const HISTORY: usize = 4;
const ARCHIVED_HISTORY: usize = 3;

fn pick(cx: &mut VisualTestContext, selector: &'static str) {
    click(cx, selector);
    settle(cx);
}

fn add(cx: &mut VisualTestContext, kind: usize, name: &str) {
    click(cx, "button-Add");
    click(cx, format!("choice-{kind}").leak());
    settle(cx);
    cx.simulate_input(name);
    settle(cx);
    press(cx, "enter");
    wait_saved(cx);
}

fn wait_saved(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(1100));
    wait(cx, |cx| {
        cx.update(|window, _| window.refresh());
        present(cx, "template-save-state-Saved")
    });
    settle(cx);
}

fn history_of(
    cx: &mut VisualTestContext,
    slot: &StorageSlot,
    id: MassTemplateId,
) -> Vec<MassTemplateHistoryEntry> {
    let read = slot
        .with(|storage| storage.mass_template_history(id))
        .expect("open");
    cx.foreground_executor().block_test(read).expect("history")
}

/// Saves a change behind the page's back.
fn save(
    cx: &mut VisualTestContext,
    slot: &StorageSlot,
    id: MassTemplateId,
    change: impl FnOnce(&mut MassTemplateContent),
) {
    let read = slot
        .with(|storage| storage.mass_template(id))
        .expect("open");
    let record = cx.foreground_executor().block_test(read).expect("read");
    let mut content = MassTemplateContent::from(&record.template);
    change(&mut content);
    let session = HistorySessionId::from_entity(fresh_entity());
    let expected = record.template.revision();
    let written = slot
        .with(|storage| storage.save_mass_template(id, content, session, expected))
        .expect("open");
    cx.foreground_executor().block_test(written).expect("saved");
}

fn wait_history(cx: &mut VisualTestContext, slot: &StorageSlot, id: MassTemplateId, len: usize) {
    wait(cx, |cx| history_of(cx, slot, id).len() == len);
    settle(cx);
}

fn wait_shown(cx: &mut VisualTestContext, selector: &'static str) {
    wait(cx, |cx| {
        cx.update(|window, _| window.refresh());
        present(cx, selector)
    });
    settle(cx);
}

/// Opens the comparison of the creation revision, which is in the second row.
fn compare_creation(cx: &mut VisualTestContext) {
    wait_shown(cx, "history-session-1");
    pick(cx, "history-session-1");
    pick(cx, "history-revision-1-0");
    wait_shown(cx, "template-change-0");
}

fn restore_it(cx: &mut VisualTestContext) {
    pick(cx, "button-Restore this version");
    assert!(present(cx, "two-stage-message"));
    pick(cx, "button-Restore entire template");
}

#[gpui::test]
fn history_lists_edits_compares_them_and_restores_a_version_with_undo(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "history-restore", vec![draft("Misa", "Cebuano")]);
    let id = stored(&shell, "Misa", vcx).id();
    save(vcx, &slot, id, |content| {
        content.details.purpose = Some("Sundays".to_owned());
    });
    let edited = stored_content(vcx, &slot, id);
    let library = library(&shell, vcx);
    library.update(vcx, |library, cx| {
        library.store().update(cx, |store, cx| store.reload(cx));
    });
    settle(vcx);
    choose(vcx, "Misa", HISTORY);
    assert_eq!(dialog(&shell, vcx).as_deref(), Some("History"));
    compare_creation(vcx);
    assert_eq!(dialog(&shell, vcx).as_deref(), Some("Compare version"));
    restore_it(vcx);
    wait_history(vcx, &slot, id, 3);
    assert_eq!(dialog(&shell, vcx), None, "both surfaces closed");
    assert_eq!(stored_content(vcx, &slot, id).details.purpose, None);
    wait_shown(vcx, "button-Undo");
    pick(vcx, "button-Undo");
    wait_history(vcx, &slot, id, 4);
    assert_eq!(stored_content(vcx, &slot, id), edited);
    close(vcx, &slot, &dir);
}

fn stored_content(
    cx: &mut VisualTestContext,
    slot: &StorageSlot,
    id: MassTemplateId,
) -> MassTemplateContent {
    let read = slot
        .with(|storage| storage.mass_template(id))
        .expect("open");
    let record = cx.foreground_executor().block_test(read).expect("read");
    MassTemplateContent::from(&record.template)
}

#[gpui::test]
fn restoring_from_the_editor_shows_the_version_and_ctrl_z_leaves_it(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "history-editor", vec![draft("Misa", "Cebuano")]);
    vcx.simulate_resize(size(px(1920.0), px(1400.0)));
    let id = stored(&shell, "Misa", vcx).id();
    pick(vcx, "template-edit-Misa");
    add(vcx, HOLD, "Quiet");
    let saved = history_of(vcx, &slot, id).len();
    pick(vcx, "template-history");
    wait_shown(vcx, "history-list");
    compare_creation(vcx);
    restore_it(vcx);
    wait_history(vcx, &slot, id, saved + 1);
    wait(vcx, |cx| {
        cx.update(|window, _| window.refresh());
        !present(cx, "outline-item-Quiet")
    });
    assert!(present(vcx, "template-editor"));
    press(vcx, "ctrl-z");
    settle(vcx);
    vcx.executor().advance_clock(Duration::from_millis(1100));
    settle(vcx);
    assert_eq!(history_of(vcx, &slot, id).len(), saved + 1);
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn history_from_the_editor_saves_pending_text_first(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "history-pending", vec![draft("Misa", "Cebuano")]);
    vcx.simulate_resize(size(px(1920.0), px(1400.0)));
    let id = stored(&shell, "Misa", vcx).id();
    pick(vcx, "template-edit-Misa");
    click(vcx, "outline-item-Silence");
    press(vcx, "f2");
    vcx.simulate_input("Quiet");
    vcx.run_until_parked();
    click(vcx, "template-history");
    wait_shown(vcx, "history-session-1");
    assert_eq!(dialog(&shell, vcx).as_deref(), Some("History"));
    assert_eq!(history_of(vcx, &slot, id).len(), 2);
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn an_archived_template_has_history_but_offers_no_restore(cx: &mut TestAppContext) {
    let drafts = vec![draft("Misa", "Cebuano"), draft("Other", "Cebuano")];
    let (dir, slot, shell, vcx) = parish(cx, "history-archived", drafts);
    let id = stored(&shell, "Other", vcx).id();
    save(vcx, &slot, id, |content| {
        content.details.purpose = Some("Sundays".to_owned());
    });
    let archive = slot
        .with(|storage| storage.archive_mass_template(id))
        .expect("open");
    vcx.foreground_executor()
        .block_test(archive)
        .expect("archived");
    let library = library(&shell, vcx);
    library.update(vcx, |library, cx| {
        library.store().update(cx, |store, cx| store.reload(cx));
    });
    settle(vcx);
    pick(vcx, "templates-show-archived");
    choose(vcx, "Other", ARCHIVED_HISTORY);
    compare_creation(vcx);
    assert!(!present(vcx, "button-Restore this version"));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_change_that_arrived_meanwhile_is_refused_and_nothing_is_written(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "history-stale", vec![draft("Misa", "Cebuano")]);
    let id = stored(&shell, "Misa", vcx).id();
    save(vcx, &slot, id, |content| {
        content.details.purpose = Some("Sundays".to_owned());
    });
    choose(vcx, "Misa", HISTORY);
    compare_creation(vcx);
    save(vcx, &slot, id, |content| {
        content.details.purpose = Some("Feasts".to_owned());
    });
    restore_it(vcx);
    wait_shown(vcx, "two-stage-refusal");
    assert_eq!(history_of(vcx, &slot, id).len(), 3);
    assert_eq!(dialog(&shell, vcx).as_deref(), Some("Compare version"));
    assert!(toasts(&shell, vcx).is_empty());
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_name_another_template_took_is_refused(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "history-name", vec![draft("Misa", "Cebuano")]);
    let id = stored(&shell, "Misa", vcx).id();
    save(vcx, &slot, id, |content| content.name = "Vigil".to_owned());
    seed_over(vcx, &slot, draft("Misa", "Cebuano"));
    let library = library(&shell, vcx);
    library.update(vcx, |library, cx| {
        library.store().update(cx, |store, cx| store.reload(cx));
    });
    wait_shown(vcx, "button-More actions for Vigil");
    settle(vcx);
    choose(vcx, "Vigil", HISTORY);
    compare_creation(vcx);
    restore_it(vcx);
    wait_shown(vcx, "two-stage-refusal");
    assert_eq!(history_of(vcx, &slot, id).len(), 2);
    close(vcx, &slot, &dir);
}

/// [`seed`] once the page is open.
fn seed_over(cx: &mut VisualTestContext, slot: &StorageSlot, draft: MassTemplateDraft) {
    let made = slot
        .with(|storage| storage.create_mass_template(draft))
        .expect("open");
    cx.foreground_executor().block_test(made).expect("created");
}

const DESK: Size<Pixels> = Size {
    width: px(1366.0),
    height: px(768.0),
};

#[gpui::test]
fn history_works_by_keyboard_on_1366_by_768_at_200_percent(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "history-keys", vec![draft("Misa", "Cebuano")]);
    let id = stored(&shell, "Misa", vcx).id();
    save(vcx, &slot, id, |content| {
        content.details.purpose = Some("Sundays".to_owned());
    });
    vcx.simulate_resize(DESK);
    press(vcx, "ctrl-= ctrl-= ctrl-= ctrl-=");
    settle(vcx);
    for _ in 0..40 {
        if focused(&shell, Some(id), vcx) {
            break;
        }
        press(vcx, "tab");
    }
    press(vcx, "tab tab enter");
    settle(vcx);
    press(vcx, "end enter");
    wait_shown(vcx, "history-session-1");
    press(vcx, "end right down enter");
    wait_shown(vcx, "template-change-0");
    let change = vcx.debug_bounds("template-change-0").expect("drawn");
    assert!(change.left() >= px(0.0) && change.right() <= DESK.width);
    press(vcx, "escape");
    settle(vcx);
    assert_eq!(dialog(&shell, vcx).as_deref(), Some("History"));
    press(vcx, "escape");
    settle(vcx);
    assert_eq!(dialog(&shell, vcx), None);
    // Focus is back on what opened History, so the keyboard can open it again.
    press(vcx, "enter");
    settle(vcx);
    press(vcx, "end enter");
    settle(vcx);
    assert_eq!(dialog(&shell, vcx).as_deref(), Some("History"));
    close(vcx, &slot, &dir);
}

/// The shell on Masses → Templates again, over a store opened anew.
fn reopen(
    cx: &mut TestAppContext,
    store: Entity<LibraryStore>,
) -> (Entity<ShellView>, &mut VisualTestContext) {
    let (shell, cx) = cx.add_window_view(|window, cx| {
        let mut shell = ShellView::new(BUILD_IDENTITY, window, cx);
        shell.set_library_store(store, window, cx);
        shell.open(Destination::Masses, window, cx);
        window.activate_window();
        let focus = shell.focus_handle(cx);
        window.focus(&focus, cx);
        shell
    });
    cx.simulate_resize(size(px(1920.0), px(1400.0)));
    settle(cx);
    click(cx, "tab-3");
    wait_ready(&shell, cx);
    (shell, cx)
}

#[gpui::test]
fn a_sunday_template_is_kept_after_reload_and_gives_a_plan_its_own_exact_copy(
    cx: &mut TestAppContext,
) {
    let (dir, slot, shell, vcx) = parish(cx, "templates-e2e", vec![draft("Misa", "Cebuano")]);
    vcx.simulate_resize(size(px(1920.0), px(1400.0)));
    settle(vcx);
    pick(vcx, "templates-new");
    name_it(vcx, "Domingo");
    wait_toast(&shell, "Created Domingo.", vcx);
    pick(vcx, "template-edit-Domingo");
    pick(vcx, "details-day-Sunday");
    wait_saved(vcx);

    // Rename a section and move it down.
    click(vcx, "outline-section-Before Mass");
    press(vcx, "f2");
    vcx.simulate_input("Gathering");
    press(vcx, "enter");
    wait_saved(vcx);
    press(vcx, "alt-down");
    wait_saved(vcx);

    // A conditional Gloria, a Song slot and a Reading slot.
    add(vcx, SONG_SLOT, "Gloria");
    pick(vcx, "item-need-Conditional");
    pick(vcx, "rule-mode-Omit on");
    pick(vcx, "rule-season-Advent");
    pick(vcx, "rule-day-Sunday");
    wait_saved(vcx);
    add(vcx, SONG_SLOT, "Communion Song");
    add(vcx, READING_SLOT, "Gospel Reading");

    // Rename a second section and move it below the first one.
    click(vcx, "outline-section-Introductory Rites");
    press(vcx, "f2");
    vcx.simulate_input("Opening");
    press(vcx, "enter");
    wait_saved(vcx);
    press(vcx, "alt-down");
    wait_saved(vcx);

    pick(vcx, "details-use-fallback");
    wait_toast(
        &shell,
        "Domingo is the Cebuano fallback. Misa no longer is.",
        vcx,
    );
    pick(vcx, "template-back");
    wait(vcx, |cx| {
        cx.update(|window, _| window.refresh());
        !present(cx, "template-editor")
    });
    let made = stored(&shell, "Domingo", vcx);
    vcx.foreground_executor().block_test(slot.shutdown());

    let (slot, store) = open_parish(cx, &dir);
    let (shell, vcx) = reopen(cx, store);
    let template = stored(&shell, "Domingo", vcx);
    assert_eq!(template, made);
    assert!(template.is_fallback());
    assert!(template.details().days.contains(&LiturgicalDay::Sunday));
    let labels: Vec<&str> = template
        .sections()
        .sections()
        .iter()
        .map(|section| section.label())
        .collect();
    assert_eq!(labels[..2], ["Gathering", "Opening"]);
    let gathering = &template.sections().sections()[0];
    let titles: Vec<&str> = gathering.items().iter().map(TemplateItem::title).collect();
    assert_eq!(titles, ["Gloria", "Communion Song", "Gospel Reading"]);
    let omit = ConditionalRule::new(RuleMode::OmitOn, [], [Season::Advent]).expect("rule");
    assert_eq!(
        gathering.items()[0].requirement(),
        &Requirement::Conditional(omit)
    );

    // A plan made from it copies the structure and owns it.
    let date = CivilDate::parse("2026-11-08").expect("date");
    let mut details = CelebrationDetails::new(date, "Ika-32 nga Domingo");
    details.season = Some(Season::OrdinaryTime);
    details.day = Some(LiturgicalDay::Sunday);
    let created = slot
        .with(|storage| storage.create_celebration(details))
        .expect("open");
    let celebration = vcx
        .foreground_executor()
        .block_test(created)
        .expect("celebration")
        .celebration;
    let celebration_id: CelebrationId = celebration.id();
    let mut plans = MassPlans::new();
    plans
        .create_celebration(
            celebration_id,
            celebration.revision(),
            celebration.details().clone(),
        )
        .expect("celebration");
    let new = NewPlan {
        id: MassPlanId::from_entity(fresh_entity()),
        revision: RevisionId::from_entity(fresh_entity()),
        schedule: Schedule {
            date,
            time: CivilTime::parse("09:00").expect("time"),
            anticipated: false,
        },
        choir: NewChoir::Set(None),
        presider: NewText::Set(None),
        location: NewText::Set(None),
    };
    let plan = plans
        .create_from_template(
            celebration_id,
            new,
            &template,
            &ParishDefaults::default(),
            &Default::default(),
            fresh_entity,
        )
        .expect("plan");
    let content = MassPlanContent::from(plan);
    let written = slot
        .with(|storage| storage.create_mass_plan(celebration_id, content))
        .expect("open");
    let id = vcx
        .foreground_executor()
        .block_test(written)
        .expect("stored plan")
        .plan
        .id();
    // Changing the template afterwards leaves the plan alone.
    save(vcx, &slot, template.id(), |content| {
        content.name = "Domingo, changed".to_owned();
        let ids: Vec<_> = content.sections.sections()[0]
            .items()
            .iter()
            .map(TemplateItem::id)
            .collect();
        content.sections.remove_item(ids[0]).expect("removed");
    });
    let read = slot.with(|storage| storage.mass_plan(id)).expect("open");
    let plan = vcx
        .foreground_executor()
        .block_test(read)
        .expect("plan")
        .plan;

    // Nor does archiving it, or restoring an earlier version once it is back.
    let archive = slot
        .with(|storage| storage.archive_mass_template(template.id()))
        .expect("open");
    vcx.foreground_executor()
        .block_test(archive)
        .expect("archived");
    let unarchive = slot
        .with(|storage| storage.unarchive_mass_template(template.id()))
        .expect("open");
    vcx.foreground_executor()
        .block_test(unarchive)
        .expect("unarchived");
    let creation = history_of(vcx, &slot, template.id())[0].id;
    let read = slot
        .with(|storage| storage.mass_template(template.id()))
        .expect("open");
    let head = vcx
        .foreground_executor()
        .block_test(read)
        .expect("read")
        .template
        .revision();
    let restore = slot
        .with(|storage| storage.restore_mass_template_revision(creation, head))
        .expect("open");
    vcx.foreground_executor()
        .block_test(restore)
        .expect("restored");
    let read = slot.with(|storage| storage.mass_plan(id)).expect("open");
    let after = vcx
        .foreground_executor()
        .block_test(read)
        .expect("plan")
        .plan;
    assert_eq!(after, plan);

    let copies = plan.sections().sections();
    let sources = template.sections().sections();
    assert_eq!(copies.len(), sources.len());
    for (copy, source) in copies.iter().zip(sources) {
        assert_eq!(copy.label(), source.label());
        assert_ne!(copy.id(), source.id());
        assert_eq!(copy.items().len(), source.items().len());
        for (copy, source) in copy.items().iter().zip(source.items()) {
            assert_eq!(copy.title().for_operator(), source.title());
            assert_eq!(copy.requirement(), source.requirement());
            assert!(*copy.content() == ItemContent::from(source.kind()));
            assert_ne!(copy.id(), source.id());
        }
    }
    close(vcx, &slot, &dir);
}
