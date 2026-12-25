//! The one naming dialog: **Create parish theme**, **Duplicate** and
//! **Rename**.

use domain::{
    identity::{RevisionId, ThemeId},
    themes::{ThemeSettings, ordo_black},
};
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement as _, KeyDownEvent,
    ParentElement, Styled, Subscription, Window, div, prelude::*, px, rgb,
};
use storage::{AssetUpload, NewTheme};
use ui::{
    environment::UiEnvironment,
    overlay::{Overlay, OverlayHost, Toast},
    primitives::{
        Availability,
        field::{Field, FieldState},
    },
    tokens,
};

use super::{
    ThemeLibrary, Undo, offering_undo,
    store::{ThemeWrite, ThemesState, ThemesStore},
};

/// What the dialog's name is for.
pub(crate) enum Naming {
    Create,
    Duplicate {
        source: String,
        settings: Box<ThemeSettings>,
    },
    Rename {
        id: ThemeId,
        name: String,
        from: RevisionId,
    },
    /// **Duplicate Theme** in the editor: the staged values, edited next.
    EditorCopy {
        source: String,
        settings: Box<ThemeSettings>,
        /// A picture chosen and not saved yet.
        picture: Option<AssetUpload>,
        unsaved: bool,
    },
}

impl Naming {
    fn title(&self) -> String {
        match self {
            Self::Create => "Create parish theme".to_owned(),
            Self::Duplicate { source, .. } | Self::EditorCopy { source, .. } => {
                format!("Duplicate {source}")
            }
            Self::Rename { .. } => "Rename Theme".to_owned(),
        }
    }

    fn note(&self) -> String {
        match self {
            Self::Create => "It starts as a copy of Ordo Black.".to_owned(),
            Self::EditorCopy {
                source,
                unsaved: true,
                ..
            } => {
                format!("The copy includes your unsaved changes. {source} itself stays as it was.")
            }
            Self::Duplicate { source, .. } | Self::EditorCopy { source, .. } => {
                format!("Mass plans using {source} keep it.")
            }
            Self::Rename { name, .. } => format!("Now called {name}."),
        }
    }

    fn prefill(&self) -> String {
        match self {
            Self::Create => "Parish theme".to_owned(),
            Self::Duplicate { source, .. } | Self::EditorCopy { source, .. } => {
                format!("{source} copy")
            }
            Self::Rename { name, .. } => name.clone(),
        }
    }

    fn action(&self) -> &'static str {
        match self {
            Self::Create => "Create theme",
            Self::Duplicate { .. } | Self::EditorCopy { .. } => "Create copy",
            Self::Rename { .. } => "Rename",
        }
    }

    /// Create and Duplicate are the same storage call.
    fn write(&self, name: String) -> ThemeWrite {
        let create = |settings: ThemeSettings, background, name| {
            ThemeWrite::Create(Box::new(NewTheme {
                name,
                settings,
                background,
            }))
        };
        match self {
            Self::Create => create(ordo_black().settings().clone(), None, name),
            Self::Duplicate { settings, .. } => create(ThemeSettings::clone(settings), None, name),
            Self::EditorCopy {
                settings, picture, ..
            } => create(ThemeSettings::clone(settings), picture.clone(), name),
            Self::Rename { id, from, .. } => ThemeWrite::Rename(*id, name, *from),
        }
    }
}

pub(crate) struct NameDialog {
    naming: Naming,
    field: FieldState,
    store: Entity<ThemesStore>,
    library: gpui::WeakEntity<ThemeLibrary>,
    host: OverlayHost,
    surface: usize,
    saving: bool,
    /// Set when the surface closes, so a save that finishes later only
    /// reports what it did.
    dismissed: bool,
    /// Why the Theme being renamed can no longer be renamed.
    blocked: Option<&'static str>,
    _subscriptions: [Subscription; 1],
}

impl NameDialog {
    /// Opens the dialog with the suggested name in the field, which has focus.
    pub(crate) fn open(
        naming: Naming,
        store: Entity<ThemesStore>,
        library: gpui::WeakEntity<ThemeLibrary>,
        host: OverlayHost,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let field = FieldState::new(window, cx);
        field.set_value(naming.prefill(), window, cx);
        let panel = cx.new(|cx| {
            let weak = cx.weak_entity();
            let typed = field.subscribe(cx, move |_, cx| {
                let _ = weak.update(cx, |_: &mut Self, cx| cx.notify());
            });
            Self {
                naming,
                field: field.clone(),
                store,
                library: library.clone(),
                host: host.clone(),
                surface: 0,
                saving: false,
                dismissed: false,
                blocked: None,
                _subscriptions: [typed],
            }
        });
        let (title, note, action) = {
            let naming = &panel.read(cx).naming;
            (naming.title(), naming.note(), naming.action())
        };
        let body = panel.clone();
        let gate = panel.clone();
        let submit = panel.clone();
        let closing = panel.clone();
        let overlay = Overlay::dialog(title)
            .description(note)
            .body(move |environment, _, cx| {
                body.update(cx, |panel, cx| panel.render(environment, cx))
            })
            .primary_gated(
                action,
                move |cx| gate.read(cx).availability(cx),
                move |window, cx| submit.update(cx, |panel, cx| panel.submit(window, cx)),
            )
            .secondary("Cancel", |_, _| {})
            .on_close(move |_, cx| {
                closing.update(cx, |panel, _| panel.dismissed = true);
                let _ = library.update(cx, |library, cx| library.dialog_closed(cx));
            });
        let surface = host.open(overlay, window, cx);
        panel.update(cx, |panel, _| panel.surface = surface);
        field.focus(window, cx);
        // The offered name is selected, so typing replaces it.
        field.select_all(window, cx);
        panel
    }

