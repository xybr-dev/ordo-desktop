//! Behaviour of the Appearance settings through the shell that hosts the
//! editor, over a real parish store.

use std::{cell::RefCell, path::PathBuf, rc::Rc};

use domain::themes::{Background, Rgb, ThemeSettings, ordo_black};
use gpui::{App, Modifiers, MouseButton, Task, point};

use super::*;
use crate::{songs::import_review::FilePicker, themes::editor::ThemeEditor};

/// Answers each request for a file with the next of these paths.
#[derive(Default)]
struct Picked {
    paths: RefCell<VecDeque<PathBuf>>,
    asked: Cell<usize>,
}

impl FilePicker for Picked {
    fn pick(&self, _: bool, _: &mut App) -> Task<Option<Vec<PathBuf>>> {
        self.asked.set(self.asked.get() + 1);
        let next = self.paths.borrow_mut().pop_front();
        Task::ready(next.map(|path| vec![path]))
    }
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

/// A new parish Theme open on its Appearance settings.
fn appearance(shell: &Entity<ShellView>, cx: &mut VisualTestContext) -> ThemeId {
    let id = create(shell, "Parish Dark", cx);
    click_and_settle(cx, "theme-open-Parish Dark");
    click_and_settle(cx, "tab-1");
    id
}

fn with_picker(shell: &Entity<ShellView>, cx: &mut VisualTestContext) -> Rc<Picked> {
    let picked = Rc::new(Picked::default());
    let installed: Rc<dyn FilePicker> = picked.clone();
    shell.update(cx, |shell, cx| shell.set_picker(installed, cx));
    picked
}

/// Writes `bytes` as a file the picker answers with next.
fn offer(picked: &Picked, dir: &Path, name: &str, bytes: &[u8]) {
    let path = dir.join(name);
    std::fs::write(&path, bytes).expect("written");
    picked.paths.borrow_mut().push_back(path);
}

fn unsaved(cx: &mut VisualTestContext) -> bool {
    present(cx, "theme-editor-unsaved")
}

fn is_picture(settings: &ThemeSettings) -> bool {
    matches!(settings.background(), Background::Image { .. })
}

fn wait_picture(shell: &Entity<ShellView>, cx: &mut VisualTestContext) {
    wait(cx, |cx| is_picture(&staged(shell, cx)));
    settle(cx);
    wait(cx, |cx| present(cx, "theme-picture-position"));
}

fn color(text: &str) -> Rgb {
    Rgb::parse(text).expect("color")
}

/// Closes the pop-up as a press outside it does.
fn close_pop_up(cx: &mut VisualTestContext) {
    click_and_settle(cx, "theme-editor-slide");
}

/// Replaces the code in the open pop-up.
fn type_code(cx: &mut VisualTestContext, code: &str) {
    click_and_settle(cx, "color-code");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(code);
    settle(cx);
}

#[gpui::test]
fn a_suggested_color_shows_on_the_slide_and_is_saved(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "appearance-color");
    let id = appearance(&shell, vcx);
    let open = editor(&shell, vcx);
    wait(vcx, |cx| {
        open.read_with(cx, |editor, cx| editor.frame(cx).is_some())
    });
    let before = open.read_with(vcx, |editor, cx| editor.frame(cx));

    click_and_settle(vcx, "theme-color-labels");
    assert!(present(vcx, "color-picker"));
    click_and_settle(vcx, "color-swatch-Sky");

    assert_eq!(staged(&shell, vcx).colors().accent, color("#9fd0f0"));
    wait(vcx, |cx| {
        open.read_with(cx, |editor, cx| editor.frame(cx) != before)
    });
    close_pop_up(vcx);
    assert!(!present(vcx, "color-picker"));
    press(vcx, "ctrl-s");
    wait_toast(&shell, "Parish Dark saved", vcx);
    assert_eq!(
        stored(&slot, id, vcx).theme.settings(),
        &staged(&shell, vcx)
    );
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn escape_puts_the_color_back_and_closing_otherwise_keeps_it(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "appearance-escape");
    appearance(&shell, vcx);
    let before = staged(&shell, vcx);

