//! The Parish page through the shell, by keyboard, over a real store in a
//! temporary folder, at 1366x768 and 200% text.

use std::{cell::Cell, path::PathBuf, rc::Rc, time::Duration};

use domain::{
    civil::CivilDate,
    mass_planning::{CelebrationDetails, MassDefaults},
};
use gpui::{Entity, FocusHandle, Focusable as _, TestAppContext, VisualTestContext, px, size};
use storage::{SeenDefaults, StorageError};
use ui::environment::{EnvironmentChange, InterfaceScale};

use super::{Load, ParishPage, ParishSource};
use crate::{
    BUILD_IDENTITY,
    shell::{ShellView, rail::Destination},
    songs::{
        StorageSlot,
        choirs::tests::{click, open_parish, present, temp_dir},
    },
    themes::runtime::StoreFuture,
};

/// The real store, which a test can make refuse writes or read as damaged.
/// The damage is faked: `storage` keeps its database driver to itself, so a
/// test here can't break real rows.
#[derive(Default)]
struct Faulty {
    slot: StorageSlot,
    fail: Cell<bool>,
    damaged: Cell<bool>,
    /// How many writes were asked for.
    writes: Cell<usize>,
}

impl ParishSource for Faulty {
    fn name(&self) -> StoreFuture<Option<String>> {
        self.slot.name()
    }

    fn defaults(&self) -> StoreFuture<MassDefaults> {
        if self.damaged.get() {
            return Box::pin(async { Err(StorageError::DamagedParishDefaults) });
        }
        self.slot.defaults()
    }

    fn replace(&self, seen: SeenDefaults, new: MassDefaults) -> StoreFuture<()> {
        self.writes.set(self.writes.get() + 1);
        if self.fail.get() {
            return Box::pin(async { Err(StorageError::WorkerUnavailable) });
        }
        // The stored rows are sound here, so starting again replaces them as
        // they are.
        if seen == SeenDefaults::Damaged && self.damaged.replace(false) {
            let slot = self.slot.clone();
            return Box::pin(async move {
                let stored = slot.defaults().await?;
                slot.replace(SeenDefaults::Read(stored), new).await
            });
        }
        if self.damaged.get() {
            return Box::pin(async { Err(StorageError::DamagedParishDefaults) });
        }
        self.slot.replace(seen, new)
    }
}

struct Open<'a> {
    shell: Entity<ShellView>,
    vcx: &'a mut VisualTestContext,
    source: Rc<Faulty>,
    dir: PathBuf,
}

/// Settings over a fresh parish, after `prepare` has had the source.
fn open<'a>(
    cx: &'a mut TestAppContext,
    tag: &str,
    prepare: impl FnOnce(&mut TestAppContext, &Faulty),
) -> Open<'a> {
    cx.executor().allow_parking();
    let dir = temp_dir(tag);
    let (slot, store) = open_parish(cx, &dir);
    let source = Rc::new(Faulty {
        slot,
        ..Faulty::default()
    });
    prepare(cx, &source);
    cx.update(crate::init_ui).expect("ui");
    let used = source.clone();
    let (shell, vcx) = cx.add_window_view(|window, cx| {
        let mut shell = ShellView::new(BUILD_IDENTITY, window, cx);
        shell.set_library_store(store, window, cx);
        shell.set_parish_source(used, window, cx);
        shell.change_from_settings(EnvironmentChange::SetScale(InterfaceScale::Percent200), cx);
        shell.open(Destination::Settings, window, cx);
        window.activate_window();
        let focus = shell.focus_handle(cx);
        window.focus(&focus, cx);
        shell
    });
    vcx.simulate_resize(size(px(1366.0), px(768.0)));
    vcx.run_until_parked();
    let mut page = Open {
        shell,
        vcx,
        source,
        dir,
    };
    page.wait(
        |page, vcx| match page.read_with(vcx, |page, _| page.load()) {
            Load::Loading => Err("still loading".to_owned()),
            _ => Ok(()),
        },
    );
    page
}

