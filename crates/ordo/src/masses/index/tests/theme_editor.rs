//! The way from the Mass Theme chooser to the Theme Editor and back (T3.11b),
//! and the task from end to end.

use domain::themes::{Rgb, ordo_black};
use rendering::BackgroundPaint;
use ui::environment::InterfaceScale;

use super::{
    forms::{surface, typed, wait_for},
    inspector::{NEXT, inspector, theme},
    planner::{
        add_to_plan, content, lay_out, open_early, opened, revisions, save_elsewhere,
        wait_presenting, wait_quit, wait_saved,
    },
    theme_chooser::{
        APPLY_AND_CLEAR_ONE, APPLY_FEAST, BACK, REVIEW, ROW_FEAST, Themed, advent_blue,
        choose_theme, chooser, color, feast_green, on, on_top, own_theme, themed, told,
        wait_preview, wait_stored,
    },
    *,
};
use crate::{
    masses::{
        readiness::Fault,
        theme_chooser::{DISCARD_TITLE, TITLE},
    },
    shell::{SAVE_GUARD_TITLE, rail::Destination},
};

const EDIT: &str = "button-Edit selected theme";
const VIEW: &str = "button-View selected theme";
/// The header's way back to the chooser.
const RETURN: &str = "theme-editor-back";
const RED: &str = "#402020";

/// [`themed`] and a second item without a Theme of its own, **Sunod**.
fn two_that_follow(parish: &mut Parish<'_>) -> Themed {
    let shelf = themed(parish);
    let sunod = told("Sunod", None, "Magmaya");
    add_to_plan(parish, shelf.plan, vec![sunod], None);
    shelf
}

/// The name of the Theme that is open in the editor.
fn edited(page: &mut Opened<'_>) -> Option<String> {
    let themes = page
        .shell
        .read_with(page.vcx, |shell, _| shell.themes().clone());
    themes.read_with(page.vcx, |themes, cx| {
        let editor = themes.editor()?;
        Some(editor.read(cx).name().to_string())
    })
}

fn destination(page: &mut Opened<'_>) -> Destination {
    page.shell
        .read_with(page.vcx, |shell, _| shell.destination())
}

/// Leaves for `to` as the rail does.
fn go(page: &mut Opened<'_>, to: Destination) {
    let shell = page.shell.clone();
    page.vcx.update(|window, cx| {
        shell.update(cx, |shell, cx| shell.open(to, window, cx));
    });
    settle(page.vcx);
}

/// Gives the open Theme another background, without saving it.
fn recolor(page: &mut Opened<'_>, code: &str) {
    page.click("tab-1");
    page.click("theme-color-background");
    page.click("color-code");
    page.press("ctrl-a");
    typed(page, code);
    page.click("theme-editor-slide");
    assert!(page.present("theme-editor-unsaved"));
}

/// Chooses Feast, lets **Larawan** go and opens the editor on Feast.
fn stage_and_edit(page: &mut Opened<'_>) {
    choose_theme(page);
    page.click(ROW_FEAST);
    page.click("button-Review");
    page.click("theme-toggle-Larawan");
    page.click(BACK);
    page.click(EDIT);
    assert_eq!(edited(page).as_deref(), Some("Feast"));
}

/// Goes back and waits for the chooser with its Themes read.
#[track_caller]
fn come_back(page: &mut Opened<'_>) {
    page.click(RETURN);
    wait_for(page, "radio-mass-theme-1");
    assert!(on_top(page, TITLE));
}

