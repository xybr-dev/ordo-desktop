//! The one naming dialog: **New template** and **Duplicate**.

use std::rc::Rc;

use domain::{
    identity::{MassSectionId, MassTemplateId, RevisionId},
    mass_planning::{
        HydrateTemplate, MassTemplateDraft, MassTemplateError, MassTemplates, TemplateItem,
    },
    mass_sections::default_sections,
    song_library::{find_language, languages, match_key},
};
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, IntoElement as _, KeyDownEvent,
    ParentElement, SharedString, Styled, Subscription, WeakEntity, Window, div, prelude::*, px,
    rgb,
};
use ui::{
    environment::UiEnvironment,
    overlay::{Overlay, OverlayHost, Toast},
    primitives::{
        Availability,
        button::Button,
        field::{Field, FieldState},
    },
    tokens,
};

use super::{
    TemplateLibrary,
    store::{TemplateWrite, TemplatesStore},
};
use crate::songs::{
    search_box::{SearchBox, in_surface, search_box},
    store::fresh_entity,
};

/// Why a copy can no longer be made of its source.
pub(crate) const SOURCE_GONE: &str = "The source template can\u{2019}t be read.";

/// What the dialog's name is for.
pub(crate) enum Naming {
    New,
    Duplicate {
        source: MassTemplateId,
        source_name: String,
        language: &'static str,
    },
}

impl Naming {
    fn title(&self) -> String {
        match self {
            Self::New => "New template".to_owned(),
            Self::Duplicate { source_name, .. } => format!("Duplicate {source_name}"),
        }
    }

    fn note(&self) -> &'static str {
        match self {
            Self::New => "It starts with the six default sections, all empty.",
            Self::Duplicate { .. } => {
                "A copy in another language keeps the structure. Translate its responses \
                 afterwards."
            }
        }
    }

    fn prefill(&self) -> String {
        match self {
            Self::New => String::new(),
            Self::Duplicate { source_name, .. } => format!("{source_name} copy"),
        }
    }

    fn first_language(&self) -> &'static str {
        match self {
            Self::New => languages().first().map_or("", |language| language.name()),
            Self::Duplicate { language, .. } => language,
        }
    }

    fn action(&self) -> &'static str {
        match self {
            Self::New => "Create template",
            Self::Duplicate { .. } => "Create copy",
        }
    }

    /// What storage is asked to create, checked by the library's own rules.
    fn draft(
        &self,
        library: &MassTemplates,
        name: &str,
        language: &str,
    ) -> Result<MassTemplateDraft, String> {
        let mut library = library.clone();
        let id = MassTemplateId::from_entity(fresh_entity());
        let revision = RevisionId::from_entity(fresh_entity());
        let made = match self {
            Self::New => {
                let draft = empty_draft(name, language)?;
                library.create(id, revision, draft)
            }
            Self::Duplicate { source, .. } => {
                library.duplicate(*source, id, revision, name, language, fresh_entity)
            }
        };
        made.map(|template| HydrateTemplate::from(template).draft)
            .map_err(|error| match error {
                MassTemplateError::UnknownTemplate(_) => SOURCE_GONE.to_owned(),
                error => error.to_string(),
            })
    }
}

/// The six default sections with nothing in them.
fn empty_draft(name: &str, language: &str) -> Result<MassTemplateDraft, String> {
    let ids = std::array::from_fn(|_| MassSectionId::from_entity(fresh_entity()));
    let sections = default_sections::<TemplateItem>(ids).map_err(|error| error.to_string())?;
    Ok(MassTemplateDraft::new(name, language, sections))
}

/// Why a template can't be called `typed`: it is blank, or another one than
/// `own` holds it, ignoring case and spacing as the library's own check does.
pub(crate) fn refused_name(
    library: &MassTemplates,
    typed: &str,
    own: Option<MassTemplateId>,
) -> Option<SharedString> {
    let key = match_key(typed);
    if key.is_empty() {
        return Some("Type a name first.".into());
    }
    library
        .templates()
        .find(|template| Some(template.id()) != own && match_key(template.name()) == key)?;
    // Short, so it takes one line and the dialog's buttons stay put.
    Some("That name is already used.".into())
}

