//! Behaviour of the Theme Editor through the shell that hosts it, over a real
//! parish store.

use domain::{
    civil::{CivilDate, CivilTime},
    identity::{CelebrationId, MassPlanId, MassSectionId},
    mass_planning::{CelebrationDetails, PlanDetails, Schedule, TitleCue},
    mass_sections::{MassSections, SectionDraft},
    themes::{Alignment, GroupChange, TextGroup, ThemeSettings, Typeface, VerticalPlacement},
};
use storage::{AssetUpload, MassPlanContent};

use super::*;
use crate::{
    shell::tests::recovery_startup::{interrupted_session, use_projector},
    themes::editor::ThemeEditor,
};

const SAVE_GUARD: &str = "Save changes to Parish Dark?";

fn editing(shell: &Entity<ShellView>, cx: &mut VisualTestContext) -> bool {
    library(shell, cx).read_with(cx, |library, _| library.editing())
}

fn editor(shell: &Entity<ShellView>, cx: &mut VisualTestContext) -> Entity<ThemeEditor> {
    library(shell, cx).read_with(cx, |library, _| library.editor().expect("editing").clone())
}

fn staged(shell: &Entity<ShellView>, cx: &mut VisualTestContext) -> ThemeSettings {
    editor(shell, cx).read_with(cx, |editor, _| editor.staged().clone())
}

fn stored(slot: &StorageSlot, id: ThemeId, cx: &mut VisualTestContext) -> ThemeRecord {
    let read = slot.with(|storage| storage.theme(id)).expect("open");
    cx.foreground_executor().block_test(read).expect("theme")
}

fn click_and_settle(cx: &mut VisualTestContext, selector: &str) {
    click(cx, selector.to_owned().leak());
    settle(cx);
}

/// Creates a parish Theme called "Parish Dark" and opens it.
fn edit_new(shell: &Entity<ShellView>, cx: &mut VisualTestContext) -> ThemeId {
    let id = create(shell, "Parish Dark", cx);
    click_and_settle(cx, "theme-open-Parish Dark");
    id
}

/// One change to what is staged.
fn lighten_lyrics(cx: &mut VisualTestContext) {
    click_and_settle(cx, "theme-lyrics-weight-400");
}

fn unsaved(cx: &mut VisualTestContext) -> bool {
    present(cx, "theme-editor-unsaved")
}

fn open_destination(
    shell: &Entity<ShellView>,
    destination: Destination,
    cx: &mut VisualTestContext,
) {
    shell.update_in(cx, |shell, window, cx| shell.open(destination, window, cx));
    settle(cx);
}