/// Waits until the Inspector draws `word` of the item `title` on `background`.
#[track_caller]
fn wait_drawn(page: &mut Opened<'_>, title: &str, word: &str, background: Rgb) {
    page.click(&format!("outline-item-{title}"));
    let mut last = None;
    for _ in 0..200 {
        page.vcx.executor().advance_clock(Duration::from_millis(60));
        page.vcx.run_until_parked();
        let held = inspector(page);
        let (seen, frame) = held.read_with(page.vcx, |held, _| (held.seen(), held.drawn_frame()));
        let paint = frame.map(|frame| frame.paint().clone());
        let shown = seen.as_ref().is_some_and(|seen| seen.3.contains(word));
        if shown && paint == Some(BackgroundPaint::Solid(background)) {
            settle(page.vcx);
            return;
        }
        last = Some((seen, paint));
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("{title} never showed {word:?} on {background:?}; last {last:?}");
}

#[gpui::test]
fn a_theme_saved_in_the_editor_shows_in_the_chooser_that_comes_back_as_it_was(
    cx: &mut TestAppContext,
) {
    let (mut page, shelf) = open(cx, "theme-edit", two_that_follow);
    let before = content(&mut page, shelf.plan);
    let first = revisions(&mut page, shelf.plan);
    choose_theme(&mut page);
    page.click(ROW_FEAST);
    page.click("button-Review");
    page.click("theme-toggle-Larawan");
    page.click(BACK);
    wait_preview(&mut page, "Amen", feast_green());
    page.click(NEXT);
    // Larawan follows the Mass Theme now, so it is walked too.
    wait_preview(&mut page, "Tan-awa", feast_green());

    page.click(EDIT);
    assert_eq!(destination(&mut page), Destination::Themes);
    assert_eq!(edited(&mut page).as_deref(), Some("Feast"));
    assert_eq!(surface(&mut page), None, "nothing is asked");
    assert!(page.present("button-Back to Mass Theme"));
    recolor(&mut page, RED);
    page.click("button-Save");
    page.wait_toast("Feast saved \u{b7} 1 Mass plan updated");
    assert_eq!(content(&mut page, shelf.plan), before, "nothing is applied");

    come_back(&mut page);
    assert_eq!(opened(&mut page), Some(shelf.plan));
    wait_preview(&mut page, "Tan-awa", color(RED));
    assert!(page.present("theme-own-2-1"));
    assert!(page.present(APPLY_AND_CLEAR_ONE));
    assert!(!page.present("theme-dropped"));
    assert_eq!(revisions(&mut page, shelf.plan), first);
    // The keyboard is on the button that opened the editor.
    page.press("enter");
    assert_eq!(edited(&mut page).as_deref(), Some("Feast"));
    come_back(&mut page);
    page.click("button-Review");
    assert!(on_top(&mut page, REVIEW));
    assert!(page.present("theme-row-Larawan-Advent \u{2192} Feast-Will follow the Mass Theme."));
    assert!(page.present("theme-row-Pista-Feast \u{2192} Feast-Keeps its own Theme."));
    page.click(BACK);

    page.click(APPLY_AND_CLEAR_ONE);
    wait_stored(&mut page, shelf.plan, |stored| {
        stored.details.theme == Some(shelf.feast)
    });
    wait_drawn(&mut page, "Yano", "Amen", color(RED));
    page.close();
}

#[gpui::test]
fn the_chooser_spans_the_header_and_recedes_while_its_review_is_up(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "theme-spans", themed);
    choose_theme(&mut page);
    let bounds = |page: &mut Opened<'_>, selector: &'static str| {
        let bounds = page.vcx.debug_bounds(selector);
        bounds.unwrap_or_else(|| panic!("no {selector}"))
    };
    let rest = bounds(&mut page, "overlay-Mass Theme");
    let header = bounds(&mut page, "masses-plan-back");
    // It floats, a gutter from the window's edges, over the header too.
    assert!(rest.top() < header.bottom(), "{rest:?} is under the header");
    assert_eq!(rest.top() + rest.bottom(), px(1080.0));

    page.click("button-Review");
    let child = bounds(&mut page, "overlay-Theme Overrides");
    assert_eq!((child.top(), child.bottom()), (rest.top(), rest.bottom()));
    // The parent is still there, a little further from the window's edge.
    assert!(bounds(&mut page, "overlay-Mass Theme").right() < rest.right());
    page.click(BACK);
    assert_eq!(bounds(&mut page, "overlay-Mass Theme"), rest);
    page.close();
}

#[gpui::test]
fn a_theme_left_without_saving_is_shown_as_it_was(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "theme-edit-dropped", themed);
    stage_and_edit(&mut page);
    recolor(&mut page, RED);
    page.click(RETURN);
    assert!(on_top(&mut page, "Save changes to Feast?"));
    page.click("button-Keep editing");
    assert_eq!(edited(&mut page).as_deref(), Some("Feast"));

    page.click(RETURN);
    page.click("button-Discard changes");
    wait_for(&mut page, ROW_FEAST);
    assert!(on_top(&mut page, TITLE));
    wait_preview(&mut page, "Amen", feast_green());
    assert!(page.present(APPLY_AND_CLEAR_ONE));
    page.close();
}