pub(crate) struct NameDialog {
    naming: Naming,
    name: FieldState,
    language: &'static str,
    /// The language search, while it is open.
    picking: bool,
    search: FieldState,
    active: usize,
    /// Set when an arrow key moved the highlight, to bring it into view.
    reveal_active: bool,
    language_button: FocusHandle,
    store: Entity<TemplatesStore>,
    library: WeakEntity<TemplateLibrary>,
    host: OverlayHost,
    surface: usize,
    saving: bool,
    /// Set when the surface closes, so a save that finishes later only
    /// reports what it did.
    dismissed: bool,
    _subscriptions: [Subscription; 3],
}

impl NameDialog {
    /// Opens the dialog with the suggested name in the field, which has focus.
    pub(crate) fn open(
        naming: Naming,
        store: Entity<TemplatesStore>,
        library: WeakEntity<TemplateLibrary>,
        host: OverlayHost,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let name = FieldState::new(window, cx);
        name.set_value(naming.prefill(), window, cx);
        let search = FieldState::new(window, cx);
        let language_button = cx.focus_handle().tab_stop(true);
        let panel = cx.new(|cx| {
            let weak = cx.weak_entity();
            let typed = name.subscribe(cx, move |_, cx| {
                let _ = weak.update(cx, |_: &mut Self, cx| cx.notify());
            });
            let weak = cx.weak_entity();
            let searched = search.subscribe(cx, move |_, cx| {
                let _ = weak.update(cx, |panel: &mut Self, cx| {
                    panel.active = 0;
                    cx.notify();
                });
            });
            let read = cx.observe(&store, |_, _, cx| cx.notify());
            Self {
                language: naming.first_language(),
                naming,
                name: name.clone(),
                picking: false,
                search: search.clone(),
                active: 0,
                reveal_active: false,
                language_button,
                store: store.clone(),
                library: library.clone(),
                host: host.clone(),
                surface: 0,
                saving: false,
                dismissed: false,
                _subscriptions: [typed, searched, read],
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
        name.focus(window, cx);
        // An offered name is selected, so typing replaces it.
        name.select_all(window, cx);
        panel
    }

    #[cfg(test)]
    pub(crate) fn language(&self) -> &'static str {
        self.language
    }

    #[cfg(test)]
    pub(crate) fn name(&self, cx: &App) -> String {
        self.name.value(cx).to_string()
    }

    pub(super) fn availability(&self, cx: &App) -> Availability {
        let typed = self.name.value(cx);
        let typed = typed.trim();
        let library = self.store.read(cx).templates();
        if let Naming::Duplicate { source, .. } = &self.naming
            && library.template(*source).is_err()
        {
            Availability::unavailable(SOURCE_GONE)
        } else if self.saving && !typed.is_empty() {
            Availability::Disabled
        } else if let Some(why) = refused_name(library, typed, None) {
            Availability::unavailable(why)
        } else {
            Availability::Available
        }
    }

    /// Creates the template. The dialog stays open until the write succeeds,
    /// and what the write did is reported even if it was closed before that.
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.availability(cx).is_available() {
            return;
        }
        let name = self.name.value(cx).trim().to_owned();
        let library = self.store.read(cx).templates();
        let draft = match self.naming.draft(library, &name, self.language) {
            Ok(draft) => draft,
            Err(message) => {
                let failure = format!("Couldn't create {name}. {message}");
                self.host.notify(Toast::failure(failure), cx);
                return;
            }
        };
        self.saving = true;
        let language = self.language;
        let write = TemplateWrite::Create(Box::new(draft));
        let task = self.store.update(cx, |store, cx| store.write(write, cx));
        let dialog = cx.weak_entity();
        let (library, host) = (self.library.clone(), self.host.clone());
        window
            .spawn(cx, async move |cx| {
                let outcome = task.await;
                cx.update(|window, cx| {
                    let open = dialog.upgrade().filter(|open| !open.read(cx).dismissed);
                    match outcome {
                        Ok(written) => {
                            host.notify(Toast::confirmation(format!("Created {name}.")), cx);
                            let _ = library.update(cx, |library, cx| {
                                library.show_language(language, cx);
                            });
                            if let Some(open) = open {
                                let _ = library.update(cx, |library, _| {
                                    library.return_to(written.created);
                                });
                                let surface = open.read(cx).surface;
                                host.close(surface, window, cx);
                            }
                        }
                        Err(message) => {
                            let failure = match &open {
                                Some(_) => format!("Couldn't save. {message}"),
                                None => format!("Couldn't create {name}. {message}"),
                            };
                            host.notify(Toast::failure(failure), cx);
                            if let Some(open) = open {
                                open.update(cx, |dialog, cx| {
                                    dialog.saving = false;
                                    cx.notify();
                                });
                            }
                        }
                    }
                })
                .ok();
            })
            .detach();
        cx.notify();
    }

    fn toggle_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.picking {
            self.close_picker(window, cx);
            return;
        }
        self.picking = true;
        self.active = 0;
        self.search.set_value("", window, cx);
        self.search.focus(window, cx);
        cx.notify();
    }

