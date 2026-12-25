//! The Theme Editor (Decisions 96 to 102, 284 and 322): staged changes to one
//! parish Theme beside a sample slide drawn by the real renderer.
//!
//! Nothing outside the editor changes before **Save**. The Theme Library owns
//! the one open editor and decides when it can be left.

mod appearance;
pub(crate) mod picture;
pub(in crate::themes) mod preview;
pub(in crate::themes) mod specimens;
mod staged;
mod view;

use std::{cell::Cell, collections::VecDeque, rc::Rc};

use domain::{
    identity::ThemeId,
    themes::{GroupChange, TextGroup, Theme, ThemeSettings, ordo_black},
};
use gpui::{
    AppContext as _, Context, Entity, FocusHandle, SharedString, Subscription, Task, WeakEntity,
    Window,
};
use storage::{AssetUpload, ThemeRecord};
use ui::{
    overlay::{Overlay, OverlayHost, Toast},
    primitives::{
        Availability,
        selection::{Choice, SelectionState},
    },
    scroll::Scroll,
};

use self::{
    appearance::Appearance,
    preview::{Preview, Request},
    specimens::SAMPLES,
    staged::Staged,
};
use super::library::{
    ThemeLibrary, Undo, offering_undo,
    store::{ThemeWrite, ThemesStore},
};
use crate::{masses::templates::Then, songs::import_review::FilePicker};

/// How many changes Ctrl+Z steps back through: a sitting's work, not a history.
const MAXIMUM_UNDO_STEPS: usize = 100;
/// The parts of the controls that scroll into view when the keyboard enters.
const SECTIONS: usize = 8;

pub(crate) struct ThemeEditor {
    store: Entity<ThemesStore>,
    library: WeakEntity<ThemeLibrary>,
    overlays: OverlayHost,
    /// The Theme as last saved; `None` is Ordo Black, which cannot be changed.
    record: Option<ThemeRecord>,
    staged: Staged,
    /// What was staged before each step, the latest last.
    earlier: VecDeque<Staged>,
    /// The gesture that made the last step, so that the rest of one stretch of
    /// dragging adds none.
    merging: Option<(&'static str, u64)>,
    appearance: Appearance,
    /// Which of [`SAMPLES`] the slide shows.
    sample: usize,
    tabs: SelectionState,
    preview: Entity<Preview>,
    /// How many Mass plans use the Theme; 0 until counted.
    plans: usize,
    counting: Option<Task<()>>,
    saving: bool,
    /// The count a **Save** waits for. Dropping it, with the editor, drops the
    /// save before anything is written.
    checking: Option<Task<()>>,
    /// Set while the shared-Theme question is open.
    asking: bool,
    /// Set when a newer revision was saved somewhere else.
    conflicted: bool,
    /// Where the operator was going when they chose to save on the way out.
    leaving: Option<Then>,
    /// What goes on once the save asked for from History has succeeded.
    after_save: Option<Then>,
    /// The **Themes** button, which takes focus when the editor opens.
    back: FocusHandle,
    /// The page under the header, which holds the keyboard once a save makes
    /// the focused button unavailable.
    body: FocusHandle,
    pending_focus: bool,
    sections: [FocusHandle; SECTIONS],
    /// The section last scrolled into view.
    revealed: Rc<Cell<Option<usize>>>,
    scroll: Scroll,
    _subscriptions: [Subscription; 2],
}

/// What a refused save of a Theme changed elsewhere says.
const CHANGED_ELSEWHERE: &str = "Couldn't save. This Theme changed in the meantime. \
    Duplicate Theme keeps your changes, or load the saved Theme.";

/// What **Save** says it did (Decision 98).
fn saved_message(name: &str, plans: usize) -> String {
    match plans {
        0 => format!("{name} saved"),
        1 => format!("{name} saved \u{b7} 1 Mass plan updated"),
        n => format!("{name} saved \u{b7} {n} Mass plans updated"),
    }
}

fn settings_of(record: Option<&ThemeRecord>) -> ThemeSettings {
    match record {
        Some(record) => record.theme.settings().clone(),
        None => ordo_black().settings().clone(),
    }
}

impl ThemeEditor {
    pub(super) fn new(
        record: Option<ThemeRecord>,
        store: Entity<ThemesStore>,
        library: WeakEntity<ThemeLibrary>,
        overlays: OverlayHost,
        picker: Rc<dyn FilePicker>,
        cx: &mut Context<Self>,
    ) -> Self {
        let source = store.read(cx).source();
        let preview = cx.new(|_| Preview::new(source));
        let drawn = cx.observe(&preview, |_, _, cx| cx.notify());
        let written = cx.observe(&store, |this, _, cx| this.follow(cx));
        let tabs = ["Typography", "Appearance", "Layout"].map(Choice::new);
        let mut editor = Self {
            staged: Staged::new(settings_of(record.as_ref())),
            merging: None,
            appearance: Appearance::new(picker, cx),
            store,
            library,
            overlays,
            record,
            earlier: VecDeque::new(),
            sample: 0,
            tabs: SelectionState::new(tabs.to_vec(), Some(0), cx),
            preview,
            plans: 0,
            counting: None,
            saving: false,
            checking: None,
            asking: false,
            conflicted: false,
            leaving: None,
            after_save: None,
            back: cx.focus_handle().tab_stop(true),
            body: cx.focus_handle(),
            pending_focus: true,
            sections: std::array::from_fn(|_| cx.focus_handle()),
            revealed: Rc::default(),
            scroll: Scroll::new(),
            _subscriptions: [drawn, written],
        };
        editor.redraw(cx);
        editor.count(cx);
        editor
    }

