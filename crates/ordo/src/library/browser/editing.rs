//! The selected entry's editor: opening it, what it shows about saving, and
//! settling it before anything takes its place.

use std::rc::Rc;

use domain::identity::{HistorySessionId, RevisionId};
use gpui::{
    AnyElement, App, Context, Entity, IntoElement, ParentElement, Role, ScrollHandle, SharedString,
    Styled, Subscription, Window, div, prelude::*, px, rgb,
};
use ui::{
    environment::UiEnvironment,
    overlay::{Overlay, Toast},
    primitives::{Availability, button::Button},
    tokens,
};

use super::{Browser, EntryKind, Source, fold};
use crate::{
    edit_session::{NavigationGuard, SaveState},
    library::saving::{Head, Saving, Writes},
    masses::templates::Then,
    shell::SAVE_GUARD_TITLE,
    themes::runtime::StoreFuture,
};

/// The detail pane's editor of one kind of entry, below the entry's heading.
pub(crate) trait Pane: 'static + Sized {
    /// Names one of the entry's texts.
    type Words: Copy + 'static;

    /// Takes the keyboard to `words` once they are drawn. False when the entry
    /// no longer has them or is inspect only.
    fn focus_words(&mut self, words: Self::Words, cx: &App) -> bool;

    fn render_pane(
        &mut self,
        environment: UiEnvironment,
        scroll: &ScrollHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement;

    /// Keeps the keyboard in the editor: Undo and Redo can dim the control that
    /// had it, and a dimmed control drops it.
    fn hold_focus(&mut self, window: &mut Window, cx: &mut App);

    /// The entry is being left, or the window taken: takes back what was
    /// offered for it, a file dialog included.
    fn closing(&mut self, cx: &mut App);

    /// The label of the button that saves the entry without what can't be
    /// stored, when there is such a part.
    fn save_without_label(&self) -> Option<&'static str> {
        None
    }

    /// Takes that part out and saves the rest.
    fn save_without(&mut self, _: &mut Context<Self>) {}
}

/// The editor of the selected entry.
pub(super) struct Open<K: EntryKind> {
    pub id: K::Id,
    /// Opened on an archived entry: inspect only.
    pub locked: bool,
    /// The revision the editor was opened on.
    opened: RevisionId,
    pub saving: Saving<K::Content>,
    pub editor: Entity<K::Editor>,
    _observers: [Subscription; 2],
}

/// One entry's writes, over the kind's source.
struct SourceWrites<K: EntryKind> {
    source: Rc<dyn Source<K>>,
    desk: K::Desk,
    id: K::Id,
}

impl<K: EntryKind> Writes<K::Content> for SourceWrites<K> {
    fn rename(
        &self,
        name: String,
        session: HistorySessionId,
        expected: RevisionId,
    ) -> StoreFuture<Head<K::Content>> {
        self.source.rename(self.id, name, session, expected)
    }

    fn save(
        &self,
        content: K::Content,
        session: HistorySessionId,
        expected: RevisionId,
    ) -> StoreFuture<Head<K::Content>> {
        K::save(
            &*self.source,
            &self.desk,
            self.id,
            content,
            session,
            expected,
        )
    }
}

impl<K: EntryKind> Browser<K> {
    /// Whether the open editor holds something not yet written.
    pub(crate) fn unsettled(&self, cx: &App) -> bool {
        self.open
            .as_ref()
            .is_some_and(|open| open.saving.state(cx) != SaveState::Saved)
    }

    #[cfg(test)]
    pub(crate) fn editor(&self) -> Option<Entity<K::Editor>> {
        self.open.as_ref().map(|open| open.editor.clone())
    }

    #[cfg(test)]
    pub(crate) fn saving(&self) -> Option<Saving<K::Content>> {
        self.open.as_ref().map(|open| open.saving.clone())
    }

    /// Takes back what the open editor offered.
    pub(super) fn set_aside(&mut self, cx: &mut Context<Self>) {
        if let Some(open) = &self.open {
            open.editor.update(cx, |editor, cx| editor.closing(cx));
        }
    }

    /// Writes what is pending, as when Presenter Mode takes the window. Whatever
    /// waited on a save is given up: nothing may open over the Presenter.
    pub(crate) fn flush(&mut self, cx: &mut Context<Self>) {
        self.departing = None;
        self.way_out = None;
        self.set_aside(cx);
        if let Some(open) = &self.open {
            open.saving.request_navigation(cx).detach();
        }
    }