#[gpui::test]
fn a_theme_opens_beside_a_sample_slide_and_back_returns_to_its_card(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "editor-open");
    let id = edit_new(&shell, vcx);
    for selector in [
        "theme-editor",
        "theme-editor-slide",
        "theme-editor-back",
        "theme-editor-duplicate",
        "theme-editor-save",
        "button-Present",
    ] {
        assert!(present(vcx, selector), "{selector}");
    }
    assert!(!present(vcx, "themes-library"));
    let open = editor(&shell, vcx);
    wait(vcx, |cx| {
        open.read_with(cx, |editor, cx| editor.frame(cx).is_some())
    });

    click_and_settle(vcx, "theme-editor-back");

    assert!(!editing(&shell, vcx));
    assert!(present(vcx, "themes-library"));
    assert!(focused(&shell, Some(id), vcx));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn ordo_black_opens_to_be_read_and_duplicated_only(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "editor-ordo-black");
    click_and_settle(vcx, "theme-open-Ordo Black");
    assert!(present(vcx, "theme-editor-read-only"));
    assert!(!present(vcx, "theme-editor-save"));

    lighten_lyrics(vcx);
    assert!(!unsaved(vcx));
    assert_eq!(&staged(&shell, vcx), ordo_black().settings());

    click_and_settle(vcx, "theme-editor-duplicate");
    assert_eq!(dialog(&shell, vcx).as_deref(), Some("Duplicate Ordo Black"));
    name_it(vcx, "Parish Dark");
    wait_toast(&shell, "Created Parish Dark.", vcx);

    let name = editor(&shell, vcx).read_with(vcx, |editor, _| editor.name());
    assert_eq!(name.as_ref(), "Parish Dark");
    assert!(present(vcx, "theme-editor-save"));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn changes_stay_in_the_editor_and_ctrl_z_steps_back_through_them(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "editor-staged");
    let id = edit_new(&shell, vcx);
    let before = stored(&slot, id, vcx);
    assert!(!unsaved(vcx));

    lighten_lyrics(vcx);
    click_and_settle(vcx, "theme-responses-garamond");
    click_and_settle(vcx, "tab-2");
    click_and_settle(vcx, "theme-align-left");
    click_and_settle(vcx, "theme-place-upper");

    assert!(unsaved(vcx));
    let now = staged(&shell, vcx);
    assert_eq!(now.group(TextGroup::Lyrics).weight, 400);
    assert_eq!(
        now.group(TextGroup::ResponsesAndPsalm).typeface,
        Typeface::EbGaramond
    );
    assert_eq!(now.layout().alignment, Alignment::Left);
    assert_eq!(now.layout().placement, VerticalPlacement::Upper);
    assert_eq!(stored(&slot, id, vcx), before, "nothing is written yet");

    press(vcx, "ctrl-z");
    let now = staged(&shell, vcx);
    assert_eq!(now.layout().placement, VerticalPlacement::Middle);
    assert_eq!(now.layout().alignment, Alignment::Left);
    press(vcx, "ctrl-z ctrl-z ctrl-z");
    settle(vcx);
    assert_eq!(&staged(&shell, vcx), before.theme.settings());
    assert!(!unsaved(vcx));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn the_slide_follows_a_change_and_every_sample_leaves_the_theme_alone(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "editor-samples");
    edit_new(&shell, vcx);
    let open = editor(&shell, vcx);
    wait(vcx, |cx| {
        open.read_with(cx, |editor, cx| editor.frame(cx).is_some())
    });
    let centered = open.read_with(vcx, |editor, cx| editor.frame(cx));

    click_and_settle(vcx, "tab-2");
    click_and_settle(vcx, "theme-align-left");
    wait(vcx, |cx| {
        open.read_with(cx, |editor, cx| editor.frame(cx) != centered)
    });
    press(vcx, "ctrl-z");
    wait(vcx, |cx| {
        open.read_with(cx, |editor, cx| editor.frame(cx) == centered)
    });

    let mut seen = centered;
    for at in 1..11 {
        click_and_settle(vcx, &format!("theme-sample-{at}"));
        wait(vcx, |cx| {
            open.read_with(cx, |editor, cx| editor.frame(cx) != seen)
        });
        seen = open.read_with(vcx, |editor, cx| editor.frame(cx));
        assert!(seen.is_some(), "sample {at}");
    }
    assert!(!unsaved(vcx));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn save_writes_the_theme_and_its_undo_brings_back_the_one_before(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "editor-save");
    let id = edit_new(&shell, vcx);
    let before = stored(&slot, id, vcx);
    lighten_lyrics(vcx);
    let changed = staged(&shell, vcx);

    press(vcx, "ctrl-s");
    wait_toast(&shell, "Parish Dark saved", vcx);

    let after = stored(&slot, id, vcx);
    assert_ne!(after.theme.revision(), before.theme.revision());
    assert_eq!(after.theme.settings(), &changed);
    assert!(!unsaved(vcx));

    click(vcx, "button-Undo");
    wait_toast(&shell, "Parish Dark is back as it was before saving.", vcx);
    assert_eq!(
        stored(&slot, id, vcx).theme.settings(),
        before.theme.settings()
    );
    assert_eq!(&staged(&shell, vcx), before.theme.settings());
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_newer_revision_saved_elsewhere_is_not_overwritten(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "editor-conflict");
    let id = edit_new(&shell, vcx);
    let before = stored(&slot, id, vcx);
    lighten_lyrics(vcx);
    let mut layout = before.theme.settings().layout();
    layout.alignment = Alignment::Left;
    let elsewhere = before.theme.settings().with_layout(layout);
    let save = slot
        .with(|storage| storage.save_theme(id, elsewhere.clone(), None, before.theme.revision()))
        .expect("open");
    vcx.foreground_executor().block_test(save).expect("saved");

    click_and_settle(vcx, "theme-editor-save");
    wait_toast(
        &shell,
        "Couldn't save. This Theme changed in the meantime. Duplicate Theme keeps your \
         changes, or load the saved Theme.",
        vcx,
    );

    assert_eq!(stored(&slot, id, vcx).theme.settings(), &elsewhere);
    assert!(present(vcx, "theme-editor-conflict"));
    assert_eq!(staged(&shell, vcx).group(TextGroup::Lyrics).weight, 400);

    click_and_settle(vcx, "button-Load the saved Theme");
    assert_eq!(staged(&shell, vcx), elsewhere);
    assert!(!unsaved(vcx));
    close(vcx, &slot, &dir);
}