    /// Closes the language search and gives focus back to its button.
    fn close_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.picking {
            self.picking = false;
            self.language_button.focus(window, cx);
            cx.notify();
        }
    }

    fn choose(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let found = find_language(&self.search.value(cx));
        if let Some(found) = found.get(at) {
            self.language = found.language.name();
            self.close_picker(window, cx);
        }
    }

    /// Up, Down and Enter in the language search; Enter in the name creates.
    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        let key = event.keystroke.key.as_str();
        if self.picking && self.search.focus_handle(cx).is_focused(window) {
            let rows = find_language(&self.search.value(cx)).len();
            match key {
                "enter" => self.choose(self.active, window, cx),
                "down" if rows > 0 => {
                    self.active = (self.active + 1) % rows;
                    self.reveal_active = true;
                }
                "up" if rows > 0 => {
                    self.active = (self.active + rows - 1) % rows;
                    self.reveal_active = true;
                }
                _ => return,
            }
        } else if key == "enter" && self.name.focus_handle(cx).is_focused(window) {
            self.submit(window, cx);
        } else {
            return;
        }
        cx.notify();
        cx.stop_propagation();
    }

    fn render(&mut self, environment: UiEnvironment, cx: &mut Context<Self>) -> AnyElement {
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let weak = cx.weak_entity();
        let button = Button::new(
            "template-language",
            format!("Language: {}", self.language),
            environment,
        )
        .name("Language")
        .on_surface(palette.surface)
        .track_focus(&self.language_button)
        .on_activate(move |window, cx| {
            let _ = weak.update(cx, |panel, cx| panel.toggle_picker(window, cx));
        });
        let reveal = std::mem::take(&mut self.reveal_active).then(|| self.host.clone());
        let picker = self.picking.then(|| self.picker(reveal, environment, cx));
        let root = div()
            .debug_selector(|| "template-name-dialog".into())
            .flex()
            .flex_col()
            .items_start()
            .gap(px(scale.apply(tokens::spacing::RELATED)))
            .text_color(rgb(palette.text))
            .on_key_down(cx.listener(Self::key_down))
            .child(div().w_full().child(Field::new(
                "template-name",
                "Name",
                &self.name,
                environment,
            )))
            .child(
                div()
                    .debug_selector(|| "template-language".into())
                    .child(button),
            )
            .children(picker);
        let weak = cx.weak_entity();
        // Escape closes the search before it closes the dialog.
        ui::overlay::escape_first(root, move |window, cx| {
            weak.update(cx, |panel, cx| {
                let open = panel.picking;
                panel.close_picker(window, cx);
                open
            })
            .unwrap_or(false)
        })
        .into_any_element()
    }

    fn picker(
        &self,
        reveal: Option<OverlayHost>,
        environment: UiEnvironment,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let typed = self.search.value(cx);
        let rows: Vec<_> = find_language(&typed)
            .into_iter()
            .map(|found| {
                let also = found.matched_alias;
                let detail = also.map(|alias| format!("also called {alias}"));
                (found.language.name().to_owned(), detail)
            })
            .collect();
        let none = (!typed.trim().is_empty())
            .then(|| format!("No language in Ordo\u{2019}s list matches \u{201c}{typed}\u{201d}."));
        let weak = cx.weak_entity();
        let choose = Rc::new(move |at: usize, window: &mut Window, cx: &mut App| {
            let _ = weak.update(cx, |panel, cx| panel.choose(at, window, cx));
        });
        let weak = cx.weak_entity();
        search_box(
            SearchBox {
                selector: "template-picker-language",
                prefix: "template-pick",
                row_id: "template-pick-row",
                done_id: "template-pick-done",
                field_id: "template-language-search",
                name: "Language",
                placeholder: "Find a language",
                field: &self.search,
                active: self.active.min(rows.len().saturating_sub(1)),
                rows,
                reveal: reveal.map(in_surface),
                none,
                foot: "A template\u{2019}s language can\u{2019}t be changed later.",
            },
            environment,
            choose,
            move |window, cx| {
                let _ = weak.update(cx, |panel, cx| panel.close_picker(window, cx));
            },
        )
    }
}