    /// Takes a write into the list, so that it never shows older words.
    pub(super) fn absorb(&mut self, id: K::Id, head: Head<K::Content>, cx: &mut Context<Self>) {
        let Some(entry) = self.listing.entries.iter_mut().find(|entry| entry.id == id) else {
            return;
        };
        entry.name = head.state.name;
        entry.content = head.state.content;
        entry.revision = head.revision;
        entry.edited_at = head.edited_at;
        if let Some(keys) = self.keys.get_mut(&id) {
            keys.name = fold(&entry.name);
            keys.words = K::words(&entry.content).into_iter().map(fold).collect();
        }
        cx.notify();
    }

    /// The editor of `id`, opened from the list once no read or write is due
    /// that could make the list newer.
    pub(super) fn editor_for(
        &mut self,
        id: K::Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<K::Editor>> {
        let entry = self.entry(id)?;
        if let Some(open) = &self.open
            && open.id == id
            && open.locked == entry.archived
        {
            return Some(open.editor.clone());
        }
        if !self.shown || self.busy || self.load.is_some() || self.retiring.is_some() {
            return None;
        }
        let locked = entry.archived;
        let head = Head {
            state: storage::NamedContent {
                name: entry.name.clone(),
                content: entry.content.clone(),
            },
            revision: entry.revision,
            edited_at: entry.edited_at,
        };
        let opened = head.revision;
        let desk = K::desk(self.source.clone(), self.picker.clone());
        let writes = Rc::new(SourceWrites::<K> {
            source: self.source.clone(),
            desk: desk.clone(),
            id,
        });
        let browser = cx.weak_entity();
        let on_written = Rc::new(move |head: Head<K::Content>, cx: &mut App| {
            let _ = browser.update(cx, |this, cx| this.absorb(id, head, cx));
        });
        let saving = Saving::new(K::edited(id), head, writes, on_written, cx);
        let editor = K::editor(
            saving.clone(),
            desk,
            locked,
            self.overlays.clone(),
            window,
            cx,
        );
        let observers = [
            cx.observe(saving.session(), |_, _, cx| cx.notify()),
            cx.observe(&editor, |_, _, cx| cx.notify()),
        ];
        self.open = Some(Open {
            id,
            locked,
            opened,
            saving,
            editor: editor.clone(),
            _observers: observers,
        });
        Some(editor)
    }

    /// Drops the editor of an entry no longer selected. One whose save failed
    /// keeps the selection instead, so its words are not lost unasked.
    pub(super) fn follow_selection(&mut self, cx: &mut Context<Self>) {
        let Some(open) = &self.open else {
            return;
        };
        let id = open.id;
        if self.draft.is_none() && self.selected == Some(id) && self.entry(id).is_some() {
            return;
        }
        if open.saving.state(cx) == SaveState::CouldntSave && self.entry(id).is_some() {
            self.selected = Some(id);
            return;
        }
        self.close_editor(cx);
    }

    /// Ends the visit. What is still pending is written first, and the editor
    /// lives until it is.
    pub(super) fn close_editor(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.open.take() else {
            return;
        };
        open.editor.update(cx, |editor, cx| editor.closing(cx));
        if open.saving.state(cx) == SaveState::Saved {
            open.saving.leave(cx);
            // A read in flight may be older than what was written.
            if open.saving.head().revision != open.opened {
                self.reload(cx);
            }
        } else {
            let flush = open.saving.request_navigation(cx);
            self.retiring = Some(cx.spawn(async move |this, cx| {
                if flush.await == NavigationGuard::Blocked {
                    eprintln!("a {} entry could not be saved before leaving", K::TITLE);
                }
                drop(open);
                let _ = this.update(cx, |this, cx| {
                    this.retiring = None;
                    this.reload(cx);
                });
            }));
        }
        cx.notify();
    }

    /// Gives up what could not be written and ends the visit.
    fn discard_edits(&mut self, cx: &mut Context<Self>) {
        if let Some(open) = &self.open {
            open.saving.leave_without_saving(cx);
        }
        self.close_editor(cx);
        self.reload(cx);
    }

    /// Runs `then` once the editor is written and closed. A failed save asks,
    /// unless `quiet`, where nothing may cover the Presenter.
    pub(super) fn leave_editor_then(
        &mut self,
        then: Then,
        quiet: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.unsettled(cx) {
            self.close_editor(cx);
            window.defer(cx, move |window, cx| then(window, cx));
            return;
        }
        self.set_aside(cx);
        let Some(open) = &self.open else {
            return;
        };
        let flush = open.saving.request_navigation(cx);
        self.departing = Some(cx.spawn_in(window, async move |this, cx| {
            let guard = flush.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.departing = None;
                if guard == NavigationGuard::Blocked && !quiet {
                    this.ask_unsaved(then, window, cx);
                    return;
                }
                this.close_editor(cx);
                window.defer(cx, move |window, cx| then(window, cx));
            });
        }));
    }

    /// The dialog a failed save opens on the way out. After a conflict a retry
    /// could only fail again, so it is not offered.
    fn ask_unsaved(&mut self, then: Then, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &self.open else {
            return;
        };
        let (saving, conflicted) = (open.saving.clone(), open.saving.conflicted());
        let browser = cx.weak_entity();
        let retry = {
            let (browser, then) = (browser.clone(), then.clone());
            move |window: &mut Window, cx: &mut App| {
                saving.retry(cx);
                let then = then.clone();
                let _ = browser.update(cx, |this, cx| {
                    this.leave_then(then, false, window, cx);
                });
            }
        };
        let leave = {
            let overlays = self.overlays.clone();
            move |window: &mut Window, cx: &mut App| {
                overlays.close_top(window, cx);
                let _ = browser.update(cx, |this, cx| this.discard_edits(cx));
                let then = then.clone();
                window.defer(cx, move |window, cx| then(window, cx));
            }
        };
        let dialog = Overlay::dialog(SAVE_GUARD_TITLE);
        let dialog = if conflicted {
            dialog
                .description(CHANGED_ELSEWHERE)
                .primary("Keep editing", |_, _| {})
        } else {
            dialog
                .description("Leaving now would lose the changes that aren\u{2019}t saved.")
                .primary("Retry save", retry)
                .secondary("Keep editing", |_, _| {})
        };
        let dialog =
            dialog.leading_gated("Leave without saving", |_| Availability::Available, leave);
        self.overlays.open(dialog, window, cx);
        cx.notify();
    }

    /// Editor Undo or Redo of the open entry.
    pub(super) fn step(&mut self, undo: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(open) = self.open.as_ref().filter(|open| !open.locked) {
            open.editor
                .update(cx, |editor, cx| editor.hold_focus(window, cx));
        }
        let refused = self
            .open
            .as_ref()
            .filter(|open| !open.locked)
            .and_then(|open| open.saving.step(undo, cx));
        if let Some(refused) = refused {
            self.overlays.notify(Toast::failure(refused), cx);
        }
    }

    /// Whether the entry is saved, and what to do when it could not be.
    pub(super) fn save_status(
        &self,
        environment: UiEnvironment,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let open = self.open.as_ref().filter(|open| !open.locked)?;
        let state = open.saving.state(cx);
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let conflicted = open.saving.conflicted();
        let text: SharedString = if conflicted {
            CHANGED_ELSEWHERE.into()
        } else {
            state.label().into()
        };
        let without = (!conflicted && state == SaveState::CouldntSave)
            .then(|| open.editor.read(cx).save_without_label())
            .flatten()
            .map(|label| {
                let editor = open.editor.clone();
                Button::new("reusable-save-without", label, environment).on_activate(
                    move |_, cx| editor.update(cx, |editor, cx| editor.save_without(cx)),
                )
            });
        let browser = cx.weak_entity();
        let action = if conflicted {
            Some(
                Button::new(
                    "reusable-discard",
                    "Discard my changes and reload",
                    environment,
                )
                .on_activate(move |_, cx| {
                    let _ = browser.update(cx, |this, cx| this.discard_edits(cx));
                }),
            )
        } else if state == SaveState::CouldntSave {
            let saving = open.saving.clone();
            Some(
                Button::new("reusable-retry-save", "Retry save", environment)
                    .on_activate(move |_, cx| saving.retry(cx)),
            )
        } else {
            None
        };
        let color = if state == SaveState::CouldntSave {
            palette.warning
        } else {
            palette.text_muted
        };
        Some(
            div()
                .id("reusable-save-state")
                .debug_selector(|| "reusable-save-state".into())
                .role(Role::Status)
                .aria_label(text.clone())
                .flex()
                .flex_wrap()
                .items_center()
                .w_full()
                .gap(px(scale.apply(tokens::spacing::RELATED)))
                .text_size(px(scale.apply(tokens::typography::META.size)))
                .text_color(rgb(color))
                .child(text)
                .children(action)
                .children(without)
                .into_any_element(),
        )
    }
}

/// Said when the store holds a newer revision than the editor's.
const CHANGED_ELSEWHERE: &str = "This entry was changed elsewhere. Nothing was overwritten, and \
                                 your latest changes aren\u{2019}t saved.";
