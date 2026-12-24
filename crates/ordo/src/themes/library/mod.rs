//! The Theme Library: the Themes destination of the rail (Decisions 103, 222
//! and 284).
//!
//! One [`ThemeLibrary`] lives as long as the shell. The shell draws its header
//! actions and its page; everything inside them is decided here.

pub(crate) mod cards;
mod naming;
pub(crate) mod store;
#[cfg(test)]
mod tests;
mod view;

use std::{cell::Cell, collections::HashMap, rc::Rc};

use domain::{identity::ThemeId, themes::ordo_black};
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, IntoElement as _, SharedString,
    Subscription, Window, prelude::*,
};
use ui::{
    assets::icon,
    environment::UiEnvironment,
    overlay::{OverlayHost, Toast},
    primitives::{
        Availability,
        button::{Button, Tone},
    },
    scroll::Scroll,
    tokens,
};

pub(crate) use cards::{Card, CardAction};
use naming::{NameDialog, Naming};
use store::{ThemeLibrarySource, ThemeWrite, ThemesState, ThemesStore};

use crate::songs::LibraryStore;

pub(crate) struct ThemeLibrary {
    store: Entity<ThemesStore>,
    overlays: OverlayHost,
    show_archived: bool,
    /// The card last chosen or created; `Some(None)` is Ordo Black.
    selected: Option<Option<ThemeId>>,
    focus: HashMap<Option<ThemeId>, FocusHandle>,
    /// The card that takes focus once the next frame draws it.
    pending_focus: Option<Option<ThemeId>>,
    /// The card focus goes to when the naming dialog closes.
    return_to: Option<Option<ThemeId>>,
    naming: Option<Entity<NameDialog>>,
    scroll: Scroll,
    /// The card the page last scrolled into view.
    revealed: Rc<Cell<Option<Option<ThemeId>>>>,
    _observer: Subscription,
}

impl ThemeLibrary {
    /// A Library over `source`, loading once `library` has opened the parish
    /// database.
    pub(crate) fn new(
        source: Rc<dyn ThemeLibrarySource>,
        library: &Entity<LibraryStore>,
        overlays: OverlayHost,
        cx: &mut Context<Self>,
    ) -> Self {
        let store = cx.new(|cx| ThemesStore::new(source, library, cx));
        let observer = cx.observe(&store, |_, _, cx| cx.notify());
        Self {
            store,
            overlays,
            show_archived: false,
            selected: None,
            focus: HashMap::new(),
            pending_focus: None,
            return_to: None,
            naming: None,
            scroll: Scroll::new(),
            revealed: Rc::default(),
            _observer: observer,
        }
    }

    #[cfg(test)]
    pub(crate) fn store(&self) -> &Entity<ThemesStore> {
        &self.store
    }