#[gpui::test]
fn a_copy_made_in_the_editor_is_chosen_on_the_way_back_and_not_applied(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "theme-edit-copy", themed);
    let before = content(&mut page, shelf.plan);
    stage_and_edit(&mut page);
    page.click("button-Duplicate Theme");
    page.press("ctrl-a");
    typed(&mut page, "Bag-o");
    page.press("enter");
    page.wait_toast("Created Bag-o.");
    assert_eq!(edited(&mut page).as_deref(), Some("Bag-o"));

    come_back(&mut page);
    let apply = "button-Apply \u{201c}Bag-o\u{201d} and clear 1 item Theme";
    assert!(page.present(apply));
    // It says that another Theme is chosen than before.
    assert!(page.present("theme-dropped"));
    assert_eq!(content(&mut page, shelf.plan), before);
    page.close();
}

#[gpui::test]
fn ordo_black_is_only_viewed_and_duplicated(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "theme-edit-black", themed);
    choose_theme(&mut page);
    // The Parish's Theme is Ordo Black here, and so is the next row.
    assert!(page.present(VIEW));
    page.click("radio-mass-theme-1");
    assert!(page.present(VIEW));
    assert!(page.present("theme-edit-said"));
    page.click(VIEW);
    assert_eq!(edited(&mut page).as_deref(), Some(ordo_black().name()));
    assert!(page.present("theme-editor-read-only"));

    come_back(&mut page);
    assert!(page.present("button-Apply \u{201c}Ordo Black\u{201d}"));
    assert!(!page.present("theme-dropped"));
    page.close();
}

#[gpui::test]
fn a_theme_archived_or_damaged_meanwhile_is_dropped_and_said(cx: &mut TestAppContext) {
    for damaged in [false, true] {
        let (mut page, shelf) = open(cx, "theme-edit-gone", themed);
        stage_and_edit(&mut page);
        if damaged {
            let readiness = page
                .shell
                .read_with(page.vcx, |shell, _| shell.readiness().clone());
            readiness.update(page.vcx, |store, cx| {
                store.break_source(Fault::DamagedTheme(shelf.feast), cx);
            });
        } else {
            let archived = page.slot.with(|storage| storage.archive_theme(shelf.feast));
            let executor = page.vcx.foreground_executor().clone();
            let archived = executor.block_test(archived.expect("open"));
            archived.expect("archived");
        }

        come_back(&mut page);
        assert!(page.present("theme-dropped"), "damaged: {damaged}");
        assert!(!page.present(ROW_FEAST), "damaged: {damaged}");
        // The item is still let go; the Theme is the one the Mass has.
        assert!(page.present("button-Clear 1 item Theme"));
        wait_preview(&mut page, "Amen", Rgb::BLACK);
        page.close();
    }
}

#[gpui::test]
fn the_current_theme_of_a_mass_that_is_archived_can_not_be_edited(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "theme-edit-archived", themed);
    stage_and_edit(&mut page);
    come_back(&mut page);
    page.click(APPLY_AND_CLEAR_ONE);
    wait_saved(&mut page);
    let archived = page.slot.with(|storage| storage.archive_theme(shelf.feast));
    let executor = page.vcx.foreground_executor().clone();
    let archived = executor.block_test(archived.expect("open"));
    archived.expect("archived");
    let readiness = page
        .shell
        .read_with(page.vcx, |shell, _| shell.readiness().clone());
    readiness.update(page.vcx, |store, cx| store.refresh(cx));
    wait_for(&mut page, "button-Mass Theme: Feast (archived)");

    page.click("button-Mass Theme: Feast (archived)");
    wait_for(&mut page, "theme-edit-said");
    page.click(EDIT);
    assert_eq!(destination(&mut page), Destination::Masses);
    assert!(on_top(&mut page, TITLE));
    page.close();
}

