//! **Delete permanently**: the dialog that says what goes (Decision 37).

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use domain::mass_planning::PlanRecord;
use gpui::{
    Context, IntoElement as _, ParentElement as _, SharedString, Styled as _, Window, div,
    prelude::*, px, rgb,
};
use ui::{
    overlay::{Overlay, Toast},
    primitives::Availability,
    tokens,
};

use super::{MassesIndex, model::Key, store::Write};

/// One deletion the operator is being asked about.
#[derive(Clone)]
struct Asked {
    record: PlanRecord,
    name: String,
    /// The rows to focus once it is gone.
    then: Vec<Key>,
    /// Why the last try did not delete.
    failure: Rc<RefCell<Option<SharedString>>>,
    dialog: Rc<Cell<usize>>,
}

/// What a failed deletion says.
fn not_deleted(message: &str) -> String {
    format!("Couldn\u{2019}t delete. {message}")
}

impl MassesIndex {
    /// Reads what deleting `record` removes, then asks.
    pub(super) fn ask_delete(
        &mut self,
        record: PlanRecord,
        name: String,
        then: Vec<Key>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let removal = self.store.update(cx, |store, cx| store.removal(record, cx));
        cx.spawn_in(window, async move |this, cx| {
            let removal = removal.await;
            let _ = this.update_in(cx, |this, window, cx| match removal {
                Ok(revisions) => {
                    let asked = Asked {
                        record,
                        name,
                        then,
                        failure: Rc::default(),
                        dialog: Rc::default(),
                    };
                    this.open_delete(asked, revisions, window, cx);
                }
                Err(message) => {
                    let failure = Toast::failure(not_deleted(&message));
                    this.overlays.notify(failure, cx);
                    this.focus_on(vec![Key::of(record)], cx);
                }
            });
        })
        .detach();
    }

    fn open_delete(
        &mut self,
        asked: Asked,
        revisions: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.overlays.depth(cx) > 0 {
            return;
        }
        let history = match revisions {
            1 => "its 1 revision".to_owned(),
            n => format!("its {n} revisions"),
        };
        let name = &asked.name;
        let cancel = cx.focus_handle().tab_stop(true);
        let weak = cx.weak_entity();
        let store = self.store.clone();
        let failure = asked.failure.clone();
        let dialog = asked.dialog.clone();
        let overlay = Overlay::dialog(format!("Delete {name} permanently?"))
            .description(format!(
                "This erases {name} and {history}. This can\u{2019}t be undone."
            ))
            .body(move |environment, _, _| {
                let palette = tokens::palette(environment.appearance());
                let scale = environment.preferences().scale;
                let failure = failure.borrow().clone();
                div()
                    .children(failure.map(|failure| {
                        div()
                            .debug_selector(|| "masses-delete-failure".into())
                            .text_size(px(scale.apply(tokens::typography::BODY.size)))
                            .text_color(rgb(palette.danger))
                            .child(failure)
                    }))
                    .into_any_element()
            })
            // The safe answer is the primary one, so the dialog starts on it.
            // The other stays open until the record is really gone.
            .leading_gated(
                "Delete permanently",
                move |cx| match store.read(cx).is_busy() {
                    true => Availability::Disabled,
                    false => Availability::Available,
                },
                move |window, cx| {
                    let _ = weak.update(cx, |this, cx| this.delete(asked.clone(), window, cx));
                },
            )
            .primary("Cancel", |_, _| {})
            .primary_focus(&cancel);
        dialog.set(self.overlays.open(overlay, window, cx));
    }

    fn delete(&mut self, asked: Asked, window: &mut Window, cx: &mut Context<Self>) {
        let write = Write::Delete(asked.record);
        let task = self
            .store
            .update(cx, |store, cx| store.write(write, None, cx));
        cx.spawn_in(window, async move |this, cx| {
            let outcome = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match outcome {
                    Ok(()) => {
                        this.overlays.close(asked.dialog.get(), window, cx);
                        let done = format!("Deleted {} permanently.", asked.name);
                        this.overlays.notify(Toast::confirmation(done), cx);
                        this.focus_on(asked.then, cx);
                    }
                    Err(message) => {
                        *asked.failure.borrow_mut() = Some(not_deleted(&message).into());
                        window.refresh();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}
