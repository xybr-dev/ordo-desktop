//! The Template Editor: one visit to one template.
//!
//! [`TemplateEditor`] owns the visit's [`EditSession`], so autosave, Undo and
//! leaving work as they do for an Arrangement, and it owns the outline, which
//! knows only of sections and items. Nothing here repeats a domain rule.

mod details_pane;
mod fields;
mod item_pane;
mod panes;
mod samples;

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    future::Future,
    pin::Pin,
    rc::Rc,
};

use domain::{
    identity::{MassItemId, MassTemplateId, RevisionId},
    mass_planning::{ConditionalRule, ReadingRole, Requirement, TemplateItem, TemplateItemKind},
    mass_sections::{MassSections, SectionError},
    revisions::EditPoint,
};
use gpui::{
    AnyElement, App, AppContext as _, AsyncApp, Context, Entity, FocusHandle, FontWeight,
    IntoElement, ParentElement, SharedString, Styled, Subscription, Task, WeakEntity, Window, div,
    prelude::*, px, rgb,
};
use storage::{MassTemplateContent, MassTemplateRecord, StorageError};
use ui::{
    assets::icon,
    environment::UiEnvironment,
    overlay::{OverlayHost, Toast},
    primitives::{Availability, button::Button, selection::SelectionState},
    scroll::Scroll,
    tokens,
};

use self::{
    fields::{Binding, Text},
    panes::{Layout, Side, edit_keys},
    samples::SAMPLES,
};
use super::store::TemplatesStore;
use crate::{
    edit_session::{
        CommitPoint, EditSession, Edited, NavigationGuard, RevisionPort, SaveFailure, SaveState,
    },
    mass_structure::{Added, Addition, Change, Described, Host, Outline},
};

const RETRY_FIRST: &str = "Retry the save before changing the outline.";
/// The same, for a choice in a pane.
const RETRY_BEFORE_CHOICE: &str = "Retry the save before changing anything else.";
/// Decision 287's banner.
const APPLIES_FROM_NOW: &str = "Changes here apply to Mass plans created from now on. Plans \
                                already made from this template don\u{2019}t change.";
const STILL_SAVING: &str = "Still saving. Try again.";
const CHANGED_ELSEWHERE: &str = "This template was changed elsewhere. Nothing was overwritten, \
    and your latest changes aren\u{2019}t saved.";

/// Persists the content through the store, over the revision it last wrote.
struct Port {
    store: WeakEntity<TemplatesStore>,
    id: MassTemplateId,
    base: Rc<Cell<RevisionId>>,
    /// Set when storage holds a newer revision than the editor's.
    conflicted: Rc<Cell<bool>>,
    cx: AsyncApp,
}

impl RevisionPort<MassTemplateContent> for Port {
    fn commit(
        &self,
        content: MassTemplateContent,
        point: CommitPoint,
    ) -> Pin<Box<dyn Future<Output = Result<(), SaveFailure>>>> {
        let (store, id) = (self.store.clone(), self.id);
        let (base, conflicted) = (self.base.clone(), self.conflicted.clone());
        let mut cx = self.cx.clone();
        // The store is updated when the future is polled: the session holds
        // its own entity while it calls this.
        Box::pin(async move {
            let failure = |message: &str| SaveFailure {
                message: SharedString::from(message.to_owned()),
            };
            let Some(session) = point.session else {
                return Err(failure("A template is saved as edits."));
            };
            let saving = store
                .update(&mut cx, |store, cx| {
                    store.save(id, content, session, base.get(), cx)
                })
                .map_err(|_| failure("The parish store is not open."))?;
            match saving.await {
                Ok(revision) => {
                    base.set(revision);
                    Ok(())
                }
                Err(error) => {
                    eprintln!("a Mass template was not saved: {error}");
                    if matches!(error, StorageError::StaleRevision { .. }) {
                        conflicted.set(true);
                    }
                    Err(failure("The template couldn\u{2019}t be saved."))
                }
            }
        })
    }
}

fn icon_of(kind: &TemplateItemKind) -> (&'static str, &'static str) {
    match kind {
        TemplateItemKind::SongSlot { .. } => ("Song slot", icon::MIC),
        TemplateItemKind::ReadingSlot { .. } => ("Reading slot", icon::FILE_TEXT),
        TemplateItemKind::Song { .. } => ("Song", icon::MIC),
        TemplateItemKind::ResponsePrayer { .. } => ("Response sequence", icon::LIST),
        TemplateItemKind::GeneralPresentation { .. } => ("General Presentation", icon::LAYOUT_GRID),
        TemplateItemKind::Hold => ("Hold", icon::SQUARE),
    }
}

