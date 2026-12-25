//! Behaviour of the Appearance settings through the shell that hosts the
//! editor, over a real parish store.

use std::{cell::RefCell, path::PathBuf, rc::Rc};

use domain::themes::{Background, Rgb, ThemeSettings, ordo_black};
use gpui::{App, Modifiers, MouseButton, Task, point};

use super::super::store::ThemeWrite;
use super::*;
use crate::{songs::import_review::FilePicker, themes::editor::ThemeEditor};

/// Answers each request for a file with the next of these paths.
#[derive(Default)]
pub(super) struct Picked {
    paths: RefCell<VecDeque<PathBuf>>,
    /// Answers the next request once a path is sent.
    later: RefCell<Option<async_channel::Receiver<PathBuf>>>,
    asked: Cell<usize>,
}

impl FilePicker for Picked {
    fn pick(&self, _: bool, cx: &mut App) -> Task<Option<Vec<PathBuf>>> {
        self.asked.set(self.asked.get() + 1);
        if let Some(later) = self.later.borrow_mut().take() {
            return cx.spawn(async move |_| later.recv().await.ok().map(|path| vec![path]));
        }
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

pub(super) fn with_picker(shell: &Entity<ShellView>, cx: &mut VisualTestContext) -> Rc<Picked> {
    let picked = Rc::new(Picked::default());
    let installed: Rc<dyn FilePicker> = picked.clone();
    shell.update(cx, |shell, cx| shell.set_picker(installed, cx));
    picked
}

/// Writes `bytes` as a file the picker answers with next.
pub(super) fn offer(picked: &Picked, dir: &Path, name: &str, bytes: &[u8]) {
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

pub(super) fn wait_picture(shell: &Entity<ShellView>, cx: &mut VisualTestContext) {
    wait(cx, |cx| is_picture(&staged(shell, cx)));
    settle(cx);
    // Both pictures here are small, which the first drawing of one says.
    wait(cx, |cx| present(cx, "theme-picture-small"));
}

/// A square picture, which has to be cropped to fill a slide.
pub(super) fn tall_png() -> Vec<u8> {
    let pixels = image::RgbImage::from_fn(64, 64, |x, y| image::Rgb([x as u8, y as u8, 90]));
    let mut bytes = Vec::new();
    pixels
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .expect("encoded");
    bytes
}

/// Presses `key` and keeps it down long enough to repeat.
fn keep_down(cx: &mut VisualTestContext, key: &str, repeats: usize) {
    let keystroke = gpui::Keystroke::parse(key).expect("key");
    for is_held in std::iter::once(false).chain(std::iter::repeat_n(true, repeats)) {
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held,
            prefer_character_input: false,
        });
        cx.run_until_parked();
    }
    cx.simulate_event(gpui::KeyUpEvent { keystroke });
    settle(cx);
}

fn color(text: &str) -> Rgb {
    Rgb::parse(text).expect("color")
}

/// Closes the pop-up as a press outside it does.
pub(super) fn close_pop_up(cx: &mut VisualTestContext) {
    click_and_settle(cx, "theme-editor-slide");
}

/// Replaces the code in the open pop-up.
pub(super) fn type_code(cx: &mut VisualTestContext, code: &str) {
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
    assert!(
        !present(vcx, "theme-picture-position"),
        "a 16:9 picture shows whole"
    );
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
    offer(&picked, &dir, "nave.png", &tall_png());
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
    assert!(popup.top() >= px(0.0) && popup.bottom() <= px(768.0));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_key_kept_down_is_one_undo_step(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "appearance-held");
    let picked = with_picker(&shell, vcx);
    appearance(&shell, vcx);
    let before = staged(&shell, vcx);
    click_and_settle(vcx, "theme-color-labels");
    keep_down(vcx, "left", 3);
    close_pop_up(vcx);
    assert_ne!(staged(&shell, vcx), before);
    press(vcx, "ctrl-z");
    settle(vcx);
    assert_eq!(staged(&shell, vcx), before);

    offer(&picked, &dir, "nave.png", &png());
    click_and_settle(vcx, "theme-background-picture");
    wait_picture(&shell, vcx);
    click_and_settle(vcx, "theme-picture-darkening");
    let pressed = staged(&shell, vcx);
    keep_down(vcx, "right", 3);
    assert_eq!(staged(&shell, vcx).background().darkening(), 70);
    press(vcx, "ctrl-z");
    settle(vcx);
    assert_eq!(staged(&shell, vcx), pressed);
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn escape_after_a_picture_arrived_keeps_it_and_undo_still_reaches_back(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "appearance-late");
    let picked = with_picker(&shell, vcx);
    appearance(&shell, vcx);
    let before = staged(&shell, vcx);
    let path = dir.join("nave.png");
    std::fs::write(&path, png()).expect("written");
    let (send, later) = async_channel::bounded(1);
    *picked.later.borrow_mut() = Some(later);

    click_and_settle(vcx, "theme-background-picture");
    click_and_settle(vcx, "theme-color-text");
    click_and_settle(vcx, "color-swatch-Yellow");
    send.try_send(path).expect("waited for");
    wait_picture(&shell, vcx);
    press(vcx, "escape");
    settle(vcx);

    assert!(is_picture(&staged(&shell, vcx)));
    assert_eq!(staged(&shell, vcx).colors(), before.colors());
    press(vcx, "ctrl-z");
    settle(vcx);
    assert_eq!(staged(&shell, vcx).colors().text, color("#ffe45c"));
    press(vcx, "ctrl-z ctrl-z");
    settle(vcx);
    assert_eq!(staged(&shell, vcx), before);
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn dragging_on_the_picture_moves_its_position_in_one_step(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "appearance-drag-position");
    let picked = with_picker(&shell, vcx);
    appearance(&shell, vcx);
    offer(&picked, &dir, "nave.png", &tall_png());
    click_and_settle(vcx, "theme-background-picture");
    wait_picture(&shell, vcx);
    let chosen = staged(&shell, vcx);
    let small = vcx.debug_bounds("theme-picture-position").expect("picture");
    let at = |x: f32, y: f32| {
        point(
            small.left() + small.size.width * x,
            small.top() + small.size.height * y,
        )
    };

    let held = Modifiers::default();
    vcx.simulate_mouse_down(at(0.5, 0.5), MouseButton::Left, held);
    for (x, y) in [(0.7, 0.6), (0.8, 0.7), (0.9, 0.8)] {
        vcx.simulate_mouse_move(at(x, y), Some(MouseButton::Left), held);
        vcx.run_until_parked();
    }
    vcx.simulate_mouse_up(at(0.9, 0.8), MouseButton::Left, held);
    settle(vcx);

    let Background::Image { focal, .. } = *staged(&shell, vcx).background() else {
        panic!("a picture");
    };
    assert_eq!((focal.x(), focal.y()), (90, 80));
    press(vcx, "ctrl-z");
    settle(vcx);
    assert_eq!(staged(&shell, vcx), chosen);
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_damaged_picture_is_said_to_be_damaged(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "appearance-damaged");
    let picked = with_picker(&shell, vcx);
    let id = appearance(&shell, vcx);
    offer(&picked, &dir, "nave.png", &png());
    click_and_settle(vcx, "theme-background-picture");
    wait_picture(&shell, vcx);
    press(vcx, "ctrl-s");
    wait_toast(&shell, "Parish Dark saved", vcx);
    let asset = stored(&slot, id, vcx).background.expect("a picture").id;
    let file = std::fs::read_dir(dir.join("assets"))
        .expect("assets")
        .map(|entry| entry.expect("entry").path())
        .find(|path| path.to_string_lossy().contains(&asset.to_string()))
        .expect("the asset file");
    std::fs::write(file, b"other bytes").expect("written");
    click_and_settle(vcx, "theme-editor-back");

    click_and_settle(vcx, "theme-open-Parish Dark");
    click_and_settle(vcx, "tab-1");
    wait(vcx, |cx| present(cx, "theme-picture-damaged"));

    assert!(!present(vcx, "theme-picture-missing"));
    assert!(present(vcx, "theme-contrast-text-good"), "on the fallback");
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_picture_chosen_during_a_save_stays_staged_for_the_next(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = temp_dir("appearance-during-save");
    let fake = Rc::new(Fake::default());
    *fake.themes.borrow_mut() = vec![plain_record(3)];
    let (shell, vcx) = over(cx, fake.clone());
    let picked = with_picker(&shell, vcx);
    click_and_settle(vcx, "theme-open-Parish");
    click_and_settle(vcx, "tab-1");
    offer(&picked, &dir, "nave.png", &png());
    click_and_settle(vcx, "theme-background-picture");
    wait_picture(&shell, vcx);
    let first = staged(&shell, vcx);

    let gate = hold(&fake.hold_writes);
    press(vcx, "ctrl-s");
    settle(vcx);
    offer(&picked, &dir, "altar.png", &png());
    click_and_settle(vcx, "theme-picture-replace");
    wait(vcx, |cx| staged(&shell, cx) != first);
    drop(gate);
    wait_toast(&shell, "Parish saved", vcx);

    assert!(unsaved(vcx), "the second picture is still to be saved");
    press(vcx, "ctrl-z");
    settle(vcx);
    assert!(
        !unsaved(vcx),
        "the first is the saved one by its new identity"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui::test]
fn a_saved_themes_card_says_its_picture_is_being_updated_until_it_is(cx: &mut TestAppContext) {
    let fake = Rc::new(Fake::default());
    let held_record = pictured_record();
    let (id, revision) = (held_record.theme.id(), held_record.theme.revision());
    let changed = settings(&[64], held_record.theme.settings().background().clone());
    *fake.themes.borrow_mut() = vec![held_record];
    let (shell, vcx) = over(cx, fake.clone());
    wait(vcx, |cx| has_picture(&shell, Some(id), cx));
    assert!(!present(vcx, "chip-Updating picture"));

    let gate = hold(&fake.hold_pictures);
    let store = library(&shell, vcx).read_with(vcx, |library, _| library.store().clone());
    let save = ThemeWrite::Save(id, Box::new(changed), None, revision);
    store
        .update(vcx, |store, cx| store.write(save, cx))
        .detach();
    settle(vcx);
    assert!(present(vcx, "chip-Updating picture"));

    drop(gate);
    wait(vcx, |cx| !present(cx, "chip-Updating picture"));
}

#[gpui::test]
fn contrast_over_a_picture_is_being_checked_until_the_slide_is_drawn(cx: &mut TestAppContext) {
    let fake = Rc::new(Fake::default());
    *fake.themes.borrow_mut() = vec![pictured_record()];
    let (_shell, vcx) = over(cx, fake.clone());
    let gate = hold(&fake.hold_pictures);
    click_and_settle(vcx, "theme-open-Parish");
    click_and_settle(vcx, "tab-1");

    assert!(present(vcx, "theme-contrast-text-checking"));

    drop(gate);
    wait(vcx, |cx| present(cx, "theme-picture-missing"));
    assert!(!present(vcx, "theme-contrast-text-checking"), "judged now");
}

#[gpui::test]
fn a_picture_that_cannot_be_read_is_not_called_missing(cx: &mut TestAppContext) {
    let fake = Rc::new(Fake::default());
    *fake.themes.borrow_mut() = vec![pictured_record()];
    let (_shell, vcx) = over(cx, fake.clone());
    fake.picture_answers
        .borrow_mut()
        .push_back(Err(StorageError::Busy));
    click_and_settle(vcx, "theme-open-Parish");
    click_and_settle(vcx, "tab-1");

    wait(vcx, |cx| present(cx, "theme-picture-unread"));
    assert!(!present(vcx, "theme-picture-missing"));
}