#[gpui::test]
fn a_mass_changed_while_its_theme_was_edited_is_followed(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "theme-edit-elsewhere", themed);
    stage_and_edit(&mut page);
    let mut other = content(&mut page, shelf.plan);
    let mut items = other.sections.sections()[0].items().iter();
    let gone = items.find(|item| item.title().for_operator() == "Larawan");
    let gone = gone.expect("Larawan").id();
    other.sections.remove_item(gone).expect("removed");
    save_elsewhere(&mut page, shelf.plan, other);

    come_back(&mut page);
    assert!(page.present("theme-dropped"));
    assert!(page.present("theme-own-1-0"));
    page.click(APPLY_FEAST);
    let stored = wait_stored(&mut page, shelf.plan, |stored| {
        stored.details.theme == Some(shelf.feast)
    });
    assert_eq!(own_theme(&stored, "Pista"), Some(shelf.feast));
    page.close();
}

#[gpui::test]
fn a_mass_that_became_past_or_archived_meanwhile_keeps_the_choosers_rules(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "theme-edit-held", themed);
    stage_and_edit(&mut page);
    // Past: it could be edited when the visit began, so it still can.
    page.clock.set(moment(11, 20, 9, 0));
    come_back(&mut page);
    let held = |page: &mut Opened<'_>| {
        let chooser = chooser(page);
        chooser.read_with(page.vcx, |chooser, cx| chooser.held(cx))
    };
    assert_eq!(held(&mut page), None);
    assert!(page.present(EDIT));

    page.click(EDIT);
    let archived = page.slot.archive(PlanRecord::Plan(shelf.plan));
    let archived = page.vcx.foreground_executor().block_test(archived);
    archived.expect("archived");
    page.reload();
    come_back(&mut page);
    assert!(held(&mut page).is_some());
    assert!(page.present(APPLY_AND_CLEAR_ONE), "what was staged stays");
    assert!(!page.present(EDIT), "a read-only Mass doesn't offer it");
    page.close();
}

#[gpui::test]
fn leaving_the_editor_another_way_asks_once_about_what_is_staged(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "theme-edit-leave", themed);
    let first = revisions(&mut page, shelf.plan);
    stage_and_edit(&mut page);
    let shell = page.shell.clone();
    page.vcx
        .update(|window, cx| shell.update(cx, |shell, cx| shell.allow_close(window, cx)));
    settle(page.vcx);
    let said = shell.read_with(page.vcx, |shell, cx| shell.overlays().top_description(cx));
    assert_eq!(
        said.expect("the question").as_ref(),
        "The change of Theme, with 1 item Theme cleared, isn\u{2019}t applied yet. Quitting \
         discards it."
    );
    page.press("escape");

    page.vcx
        .update(|window, cx| shell.update(cx, |shell, cx| shell.enter_presenter(window, cx)));
    settle(page.vcx);
    assert!(on_top(&mut page, DISCARD_TITLE));
    page.press("enter");
    go(&mut page, Destination::Library);
    assert!(on_top(&mut page, DISCARD_TITLE));
    // Enter keeps what was chosen, and the editor.
    page.press("enter");
    assert_eq!(edited(&mut page).as_deref(), Some("Feast"));

    // Masses on the rail is the way back too.
    go(&mut page, Destination::Masses);
    wait_for(&mut page, ROW_FEAST);
    assert!(page.present(APPLY_AND_CLEAR_ONE));

    page.click(EDIT);
    go(&mut page, Destination::Library);
    page.click("button-Discard");
    assert_eq!(surface(&mut page), None);
    assert_eq!(destination(&mut page), Destination::Library);
    go(&mut page, Destination::Masses);
    assert_eq!(opened(&mut page), None);
    assert_eq!(surface(&mut page), None);
    assert_eq!(revisions(&mut page, shelf.plan), first);
    page.close();
}

#[gpui::test]
fn a_mass_that_cannot_be_saved_keeps_the_chooser_until_it_can(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "theme-edit-unsaved", themed);
    choose_theme(&mut page);
    page.click(ROW_FEAST);
    page.source.fail_writes.set(true);
    page.click(APPLY_FEAST);
    wait_for(&mut page, "plan-save-state-Couldn't save");
    page.click("button-Mass Theme: Feast");
    wait_for(&mut page, "radio-mass-theme-2");
    page.click("radio-mass-theme-2");

    page.click(EDIT);
    wait_for(&mut page, "button-Keep editing");
    assert!(on_top(&mut page, SAVE_GUARD_TITLE));
    page.click("button-Keep editing");
    assert!(on_top(&mut page, TITLE));
    assert!(page.present("button-Apply \u{201c}Advent\u{201d}"));
    assert_eq!(destination(&mut page), Destination::Masses);

    page.source.fail_writes.set(false);
    page.click(EDIT);
    page.click("button-Retry save");
    wait_for(&mut page, "theme-editor");
    assert_eq!(edited(&mut page).as_deref(), Some("Advent"));
    assert_eq!(
        content(&mut page, shelf.plan).details.theme,
        Some(shelf.feast)
    );
    come_back(&mut page);
    assert!(page.present("button-Apply \u{201c}Advent\u{201d}"));
    page.close();
}