    click_and_settle(vcx, "theme-color-text");
    click_and_settle(vcx, "color-swatch-Yellow");
    click_and_settle(vcx, "color-swatch-Sky");
    press(vcx, "escape");
    settle(vcx);
    assert!(!present(vcx, "color-picker"));
    assert_eq!(staged(&shell, vcx), before);
    assert!(!unsaved(vcx));

    click_and_settle(vcx, "theme-color-text");
    click_and_settle(vcx, "color-swatch-Yellow");
    close_pop_up(vcx);
    assert!(!present(vcx, "color-picker"));
    assert_eq!(staged(&shell, vcx).colors().text, color("#ffe45c"));
    press(vcx, "ctrl-z");
    settle(vcx);
    assert_eq!(staged(&shell, vcx), before);
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn one_stretch_of_dragging_in_the_field_is_one_undo_step(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "appearance-drag");
    appearance(&shell, vcx);
    let before = staged(&shell, vcx);
    click_and_settle(vcx, "theme-color-labels");
    let field = vcx.debug_bounds("color-field").expect("field");
    let at = |x: f32, y: f32| {
        point(
            field.left() + field.size.width * x,
            field.top() + field.size.height * y,
        )
    };

    let held = Modifiers::default();
    vcx.simulate_mouse_down(at(0.2, 0.2), MouseButton::Left, held);
    let pressed = staged(&shell, vcx);
    for step in [0.4, 0.6, 0.8] {
        vcx.simulate_mouse_move(at(step, 0.3), Some(MouseButton::Left), held);
        vcx.run_until_parked();
    }
    vcx.simulate_mouse_up(at(0.8, 0.3), MouseButton::Left, held);
    settle(vcx);

    assert_ne!(pressed, before, "the press picks a color");
    assert_ne!(staged(&shell, vcx), pressed, "dragging goes on picking");
    close_pop_up(vcx);
    press(vcx, "ctrl-z");
    settle(vcx);
    assert_eq!(staged(&shell, vcx), before);
    assert!(!unsaved(vcx));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn the_arrow_keys_move_in_the_field_and_on_the_strip(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "appearance-keys");
    appearance(&shell, vcx);
    click_and_settle(vcx, "theme-color-labels");
    // The keyboard starts on the field.
    let opened = staged(&shell, vcx).colors().accent;
    press(vcx, "shift-left");
    settle(vcx);
    let paler = staged(&shell, vcx).colors().accent;
    assert_ne!(paler, opened);
    assert!(paler.b > opened.b, "less saturated: {opened} to {paler}");

    press(vcx, "tab shift-right shift-right shift-right shift-right");
    settle(vcx);
    let turned = staged(&shell, vcx).colors().accent;
    assert!(turned.g > turned.r, "toward green: {turned}");

    press(vcx, "escape");
    settle(vcx);
    assert_eq!(staged(&shell, vcx).colors().accent, opened);
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_whole_code_is_taken_and_a_wrong_one_changes_nothing(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "appearance-code");
    appearance(&shell, vcx);
    let before = staged(&shell, vcx);
    click_and_settle(vcx, "theme-color-quiet");

    type_code(vcx, "#12");
    assert!(!present(vcx, "color-code-wrong"), "still being typed");
    type_code(vcx, "#gold");
    assert!(present(vcx, "color-code-wrong"));
    assert_eq!(staged(&shell, vcx), before);

    type_code(vcx, "#A0B0C0");
    assert!(!present(vcx, "color-code-wrong"));
    assert_eq!(staged(&shell, vcx).colors().muted, color("#a0b0c0"));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn low_contrast_is_said_in_words_and_does_not_stop_a_save(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "appearance-contrast");
    let id = appearance(&shell, vcx);
    assert!(present(vcx, "theme-contrast-text-good"));
    click_and_settle(vcx, "theme-color-text");