    /// The name field, so a test can type into it.
    #[cfg(test)]
    pub(crate) fn field(&self) -> &FieldState {
        &self.field
    }

    pub(super) fn availability(&self, cx: &App) -> Availability {
        if let Some(reason) = self.blocked {
            Availability::unavailable(reason)
        } else if self.field.value(cx).trim().is_empty() {
            Availability::unavailable("Type a name first.")
        } else if self.saving {
            Availability::Disabled
        } else {
            Availability::Available
        }
    }

    /// Writes the typed name. The dialog stays open until the write succeeds,
    /// and what the write did is reported even if it was closed before that.
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.availability(cx).is_available() {
            return;
        }
        self.saving = true;
        let name = self.field.value(cx).trim().to_owned();
        let write = self.naming.write(name.clone());
        let renamed = match &self.naming {
            Naming::Rename { id, name, .. } => Some((*id, name.clone())),
            _ => None,
        };
        // A new Theme and the editor's copy are edited next; a card's copy is not.
        let edit_next = matches!(self.naming, Naming::Create | Naming::EditorCopy { .. });
        let task = self.store.update(cx, |store, cx| store.write(write, cx));
        let dialog = cx.weak_entity();
        let (store, library, host) = (self.store.clone(), self.library.clone(), self.host.clone());
        window
            .spawn(cx, async move |cx| {
                let outcome = task.await;
                cx.update(|window, cx| {
                    let open = dialog.upgrade().filter(|open| !open.read(cx).dismissed);
                    match outcome {
                        Ok(created) => {
                            let id = created.or(renamed.as_ref().map(|(id, _)| *id));
                            let toast = match renamed {
                                Some((id, previous)) => {
                                    let done = Toast::confirmation(format!("Renamed to {name}."));
                                    let undo = Undo::rename(id, previous, store.read(cx));
                                    offering_undo(done, undo, library.clone())
                                }
                                None => Toast::confirmation(format!("Created {name}.")),
                            };
                            host.notify(toast, cx);
                            if let Some(open) = open {
                                let _ = library.update(cx, |library, cx| {
                                    library.return_to(id);
                                    if edit_next {
                                        library.edit(id, cx);
                                    }
                                });
                                let surface = open.read(cx).surface;
                                host.close(surface, window, cx);
                            }
                        }
                        Err(message) => {
                            let failure = match (&open, &renamed) {
                                (Some(_), _) => format!("Couldn't save. {message}"),
                                (None, Some(_)) => {
                                    format!("Couldn't rename to {name}. {message}")
                                }
                                (None, None) => format!("Couldn't create {name}. {message}"),
                            };
                            host.notify(Toast::failure(failure), cx);
                            if let Some(open) = open {
                                open.update(cx, |dialog, cx| dialog.failed(cx));
                            }
                        }
                    }
                })
                .ok();
            })
            .detach();
        cx.notify();
    }

    /// Makes the dialog ready for another try. A rename takes the revision and
    /// name the Theme has now, or says why it can no longer be renamed.
    fn failed(&mut self, cx: &mut Context<Self>) {
        self.saving = false;
        cx.notify();
        let Naming::Rename { id, name, from } = &mut self.naming else {
            return;
        };
        let store = self.store.read(cx);
        if *store.state() != ThemesState::Ready {
            return;
        }
        let list = store.list();
        match list.themes.iter().find(|record| record.theme.id() == *id) {
            Some(record) if record.archived_at.is_none() => {
                *name = record.theme.name().to_owned();
                *from = record.theme.revision();
            }
            Some(_) => self.blocked = Some("This Theme has been archived."),
            None if list.damaged.iter().any(|theme| theme.id == *id) => {
                self.blocked = Some("This Theme can\u{2019}t be read.");
            }
            None => self.blocked = Some("This Theme is no longer here."),
        }
        let note = self
            .blocked
            .map_or_else(|| self.naming.note(), str::to_owned);
        self.host.set_description(self.surface, note, cx);
    }

    fn render(&mut self, environment: UiEnvironment, cx: &mut Context<Self>) -> AnyElement {
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        div()
            .debug_selector(|| "theme-name-dialog".into())
            .flex()
            .flex_col()
            .gap(px(scale.apply(tokens::spacing::RELATED)))
            .text_color(rgb(palette.text))
            .on_key_down(cx.listener(|panel, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "enter" && !event.keystroke.modifiers.modified() {
                    panel.submit(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(Field::new("theme-name", "Name", &self.field, environment))
            .into_any_element()
    }
}