#[gpui::test]
fn the_way_to_the_editor_is_in_reach_of_the_keyboard_in_a_small_window(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "theme-edit-small", themed);
    open_early(&mut page);
    lay_out(&mut page, 1366.0, 768.0, InterfaceScale::Percent200);
    page.click("button-Parish\u{2019}s Theme: Ordo Black");
    wait_for(&mut page, ROW_FEAST);
    // Back puts the keyboard on Review, with the Themes after it.
    page.click("button-Review");
    page.click(BACK);
    page.press("tab tab");
    let bounds = page.vcx.debug_bounds(VIEW).expect("the button");
    let body = page.vcx.debug_bounds("overlay-body-Mass Theme");
    let body = body.expect("the body");
    assert!(
        bounds.top() >= body.top() && bounds.bottom() <= body.bottom(),
        "{bounds:?} is cut by {body:?}"
    );
    page.press("enter");
    assert_eq!(edited(&mut page).as_deref(), Some(ordo_black().name()));
    page.close();
}

#[gpui::test]
fn nothing_staged_is_nothing_to_ask_about(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "theme-edit-unstaged", themed);
    choose_theme(&mut page);
    page.click(VIEW);
    go(&mut page, Destination::Library);
    assert_eq!(surface(&mut page), None);
    assert_eq!(destination(&mut page), Destination::Library);

    // The editor opened from its card goes back to the cards.
    go(&mut page, Destination::Themes);
    page.click("theme-open-Feast");
    assert!(page.present("button-Themes"));
    page.click(RETURN);
    assert_eq!(destination(&mut page), Destination::Themes);
    page.close();
}

fn present_mass(page: &mut Opened<'_>) {
    let shell = page.shell.clone();
    page.vcx
        .update(|window, cx| shell.update(cx, |shell, cx| shell.enter_presenter(window, cx)));
    settle(page.vcx);
}

fn presenting(page: &mut Opened<'_>) -> bool {
    page.shell
        .read_with(page.vcx, |shell, _| shell.presenter_mode().is_presenter())
}

fn quit(page: &mut Opened<'_>) -> String {
    let shell = page.shell.clone();
    page.vcx
        .update(|window, cx| shell.update(cx, |shell, cx| shell.allow_close(window, cx)));
    settle(page.vcx);
    let said = shell.read_with(page.vcx, |shell, cx| shell.overlays().top_description(cx));
    said.expect("the question").to_string()
}

/// Runs `write` on the storage, as from another session.
fn elsewhere<F, T, E>(page: &mut Opened<'_>, write: impl FnOnce(&storage::Storage) -> F) -> T
where
    F: Future<Output = Result<T, E>>,
    E: std::fmt::Debug,
{
    let asked = page.slot.with(write).expect("open");
    let done = page.vcx.foreground_executor().block_test(asked);
    done.expect("done")
}

#[gpui::test]
fn what_is_staged_stays_until_the_editor_is_really_left(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "theme-edit-stays", themed);
    stage_and_edit(&mut page);
    recolor(&mut page, RED);
    for present in [false, true, false] {
        // Each way out asks about both again.
        match present {
            true => present_mass(&mut page),
            false => go(&mut page, Destination::Library),
        }
        assert!(on_top(&mut page, DISCARD_TITLE), "present: {present}");
        page.click("button-Discard");
        assert!(on_top(&mut page, "Save changes to Feast?"));
        page.click("button-Keep editing");
        assert_eq!(edited(&mut page).as_deref(), Some("Feast"));
        assert!(!presenting(&mut page));
    }

    page.click(RETURN);
    page.click("button-Discard changes");
    wait_for(&mut page, ROW_FEAST);
    assert!(page.present(APPLY_AND_CLEAR_ONE));
    page.close();
}