fn describe(item: &TemplateItem) -> Described {
    let (kind, icon) = icon_of(item.kind());
    let note = match item.requirement() {
        Requirement::Optional => Some("Optional"),
        Requirement::Conditional(_) => Some("Conditional"),
        Requirement::Required | Requirement::Always => None,
    };
    Described {
        title: item.title().to_owned().into(),
        kind,
        icon,
        note,
        mark: None,
    }
}

/// An item as the outline shows it, marked while it is checked against a
/// sample Celebration.
fn describe_checked(item: &TemplateItem, check: Option<usize>) -> Described {
    let mut described = describe(item);
    let sample = check.and_then(|at| SAMPLES.get(at));
    described.mark = sample.and_then(|sample| samples::mark(item, sample));
    if described.mark.is_some() {
        described.note = None;
    }
    described
}

fn retitle(item: &TemplateItem, title: &str) -> Result<TemplateItem, SharedString> {
    TemplateItem::new(
        item.id(),
        title,
        item.requirement().clone(),
        item.kind().clone(),
    )
    .map_err(|_| "An item needs a name".into())
}

/// What the outline's **Add** offers for a template.
fn additions() -> Vec<Addition<TemplateItem>> {
    let slot = |label: &'static str,
                title: &'static str,
                requirement: Requirement,
                kind: TemplateItemKind| {
        let (_, icon) = icon_of(&kind);
        Addition {
            label,
            icon,
            make: Ok(Rc::new(move |id| {
                TemplateItem::new(id, title, requirement.clone(), kind.clone()).ok()
            })),
        }
    };
    let link = |label: &'static str, icon: &'static str| Addition {
        label,
        icon,
        make: Err("Needs a Library entry".into()),
    };
    vec![
        slot(
            "Song slot",
            "Song",
            Requirement::Required,
            TemplateItemKind::SongSlot {
                moment: "Communion".to_owned(),
            },
        ),
        slot(
            "Reading slot",
            "Reading",
            Requirement::Required,
            TemplateItemKind::ReadingSlot {
                role: ReadingRole::FirstReading,
                exchanges: Default::default(),
            },
        ),
        slot("Hold", "Hold", Requirement::Always, TemplateItemKind::Hold),
        link("Response sequence", icon::LIST),
        link("General Presentation", icon::LAYOUT_GRID),
    ]
}

/// Gives this template, which has the name passed in, its language's fallback
/// role, as the list does.
pub(super) type ChooseFallback = Rc<dyn Fn(String, &mut Window, &mut App)>;

/// Opens this template's History.
pub(super) type ShowHistory = Rc<dyn Fn(&mut Window, &mut App)>;

const HISTORY_BLOCKED: &str = "Couldn\u{2019}t save, so History didn\u{2019}t open. \
                               Retry the save first.";

/// The content before a structural change, for its toast's **Undo**.
#[derive(Clone)]
struct Before {
    content: MassTemplateContent,
    added: Option<Added>,
    /// How many changes the session had counted once it was made.
    changes: u64,
}

pub(crate) struct TemplateEditor {
    id: MassTemplateId,
    language: &'static str,
    session: Entity<EditSession<MassTemplateContent>>,
    outline: Entity<Outline<TemplateItem>>,
    conflicted: Rc<Cell<bool>>,
    overlays: OverlayHost,
    back_focus: FocusHandle,
    /// The message of the structure toast still offering Undo.
    toast: Option<SharedString>,
    store: WeakEntity<TemplatesStore>,
    choose_fallback: ChooseFallback,
    show_history: ShowHistory,
    /// The History press waiting for a save.
    opening_history: Option<Task<()>>,
    /// The sample Celebration being checked against, which is never saved.
    check: Rc<Cell<Option<usize>>>,
    texts: HashMap<Text, Binding>,
    moment_choice: SelectionState,
    role_choice: SelectionState,
    check_choice: SelectionState,
    layout: Layout,
    /// Whether a width has been taken yet.
    arranged: bool,
    /// The slideover that is open, and its surface.
    side: Option<(Side, usize)>,
    /// How many times each slideover has been opened.
    openings: [usize; 2],
    /// The rule each item's Conditional last had in this visit.
    rules: HashMap<MassItemId, ConditionalRule>,
    /// How often a slideover drew its pane.
    #[cfg(test)]
    pub(super) side_draws: usize,
    /// The buttons that open the outline and the details.
    openers: [FocusHandle; 2],
    /// The outline and details panes, while they have a place on the page.
    panes: [FocusHandle; 2],
    item_scroll: Scroll,
    details_scroll: Scroll,
    /// The parts of the panes, and the focus last scrolled into view.
    parts: HashMap<&'static str, FocusHandle>,
    revealed: Rc<RefCell<Option<FocusHandle>>>,
    _observers: Vec<Subscription>,
}