    #[cfg(test)]
    pub(crate) fn naming(&self) -> Option<&Entity<NameDialog>> {
        self.naming.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn selected(&self) -> Option<Option<ThemeId>> {
        self.selected
    }

    /// Whether the card for `id` holds the keyboard.
    #[cfg(test)]
    pub(crate) fn card_is_focused(&self, id: Option<ThemeId>, window: &Window) -> bool {
        self.focus.get(&id).is_some_and(|h| h.is_focused(window))
    }

    /// Ordo Black's card.
    pub(crate) fn system_card(&self, cx: &App) -> Card {
        let store = self.store.read(cx);
        let list = (*store.state() == ThemesState::Ready).then(|| store.list());
        cards::built_in(list, store.mass_plans_using(None))
    }

    /// The parish cards shown now.
    pub(crate) fn parish_cards(&self, cx: &App) -> Vec<Card> {
        let store = self.store.read(cx);
        if *store.state() != ThemesState::Ready {
            return Vec::new();
        }
        cards::parish(
            store.list(),
            self.show_archived,
            |id| store.specimen(Some(id)).degraded,
            |id| store.mass_plans_using(Some(id)),
        )
    }

    fn archived_count(&self, cx: &App) -> usize {
        cards::archived_count(self.store.read(cx).list())
    }

    fn set_show_archived(&mut self, show: bool, cx: &mut Context<Self>) {
        self.show_archived = show;
        cx.notify();
    }

    fn focus_card(&mut self, id: Option<ThemeId>, cx: &mut Context<Self>) {
        self.selected = Some(id);
        self.pending_focus = Some(id);
        cx.notify();
    }

    /// Where focus goes when the open naming dialog closes.
    fn return_to(&mut self, id: Option<ThemeId>) {
        self.return_to = Some(id);
    }

    fn dialog_closed(&mut self, cx: &mut Context<Self>) {
        self.naming = None;
        if let Some(id) = self.return_to.take() {
            self.focus_card(id, cx);
        }
    }

    fn open_naming(
        &mut self,
        naming: Naming,
        from: Option<Option<ThemeId>>,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.naming.is_some() || self.overlays.depth(cx) > 0 {
            return;
        }
        self.return_to = from;
        self.naming = Some(NameDialog::open(
            naming,
            self.store.clone(),
            cx.weak_entity(),
            self.overlays.clone(),
            environment,
            window,
            cx,
        ));
        cx.notify();
    }

    /// Runs a card's action.
    pub(crate) fn act_on(
        &mut self,
        id: Option<ThemeId>,
        action: CardAction,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let list = self.store.read(cx).list();
        let record = id.and_then(|id| list.themes.iter().find(|t| t.theme.id() == id));
        let name: SharedString = match (record, id) {
            (Some(record), _) => record.theme.name().to_owned().into(),
            (None, None) => ordo_black().name().to_owned().into(),
            (None, Some(_)) => "the Theme".into(),
        };
        match action {
            CardAction::Rename => {
                let Some(record) = record else { return };
                let naming = Naming::Rename {
                    id: record.theme.id(),
                    name: record.theme.name().to_owned(),
                    from: record.theme.revision(),
                };
                self.open_naming(naming, Some(id), environment, window, cx);
            }
            CardAction::Duplicate => {
                let settings = match (record, id) {
                    (Some(record), _) => record.theme.settings().clone(),
                    (None, None) => ordo_black().settings().clone(),
                    (None, Some(_)) => return,
                };
                let naming = Naming::Duplicate {
                    source: name.to_string(),
                    settings: Box::new(settings),
                };
                self.open_naming(naming, Some(id), environment, window, cx);
            }
            CardAction::SetDefault => {
                let done = format!("{name} is the parish default for new Mass plans.");
                self.run(ThemeWrite::SetDefault(id), done, id, window, cx);
            }
            CardAction::SetOrdoBlack => {
                let done = "Ordo Black is the parish default for new Mass plans.".to_owned();
                self.run(ThemeWrite::SetDefault(None), done, id, window, cx);
            }
            CardAction::Archive => {
                if let Some(id) = id {
                    self.archive(id, name, window, cx);
                }
            }
            CardAction::Restore => {
                if let Some(theme) = id {
                    let done = format!("Restored {name}.");
                    self.run(ThemeWrite::Unarchive(theme), done, id, window, cx);
                }
            }
        }
    }

    /// Writes, then says `done` and focuses `then`, or says why not.
    fn run(
        &mut self,
        write: ThemeWrite,
        done: String,
        then: Option<ThemeId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let task = self.store.update(cx, |store, cx| store.write(write, cx));
        cx.spawn_in(window, async move |this, cx| {
            let outcome = task.await;
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok(_) => this.overlays.notify(Toast::confirmation(done), cx),
                    Err(message) => this.fail(&message, cx),
                }
                this.focus_card(then, cx);
            });
        })
        .detach();
    }

    fn fail(&self, message: &str, cx: &mut App) {
        let failure = format!("Couldn't save. {message}");
        self.overlays.notify(Toast::failure(failure), cx);
    }

    /// Archives at once; the toast offers Undo.
    fn archive(
        &mut self,
        id: ThemeId,
        name: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The card that takes over focus if this one leaves the page.
        let shown: Vec<Option<ThemeId>> =
            self.parish_cards(cx).iter().map(|card| card.id).collect();
        let at = shown.iter().position(|card| *card == Some(id));
        let neighbor = at
            .and_then(|at| {
                let before = at.checked_sub(1).and_then(|at| shown.get(at));
                shown.get(at + 1).or(before)
            })
            .copied()
            .flatten();
        let task = self
            .store
            .update(cx, |store, cx| store.write(ThemeWrite::Archive(id), cx));
        cx.spawn_in(window, async move |this, cx| {
            let outcome = task.await;
            let _ = this.update(cx, |this, cx| match outcome {
                Ok(_) => {
                    let weak = cx.weak_entity();
                    let restored = format!("Restored {name}.");
                    let toast = Toast::confirmation(format!(
                        "Archived {name}. Mass plans that use it keep it."
                    ))
                    .undo("Undo", move |current, cx| {
                        let restored = restored.clone();
                        let _ = weak.update(cx, |this, cx| {
                            this.run(ThemeWrite::Unarchive(id), restored, Some(id), current, cx);
                        });
                    });
                    this.overlays.notify(toast, cx);
                    let then = if this.show_archived {
                        Some(id)
                    } else {
                        neighbor
                    };
                    this.focus_card(then, cx);
                }
                Err(message) => {
                    this.fail(&message, cx);
                    this.focus_card(Some(id), cx);
                }
            });
        })
        .detach();
    }

    /// The destination's actions in the workspace header.
    pub(crate) fn header_actions(
        &mut self,
        environment: UiEnvironment,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let surface = tokens::palette(environment.appearance()).surface;
        let archived = self.archived_count(cx);
        let ready = *self.store.read(cx).state() == ThemesState::Ready;
        let weak = cx.weak_entity();
        let show = self.show_archived && archived > 0;
        self.show_archived = show;
        let toggle = (archived > 0).then(|| {
            let weak = weak.clone();
            gpui::div()
                .debug_selector(|| "themes-show-archived".into())
                .child(
                    Button::new(
                        "themes-show-archived-button",
                        format!("Show archived ({archived})"),
                        environment,
                    )
                    .name("Show archived")
                    .current(show)
                    .icon(icon::CHECK)
                    .icon_hidden(!show)
                    .on_surface(surface)
                    .on_activate(move |_, cx| {
                        let _ = weak.update(cx, |this, cx| this.set_show_archived(!show, cx));
                    }),
                )
                .into_any_element()
        });
        let create = gpui::div()
            .debug_selector(|| "themes-create".into())
            .child(self.create_button("themes-create-button", ready, environment, cx))
            .into_any_element();
        toggle.into_iter().chain([create]).collect()
    }

    fn create_button(
        &self,
        id: &'static str,
        ready: bool,
        environment: UiEnvironment,
        cx: &Context<Self>,
    ) -> Button {
        let weak = cx.weak_entity();
        let button = Button::new(id, "Create parish theme", environment)
            .icon(icon::PLUS)
            .tone(Tone::Primary)
            .on_surface(tokens::palette(environment.appearance()).surface)
            .on_activate(move |window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.open_naming(Naming::Create, None, environment, window, cx);
                });
            });
        if ready {
            button
        } else {
            button.availability(Availability::unavailable(
                "The parish library is not open yet",
            ))
        }
    }

    /// The page the shell hosts in its viewer region.
    pub(crate) fn render_page(
        &mut self,
        environment: UiEnvironment,
        gutter: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(id) = self.pending_focus.take() {
            // A card asked for again is brought back into view again.
            self.revealed.set(None);
            let handle = self.card_focus(id, cx);
            // The card is drawn by this very render, so focus moves after it.
            window
                .spawn(cx, async move |cx| {
                    cx.update(|window, cx| handle.focus(window, cx)).ok();
                })
                .detach();
        }
        view::render(self, environment, gutter, window, cx)
    }

    fn card_focus(&mut self, id: Option<ThemeId>, cx: &mut App) -> FocusHandle {
        self.focus
            .entry(id)
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone()
    }
}