#[gpui::test]
fn what_is_staged_stays_when_the_theme_can_not_be_saved_on_the_way_out(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "theme-edit-refused", themed);
    stage_and_edit(&mut page);
    recolor(&mut page, RED);
    let now = elsewhere(&mut page, |storage| storage.theme(shelf.feast));
    let revision = now.theme.revision();
    elsewhere(&mut page, |storage| {
        storage.save_theme(shelf.feast, on(color("#102010")), None, revision)
    });

    go(&mut page, Destination::Library);
    page.click("button-Discard");
    page.click("button-Save changes");
    wait_for(&mut page, "theme-editor-conflict");
    assert_eq!(destination(&mut page), Destination::Themes);
    go(&mut page, Destination::Library);
    assert!(on_top(&mut page, DISCARD_TITLE), "it asks again");
    page.press("enter");

    page.click(RETURN);
    page.click("button-Discard changes");
    wait_for(&mut page, ROW_FEAST);
    assert!(page.present(APPLY_AND_CLEAR_ONE));
    page.close();
}

#[gpui::test]
fn presenting_from_the_editor_ends_the_way_back_to_the_chooser(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "theme-edit-present", themed);
    let before = content(&mut page, shelf.plan);
    stage_and_edit(&mut page);
    recolor(&mut page, RED);
    present_mass(&mut page);
    page.click("button-Discard");
    page.click("button-Discard changes");
    wait_presenting(&mut page);
    let shell = page.shell.clone();
    page.vcx.update(|window, cx| {
        shell.update(cx, |shell, cx| shell.request_leave_presenter(window, cx));
    });
    settle(page.vcx);
    assert!(!presenting(&mut page));
    assert_eq!(edited(&mut page), None);

    // A card's own editor goes back to the cards.
    page.click("theme-open-Feast");
    assert!(page.present("button-Themes"));
    page.click(RETURN);
    go(&mut page, Destination::Masses);
    assert_eq!(opened(&mut page), None);
    assert_eq!(surface(&mut page), None);
    assert_eq!(content(&mut page, shelf.plan), before);
    page.close();
}

#[gpui::test]
fn presenting_over_an_unchanged_theme_keeps_the_way_back_with_nothing_staged(
    cx: &mut TestAppContext,
) {
    let (mut page, _) = open(cx, "theme-edit-behind", themed);
    stage_and_edit(&mut page);
    present_mass(&mut page);
    page.click("button-Discard");
    wait_presenting(&mut page);
    let shell = page.shell.clone();
    page.vcx.update(|window, cx| {
        shell.update(cx, |shell, cx| shell.request_leave_presenter(window, cx));
    });
    settle(page.vcx);
    assert_eq!(edited(&mut page).as_deref(), Some("Feast"));
    come_back(&mut page);
    assert!(page.present("button-Apply"));
    assert!(!page.present(APPLY_AND_CLEAR_ONE));
    page.close();
}

#[gpui::test]
fn quit_asks_about_what_is_staged_and_then_about_the_theme(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "theme-edit-quit", themed);
    let before = content(&mut page, shelf.plan);
    stage_and_edit(&mut page);
    recolor(&mut page, RED);
    let said = "The change of Theme, with 1 item Theme cleared, isn\u{2019}t applied yet. \
                Quitting discards it.";
    assert_eq!(quit(&mut page), said);
    page.click("button-Quit without saving");
    assert!(on_top(&mut page, "Save changes to Feast?"));
    page.click("button-Keep editing");
    assert_eq!(edited(&mut page).as_deref(), Some("Feast"));

    assert_eq!(quit(&mut page), said, "it is still staged");
    page.click("button-Quit without saving");
    click(page.vcx, "button-Discard changes");
    wait_quit(&mut page);
    assert_eq!(content(&mut page, shelf.plan), before);
    page.close();
}

/// Renames **Yano** to **Tubag**, whose save is not answered or fails, and
/// chooses Feast.
fn rename_and_stage(page: &mut Opened<'_>) {
    choose_theme(page);
    page.press("escape");
    page.click("outline-item-Yano");
    page.press("f2");
    page.press("ctrl-a");
    typed(page, "Tubag");
    page.click("button-Parish\u{2019}s Theme: Ordo Black");
    wait_for(page, ROW_FEAST);
    page.click(ROW_FEAST);
}