    /// `None` is Ordo Black.
    pub(crate) fn id(&self) -> Option<ThemeId> {
        self.record.as_ref().map(|record| record.theme.id())
    }

    pub(crate) fn name(&self) -> SharedString {
        match &self.record {
            Some(record) => record.theme.name().to_owned().into(),
            None => ordo_black().name().to_owned().into(),
        }
    }

    /// Whether what is staged differs from the saved Theme.
    pub(crate) fn is_dirty(&self) -> bool {
        self.record
            .as_ref()
            .is_some_and(|record| *record.theme.settings() != self.staged.settings)
    }

    pub(crate) fn is_saving(&self) -> bool {
        self.saving
    }

    pub(crate) fn is_conflicted(&self) -> bool {
        self.conflicted
    }

    /// Whether a **Save** is being written or asked about.
    pub(crate) fn save_under_way(&self) -> bool {
        self.saving || self.asking
    }

    #[cfg(test)]
    pub(crate) fn staged(&self) -> &ThemeSettings {
        &self.staged.settings
    }

    /// The sample slide last drawn.
    #[cfg(test)]
    pub(crate) fn frame(&self, cx: &gpui::App) -> Option<std::sync::Arc<rendering::Frame>> {
        self.preview.read(cx).frame()
    }

    /// Runs `then` once the save now asked for has succeeded.
    pub(crate) fn leave_after_save(&mut self, then: Then) {
        self.leaving = Some(then);
    }

    /// **Save**, then `then` once it has succeeded, with the editor staying open.
    /// Nothing runs when the save is refused or not confirmed.
    pub(in crate::themes) fn save_then(
        &mut self,
        then: Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.after_save = Some(then);
        self.save(window, cx);
        if !self.save_under_way() {
            self.after_save = None;
        }
    }

    fn change(&mut self, next: ThemeSettings, cx: &mut Context<Self>) {
        let next = self.staged.with_settings(next);
        self.stage(next, None, cx);
    }