impl TemplateEditor {
    pub(crate) fn new(
        record: &MassTemplateRecord,
        store: WeakEntity<TemplatesStore>,
        overlays: OverlayHost,
        choose_fallback: ChooseFallback,
        show_history: ShowHistory,
        cx: &mut Context<Self>,
    ) -> Self {
        let template = &record.template;
        let id = template.id();
        let conflicted: Rc<Cell<bool>> = Rc::default();
        let port: Rc<dyn RevisionPort<MassTemplateContent>> = Rc::new(Port {
            store: store.clone(),
            id,
            base: Rc::new(Cell::new(template.revision())),
            conflicted: conflicted.clone(),
            cx: cx.to_async(),
        });
        let committed = MassTemplateContent::from(template);
        let session = cx.new(|cx| EditSession::new(Edited::MassTemplate(id), committed, port, cx));
        let editor = cx.weak_entity();
        let read = session.clone();
        let check: Rc<Cell<Option<usize>>> = Rc::default();
        let checked = check.clone();
        let host = Host {
            title: "Template outline".into(),
            sections: Rc::new(move |cx: &App| -> MassSections<TemplateItem> {
                read.read(cx).content().sections.clone()
            }),
            describe: Rc::new(move |item| describe_checked(item, checked.get())),
            retitle: Rc::new(retitle),
            additions: additions(),
            apply: Rc::new(move |change, cx| {
                editor
                    .update(cx, |editor, cx| editor.apply(change, cx))
                    .unwrap_or(false)
            }),
        };
        let outline = cx.new(|cx| Outline::new(host, cx));
        let mut observers = vec![
            // The pane reads the selection even while the outline isn't drawn.
            cx.observe(&session, |editor: &mut Self, _, cx| {
                editor.outline.update(cx, |outline, cx| outline.follow(cx));
                cx.notify();
            }),
            cx.observe(&outline, |_, _, cx| cx.notify()),
        ];
        if let Some(store) = store.upgrade() {
            observers.push(cx.observe(&store, |_, _, cx| cx.notify()));
        }
        let choice = |cx: &mut Context<Self>| SelectionState::new(Vec::new(), None, cx);
        Self {
            id,
            language: template.language(),
            session,
            outline,
            conflicted,
            overlays,
            back_focus: cx.focus_handle().tab_stop(true),
            toast: None,
            store,
            choose_fallback,
            show_history,
            opening_history: None,
            check,
            texts: HashMap::new(),
            moment_choice: choice(cx),
            role_choice: choice(cx),
            check_choice: choice(cx),
            layout: Layout::Three,
            arranged: false,
            side: None,
            openings: [0; 2],
            rules: HashMap::new(),
            #[cfg(test)]
            side_draws: 0,
            openers: [(); 2].map(|()| cx.focus_handle().tab_stop(true)),
            panes: [(); 2].map(|()| cx.focus_handle()),
            item_scroll: Scroll::new(),
            details_scroll: Scroll::new(),
            parts: HashMap::new(),
            revealed: Rc::default(),
            _observers: observers,
        }
    }

    pub(crate) fn id(&self) -> MassTemplateId {
        self.id
    }

    /// Whether the outline pane, and the details pane, hold the keyboard.
    #[cfg(test)]
    pub(super) fn panes_focused(&self, window: &Window) -> [bool; 2] {
        [0, 1].map(|at| self.panes[at].is_focused(window))
    }

    /// How many changes this visit has made.
    pub(super) fn change_count(&self, cx: &App) -> u64 {
        self.session.read(cx).change_count()
    }

    pub(super) fn is_saved(&self, cx: &App) -> bool {
        self.session.read(cx).save_state() == SaveState::Saved
    }