fn nothing(_: &mut TestAppContext, _: &Faulty) {}

impl Open<'_> {
    fn page(&mut self) -> Entity<ParishPage> {
        self.shell
            .read_with(self.vcx, |shell, _| shell.parish().clone())
    }

    /// Lets the storage worker and the foreground catch up until `state` holds.
    #[track_caller]
    fn wait(
        &mut self,
        mut state: impl FnMut(&Entity<ParishPage>, &mut VisualTestContext) -> Result<(), String>,
    ) {
        let page = self.page();
        let mut seen = String::new();
        for _ in 0..400 {
            self.vcx.run_until_parked();
            match state(&page, self.vcx) {
                Ok(()) => return,
                Err(saw) => seen = saw,
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("the state never came; last seen: {seen}");
    }

    /// Presses and releases each key: a button answers on the release.
    fn press(&mut self, keys: &str) {
        for key in keys.split_whitespace() {
            let keystroke = gpui::Keystroke::parse(key).expect("key");
            self.vcx.simulate_event(gpui::KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            self.vcx.simulate_event(gpui::KeyUpEvent { keystroke });
            self.vcx.run_until_parked();
        }
    }

    /// Lets what is leaving the screen go: a closing dialog holds Tab, and
    /// its exit is timed on the executor's clock.
    fn settle(&mut self) {
        for _ in 0..10 {
            self.vcx.executor().advance_clock(Duration::from_millis(60));
            self.vcx.update(|window, _| window.refresh());
            self.vcx.run_until_parked();
        }
    }

    /// Answers the open dialog with `keys`.
    fn answer(&mut self, keys: &str) {
        self.press(keys);
        self.settle();
    }

    fn typed(&mut self, text: &str) {
        self.vcx.simulate_input(text);
        self.vcx.run_until_parked();
    }

    /// Tabs until `focus` has the keyboard.
    #[track_caller]
    fn tab_to(&mut self, focus: &FocusHandle) {
        for _ in 0..120 {
            if self.vcx.update(|window, _| focus.is_focused(window)) {
                return;
            }
            self.press("tab");
        }
        panic!("Tab never reached the control");
    }

    fn reach_add(&mut self) {
        let page = self.page();
        let focus = page.read_with(self.vcx, |page, cx| page.add.focus_handle(cx));
        self.tab_to(&focus);
    }

    fn reach_location(&mut self) {
        let page = self.page();
        let focus = page.read_with(self.vcx, |page, cx| page.location.focus_handle(cx));
        self.tab_to(&focus);
    }

    fn reach_name(&mut self, name: &str) {
        let page = self.page();
        let focus = page.update(self.vcx, |page, cx| page.row_focus(name, cx));
        self.tab_to(&focus.name);
    }

    /// F6 until the region called `name` has the keyboard.
    #[track_caller]
    fn reach_region(&mut self, name: &str) {
        for _ in 0..8 {
            let held = self.shell.update_in(self.vcx, |shell, window, cx| {
                shell.focused_region(window, cx)
            });
            if held.as_deref() == Some(name) {
                return;
            }
            self.press("f6");
        }
        panic!("F6 never reached {name}");
    }

    fn add(&mut self, name: &str) {
        self.reach_add();
        self.typed(name);
        self.press("enter");
    }

    fn add_field(&mut self) -> String {
        let page = self.page();
        page.read_with(self.vcx, |page, cx| page.add.value(cx).to_string())
    }

    fn stored(&mut self) -> MassDefaults {
        let read = self.source.slot.defaults();
        self.vcx
            .foreground_executor()
            .block_test(read)
            .expect("read")
    }

    #[track_caller]
    fn wait_stored(&mut self, names: &[&str], default: Option<&str>, location: Option<&str>) {
        let slot = self.source.slot.clone();
        self.wait(|_, vcx| {
            let read = slot.defaults();
            let stored = vcx.foreground_executor().block_test(read).expect("read");
            let same = stored.presiders() == names
                && stored.default_presider() == default
                && stored.location() == location;
            same.then_some(()).ok_or_else(|| format!("{stored:?}"))
        });
    }

    /// Changes the stored presiders behind the page's back.
    fn change_elsewhere(&mut self, name: &str) {
        let seen = SeenDefaults::Read(self.stored());
        let mut other = MassDefaults::default();
        other.add_presider(name).expect("name");
        let written = self.source.slot.replace(seen, other);
        self.vcx
            .foreground_executor()
            .block_test(written)
            .expect("written");
    }

    /// Asks to close the window and confirms **Quit**.
    fn quit(&mut self) {
        let allowed = self
            .shell
            .update_in(self.vcx, |shell, window, cx| shell.allow_close(window, cx));
        assert!(!allowed, "the close always asks first");
        self.vcx.run_until_parked();
        self.press("enter");
    }

    fn quit_confirmed(&mut self) -> bool {
        self.shell
            .read_with(self.vcx, |shell, _| shell.quit_confirmed())
    }

    fn close(self) {
        let outcome = self
            .vcx
            .foreground_executor()
            .block_test(self.source.slot.shutdown());
        assert!(outcome.is_some());
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[gpui::test]
fn the_pages_are_walked_by_keyboard_and_f6_goes_between_the_list_and_the_page(
    cx: &mut TestAppContext,
) {
    let mut open = open(cx, "parish-pages", nothing);
    assert!(present(open.vcx, "parish-page"), "Parish shows first");
    open.reach_region("Primary list");
    open.press("down");
    assert!(present(open.vcx, "settings-panel"));
    open.press("home");
    assert!(present(open.vcx, "parish-page"));
    open.press("end");
    assert!(present(open.vcx, "parish-page"), "reaching the link stays");
    open.press("up");
    assert!(present(open.vcx, "settings-panel"));
    open.reach_region("Main editor");
    open.reach_region("Primary list");
    open.press("end enter");
    open.shell.read_with(open.vcx, |shell, _| {
        assert_eq!(shell.destination(), Destination::Diagnostics);
    });
    open.close();
}

#[gpui::test]
fn regular_presiders_are_added_renamed_ordered_chosen_and_removed_with_undo(
    cx: &mut TestAppContext,
) {
    let mut open = open(cx, "parish-presiders", nothing);
    open.add("Fr. Reyes");
    open.wait_stored(&["Fr. Reyes"], None, None);
    // Enter on the Add button adds once and says nothing.
    open.reach_add();
    open.typed("Fr. Cruz");
    open.press("tab enter");
    open.wait_stored(&["Fr. Reyes", "Fr. Cruz"], None, None);
    assert!(!present(open.vcx, "parish-add-refused"));

    open.reach_name("Fr. Cruz");
    open.press("tab tab enter");
    open.wait_stored(&["Fr. Reyes", "Fr. Cruz"], Some("Fr. Cruz"), None);

    open.reach_name("Fr. Cruz");
    open.press("alt-up");
    open.wait_stored(&["Fr. Cruz", "Fr. Reyes"], Some("Fr. Cruz"), None);
    open.press("alt-down");
    open.wait_stored(&["Fr. Reyes", "Fr. Cruz"], Some("Fr. Cruz"), None);

    open.reach_name("Fr. Reyes");
    open.press("tab enter");
    open.typed("Fr. Santos");
    open.press("enter");
    open.wait_stored(&["Fr. Santos", "Fr. Cruz"], Some("Fr. Cruz"), None);

    // The last row's Remove is the stop before the add field.
    open.reach_add();
    open.press("shift-tab enter");
    open.wait_stored(&["Fr. Santos"], None, None);
    click(open.vcx, "button-Undo");
    open.settle();
    open.wait_stored(&["Fr. Santos", "Fr. Cruz"], Some("Fr. Cruz"), None);
    let page = open.page();
    let back = page.update(open.vcx, |page, cx| page.row_focus("Fr. Cruz", cx));
    assert!(
        open.vcx.update(|window, _| back.name.is_focused(window)),
        "focus goes to the returned row"
    );

    // Undo leaves a default chosen since the removal alone.
    open.reach_add();
    open.press("shift-tab enter");
    open.wait_stored(&["Fr. Santos"], None, None);
    open.reach_name("Fr. Santos");
    open.press("tab tab enter");
    open.wait_stored(&["Fr. Santos"], Some("Fr. Santos"), None);
    click(open.vcx, "button-Undo");
    open.settle();
    open.wait_stored(&["Fr. Santos", "Fr. Cruz"], Some("Fr. Santos"), None);

    open.reach_name("Fr. Santos");
    open.press("tab tab enter");
    open.wait_stored(&["Fr. Santos", "Fr. Cruz"], None, None);

    open.reach_location();
    open.typed("Main church");
    open.vcx
        .executor()
        .advance_clock(Duration::from_millis(1100));
    open.wait_stored(&["Fr. Santos", "Fr. Cruz"], None, Some("Main church"));
    open.close();
}

#[gpui::test]
fn tab_moves_on_from_a_toasts_undo_and_shift_tab_goes_back(cx: &mut TestAppContext) {
    let mut open = open(cx, "parish-toast-tab", nothing);
    open.add("Fr. Reyes");
    open.wait_stored(&["Fr. Reyes"], None, None);
    // Remove, the last row's last button.
    open.reach_add();
    open.press("shift-tab enter");
    open.wait_stored(&[], None, None);
    open.settle();
    assert!(present(open.vcx, "button-Undo"));

    // A toast is drawn over the page, so its Undo is the window's last stop.
    let focused = |open: &mut Open| open.vcx.update(|window, cx| window.focused(cx));
    open.vcx.update(|window, cx| {
        window.blur(cx);
        window.focus_prev(cx);
    });
    let undo = focused(&mut open);
    open.press("tab");
    assert!(focused(&mut open) != undo, "Tab stayed on Undo");
    open.press("shift-tab");
    assert!(focused(&mut open) == undo);
    open.press("enter");
    open.wait_stored(&["Fr. Reyes"], None, None);
    open.close();
}

#[gpui::test]
fn a_blank_or_doubled_name_is_refused_in_words_and_stays_typed(cx: &mut TestAppContext) {
    let mut open = open(cx, "parish-refused", nothing);
    open.reach_add();
    open.press("enter");
    assert!(present(open.vcx, "parish-add-refused"));
    open.add("Fr. Reyes");
    open.add("fr. reyes");
    assert!(present(open.vcx, "parish-add-refused"));
    assert_eq!(open.add_field(), "fr. reyes");
    open.press("ctrl-a backspace");
    open.add("Fr. Cruz");
    open.wait_stored(&["Fr. Reyes", "Fr. Cruz"], None, None);

    open.reach_name("Fr. Cruz");
    open.press("tab enter");
    open.typed("Fr. Reyes");
    open.press("enter");
    assert!(present(open.vcx, "parish-rename-refused"));
    let page = open.page();
    page.read_with(open.vcx, |page, cx| {
        assert_eq!(page.rename.value(cx).as_ref(), "Fr. Reyes");
    });
    open.press("escape");
    assert!(!present(open.vcx, "parish-rename-refused"));
    open.wait_stored(&["Fr. Reyes", "Fr. Cruz"], None, None);
    open.close();
}

#[gpui::test]
fn a_failed_save_keeps_what_was_typed_and_retry_writes_it(cx: &mut TestAppContext) {
    let mut open = open(cx, "parish-failed", nothing);
    open.source.fail.set(true);
    open.add("Fr. Reyes");
    assert!(present(open.vcx, "button-Retry save"));
    assert!(present(open.vcx, "parish-presider-0"), "the name stays");
    open.wait_stored(&[], None, None);
    // The list is held, so the next name waits in its field.
    open.add("Fr. Cruz");
    assert!(present(open.vcx, "parish-add-refused"));
    assert_eq!(open.add_field(), "Fr. Cruz");

    open.quit();
    assert!(!open.quit_confirmed(), "quitting asks before losing it");
    open.answer("escape");

    open.reach_add();
    open.press("ctrl-a backspace");
    open.source.fail.set(false);
    open.reach_name("Fr. Reyes");
    open.press("shift-tab enter");
    open.wait_stored(&["Fr. Reyes"], None, None);
    open.close();
}

#[gpui::test]
fn a_change_made_elsewhere_is_never_written_over_or_quit_past(cx: &mut TestAppContext) {
    let mut open = open(cx, "parish-elsewhere", nothing);
    open.add("Fr. Reyes");
    open.wait_stored(&["Fr. Reyes"], None, None);
    open.change_elsewhere("Fr. Other");

    // Remove, the last row's last button.
    open.reach_add();
    open.press("shift-tab enter");
    open.wait(|page, vcx| {
        let conflicted = page.read_with(vcx, |page, _| page.conflicted());
        conflicted
            .then_some(())
            .ok_or_else(|| "no conflict".to_owned())
    });
    assert!(present(open.vcx, "parish-conflict"));
    assert!(!present(open.vcx, "parish-presider-0"), "the draft stays");
    open.wait_stored(&["Fr. Other"], None, None);

    open.quit();
    assert!(!open.quit_confirmed());
    assert!(!present(open.vcx, "button-Retry save"));
    open.answer("escape");
    let page = open.page();
    page.update(open.vcx, |page, cx| page.retry_save(cx));
    open.vcx.run_until_parked();
    open.quit();
    assert!(!open.quit_confirmed(), "a retry does not slip past");
    open.answer("escape");
    open.wait_stored(&["Fr. Other"], None, None);

    // **Discard my changes and reload** is the stop before the add field.
    open.reach_add();
    open.press("shift-tab enter");
    open.wait(|page, vcx| {
        let shown = page.read_with(vcx, |page, cx| {
            (page.conflicted(), page.draft(cx).presiders().to_vec())
        });
        (shown == (false, vec!["Fr. Other".to_owned()]))
            .then_some(())
            .ok_or_else(|| format!("{shown:?}"))
    });
    open.close();
}

#[gpui::test]
fn damaged_defaults_say_so_and_start_again_asks_first(cx: &mut TestAppContext) {
    let mut open = open(cx, "parish-damaged", |cx, source| {
        let mut held = MassDefaults::default();
        held.add_presider("Fr. Reyes").expect("name");
        let seen = SeenDefaults::Read(MassDefaults::default());
        let written = source.slot.replace(seen, held);
        cx.foreground_executor()
            .block_test(written)
            .expect("written");
        source.damaged.set(true);
    });
    assert!(present(open.vcx, "parish-damaged"));
    open.reach_region("Main editor");
    open.press("enter");
    let asked = open
        .shell
        .read_with(open.vcx, |shell, cx| shell.overlays().depth(cx));
    assert_eq!(asked, 1, "a question comes first");
    assert!(open.source.damaged.get(), "nothing is replaced yet");
    open.answer("escape");
    open.reach_region("Main editor");
    open.press("enter");
    // The dialog starts on Cancel.
    open.answer("left enter");
    open.wait(|page, vcx| {
        let load = page.read_with(vcx, |page, _| page.load());
        (load == Load::Ready)
            .then_some(())
            .ok_or_else(|| format!("{load:?}"))
    });
    open.wait_stored(&[], None, None);

    // Damage found by a save shows the same way, with nothing to retry.
    open.source.damaged.set(true);
    open.add("Fr. Cruz");
    assert!(present(open.vcx, "parish-damaged"));
    assert!(!present(open.vcx, "button-Retry save"));
    open.close();
}

#[gpui::test]
fn add_mass_holds_the_new_defaults_after_a_save(cx: &mut TestAppContext) {
    let mut open = open(cx, "parish-masses", |cx, source| {
        let date = CivilDate::parse("2099-11-02").expect("date");
        let details = CelebrationDetails::new(date, "All Souls");
        let made = source
            .slot
            .with(|storage| storage.create_celebration(details))
            .expect("open");
        cx.foreground_executor()
            .block_test(made)
            .expect("celebration");
    });
    open.add("Fr. Reyes");
    open.reach_name("Fr. Reyes");
    open.press("tab tab enter");
    open.reach_location();
    open.typed("Main church");
    let shell = open.shell.clone();
    shell.update_in(open.vcx, |shell, window, cx| {
        shell.open(Destination::Masses, window, cx);
    });
    open.wait_stored(&["Fr. Reyes"], Some("Fr. Reyes"), Some("Main church"));
    // The lists' read is several questions, each asked after the last answer.
    for _ in 0..8 {
        open.stored();
        open.vcx.run_until_parked();
    }
    click(open.vcx, "add-first-mass-All Souls");
    let masses = shell.read_with(open.vcx, |shell, _| shell.masses().clone());
    let held = masses.read_with(open.vcx, |masses, cx| masses.add_mass_names(cx));
    assert_eq!(
        held,
        Some(("Fr. Reyes".to_owned(), "Main church".to_owned()))
    );
    open.close();
}

#[gpui::test]
fn manage_choirs_opens_the_choirs_of_the_library_and_keeps_what_was_typed(cx: &mut TestAppContext) {
    let mut open = open(cx, "parish-choirs", nothing);
    open.reach_location();
    open.typed("Chapel");
    open.press("tab");
    assert!(present(open.vcx, "button-Manage Choirs"));
    open.press("enter");
    open.settle();
    let shell = open.shell.clone();
    let at = shell.read_with(open.vcx, |shell, cx| {
        (shell.destination(), shell.local_view(cx))
    });
    assert_eq!(at, (Destination::Library, Some("Choirs")));
    open.wait_stored(&[], None, Some("Chapel"));
    open.close();
}

#[gpui::test]
fn leaving_and_presenting_write_what_is_being_typed_at_once(cx: &mut TestAppContext) {
    let mut open = open(cx, "parish-leaving", nothing);
    open.reach_location();
    open.typed("Chapel");
    let shell = open.shell.clone();
    let source = open.source.clone();
    // Asked inside the same turn, before a blur or a timer could write it.
    shell.update_in(open.vcx, |shell, window, cx| {
        let before = source.writes.get();
        shell.open(Destination::Masses, window, cx);
        assert_eq!(source.writes.get(), before + 1);
    });
    open.wait_stored(&[], None, Some("Chapel"));

    shell.update_in(open.vcx, |shell, window, cx| {
        shell.open(Destination::Settings, window, cx);
    });
    open.vcx.run_until_parked();
    open.reach_add();
    open.typed("Fr. Reyes");
    shell.update_in(open.vcx, |shell, window, cx| {
        let before = source.writes.get();
        shell.enter_presenter(window, cx);
        assert_eq!(source.writes.get(), before + 1);
    });
    open.wait_stored(&["Fr. Reyes"], None, Some("Chapel"));
    open.close();
}

#[gpui::test]
fn quitting_writes_what_is_typed_and_asks_about_a_refused_name(cx: &mut TestAppContext) {
    let mut open = open(cx, "parish-quit", nothing);
    open.add("Fr. Reyes");
    open.wait_stored(&["Fr. Reyes"], None, None);
    open.typed("fr. reyes");
    open.quit();
    assert!(!open.quit_confirmed());
    assert!(present(open.vcx, "button-Keep editing"));
    open.press("escape");
    assert_eq!(open.add_field(), "fr. reyes");

    open.reach_add();
    open.press("ctrl-a backspace");
    open.reach_location();
    open.typed("Hall");
    open.quit();
    open.wait_stored(&["Fr. Reyes"], None, Some("Hall"));
    let shell = open.shell.clone();
    open.wait(|_, vcx| {
        let done = shell.read_with(vcx, |shell, _| shell.quit_confirmed());
        done.then_some(()).ok_or_else(|| "not quitting".to_owned())
    });
}