/// Plans one Mass on its own Sunday, with `theme` as its Mass Theme.
pub(super) fn plan(
    slot: &StorageSlot,
    day: u8,
    theme: Option<ThemeId>,
    cx: &mut VisualTestContext,
) -> (CelebrationId, MassPlanId) {
    let date = CivilDate::new(2027, 1, day).expect("date");
    let details = CelebrationDetails::new(date, "Domingo");
    let made = slot
        .with(|storage| storage.create_celebration(details))
        .expect("open");
    let celebration = cx.foreground_executor().block_test(made).expect("made");
    let content = MassPlanContent {
        schedule: Schedule {
            date,
            time: CivilTime::new(8, 0).expect("time"),
            anticipated: false,
        },
        language: "Cebuano".to_owned(),
        details: PlanDetails {
            theme,
            ..PlanDetails::default()
        },
        template: None,
        title_cue: TitleCue::default(),
        sections: MassSections::new(vec![SectionDraft::new(
            MassSectionId::from_entity(entity(day)),
            "Entrance",
        )])
        .expect("sections"),
        bindings: Default::default(),
    };
    let id = celebration.celebration.id();
    let planned = slot
        .with(|storage| storage.create_mass_plan(id, content))
        .expect("open");
    let planned = cx.foreground_executor().block_test(planned);
    (id, planned.expect("planned").plan.id())
}

#[gpui::test]
fn a_theme_that_several_mass_plans_use_asks_before_saving(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "editor-shared");
    let id = create(&shell, "Parish Dark", vcx);
    let other = create(&shell, "Feast", vcx);
    let chosen = slot
        .with(|storage| storage.set_default_theme(Some(id)))
        .expect("open");
    vcx.foreground_executor().block_test(chosen).expect("set");
    // One plan takes the parish default, one names the Theme, one another.
    plan(&slot, 3, None, vcx);
    plan(&slot, 10, Some(id), vcx);
    plan(&slot, 17, Some(other), vcx);
    let before = stored(&slot, id, vcx);
    click_and_settle(vcx, "theme-open-Parish Dark");
    lighten_lyrics(vcx);
    wait(vcx, |cx| present(cx, "theme-editor-shared"));

    click_and_settle(vcx, "theme-editor-save");
    wait(vcx, |cx| dialog(&shell, cx).is_some());
    assert_eq!(
        dialog(&shell, vcx).as_deref(),
        Some("Save Parish Dark for 2 Mass plans?")
    );
    click_and_settle(vcx, "button-Keep editing");
    assert!(unsaved(vcx));
    assert_eq!(stored(&slot, id, vcx), before);

    // The keys still reach the editor once the question is gone.
    press(vcx, "ctrl-s");
    wait(vcx, |cx| dialog(&shell, cx).is_some());
    click_and_settle(vcx, "button-Keep editing");
    press(vcx, "ctrl-z");
    settle(vcx);
    assert!(!unsaved(vcx));
    lighten_lyrics(vcx);

    click_and_settle(vcx, "theme-editor-save");
    wait(vcx, |cx| dialog(&shell, cx).is_some());
    click(vcx, "button-Save for 2 plans");
    wait_toast(&shell, "Parish Dark saved \u{b7} 2 Mass plans updated", vcx);
    assert_eq!(
        stored(&slot, id, vcx).theme.settings(),
        &staged(&shell, vcx)
    );
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn every_way_out_asks_about_unsaved_changes(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "editor-leave");
    let id = edit_new(&shell, vcx);
    let before = stored(&slot, id, vcx);
    lighten_lyrics(vcx);

    click_and_settle(vcx, "theme-editor-back");
    assert_eq!(dialog(&shell, vcx).as_deref(), Some(SAVE_GUARD));
    click_and_settle(vcx, "button-Keep editing");

    open_destination(&shell, Destination::Library, vcx);
    assert_eq!(dialog(&shell, vcx).as_deref(), Some(SAVE_GUARD));
    click_and_settle(vcx, "button-Keep editing");

    click_and_settle(vcx, "button-Present");
    assert_eq!(dialog(&shell, vcx).as_deref(), Some(SAVE_GUARD));
    click_and_settle(vcx, "button-Keep editing");

    let allowed = shell.update_in(vcx, |shell, window, cx| shell.allow_close(window, cx));
    assert!(!allowed);
    settle(vcx);
    click_and_settle(vcx, "button-Quit");
    assert_eq!(dialog(&shell, vcx).as_deref(), Some(SAVE_GUARD));
    click_and_settle(vcx, "button-Keep editing");
    assert!(editing(&shell, vcx));

    open_destination(&shell, Destination::Library, vcx);
    click_and_settle(vcx, "button-Discard changes");
    assert!(!editing(&shell, vcx));
    let there = shell.read_with(vcx, |shell, _| shell.destination());
    assert_eq!(there, Destination::Library);
    assert_eq!(stored(&slot, id, vcx), before);
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn save_changes_on_the_way_out_saves_and_then_goes(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "editor-leave-save");
    let id = edit_new(&shell, vcx);
    lighten_lyrics(vcx);
    let changed = staged(&shell, vcx);
    open_destination(&shell, Destination::Library, vcx);

    click(vcx, "button-Save changes");
    wait_toast(&shell, "Parish Dark saved", vcx);
    wait(vcx, |cx| !editing(&shell, cx));

    let there = shell.read_with(vcx, |shell, _| shell.destination());
    assert_eq!(there, Destination::Library);
    assert_eq!(stored(&slot, id, vcx).theme.settings(), &changed);
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn duplicate_takes_the_staged_values_and_goes_on_with_the_copy(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "editor-duplicate");
    let id = edit_new(&shell, vcx);
    let before = stored(&slot, id, vcx);
    lighten_lyrics(vcx);
    let changed = staged(&shell, vcx);

    click_and_settle(vcx, "theme-editor-duplicate");
    assert_eq!(
        description(&shell, vcx).as_deref(),
        Some("The copy includes your unsaved changes. Parish Dark itself stays as it was.")
    );
    press(vcx, "enter");
    wait_toast(&shell, "Created Parish Dark copy.", vcx);

    let copy = id_of_open(&shell, vcx);
    assert_ne!(copy, id);
    assert_eq!(stored(&slot, copy, vcx).theme.settings(), &changed);
    assert_eq!(stored(&slot, id, vcx), before);
    assert!(!unsaved(vcx));
    close(vcx, &slot, &dir);
}