    /// Stages `next` as one step for [`Self::undo`]; changes of one gesture
    /// share the step.
    fn stage(
        &mut self,
        next: Staged,
        gesture: Option<(&'static str, u64)>,
        cx: &mut Context<Self>,
    ) {
        if self.record.is_none() || next == self.staged {
            return;
        }
        let before = std::mem::replace(&mut self.staged, next);
        if gesture.is_none() || gesture != self.merging {
            if self.earlier.len() == MAXIMUM_UNDO_STEPS {
                self.earlier.pop_front();
            }
            self.earlier.push_back(before);
        }
        self.merging = gesture;
        self.appearance.refusal = None;
        // An Undo of the last save would now be a conflict with these changes.
        self.overlays.dismiss_confirmations(cx);
        self.redraw(cx);
    }

    pub(crate) fn change_group(
        &mut self,
        group: TextGroup,
        change: GroupChange,
        cx: &mut Context<Self>,
    ) {
        match self.staged.settings.with_group(group, change) {
            Ok(next) => self.change(next, cx),
            Err(error) => eprintln!("a Theme change was refused: {error}"),
        }
    }

    /// Steps back through the unsaved changes.
    fn undo(&mut self, cx: &mut Context<Self>) {
        if let Some(before) = self.earlier.pop_back() {
            self.staged = before;
            self.merging = None;
            self.redraw(cx);
        }
    }

    fn show_sample(&mut self, sample: usize, cx: &mut Context<Self>) {
        self.sample = sample;
        self.redraw(cx);
    }

    /// Asks for the slide as staged.
    fn redraw(&mut self, cx: &mut Context<Self>) {
        let record = self.record.as_ref().map(|record| {
            let mut staged = record.clone();
            let theme = &record.theme;
            // The name and identity were already accepted once.
            if let Ok(theme) = Theme::new(
                theme.id(),
                theme.name(),
                self.staged.settings.clone(),
                theme.revision(),
            ) {
                staged.theme = theme;
            }
            staged
        });
        if let Some(sample) = SAMPLES.get(self.sample) {
            let content = sample.content();
            let file = self.staged.unsaved_file().cloned();
            self.preview.update(cx, |preview, cx| {
                let request = Request {
                    record,
                    content,
                    file,
                };
                preview.show(request, cx);
            });
        }
        cx.notify();
    }

    fn count(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.id() else { return };
        let counted = self.store.read(cx).source().mass_plan_counts();
        self.counting = Some(cx.spawn(async move |this, cx| {
            let counted = counted.await;
            let _ = this.update(cx, |this, cx| {
                match counted {
                    Ok(counts) => this.plans = counts.get(&id).copied().unwrap_or(0),
                    Err(error) => eprintln!("the Mass plans using a Theme were not read: {error}"),
                }
                cx.notify();
            });
        }));
    }

    /// Takes in what was read after a write to the Themes. A newer revision
    /// with other settings is a conflict while changes are staged.
    fn follow(&mut self, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let Some(held) = &self.record else { return };
        let Some(latest) = self.store.read(cx).record(held.theme.id()) else {
            return;
        };
        if latest.theme.revision() == held.theme.revision() {
            return;
        }
        let latest = latest.clone();
        if !self.is_dirty() {
            self.adopt(latest, cx);
        } else if latest.theme.settings() == held.theme.settings() {
            // Only the name moved on, or an Undo brought the settings back:
            // saving overwrites nothing.
            self.record = Some(latest);
            self.conflicted = false;
        } else {
            self.conflicted = true;
        }
        cx.notify();
    }

    fn adopt(&mut self, record: ThemeRecord, cx: &mut Context<Self>) {
        self.staged = Staged::new(record.theme.settings().clone());
        self.record = Some(record);
        self.earlier.clear();
        self.merging = None;
        self.appearance.refusal = None;
        self.conflicted = false;
        self.redraw(cx);
    }

    pub(in crate::themes) fn settings_staged(&self) -> &ThemeSettings {
        &self.staged.settings
    }

    /// Drops the changes that were staged as `dropped`, once what replaces
    /// them is saved. Changes made since then stay.
    pub(in crate::themes) fn discard(&mut self, dropped: &ThemeSettings, cx: &mut Context<Self>) {
        if self.staged.settings == *dropped {
            self.load_saved(cx);
        }
    }

    /// Drops the staged changes for the Theme as it is saved now.
    fn load_saved(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.id() else { return };
        if let Some(latest) = self.store.read(cx).record(id).cloned() {
            self.adopt(latest, cx);
        }
    }

    /// **Save**: asks first when more than one Mass plan uses the Theme.
    pub(crate) fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.id() else { return };
        if self.save_under_way() || self.conflicted || !self.is_dirty() {
            return;
        }
        self.saving = true;
        // The Save button is unavailable from here, and would lose the keys.
        // A save asked for from History leaves the keyboard on that surface.
        if self.after_save.is_none() {
            self.body.focus(window, cx);
        }
        let counted = self.store.read(cx).source().mass_plan_counts();
        self.checking = Some(cx.spawn_in(window, async move |this, cx| {
            let counted = counted.await;
            let _ = this.update_in(cx, |this, window, cx| match counted {
                Ok(counts) => {
                    this.plans = counts.get(&id).copied().unwrap_or(0);
                    if this.plans > 1 {
                        this.saving = false;
                        this.ask_shared(window, cx);
                    } else {
                        this.write(window, cx);
                    }
                }
                Err(error) => {
                    eprintln!("the Mass plans using a Theme were not read: {error}");
                    this.saving = false;
                    this.leaving = None;
                    this.after_save = None;
                    let failure = "Couldn't save. The Mass plans that use this Theme \
                                   couldn\u{2019}t be read.";
                    this.overlays.notify(Toast::failure(failure), cx);
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    /// The dialog of Decision 284.
    fn ask_shared(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (name, plans) = (self.name(), self.plans);
        let weak = cx.weak_entity();
        let save = {
            let weak = weak.clone();
            move |window: &mut Window, cx: &mut gpui::App| {
                let _ = weak.update(cx, |this, cx| this.write(window, cx));
            }
        };
        let duplicate = {
            let (weak, overlays) = (weak.clone(), self.overlays.clone());
            move |window: &mut Window, cx: &mut gpui::App| {
                overlays.close_top(window, cx);
                let weak = weak.clone();
                window.defer(cx, move |window, cx| {
                    let _ = weak.update(cx, |this, cx| this.duplicate(window, cx));
                });
            }
        };
        let dialog = Overlay::dialog(format!("Save {name} for {plans} Mass plans?"))
            .description(format!(
                "Every Mass plan that uses {name} will show the change. Presentations \
                 already made don\u{2019}t change, and Undo stays available after saving."
            ))
            .primary(format!("Save for {plans} plans"), save)
            .secondary("Keep editing", |_, _| {});
        // A copy is named in a dialog of its own, which History is in the way of.
        let dialog = if self.after_save.is_none() {
            dialog.leading_gated("Duplicate instead", |_| Availability::Available, duplicate)
        } else {
            dialog
        };
        let dialog = dialog.on_close(move |_, cx| {
            // Closed without saving: the operator stays.
            let _ = weak.update(cx, |this, _| {
                this.asking = false;
                if !this.saving {
                    this.leaving = None;
                    this.after_save = None;
                }
            });
        });
        self.asking = true;
        self.overlays.open(dialog, window, cx);
        cx.notify();
    }

    fn write(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(record) = &self.record else { return };
        let (id, name, from) = (record.theme.id(), self.name(), record.theme.revision());
        let written = self.staged.clone();
        let upload = written.upload();
        self.saving = true;
        let settings = Box::new(written.settings.clone());
        let write = ThemeWrite::Save(id, settings, upload, from);
        let task = self.store.update(cx, |store, cx| store.write(write, cx));
        let editor = cx.weak_entity();
        let (store, library, overlays) = (
            self.store.clone(),
            self.library.clone(),
            self.overlays.clone(),
        );
        let plans = self.plans;
        // Reported by the window, so it is said even if the editor is gone.
        window
            .spawn(cx, async move |cx| {
                let outcome = task.await;
                cx.update(|window, cx| {
                    let succeeded = outcome.is_ok();
                    let (moved_on, conflicted) = editor
                        .update(cx, |this, cx| {
                            let moved_on = this.saved(succeeded, &written, window, cx);
                            (moved_on, this.conflicted)
                        })
                        .unwrap_or_default();
                    match outcome {
                        Ok(_) => {
                            // Changes staged meanwhile would make an Undo of
                            // this save a conflict.
                            let saved = store.read(cx).record(id).filter(|_| !moved_on);
                            let undo = saved.map(|saved| Undo::Save {
                                id,
                                name: name.clone(),
                                back_to: from,
                                from: saved.theme.revision(),
                            });
                            let toast = Toast::confirmation(saved_message(&name, plans));
                            overlays.notify(offering_undo(toast, undo, library), cx);
                        }
                        Err(message) => {
                            // Save is unavailable now, so trying again is not offered.
                            let failure = if conflicted {
                                CHANGED_ELSEWHERE.to_owned()
                            } else {
                                format!("Couldn't save. {message}")
                            };
                            overlays.notify(Toast::failure(failure), cx);
                        }
                    }
                })
                .ok();
            })
            .detach();
        cx.notify();
    }

    /// The write answered, after the list was read again. Says whether more
    /// was staged while it was being written.
    fn saved(
        &mut self,
        saved: bool,
        written: &Staged,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.saving = false;
        cx.notify();
        let moved_on = self.staged != *written;
        if !saved {
            self.leaving = None;
            self.after_save = None;
            self.follow(cx);
            return moved_on;
        }
        if let Some(id) = self.id()
            && let Some(latest) = self.store.read(cx).record(id).cloned()
        {
            // The new picture has its identity now, and needs no storing again.
            if let Some(chosen) = written.unsaved_file().map(|file| file.asset)
                && let Some(asset) = latest.background.as_ref().map(|asset| asset.id)
            {
                self.staged.stored(chosen, asset);
                for step in &mut self.earlier {
                    step.stored(chosen, asset);
                }
            }
            self.record = Some(latest);
        }
        if !moved_on {
            self.earlier.clear();
        }
        self.merging = None;
        self.redraw(cx);
        self.count(cx);
        if let Some(then) = self.after_save.take() {
            window.defer(cx, move |window, cx| then(window, cx));
        }
        if let Some(then) = self.leaving.take() {
            let library = self.library.clone();
            // Leaving reads the editor, which is being updated now.
            window.defer(cx, move |window, cx| {
                let _ = library.update(cx, |library, cx| {
                    library.leave_editor_then(then, window, cx);
                });
            });
        }
        moved_on
    }

    /// **Duplicate Theme**: a copy with the staged values, which the editor
    /// goes on with.
    fn duplicate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leaving = None;
        let source = self.name().to_string();
        let settings = Box::new(self.staged.settings.clone());
        let picture: Option<AssetUpload> = self.staged.upload();
        let unsaved = self.is_dirty();
        let _ = self.library.update(cx, |library, cx| {
            library.duplicate_from_editor(source, settings, picture, unsaved, window, cx);
        });
    }
}