fn names(content: &MassPlanContent) -> Vec<String> {
    let items = content.sections.sections()[0].items().iter();
    let names = items.map(|item| item.title().for_operator().to_owned());
    names.collect()
}

#[gpui::test]
fn typed_words_are_saved_first_and_the_theme_chosen_meanwhile_opens(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "theme-edit-typed", themed);
    let gate = page.source.hold_writes();
    rename_and_stage(&mut page);
    page.click(EDIT);
    assert_eq!(destination(&mut page), Destination::Masses, "it waits");
    assert!(on_top(&mut page, TITLE));
    page.click("radio-mass-theme-2");
    drop(gate);
    wait_for(&mut page, "theme-editor");
    assert_eq!(edited(&mut page).as_deref(), Some("Advent"));
    let stored = content(&mut page, shelf.plan);
    assert_eq!(names(&stored)[1..], ["Tubag", "Pista", "Larawan"]);
    assert_eq!(stored.details.theme, None);

    come_back(&mut page);
    assert!(page.present("button-Apply \u{201c}Advent\u{201d}"));
    page.close();
}

#[gpui::test]
fn a_theme_gone_by_the_time_the_mass_is_saved_leaves_the_chooser_up(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "theme-edit-vanished", themed);
    let gate = page.source.hold_writes();
    rename_and_stage(&mut page);
    page.click("button-Review");
    page.click("theme-toggle-Larawan");
    page.click(BACK);
    page.click(EDIT);
    assert_eq!(destination(&mut page), Destination::Masses, "it waits");

    elsewhere(&mut page, |storage| storage.archive_theme(shelf.feast));
    let themes = page
        .shell
        .read_with(page.vcx, |shell, _| shell.themes().clone());
    let store = themes.read_with(page.vcx, |themes, _| themes.store().clone());
    store.update(page.vcx, |store, cx| store.reload(cx));
    for _ in 0..200 {
        page.vcx.run_until_parked();
        let archived = store.read_with(page.vcx, |store, _| {
            let held = store.record(shelf.feast);
            held.is_some_and(|held| held.archived_at.is_some())
        });
        if archived {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    drop(gate);
    page.wait_toast("This Theme can\u{2019}t be opened now. Try again.");

    assert_eq!(destination(&mut page), Destination::Masses);
    assert_eq!(opened(&mut page), Some(shelf.plan));
    wait_for(&mut page, "button-Clear 1 item Theme");
    assert!(on_top(&mut page, TITLE));
    assert!(page.present("theme-dropped"));
    // There is no way back left over: another editor returns to its cards.
    page.click("button-Clear 1 item Theme");
    wait_saved(&mut page);
    go(&mut page, Destination::Themes);
    page.click("theme-open-Advent");
    assert!(page.present("button-Themes"));
    page.close();
}

#[gpui::test]
fn leaving_without_saving_drops_the_words_and_keeps_what_is_staged(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "theme-edit-without", themed);
    let before = content(&mut page, shelf.plan);
    page.source.fail_writes.set(true);
    rename_and_stage(&mut page);
    page.click(EDIT);
    wait_for(&mut page, "button-Leave without saving");
    page.click("button-Leave without saving");
    wait_for(&mut page, "theme-editor");
    assert_eq!(edited(&mut page).as_deref(), Some("Feast"));
    page.source.fail_writes.set(false);

    come_back(&mut page);
    assert!(page.present(APPLY_FEAST));
    assert!(page.present("outline-item-Yano"));
    assert_eq!(content(&mut page, shelf.plan), before);
    page.close();
}

#[gpui::test]
fn a_parish_default_changed_meanwhile_is_followed_and_named(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "theme-edit-default", themed);
    choose_theme(&mut page);
    page.click("button-Review");
    page.click("theme-toggle-Larawan");
    page.click(BACK);
    page.click(VIEW);
    elsewhere(&mut page, |storage| {
        storage.set_default_theme(Some(shelf.feast))
    });

    come_back(&mut page);
    wait_preview(&mut page, "Amen", feast_green());
    assert!(page.present("button-Clear 1 item Theme"));
    let said = "theme-edit-said-Opens Feast, the Parish\u{2019}s Theme.";
    assert!(page.present(said));
    page.click(EDIT);
    assert_eq!(edited(&mut page).as_deref(), Some("Feast"));
    come_back(&mut page);
    page.click(ROW_FEAST);
    assert!(!page.present("theme-edit-said"), "its row names it");
    page.close();
}

