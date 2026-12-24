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
use storage::NewTheme;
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
    ThemeLibrary,
    store::{ThemeWrite, ThemesStore},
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
}

impl Naming {
    fn title(&self) -> String {
        match self {
            Self::Create => "Create parish theme".to_owned(),
            Self::Duplicate { source, .. } => format!("Duplicate {source}"),
            Self::Rename { .. } => "Rename Theme".to_owned(),
        }
    }

    fn note(&self) -> String {
        match self {
            Self::Create => "It starts as a copy of Ordo Black.".to_owned(),
            Self::Duplicate { source, .. } => format!("Mass plans using {source} keep it."),
            Self::Rename { name, .. } => format!("Now called {name}."),
        }
    }

    fn prefill(&self) -> String {
        match self {
            Self::Create => "Parish theme".to_owned(),
            Self::Duplicate { source, .. } => format!("{source} copy"),
            Self::Rename { name, .. } => name.clone(),
        }
    }

    fn action(&self) -> &'static str {
        match self {
            Self::Create => "Create theme",
            Self::Duplicate { .. } => "Create copy",
            Self::Rename { .. } => "Rename",
        }
    }

    /// Create and Duplicate are the same storage call.
    fn write(&self, name: String) -> ThemeWrite {
        let create = |settings: ThemeSettings, name| {
            ThemeWrite::Create(Box::new(NewTheme {
                name,
                settings,
                background: None,
            }))
        };
        match self {
            Self::Create => create(ordo_black().settings().clone(), name),
            Self::Duplicate { settings, .. } => create(ThemeSettings::clone(settings), name),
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
    _subscriptions: [Subscription; 1],
}

impl NameDialog {
    /// Opens the dialog with the suggested name in the field, which has focus.
    pub(crate) fn open(
        naming: Naming,
        store: Entity<ThemesStore>,
        library: gpui::WeakEntity<ThemeLibrary>,
        host: OverlayHost,
        environment: UiEnvironment,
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
        let overlay = Overlay::dialog(title)
            .description(note)
            .body(move |_, _, cx| body.update(cx, |panel, cx| panel.render(environment, cx)))
            .primary_gated(
                action,
                move |cx| gate.read(cx).availability(cx),
                move |window, cx| submit.update(cx, |panel, cx| panel.submit(window, cx)),
            )
            .secondary("Cancel", |_, _| {})
            .on_close(move |_, cx| {
                let _ = library.update(cx, |library, cx| library.dialog_closed(cx));
            });
        let surface = host.open(overlay, window, cx);
        panel.update(cx, |panel, _| panel.surface = surface);
        field.focus(window, cx);
        panel
    }

    /// The name field, so a test can type into it.
    #[cfg(test)]
    pub(crate) fn field(&self) -> &FieldState {
        &self.field
    }

    fn availability(&self, cx: &App) -> Availability {
        if self.field.value(cx).trim().is_empty() {
            Availability::unavailable("Type a name first.")
        } else if self.saving {
            Availability::Disabled
        } else {
            Availability::Available
        }
    }

    /// Writes the typed name. The dialog stays open until the write succeeds.
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.availability(cx).is_available() {
            return;
        }
        self.saving = true;
        let name = self.field.value(cx).trim().to_owned();
        let write = self.naming.write(name.clone());
        let renamed = match &self.naming {
            Naming::Rename { id, .. } => Some(*id),
            _ => None,
        };
        let task = self.store.update(cx, |store, cx| store.write(write, cx));
        cx.spawn_in(window, async move |this, cx| {
            let outcome = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.saving = false;
                match outcome {
                    Ok(created) => {
                        let message = match renamed {
                            Some(_) => format!("Renamed to {name}."),
                            None => format!("Created {name}."),
                        };
                        this.host.notify(Toast::confirmation(message), cx);
                        let _ = this.library.update(cx, |library, _| {
                            library.return_to(created.or(renamed));
                        });
                        this.host.close(this.surface, window, cx);
                    }
                    Err(message) => {
                        let failure = format!("Couldn't save. {message}");
                        this.host.notify(Toast::failure(failure), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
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