fn id_of_open(shell: &Entity<ShellView>, cx: &mut VisualTestContext) -> ThemeId {
    editor(shell, cx)
        .read_with(cx, |editor, _| editor.id())
        .expect("a parish Theme")
}

#[gpui::test]
fn the_editor_holds_at_1366_by_768_and_200_percent(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "editor-narrow");
    vcx.simulate_resize(size(px(1366.0), px(768.0)));
    press(vcx, "ctrl-= ctrl-= ctrl-= ctrl-=");
    settle(vcx);
    let id = create(&shell, "Parish Dark", vcx);
    plan(&slot, 3, Some(id), vcx);
    plan(&slot, 10, Some(id), vcx);
    click_and_settle(vcx, "theme-open-Parish Dark");
    // Not by a click: at this size the group is further down the page.
    editor(&shell, vcx).update(vcx, |editor, cx| {
        editor.change_group(TextGroup::Lyrics, GroupChange::Weight(400), cx);
    });
    settle(vcx);
    wait(vcx, |cx| present(cx, "theme-editor-shared"));
    // The controls scroll up and down, never sideways.
    for selector in ["theme-responses-weight-800", "theme-responses-smallest"] {
        let bounds = vcx.debug_bounds(selector).expect(selector);
        assert!(bounds.right() <= px(1366.0), "{selector} is cut off");
    }
    for selector in [
        "theme-editor-back",
        "theme-editor-duplicate",
        "theme-editor-save",
        "button-Present",
        "theme-editor-shared",
        "theme-editor-slide",
    ] {
        let bounds = vcx.debug_bounds(selector).expect(selector);
        assert!(bounds.right() <= px(1366.0), "{selector} is cut off");
        assert!(
            bounds.bottom() <= px(768.0),
            "{selector} is below the window"
        );
    }
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_theme_whose_picture_is_missing_is_saved_with_the_picture_it_names(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "editor-missing-picture");
    let background = Background::Image {
        asset: ManagedAssetId::from_entity(entity(9)),
        focal: FocalPoint::new(50, 50).expect("percent"),
        overlay: None,
        fallback: Rgb::BLACK,
    };
    let create = slot
        .with(|storage| {
            storage.create_theme(NewTheme {
                name: "Parish Dark".to_owned(),
                settings: settings(&[96, 64], background),
                background: Some(AssetUpload {
                    bytes: png(),
                    media_type: "image/png".to_owned(),
                }),
            })
        })
        .expect("open");
    let made = vcx.foreground_executor().block_test(create).expect("made");
    let id = made.theme.id();
    std::fs::remove_dir_all(dir.join("assets")).expect("removed");
    // The list is read again, as after any write.
    let library = library(&shell, vcx);
    let store = library.read_with(vcx, |library, _| library.store().clone());
    store.update(vcx, |store, cx| store.reload(cx));
    wait(vcx, |cx| {
        store.read_with(cx, |store, _| store.record(id).is_some())
    });
    settle(vcx);

    click_and_settle(vcx, "theme-open-Parish Dark");
    lighten_lyrics(vcx);
    press(vcx, "ctrl-s");
    wait_toast(&shell, "Parish Dark saved", vcx);

    let after = stored(&slot, id, vcx);
    assert_eq!(after.theme.settings(), &staged(&shell, vcx));
    assert_eq!(
        after.theme.settings().background(),
        made.theme.settings().background()
    );
    close(vcx, &slot, &dir);
}