#[gpui::test]
fn back_pressed_twice_returns_once(cx: &mut TestAppContext) {
    let (mut page, shelf) = open(cx, "theme-edit-twice", themed);
    stage_and_edit(&mut page);
    let twice = |page: &mut Opened<'_>| {
        let themes = page
            .shell
            .read_with(page.vcx, |shell, _| shell.themes().clone());
        page.vcx.update(|window, cx| {
            themes.update(cx, |themes, cx| {
                themes.back(window, cx);
                themes.back(window, cx);
            });
        });
        settle(page.vcx);
    };
    twice(&mut page);
    wait_for(&mut page, ROW_FEAST);
    assert_eq!(opened(&mut page), Some(shelf.plan));
    assert!(page.present(APPLY_AND_CLEAR_ONE));

    page.click(EDIT);
    recolor(&mut page, RED);
    twice(&mut page);
    assert!(on_top(&mut page, "Save changes to Feast?"));
    page.click("button-Discard changes");
    wait_for(&mut page, ROW_FEAST);
    assert!(on_top(&mut page, TITLE), "asked once");
    assert!(page.present(APPLY_AND_CLEAR_ONE));
    page.close();
}

#[gpui::test]
fn t3_11_e2e_a_mass_theme_is_staged_reviewed_edited_and_applied_with_one_override_removed(
    cx: &mut TestAppContext,
) {
    let (mut page, (shelf, violet)) = open(cx, "t3-11-e2e", |parish| {
        let shelf = themed(parish);
        let violet = theme(parish, "Violet", on(color("#302040")), None);
        (shelf, violet)
    });
    let before = content(&mut page, shelf.plan);
    let first = revisions(&mut page, shelf.plan);
    open_early(&mut page);
    wait_drawn(&mut page, "Yano", "Amen", Rgb::BLACK);
    wait_drawn(&mut page, "Pista", "Viva", feast_green());
    wait_drawn(&mut page, "Larawan", "Tan-awa", advent_blue());

    // The Parish's Theme, Ordo Black, Advent, Feast and Violet.
    page.click("outline-item-Yano");
    page.click("button-Parish\u{2019}s Theme: Ordo Black");
    wait_for(&mut page, "radio-mass-theme-4");
    page.click("radio-mass-theme-4");
    page.click("button-Review");
    assert!(page.present("theme-row-Pista-Feast \u{2192} Violet-Keeps its own Theme."));
    assert!(page.present("theme-row-Larawan-Advent \u{2192} Violet-Keeps its own Theme."));
    page.click("theme-toggle-Pista");
    page.click(BACK);

    page.click(EDIT);
    recolor(&mut page, RED);
    page.click("button-Save");
    page.wait_toast("Violet saved");
    come_back(&mut page);
    wait_preview(&mut page, "Amen", color(RED));
    assert_eq!(content(&mut page, shelf.plan), before, "still only staged");

    page.click("button-Apply \u{201c}Violet\u{201d} and clear 1 item Theme");
    wait_stored(&mut page, shelf.plan, |stored| {
        stored.details.theme == Some(violet)
    });
    wait_saved(&mut page);
    assert_eq!(revisions(&mut page, shelf.plan), first + 1);

    let dir = page.shut();
    let (mut page, ()) = open_at(cx, dir, |_| {}, |_| {});
    page.wait_ready();
    let stored = content(&mut page, shelf.plan);
    assert_eq!(stored.details.theme, Some(violet));
    assert_eq!(own_theme(&stored, "Yano"), None);
    assert_eq!(
        own_theme(&stored, "Pista"),
        None,
        "no copy of the Mass Theme"
    );
    assert_eq!(own_theme(&stored, "Larawan"), Some(shelf.advent));
    open_early(&mut page);
    assert!(page.present("plan-theme-Mass Theme: Violet"));
    wait_drawn(&mut page, "Yano", "Amen", color(RED));
    wait_drawn(&mut page, "Pista", "Viva", color(RED));
    wait_drawn(&mut page, "Larawan", "Tan-awa", advent_blue());
    page.close();
}