    type_code(vcx, "#767676");
    assert!(present(vcx, "color-verdict-low"));
    assert!(present(vcx, "theme-contrast-text-low"));
    type_code(vcx, "#333333");
    assert!(present(vcx, "color-verdict-very-low"));
    assert!(present(vcx, "theme-contrast-text-very-low"));
    // The background is judged by the color that reads worst on it.
    assert!(present(vcx, "theme-contrast-background-very-low"));

    close_pop_up(vcx);
    press(vcx, "ctrl-s");
    wait_toast(&shell, "Parish Dark saved", vcx);
    assert_eq!(
        stored(&slot, id, vcx).theme.settings().colors().text,
        color("#333333")
    );
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_picture_is_stored_by_save_and_kept_while_a_color_is_tried(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "appearance-picture");
    let picked = with_picker(&shell, vcx);
    let id = appearance(&shell, vcx);
    let before = stored(&slot, id, vcx);
    offer(&picked, &dir, "nave.png", &png());

    click_and_settle(vcx, "theme-background-picture");
    wait_picture(&shell, vcx);
    let chosen = staged(&shell, vcx);
    assert!(unsaved(vcx));
    assert!(present(vcx, "theme-picture-small"), "64 by 36 pixels");
    assert_eq!(stored(&slot, id, vcx), before, "nothing is written yet");

    click_and_settle(vcx, "theme-background-color");
    assert_eq!(
        staged(&shell, vcx).background(),
        &Background::Solid(Rgb::BLACK)
    );
    click_and_settle(vcx, "theme-background-picture");
    assert_eq!(staged(&shell, vcx), chosen);
    assert_eq!(picked.asked.get(), 1, "not asked for again");

    press(vcx, "ctrl-s");
    wait_toast(&shell, "Parish Dark saved", vcx);
    let after = stored(&slot, id, vcx);
    let asset = after.background.as_ref().expect("a stored picture").id;
    assert!(matches!(
        after.theme.settings().background(),
        Background::Image { asset: named, .. } if *named == asset
    ));
    assert_eq!(&staged(&shell, vcx), after.theme.settings());
    assert!(!unsaved(vcx));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_file_that_is_not_a_picture_is_refused_with_the_reason(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "appearance-refused");
    let picked = with_picker(&shell, vcx);
    appearance(&shell, vcx);
    let before = staged(&shell, vcx);
    offer(&picked, &dir, "notes.png", b"not a picture");

    click_and_settle(vcx, "theme-background-picture");
    wait(vcx, |cx| present(cx, "theme-picture-refused"));

    assert_eq!(staged(&shell, vcx), before);
    assert!(!unsaved(vcx));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn the_position_and_darkening_move_by_keys_and_undo_steps_back(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "appearance-position");
    let picked = with_picker(&shell, vcx);
    appearance(&shell, vcx);
    offer(&picked, &dir, "nave.png", &png());
    click_and_settle(vcx, "theme-background-picture");
    wait_picture(&shell, vcx);
    let chosen = staged(&shell, vcx);
    let focal = |settings: &ThemeSettings| match settings.background() {
        Background::Image { focal, .. } => (focal.x(), focal.y()),
        Background::Solid(_) => panic!("a picture"),
    };

    click_and_settle(vcx, "theme-picture-position");
    press(vcx, "right down down");
    settle(vcx);
    assert_eq!(focal(&staged(&shell, vcx)), (55, 60));

    click_and_settle(vcx, "theme-picture-darkening");
    assert_eq!(staged(&shell, vcx).background().darkening(), 50);
    press(vcx, "right");
    settle(vcx);
    assert_eq!(staged(&shell, vcx).background().darkening(), 55);

    press(vcx, "ctrl-z ctrl-z ctrl-z ctrl-z ctrl-z");
    settle(vcx);
    assert_eq!(staged(&shell, vcx), chosen);
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn duplicate_takes_the_chosen_picture_with_it(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "appearance-duplicate");
    let picked = with_picker(&shell, vcx);
    let id = appearance(&shell, vcx);
    let before = stored(&slot, id, vcx);
    offer(&picked, &dir, "nave.png", &png());
    click_and_settle(vcx, "theme-background-picture");
    wait_picture(&shell, vcx);

