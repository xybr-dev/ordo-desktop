//! The browser's dialogs: naming a duplicate, deleting permanently and leaving
//! a new entry that is not stored.

use std::{cell::Cell, rc::Rc};

use domain::reusable_content::ReferenceKind;
use gpui::{
    App, Context, IntoElement as _, KeyDownEvent, ParentElement as _, Window, div, prelude::*,
};
use ui::{
    environment::UiEnvironment,
    overlay::{Overlay, Toast},
    primitives::{
        Availability,
        field::{Field, FieldState},
    },
};

use super::{BUSY, Browser, EntryKind, Target};
use crate::masses::templates::Then;

/// The records of a kind, as a refusal names them.
fn records(kind: ReferenceKind) -> &'static str {
    match kind {
        ReferenceKind::MassPlan => "Mass plans",
        ReferenceKind::MassTemplate => "Mass templates",
        ReferenceKind::PresentationSnapshot => "Presentation snapshots",
    }
}

impl<K: EntryKind> Browser<K> {
    /// Asks for the name of a copy of `id`.
    pub(super) fn ask_duplicate(&mut self, id: K::Id, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.entry(id) else {
            return;
        };
        if self.overlays.depth(cx) > 0 {
            return;
        }
        let field = FieldState::new(window, cx);
        field.set_value(self.copy_name(&entry.name), window, cx);
        let title = format!("Duplicate {}", self.described(id));
        let note = format!(
            "{} \u{b7} The copy isn\u{2019}t used anywhere yet.",
            K::meta(&entry.content)
        );
        let surface = Rc::new(Cell::new(0));
        let dismissed = Rc::new(Cell::new(false));
        let submit = {
            let (browser, field, surface) = (cx.weak_entity(), field.clone(), surface.clone());
            let dismissed = dismissed.clone();
            Rc::new(move |window: &mut Window, cx: &mut App| {
                let name = field.value(cx).trim().to_owned();
                let _ = browser.update(cx, |this, cx| {
                    let dismissed = dismissed.clone();
                    this.duplicate(id, name, surface.get(), dismissed, window, cx);
                });
            })
        };
        let gate = {
            let (browser, field) = (cx.weak_entity(), field.clone());
            move |cx: &App| {
                if field.value(cx).trim().is_empty() {
                    Availability::unavailable("Type a name first.")
                } else if browser.upgrade().is_some_and(|b| b.read(cx).busy) {
                    Availability::Disabled
                } else {
                    Availability::Available
                }
            }
        };
        let body = {
            let (field, submit) = (field.clone(), submit.clone());
            move |environment: UiEnvironment, _: &mut Window, _: &mut App| {
                let submit = submit.clone();
                div()
                    .on_key_down(move |event: &KeyDownEvent, window, cx| {
                        if event.keystroke.key == "enter" && !event.keystroke.modifiers.modified() {
                            cx.stop_propagation();
                            submit(window, cx);
                        }
                    })
                    .child(Field::new("duplicate-name", "Name", &field, environment))
                    .into_any_element()
            }
        };
        let overlay = Overlay::dialog(title)
            .description(note)
            .body(body)
            .primary_gated("Create copy", gate, move |window, cx| submit(window, cx))
            .secondary("Cancel", |_, _| {})
            .on_close(move |_, _| dismissed.set(true));
        surface.set(self.overlays.open(overlay, window, cx));
        field.focus(window, cx);
        field.select_all(window, cx);
    }

    /// Reads what links `id`, then asks, or says why it cannot be deleted.
    pub(super) fn ask_delete(&mut self, id: K::Id, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlays.depth(cx) > 0 {
            return;
        }
        if self.busy {
            self.overlays.notify(Toast::failure(BUSY), cx);
            return;
        }
        let from = self.selected;
        let references = self.source.references(id);
        cx.spawn_in(window, async move |this, cx| {
            let references = references.await;
            let _ = this.update_in(cx, |this, window, cx| match references {
                // Not if the operator has gone on to something else.
                Ok(references) if this.selected == from && this.draft.is_none() => {
                    this.open_delete(id, &references, window, cx);
                }
                Ok(_) => {}
                Err(error) => {
                    eprintln!("what links a {} entry was not read: {error}", K::TITLE);
                    let failure =
                        "Couldn\u{2019}t check what links it, so it wasn\u{2019}t deleted.";
                    this.overlays.notify(Toast::failure(failure), cx);
                }
            });
        })
        .detach();
    }