/// The Editor over a Theme held in memory, named "Parish", so that a save can
/// be held or refused.
fn edit_fake(cx: &mut TestAppContext) -> (Rc<Fake>, Entity<ShellView>, &mut VisualTestContext) {
    let fake = Rc::new(Fake::default());
    *fake.themes.borrow_mut() = vec![plain_record(3)];
    let (shell, vcx) = over(cx, fake.clone());
    click_and_settle(vcx, "theme-open-Parish");
    (fake, shell, vcx)
}

fn lyrics_weight(shell: &Entity<ShellView>, cx: &mut VisualTestContext) -> u16 {
    staged(shell, cx).group(TextGroup::Lyrics).weight
}

#[gpui::test]
fn the_undo_of_a_save_goes_with_the_next_change(cx: &mut TestAppContext) {
    let (_fake, shell, vcx) = edit_fake(cx);
    lighten_lyrics(vcx);
    press(vcx, "ctrl-s");
    wait_toast(&shell, "Parish saved", vcx);
    assert!(present(vcx, "button-Undo"));

    click_and_settle(vcx, "theme-lyrics-weight-700");

    assert!(!present(vcx, "button-Undo"));
}

#[gpui::test]
fn save_pressed_twice_writes_once_and_keeps_what_changed_meanwhile(cx: &mut TestAppContext) {
    let (fake, shell, vcx) = edit_fake(cx);
    lighten_lyrics(vcx);
    let gate = hold(&fake.hold_writes);

    press(vcx, "ctrl-s ctrl-s");
    settle(vcx);
    click_and_settle(vcx, "theme-lyrics-weight-700");
    drop(gate);
    wait_toast(&shell, "Parish saved", vcx);

    assert_eq!(fake.saves.get(), 1);
    assert_eq!(lyrics_weight(&shell, vcx), 700);
    assert!(unsaved(vcx), "the later change is still to be saved");
    assert!(!present(vcx, "button-Undo"), "it would be a conflict");
    assert_eq!(
        fake.themes.borrow()[0]
            .theme
            .settings()
            .group(TextGroup::Lyrics)
            .weight,
        400
    );
}

#[gpui::test]
fn a_save_that_fails_keeps_the_changes_and_the_keyboard(cx: &mut TestAppContext) {
    let (fake, shell, vcx) = edit_fake(cx);
    let saved = staged(&shell, vcx);
    lighten_lyrics(vcx);
    fake.fail_writes.set(true);

    // The pressed button becomes unavailable while the save is written.
    click_and_settle(vcx, "theme-editor-save");
    let failure = "Couldn't save. The change couldn\u{2019}t be written to the parish database.";
    wait_toast(&shell, failure, vcx);
    assert!(unsaved(vcx));

    press(vcx, "ctrl-s");
    settle(vcx);
    assert_eq!(fake.saves.get(), 2);
    press(vcx, "ctrl-z");
    settle(vcx);
    assert_eq!(staged(&shell, vcx), saved);
}

#[gpui::test]
fn a_save_is_taken_as_done_when_the_list_cannot_be_read_again(cx: &mut TestAppContext) {
    let (fake, shell, vcx) = edit_fake(cx);
    lighten_lyrics(vcx);
    fake.fail_reads.set(true);

    press(vcx, "ctrl-s");
    wait_toast(&shell, "Parish saved", vcx);

    assert!(!unsaved(vcx));
    assert_eq!(lyrics_weight(&shell, vcx), 400);
}

