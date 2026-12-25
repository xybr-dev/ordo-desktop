//! The Parish page through the shell, by keyboard, over a real store in a
//! temporary folder, at 1366x768 and 200% text.

use std::{cell::Cell, path::PathBuf, rc::Rc, time::Duration};

use domain::mass_planning::MassDefaults;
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
#[derive(Default)]
struct Faulty {
    slot: StorageSlot,
    fail: Cell<bool>,
    damaged: Cell<bool>,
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
fn open<'a>(cx: &'a mut TestAppContext, tag: &str, prepare: impl FnOnce(&Faulty)) -> Open<'a> {
    let dir = temp_dir(tag);
    let (slot, store) = open_parish(cx, &dir);
    let source = Rc::new(Faulty {
        slot,
        ..Faulty::default()
    });
    prepare(&source);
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
    page.wait(|page, vcx| match page.read_with(vcx, |page, _| page.load) {
        Load::Loading => Err("still loading".to_owned()),
        _ => Ok(()),
    });
    page
}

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

    fn press(&mut self, keys: &str) {
        self.vcx.simulate_keystrokes(keys);
        self.vcx.run_until_parked();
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
        self.tab_to(&focus);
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

    /// Changes the stored location and presiders behind the page's back.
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
    let mut open = open(cx, "parish-pages", |_| {});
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
    let mut open = open(cx, "parish-presiders", |_| {});
    open.add("Fr. Reyes");
    open.wait_stored(&["Fr. Reyes"], None, None);
    open.add("Fr. Cruz");
    open.wait_stored(&["Fr. Reyes", "Fr. Cruz"], None, None);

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
    open.wait_stored(&["Fr. Santos", "Fr. Cruz"], Some("Fr. Cruz"), None);

    open.reach_name("Fr. Cruz");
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
fn a_blank_or_doubled_name_is_refused_in_words_and_stays_typed(cx: &mut TestAppContext) {
    let mut open = open(cx, "parish-refused", |_| {});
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
    let mut open = open(cx, "parish-failed", |_| {});
    open.source.fail.set(true);
    open.add("Fr. Reyes");
    assert!(present(open.vcx, "button-Retry save"));
    assert!(present(open.vcx, "parish-presider-0"), "the name stays");
    open.wait_stored(&[], None, None);

    open.quit();
    assert!(!open.quit_confirmed(), "quitting asks before losing it");
    open.press("escape");

    open.source.fail.set(false);
    open.reach_name("Fr. Reyes");
    open.press("shift-tab enter");
    open.wait_stored(&["Fr. Reyes"], None, None);
    open.close();
}

#[gpui::test]
fn a_change_made_elsewhere_is_said_and_read_and_nothing_is_overwritten(cx: &mut TestAppContext) {
    let mut open = open(cx, "parish-elsewhere", |_| {});
    open.add("Fr. Reyes");
    open.wait_stored(&["Fr. Reyes"], None, None);
    open.change_elsewhere("Fr. Other");

    open.add("Fr. Cruz");
    open.wait(|page, vcx| {
        let shown = page.read_with(vcx, |page, _| {
            (page.conflicted, page.draft.presiders().to_vec())
        });
        (shown == (true, vec!["Fr. Other".to_owned()]))
            .then_some(())
            .ok_or_else(|| format!("{shown:?}"))
    });
    assert!(present(open.vcx, "parish-conflict"));
    assert_eq!(open.add_field(), "Fr. Cruz", "the typed name is kept");
    open.wait_stored(&["Fr. Other"], None, None);
    open.close();
}

#[gpui::test]
fn damaged_defaults_say_so_and_start_again_asks_first(cx: &mut TestAppContext) {
    let mut open = open(cx, "parish-damaged", |source| source.damaged.set(true));
    assert!(present(open.vcx, "parish-damaged"));
    open.reach_region("Main editor");
    open.press("enter");
    let asked = open
        .shell
        .read_with(open.vcx, |shell, cx| shell.overlays().depth(cx));
    assert_eq!(asked, 1, "a question comes first");
    assert!(open.source.damaged.get(), "nothing is replaced yet");
    open.press("escape");
    open.reach_region("Main editor");
    open.press("enter enter");
    open.wait(|page, vcx| {
        let load = page.read_with(vcx, |page, _| page.load);
        (load == Load::Ready)
            .then_some(())
            .ok_or_else(|| format!("{load:?}"))
    });
    assert!(!open.source.damaged.get());
    open.close();
}

#[gpui::test]
fn add_mass_reads_the_new_defaults_after_a_save(cx: &mut TestAppContext) {
    let mut open = open(cx, "parish-masses", |_| {});
    open.add("Fr. Reyes");
    let shell = open.shell.clone();
    open.wait(|_, vcx| {
        let masses = shell.read_with(vcx, |shell, _| shell.masses().clone());
        let read = masses.read_with(vcx, |masses, cx| masses.defaults_read(cx));
        let names = read.map(|read| read.presiders().to_vec());
        (names == Some(vec!["Fr. Reyes".to_owned()]))
            .then_some(())
            .ok_or_else(|| format!("{names:?}"))
    });
    open.close();
}

#[gpui::test]
fn leaving_presenting_and_quitting_write_what_is_being_typed(cx: &mut TestAppContext) {
    let mut open = open(cx, "parish-leaving", |_| {});
    open.reach_location();
    open.typed("Chapel");
    let shell = open.shell.clone();
    shell.update_in(open.vcx, |shell, window, cx| {
        shell.open(Destination::Masses, window, cx);
    });
    open.wait_stored(&[], None, Some("Chapel"));

    shell.update_in(open.vcx, |shell, window, cx| {
        shell.open(Destination::Settings, window, cx);
    });
    open.reach_add();
    open.typed("Fr. Reyes");
    shell.update_in(open.vcx, |shell, window, cx| {
        shell.enter_presenter(window, cx);
    });
    open.wait_stored(&["Fr. Reyes"], None, Some("Chapel"));
    open.close();
}

#[gpui::test]
fn quitting_writes_a_typed_name_and_asks_about_a_refused_one(cx: &mut TestAppContext) {
    let mut open = open(cx, "parish-quit", |_| {});
    open.add("Fr. Reyes");
    open.wait_stored(&["Fr. Reyes"], None, None);
    open.typed("fr. reyes");
    open.quit();
    assert!(!open.quit_confirmed());
    assert!(present(open.vcx, "button-Keep editing"));
    open.press("escape");
    assert_eq!(open.add_field(), "fr. reyes");

    open.reach_add();
    open.press("ctrl-a");
    open.typed("Fr. Cruz");
    open.quit();
    open.wait_stored(&["Fr. Reyes", "Fr. Cruz"], None, None);
    let shell = open.shell.clone();
    open.wait(|_, vcx| {
        let done = shell.read_with(vcx, |shell, _| shell.quit_confirmed());
        done.then_some(()).ok_or_else(|| "not quitting".to_owned())
    });
}