    fn open_delete(
        &mut self,
        id: K::Id,
        references: &[ReferenceKind],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Not over another page, another surface or an entry that is gone.
        if !self.shown || self.overlays.depth(cx) > 0 || !self.holds(id) {
            return;
        }
        let name = self.described(id);
        let exact = self.entry(id).map_or_else(
            || name.clone(),
            |entry| format!("{} ({})", entry.name, self.meta_line(entry)),
        );
        let cancel = cx.focus_handle().tab_stop(true);
        let overlay = Overlay::dialog(format!("Delete {name} permanently?"));
        let overlay = if references.is_empty() {
            let browser = cx.weak_entity();
            let overlays = self.overlays.clone();
            overlay
                .description(format!(
                    "This erases {exact} and its history. This can\u{2019}t be undone."
                ))
                .leading_gated(
                    "Delete permanently",
                    |_| Availability::Available,
                    move |window, cx| {
                        overlays.close_top(window, cx);
                        let _ = browser.update(cx, |this, cx| this.delete(id, window, cx));
                    },
                )
        } else {
            let kinds: Vec<&str> = references.iter().map(|kind| records(*kind)).collect();
            overlay.description(format!(
                "{exact} can\u{2019}t be deleted: {} still link it, in a current or an earlier \
                 revision. Archived, it stays out of planning.",
                kinds.join(" and ")
            ))
        };
        // The safe answer is the primary one, so the dialog starts on it.
        let overlay = overlay.primary("Cancel", |_, _| {}).primary_focus(&cancel);
        self.overlays.open(overlay, window, cx);
    }

    /// Asks before a named entry that is not stored is left for `then`.
    pub(super) fn ask_to_leave(&mut self, then: Then, window: &mut Window, cx: &mut Context<Self>) {
        if self.draft.is_none() {
            window.defer(cx, move |window, cx| then(window, cx));
            return;
        }
        let title = format!("Create {}?", self.name.value(cx).trim());
        // A later way out takes the place of the one asked about first.
        self.way_out = Some(then);
        if self.overlays.top(cx).as_deref() == Some(title.as_str()) {
            return;
        }
        let create = {
            let browser = cx.weak_entity();
            move |window: &mut Window, cx: &mut App| {
                let _ = browser.update(cx, |this, cx| this.submit_draft(window, cx));
            }
        };
        let discard = {
            let (browser, overlays) = (cx.weak_entity(), self.overlays.clone());
            move |window: &mut Window, cx: &mut App| {
                // Taken first: closing the dialog forgets the way out.
                let then = browser.update(cx, |this, _| this.way_out.take());
                overlays.close_top(window, cx);
                let _ = browser.update(cx, |this, cx| this.discard_draft(cx));
                if let Ok(Some(then)) = then {
                    window.defer(cx, move |window, cx| then(window, cx));
                }
            }
        };
        let closed = {
            let browser = cx.weak_entity();
            move |_: &mut Window, cx: &mut App| {
                let _ = browser.update(cx, |this, cx| {
                    if this.draft.as_ref().is_some_and(|draft| !draft.saving) {
                        this.way_out = None;
                        this.pending = Some(Target::Name);
                        cx.notify();
                    }
                });
            }
        };
        let dialog = Overlay::dialog(title)
            .description("It isn\u{2019}t saved yet. Leaving now would lose what you typed.")
            .primary("Create entry", create)
            .secondary("Keep typing", |_, _| {})
            .leading_gated("Discard", |_| Availability::Available, discard)
            .on_close(closed);
        self.overlays.open(dialog, window, cx);
        cx.notify();
    }
}