#[gpui::test]
fn a_quit_asked_for_while_the_leave_question_is_open_still_happens(cx: &mut TestAppContext) {
    let (_fake, shell, vcx) = edit_fake(cx);
    lighten_lyrics(vcx);
    click_and_settle(vcx, "theme-editor-back");
    let allowed = shell.update_in(vcx, |shell, window, cx| shell.allow_close(window, cx));
    assert!(!allowed);
    settle(vcx);
    click_and_settle(vcx, "button-Quit");
    assert_eq!(
        dialog(&shell, vcx).as_deref(),
        Some("Save changes to Parish?")
    );

    click(vcx, "button-Discard changes");

    assert!(shell.read_with(vcx, |shell, _| shell.quit_confirmed()));
}

#[gpui::test]
fn a_change_made_while_present_loads_is_asked_about(cx: &mut TestAppContext) {
    let (_fake, shell, vcx) = edit_fake(cx);
    let open = editor(&shell, vcx);

    shell.update_in(vcx, |shell, window, cx| shell.enter_presenter(window, cx));
    open.update(vcx, |editor, cx| {
        editor.change_group(TextGroup::Lyrics, GroupChange::Weight(400), cx);
    });
    settle(vcx);

    assert_eq!(
        dialog(&shell, vcx).as_deref(),
        Some("Save changes to Parish?")
    );
    assert!(!shell.read_with(vcx, |shell, _| shell.presenter_mode().is_presenter()));
}

#[gpui::test]
fn a_recovered_presentation_does_not_wait_on_unsaved_changes(cx: &mut TestAppContext) {
    let (_fake, shell, vcx) = edit_fake(cx);
    use_projector(&shell, vcx);
    lighten_lyrics(vcx);

    shell.update_in(vcx, |shell, window, cx| {
        shell.finish_startup_recovery(interrupted_session(), window, cx);
    });
    settle(vcx);

    assert!(shell.read_with(vcx, |shell, _| shell.presenter_mode().is_presenter()));
    assert_eq!(dialog(&shell, vcx), None);

    click_and_settle(vcx, "header-exit-presenter");
    if present(vcx, "button-End presentation") {
        click_and_settle(vcx, "button-End presentation");
    }

    assert!(!shell.read_with(vcx, |shell, _| shell.presenter_mode().is_presenter()));
    assert!(unsaved(vcx));
    assert_eq!(lyrics_weight(&shell, vcx), 400);
}

/// What the cards say about Mass plans: Ordo Black's, then the parish ones.
fn usage(shell: &Entity<ShellView>, cx: &mut VisualTestContext) -> Vec<String> {
    let mut all = vec![system(shell, cx)];
    all.extend(cards(shell, cx));
    all.into_iter()
        .map(|card| card.usage.unwrap_or_default())
        .collect()
}

#[gpui::test]
fn cards_count_the_plans_that_can_still_be_edited(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "editor-counts");
    let id = create(&shell, "Parish Dark", vcx);
    let other = create(&shell, "Feast", vcx);
    let chosen = slot
        .with(|storage| storage.set_default_theme(Some(id)))
        .expect("open");
    vcx.foreground_executor().block_test(chosen).expect("set");
    open_destination(&shell, Destination::Library, vcx);
    // One plan takes the parish default, one names the Theme, one another.
    plan(&slot, 3, None, vcx);
    plan(&slot, 10, Some(id), vcx);
    plan(&slot, 17, Some(other), vcx);
    let (_, set_aside) = plan(&slot, 24, Some(other), vcx);
    let archived = slot
        .with(|storage| storage.archive_mass_plan(set_aside))
        .expect("open");
    vcx.foreground_executor()
        .block_test(archived)
        .expect("archived");
    let (retired, _) = plan(&slot, 31, Some(other), vcx);
    let archived = slot
        .with(|storage| storage.archive_celebration(retired))
        .expect("open");
    vcx.foreground_executor()
        .block_test(archived)
        .expect("archived");

    open_destination(&shell, Destination::Themes, vcx);
    wait(vcx, |cx| usage(&shell, cx)[2] == "Used by 1 Mass plan");

    assert_eq!(
        usage(&shell, vcx),
        [
            "Not used yet",
            "Used by 2 Mass plans",
            "Used by 1 Mass plan"
        ]
    );
    close(vcx, &slot, &dir);
}
