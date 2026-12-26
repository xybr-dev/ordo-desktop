//! The Template Editor: one visit to one template.
//!
//! [`TemplateEditor`] is a [`StructureEditor`], so autosave, Undo and leaving
//! work as they do for a Mass, and it owns the outline, which knows only of
//! sections and items. Nothing here repeats a domain rule.

mod details_pane;
mod fields;
mod item_pane;
mod panes;
mod samples;

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
};

use domain::{
    identity::{MassItemId, MassTemplateId},
    mass_planning::{ConditionalRule, ReadingRole, Requirement, TemplateItem, TemplateItemKind},
    mass_sections::MassSections,
};
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, FontWeight, IntoElement,
    ParentElement, SharedString, Styled, Subscription, Task, WeakEntity, Window, div, prelude::*,
    px, rgb,
};
use storage::{MassTemplateContent, MassTemplateRecord};
use ui::{
    accessibility::RegionRegistry,
    assets::icon,
    environment::UiEnvironment,
    overlay::{OverlayHost, Toast},
    primitives::{Availability, button::Button, selection::SelectionState},
    tokens,
};

use self::{
    fields::{Binding, Text},
    panes::template_panes,
    samples::SAMPLES,
};
use super::store::TemplatesStore;
use crate::{
    edit_session::{Edited, NavigationGuard, SaveState},
    mass_structure::{Addition, Described, Edit, Host, Outline},
    masses::editing::{
        Draft, RETRY_BEFORE_CHOICE, Refused, StructureEditor, Words, conflict_banner, edit_keys,
        steps,
    },
    shell::EDITOR_ACTIONS,
    three_panes::{PaneOwner, Panes, pick_closes},
};

/// Decision 287's banner, with how many plans there are when that is known.
pub(super) fn applies_from_now(made: Option<usize>) -> String {
    let already = match made {
        None => "Plans already made from this template don\u{2019}t change.".to_owned(),
        Some(0) => "No plan has been made from this template yet.".to_owned(),
        Some(1) => "The 1 plan already made from this template doesn\u{2019}t change.".to_owned(),
        Some(made) => {
            format!("The {made} plans already made from this template don\u{2019}t change.")
        }
    };
    format!("Changes here apply to Mass plans created from now on. {already}")
}

const WORDS: Words = Words {
    named: "a Mass template",
    not_edits: "A template is saved as edits.",
    not_saved: "The template couldn\u{2019}t be saved.",
    changed_elsewhere: "This template was changed elsewhere. Nothing was overwritten, and your \
        latest changes aren\u{2019}t saved.",
    leaving_loses: "This template was changed elsewhere. Leaving now would lose your latest \
        changes.",
    changed_since: "Nothing was undone: the template has changed since. Ctrl+Z takes back the \
        latest change.",
};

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
                moment: item_pane::MOMENTS[0].to_owned(),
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