    /// Opens History once what is pending is written; a failed save keeps the
    /// editor and says why.
    fn ask_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let flush = self.request_navigation(cx);
        self.opening_history = Some(cx.spawn_in(window, async move |this, cx| {
            let guard = flush.await;
            let show = this.update(cx, |this, cx| {
                if guard == NavigationGuard::Blocked {
                    this.overlays.notify(Toast::failure(HISTORY_BLOCKED), cx);
                }
                (guard == NavigationGuard::Proceed).then(|| this.show_history.clone())
            });
            if let Ok(Some(show)) = show {
                let _ = cx.update(|window, cx| show(window, cx));
            }
        }));
    }

    pub(crate) fn is_conflicted(&self) -> bool {
        self.conflicted.get()
    }

    pub(crate) fn focus_outline(&self, cx: &mut Context<Self>) {
        self.outline
            .update(cx, |outline, cx| outline.focus_first(cx));
    }

    /// Saves what the outline asks for.
    fn apply(&mut self, change: Change<TemplateItem>, cx: &mut Context<Self>) -> bool {
        match change {
            Change::Typing(edit) => {
                self.session.update(cx, |session, cx| {
                    session.text_edited(
                        |content| {
                            // Already tried by the outline on the same content.
                            let _: Result<(), SectionError> = edit.apply(&mut content.sections);
                        },
                        cx,
                    );
                });
                true
            }
            Change::Settled => {
                self.flush(cx);
                true
            }
            Change::Structure { edit, done, added } => {
                let content = self.session.read(cx).content().clone();
                if edit.clone().apply(&mut content.sections.clone()).is_err() {
                    return false;
                }
                let taken = self.session.update(cx, |session, cx| {
                    session.structural(
                        EditPoint::Structural,
                        |content| {
                            let _: Result<(), SectionError> = edit.apply(&mut content.sections);
                        },
                        cx,
                    )
                });
                if !taken {
                    self.refused(cx);
                    return false;
                }
                let before = Before {
                    content,
                    added,
                    changes: self.session.read(cx).change_count(),
                };
                self.offer_undo(done, before, cx);
                true
            }
        }
    }

    fn offer_undo(&mut self, done: SharedString, before: Before, cx: &mut Context<Self>) {
        self.dismiss_toast(cx);
        let editor = cx.weak_entity();
        let toast = Toast::confirmation(done.clone()).undo("Undo", move |window, cx| {
            let before = before.clone();
            let _ = editor.update(cx, |editor, cx| editor.take_back(before, window, cx));
        });
        self.toast = Some(done);
        self.overlays.notify(toast, cx);
    }

    fn dismiss_toast(&mut self, cx: &mut Context<Self>) {
        if let Some(toast) = self.toast.take() {
            self.overlays.dismiss_toast(toast, cx);
        }
    }

    /// A toast's **Undo**: the content as it was before that change. Refused
    /// once something else has changed; naming what was added does not count.
    fn take_back(&mut self, before: Before, window: &mut Window, cx: &mut Context<Self>) {
        // The toast takes the keyboard with it.
        self.return_to_outline(window, cx);
        let session = self.session.clone();
        if session.read(cx).change_count() == before.changes {
            // A save in flight refuses Undo, so wait for it.
            let flush = session.update(cx, |session, cx| session.request_navigation(cx));
            cx.spawn_in(window, async move |this, cx| {
                let guard = flush.await;
                let _ = this.update(cx, |this, cx| {
                    if guard == NavigationGuard::Proceed
                        && this.session.read(cx).change_count() == before.changes
                    {
                        this.undo(cx);
                    } else {
                        this.refused(cx);
                    }
                });
            })
            .detach();
            return;
        }
        let mut without = session.read(cx).content().clone();
        let removed = match before.added {
            Some(Added::Item(id)) => without.sections.remove_item(id).is_ok(),
            Some(Added::Section(id)) => without.sections.remove_section(id).is_ok(),
            None => false,
        };
        if !removed || without != before.content {
            let why = "Nothing was undone: the template has changed since. \
                       Ctrl+Z takes back the latest change.";
            self.overlays.notify(Toast::failure(why), cx);
            return;
        }
        let taken = session.update(cx, |session, cx| {
            session.structural(
                EditPoint::Structural,
                |content| *content = before.content,
                cx,
            )
        });
        if !taken {
            self.refused(cx);
        }
    }

    /// Puts the keyboard back in the outline, or on what stands for it while it
    /// has no place.
    fn return_to_outline(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.side {
            Some((Side::Details, _)) => self.panes[Side::Details as usize].focus(window, cx),
            None if !self.is_fixed(Side::Outline) => {
                self.opener(Side::Outline).focus(window, cx);
            }
            _ => self
                .outline
                .update(cx, |outline, cx| outline.focus_current(cx)),
        }
    }

    /// One choice, which saves at once and is its own step of Undo.
    fn change(&mut self, apply: impl FnOnce(&mut MassTemplateContent), cx: &mut Context<Self>) {
        let held = self.session.read(cx).content();
        let mut next = held.clone();
        apply(&mut next);
        if next == *held {
            return;
        }
        let taken = self.session.update(cx, |session, cx| {
            session.structural(EditPoint::Structural, |content| *content = next, cx)
        });
        if !taken {
            self.refused_saying(RETRY_BEFORE_CHOICE, cx);
        }
    }

    fn refused(&self, cx: &mut Context<Self>) {
        self.refused_saying(RETRY_FIRST, cx);
    }

    /// Says why an edit was not taken; `retry` is for a save that failed.
    fn refused_saying(&self, retry: &'static str, cx: &mut Context<Self>) {
        let why = match self.session.read(cx).save_state() {
            SaveState::CouldntSave if self.is_conflicted() => CHANGED_ELSEWHERE,
            SaveState::CouldntSave => retry,
            SaveState::Saving => STILL_SAVING,
            SaveState::Saved => return,
        };
        self.overlays.notify(Toast::failure(why), cx);
    }

    /// Ctrl+Z.
    fn undo(&mut self, cx: &mut Context<Self>) {
        if !self.session.update(cx, |session, cx| session.undo(cx)) {
            self.refused(cx);
        }
    }

    fn redo(&mut self, cx: &mut Context<Self>) {
        if !self.session.update(cx, |session, cx| session.redo(cx)) {
            self.refused(cx);
        }
    }

    /// Writes what is pending; see [`EditSession::request_navigation`].
    pub(crate) fn request_navigation(&mut self, cx: &mut Context<Self>) -> Task<NavigationGuard> {
        self.session
            .update(cx, |session, cx| session.request_navigation(cx))
    }

    /// Drops a History that is waiting for a save.
    pub(super) fn cancel_history(&mut self) {
        self.opening_history = None;
    }

    /// Writes pending text now, without leaving.
    pub(crate) fn flush(&mut self, cx: &mut Context<Self>) {
        self.session
            .update(cx, |session, cx| session.focus_left(cx));
    }

    pub(crate) fn retry_save(&mut self, cx: &mut Context<Self>) {
        self.session
            .update(cx, |session, cx| session.retry_save(cx));
    }

    /// Ends the visit. `discard` drops what could not be saved.
    pub(crate) fn leave(&mut self, discard: bool, cx: &mut Context<Self>) {
        self.dismiss_toast(cx);
        self.session.update(cx, |session, cx| {
            if discard {
                session.leave_without_saving(cx);
            } else {
                session.leave(cx);
            }
        });
    }

    /// The header and the panes, in the `width` the workspace has.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render(
        &mut self,
        on_back: impl Fn(&mut Window, &mut App) + 'static,
        on_reload: impl Fn(&mut Window, &mut App) + 'static,
        environment: UiEnvironment,
        gutter: f32,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        self.arrange(width, scale, window, cx);
        let gap = px(scale.apply(tokens::spacing::RELATED));
        let content = self.session.read(cx).content();
        let name = content.name.clone();
        let items = content.sections.sections().iter();
        let slots = items
            .flat_map(|section| section.items())
            .filter(|item| {
                matches!(
                    item.kind(),
                    TemplateItemKind::SongSlot { .. } | TemplateItemKind::ReadingSlot { .. }
                )
            })
            .count();
        let detail = format!(
            "{} \u{b7} {slots} slot{}",
            self.language,
            if slots == 1 { "" } else { "s" }
        );
        let state = self.session.read(cx).save_state();
        let conflicted = self.conflicted.get();
        let editor = cx.weak_entity();
        let retry = (state == SaveState::CouldntSave && !conflicted).then(|| {
            div().debug_selector(|| "template-retry".into()).child(
                Button::new("template-retry-button", "Try again", environment)
                    .on_surface(palette.surface)
                    .on_activate(move |_, cx| {
                        let _ = editor.update(cx, |editor, cx| editor.retry_save(cx));
                    }),
            )
        });
        let label = state.label();
        let editor = cx.weak_entity();
        let history = div().debug_selector(|| "template-history".into()).child(
            Button::new("template-history-button", "History", environment)
                .on_surface(palette.surface)
                .on_activate(move |window, cx| {
                    let _ = editor.update(cx, |editor, cx| editor.ask_history(window, cx));
                }),
        );
        let header = div()
            .debug_selector(|| "template-header".into())
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(gap)
            .px(px(gutter))
            .py(gap)
            .bg(rgb(palette.surface))
            .border_b(px(tokens::border::SEPARATOR))
            .border_color(rgb(palette.border))
            .child(
                div().debug_selector(|| "template-back".into()).child(
                    Button::new("template-back-button", "Templates", environment)
                        .name("Back to Templates")
                        .icon(icon::ARROW_LEFT)
                        .quiet()
                        .on_surface(palette.surface)
                        .availability(Availability::Available)
                        .track_focus(&self.back_focus)
                        .on_activate(on_back),
                ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(scale.apply(160.0)))
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(scale.apply(tokens::typography::TITLE.size)))
                    .child(name),
            )
            .child(div().text_color(rgb(palette.text_muted)).child(detail))
            .child(
                div()
                    .debug_selector(move || format!("template-save-state-{label}"))
                    .text_color(rgb(if state == SaveState::CouldntSave {
                        palette.warning
                    } else {
                        palette.text_muted
                    }))
                    .child(label),
            )
            .children(retry)
            .child(history)
            .children(self.openers(environment, cx));
        let applies = div()
            .debug_selector(|| "template-applies".into())
            .flex_none()
            .px(px(gutter))
            .py(gap)
            .border_b(px(tokens::border::SEPARATOR))
            .border_color(rgb(palette.border))
            .text_size(px(scale.apply(tokens::typography::META.size)))
            .text_color(rgb(palette.text_muted))
            .child(APPLIES_FROM_NOW);
        let checking = self.check_strip(environment, gutter, cx);
        let banner = conflicted.then(|| {
            div()
                .debug_selector(|| "template-conflict".into())
                .flex_none()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(gap)
                .px(px(gutter))
                .py(gap)
                .bg(rgb(palette.surface_secondary))
                .child(
                    div()
                        .text_color(rgb(palette.warning))
                        .child(CHANGED_ELSEWHERE),
                )
                .child(
                    Button::new("template-reload", "Reload template", environment)
                        .on_surface(palette.surface_secondary)
                        .on_activate(on_reload),
                )
        });
        let columns = self.columns(width, environment, gutter, window, cx);
        let root = div()
            .id("template-editor")
            .debug_selector(|| "template-editor".into());
        edit_keys(root, cx.weak_entity())
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(palette.background))
            .child(header)
            .child(applies)
            .children(checking)
            .children(banner)
            .child(columns)
            .into_any_element()
    }

    /// The buttons that open the panes with no room of their own.
    fn openers(&self, environment: UiEnvironment, cx: &mut Context<Self>) -> Vec<gpui::Div> {
        let palette = tokens::palette(environment.appearance());
        let buttons = self.hidden().map(|side| {
            let editor = cx.weak_entity();
            let button = Button::new(side.title(), side.title(), environment)
                .icon(match side {
                    Side::Outline => icon::LIST,
                    Side::Details => icon::SLIDERS_HORIZONTAL,
                })
                .on_surface(palette.surface)
                .track_focus(self.opener(side))
                .on_activate(move |window, cx| {
                    let _ = editor.update(cx, |editor, cx| editor.open_side(side, window, cx));
                });
            div()
                .debug_selector(move || format!("template-open-{}", side.title()))
                .child(button)
        });
        buttons.collect()
    }

    /// Says that a check is on, at any width, and closes it.
    fn check_strip(
        &self,
        environment: UiEnvironment,
        gutter: f32,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        let sample = SAMPLES.get(self.check.get()?)?;
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let editor = cx.weak_entity();
        let close = Button::new("template-check-close", "Close check", environment)
            .on_surface(palette.surface_secondary)
            .on_activate(move |window, cx| {
                let _ = editor.update(cx, |editor, cx| {
                    editor.set_check(None, cx);
                    // This button goes with the check.
                    editor.return_to_outline(window, cx);
                });
            });
        Some(
            div()
                .debug_selector(|| "template-checking".into())
                .flex_none()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(scale.apply(tokens::spacing::RELATED)))
                .px(px(gutter))
                .py(px(scale.apply(tokens::spacing::RELATED)))
                .bg(rgb(palette.surface_secondary))
                .child(format!(
                    "Checking against {}. Nothing is saved.",
                    sample.name
                ))
                .child(close),
        )
    }
}