    click_and_settle(vcx, "theme-editor-duplicate");
    press(vcx, "enter");
    wait_toast(&shell, "Created Parish Dark copy.", vcx);

    let copy = editor(&shell, vcx)
        .read_with(vcx, |editor, _| editor.id())
        .expect("a parish Theme");
    assert_ne!(copy, id);
    assert!(stored(&slot, copy, vcx).background.is_some());
    assert_eq!(stored(&slot, id, vcx), before);
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_missing_picture_is_said_and_another_can_take_its_place(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "appearance-missing");
    let picked = with_picker(&shell, vcx);
    let id = appearance(&shell, vcx);
    offer(&picked, &dir, "nave.png", &png());
    click_and_settle(vcx, "theme-background-picture");
    wait_picture(&shell, vcx);
    press(vcx, "ctrl-s");
    wait_toast(&shell, "Parish Dark saved", vcx);
    let first = stored(&slot, id, vcx);
    std::fs::remove_dir_all(dir.join("assets")).expect("removed");
    std::fs::create_dir(dir.join("assets")).expect("made again");
    click_and_settle(vcx, "theme-editor-back");

    click_and_settle(vcx, "theme-open-Parish Dark");
    click_and_settle(vcx, "tab-1");
    wait(vcx, |cx| present(cx, "theme-picture-missing"));

    offer(&picked, &dir, "altar.png", &png());
    click_and_settle(vcx, "theme-picture-replace");
    wait(vcx, |cx| !present(cx, "theme-picture-missing"));
    press(vcx, "ctrl-s");
    wait(vcx, |cx| {
        stored(&slot, id, cx).theme.revision() != first.theme.revision()
    });
    assert_ne!(stored(&slot, id, vcx).background, first.background);

    click_and_settle(vcx, "theme-picture-remove");
    assert_eq!(
        staged(&shell, vcx).background(),
        &Background::Solid(Rgb::BLACK)
    );
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn ordo_black_shows_its_appearance_to_be_read_only(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "appearance-ordo-black");
    let picked = with_picker(&shell, vcx);
    click_and_settle(vcx, "theme-open-Ordo Black");
    click_and_settle(vcx, "tab-1");
    for selector in [
        "theme-color-text",
        "theme-color-labels",
        "theme-color-quiet",
        "theme-color-background",
    ] {
        assert!(present(vcx, selector), "{selector}");
    }

    click_and_settle(vcx, "theme-color-text");
    click_and_settle(vcx, "theme-background-picture");

    assert!(!present(vcx, "color-picker"));
    assert_eq!(picked.asked.get(), 0);
    assert_eq!(&staged(&shell, vcx), ordo_black().settings());
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn the_pop_up_stays_in_the_window_and_leaves_the_slide_in_view(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "appearance-narrow");
    vcx.simulate_resize(size(px(1366.0), px(768.0)));
    settle(vcx);
    appearance(&shell, vcx);
    click_and_settle(vcx, "theme-color-quiet");

    let popup = vcx.debug_bounds("overlay-Quiet text").expect("pop-up");
    let slide = vcx.debug_bounds("theme-editor-slide").expect("slide");
    assert!(popup.left() >= px(0.0) && popup.right() <= px(1366.0));
    assert!(popup.top() >= px(0.0) && popup.bottom() <= px(768.0));
    assert!(
        popup.left() >= slide.left() + slide.size.width / 2.0,
        "half of the slide or more is left in view"
    );
    press(vcx, "escape");
    settle(vcx);

    press(vcx, "ctrl-= ctrl-= ctrl-= ctrl-=");
    settle(vcx);
    // Not by a click: at this size the row is further down the page.
    let open = editor(&shell, vcx);
    vcx.update(|window, cx| {
        open.update(cx, |editor, cx| editor.open_quiet_color(window, cx));
    });
    settle(vcx);
    let popup = vcx.debug_bounds("overlay-Quiet text").expect("pop-up");
    assert!(popup.left() >= px(0.0) && popup.right() <= px(1366.0));
    close(vcx, &slot, &dir);
}