pub(crate) struct TemplateEditor {
    id: MassTemplateId,
    language: &'static str,
    draft: Draft<MassTemplateContent>,
    outline: Entity<Outline<TemplateItem>>,
    overlays: OverlayHost,
    back_focus: FocusHandle,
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
    panes: Panes,
    /// The rule each item's Conditional last had in this visit.
    rules: HashMap<MassItemId, ConditionalRule>,
    /// Song slots added in this visit that no section chose a moment for.
    unchosen: RefCell<HashSet<MassItemId>>,
    /// How many Mass plans were made from the template, once that is read.
    made: Option<usize>,
    /// The read of `made`, asked once a visit.
    _counting: Option<Task<()>>,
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
        let slot = store.clone();
        let draft = Draft::new(
            Edited::MassTemplate(id),
            MassTemplateContent::from(template),
            template.revision(),
            &WORDS,
            move |cx, content, session, base| {
                slot.update(cx, |store, cx| store.save(id, content, session, base, cx))
                    .map_err(|_| Refused::Closed)
            },
            cx,
        );
        let session = draft.session.clone();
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
        let picked = pick_closes(cx.weak_entity());
        let outline = cx.new(|cx| Outline::new(host, cx).on_pick(picked));
        let mut observers = vec![
            // The pane reads the selection even while the outline isn't drawn.
            cx.observe(&session, |editor: &mut Self, _, cx| {
                editor.outline.update(cx, |outline, cx| outline.follow(cx));
                cx.notify();
            }),
            cx.observe(&outline, |_, _, cx| cx.notify()),
        ];
        let mut counting = None;
        if let Some(store) = store.upgrade() {
            observers.push(cx.observe(&store, |_, _, cx| cx.notify()));
            let read = store.read(cx).plans_made(id);
            counting = Some(cx.spawn(async move |editor, cx| match read.await {
                Ok(made) => {
                    let _ = editor.update(cx, |editor: &mut Self, cx| {
                        editor.made = Some(made);
                        cx.notify();
                    });
                }
                Err(error) => eprintln!("the plans of a template were not counted: {error}"),
            }));
        }
        let choice = |cx: &mut Context<Self>| SelectionState::new(Vec::new(), None, cx);
        let panes = template_panes(overlays.clone(), cx);
        Self {
            id,
            language: template.language(),
            draft,
            outline,
            overlays,
            back_focus: cx.focus_handle().tab_stop(true),
            store,
            choose_fallback,
            show_history,
            opening_history: None,
            check,
            texts: HashMap::new(),
            moment_choice: choice(cx),
            role_choice: choice(cx),
            check_choice: choice(cx),
            panes,
            rules: HashMap::new(),
            unchosen: RefCell::default(),
            made: None,
            _counting: counting,
            _observers: observers,
        }
    }

    pub(crate) fn id(&self) -> MassTemplateId {
        self.id
    }

    /// Whether the outline pane, and the details pane, hold the keyboard.
    #[cfg(test)]
    pub(super) fn panes_focused(&self, window: &Window) -> [bool; 2] {
        self.panes.sides_focused(window)
    }

    /// How often a slideover drew its pane.
    #[cfg(test)]
    pub(super) fn side_draws(&self) -> usize {
        self.panes.draws
    }

    pub(super) fn is_saved(&self, cx: &App) -> bool {
        self.save_state(cx) == SaveState::Saved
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

    /// A Song slot being added under `section` starts with that section's usual
    /// moment, or else is marked as still to be chosen.
    fn starting(&self, section: &str, item: TemplateItem) -> TemplateItem {
        if !matches!(item.kind(), TemplateItemKind::SongSlot { .. }) {
            return item;
        }
        let Some(moment) = item_pane::usual_moment(section) else {
            self.unchosen.borrow_mut().insert(item.id());
            return item;
        };
        let kind = TemplateItemKind::SongSlot {
            moment: moment.to_owned(),
        };
        let requirement = item.requirement().clone();
        TemplateItem::new(item.id(), item.title(), requirement, kind).unwrap_or(item)
    }

    pub(crate) fn focus_outline(&self, cx: &mut Context<Self>) {
        self.outline
            .update(cx, |outline, cx| outline.focus_first(cx));
    }

    /// One choice, which saves at once and is its own step of Undo.
    fn change(&mut self, apply: impl FnOnce(&mut MassTemplateContent), cx: &mut Context<Self>) {
        let held = self.draft.session.read(cx).content();
        let mut next = held.clone();
        apply(&mut next);
        if next != *held {
            self.commit(next, RETRY_BEFORE_CHOICE, cx);
        }
    }

    /// Drops a History that is waiting for a save.
    pub(super) fn cancel_history(&mut self) {
        self.opening_history = None;
    }

    /// The header and the panes, in the `width` the workspace has.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render(
        &mut self,
        on_back: impl Fn(&mut Window, &mut App) + 'static,
        on_reload: impl Fn(&mut Window, &mut App) + 'static,
        regions: &mut RegionRegistry,
        environment: UiEnvironment,
        gutter: f32,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        self.arrange(width, scale, regions, window, cx);
        let gap = px(scale.apply(tokens::spacing::RELATED));
        let content = self.draft.session.read(cx).content();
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
        let state = self.save_state(cx);
        let conflicted = self.is_conflicted();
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
        let said = applies_from_now(self.made);
        let counted = self.made.map_or_else(String::new, |made| made.to_string());
        let applies = div()
            .debug_selector(|| "template-applies".into())
            .flex_none()
            .px(px(gutter))
            .py(gap)
            .border_b(px(tokens::border::SEPARATOR))
            .border_color(rgb(palette.border))
            .text_size(px(scale.apply(tokens::typography::META.size)))
            .text_color(rgb(palette.text_muted))
            .child(
                div()
                    .debug_selector(move || format!("template-plans-made-{counted}"))
                    .child(said),
            );
        let checking = self.check_strip(environment, gutter, cx);
        let banner = conflicted.then(|| {
            conflict_banner(
                "template-conflict",
                &WORDS,
                ("template-reload", "Reload template"),
                on_reload,
                environment,
                gutter,
            )
        });
        // Ahead of the panes in the F6 cycle, as it is on the page.
        let bar = regions
            .region(EDITOR_ACTIONS, window, cx)
            .flex_none()
            .flex()
            .flex_col()
            .child(header)
            .child(applies)
            .children(checking)
            .children(banner);
        let columns = self.columns(width, environment, gutter, regions, window, cx);
        let root = div()
            .id("template-editor")
            .debug_selector(|| "template-editor".into());
        edit_keys(root, steps(cx.weak_entity()))
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(palette.background))
            .child(bar)
            .child(columns)
            .into_any_element()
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

impl StructureEditor for TemplateEditor {
    type Content = MassTemplateContent;

    const WORDS: &'static Words = &WORDS;

    fn draft(&self) -> &Draft<MassTemplateContent> {
        &self.draft
    }

    fn draft_mut(&mut self) -> &mut Draft<MassTemplateContent> {
        &mut self.draft
    }

    fn overlays(&self) -> &OverlayHost {
        &self.overlays
    }

    fn sections(content: &mut MassTemplateContent) -> &mut MassSections<TemplateItem> {
        &mut content.sections
    }

    fn edited(
        &self,
        mut content: MassTemplateContent,
        edit: Edit<TemplateItem>,
        _: &App,
    ) -> Option<MassTemplateContent> {
        let edit = match edit {
            Edit::AddItem {
                section,
                index,
                item,
            } => {
                let label = content.sections.section(section)?.label();
                Edit::AddItem {
                    section,
                    index,
                    item: self.starting(label, item),
                }
            }
            other => other,
        };
        edit.apply(&mut content.sections).ok().map(|()| content)
    }
}
