//! The planner's panes: the outline, the selected row, and the Inspector,
//! which tells of the Mass for a section and of the item for an item.

use domain::{
    identity::MassItemId,
    mass_planning::{EntrySource, ItemContent, PlanItem},
    mass_sections::MassSections,
    projected_header::HeaderChoice,
};
use gpui::{
    AnyElement, App, Context, Div, Entity, KeyDownEvent, ParentElement, SharedString, Styled,
    Window, canvas, div, prelude::*, px, rgb, rgba,
};
use ui::{environment::UiEnvironment, primitives::button::Button, tokens};

use super::{CHANGED_ELSEWHERE, Planner, edit_keys, items};
use crate::{
    edit_session::SaveState,
    mass_structure::Outline,
    three_panes::{Look, PaneOwner, Panes},
};

/// The most lines of a passage the middle pane shows.
const PASSAGE_LINES: usize = 6;

impl PaneOwner for Planner {
    type Item = PlanItem;

    fn panes(&self) -> &Panes {
        &self.panes
    }

    fn panes_mut(&mut self) -> &mut Panes {
        &mut self.panes
    }

    fn outline(&self) -> &Entity<Outline<PlanItem>> {
        &self.visit.outline
    }

    fn middle(&mut self, look: Look, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.window = Some(window.window_handle());
        let sections = &self.visit.session.read(cx).content().sections;
        let outline = self.visit.outline.read(cx);
        let item = outline.selected().and_then(|id| sections.item(id));
        let section = outline.target().and_then(|id| sections.section(id));
        let column = look.column();
        let column = if let Some(item) = item {
            column.children(self.item_parts(item, look, cx))
        } else if let Some(section) = section {
            let rows = section.items().iter().map(|item| {
                let (kind, _) = items::kind_of(item.content());
                let title = item.title().for_operator();
                look.meta(format!("{title} \u{b7} {kind}"))
                    .text_color(rgb(look.palette.text))
            });
            let none = section
                .items()
                .is_empty()
                .then(|| look.meta("No items in this section."));
            column
                .child(look.strong(section.label().to_owned()))
                .child(look.stack().children(rows).children(none))
        } else {
            column.child(look.meta("Nothing is selected."))
        };
        column
            .debug_selector(|| "plan-middle".into())
            .into_any_element()
    }

    fn details(&mut self, look: Look, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let sections = &self.visit.session.read(cx).content().sections;
        let selected = self.visit.outline.read(cx).selected();
        match selected.and_then(|id| about_item(sections, id)) {
            Some(said) => {
                let lines = said.into_iter().map(|line| div().child(line));
                look.column()
                    .debug_selector(|| "plan-about-item".into())
                    .children(lines)
                    .into_any_element()
            }
            None => self.mass_details(look, window, cx),
        }
    }

    fn slideover_keys(body: Div, cx: &mut Context<Self>) -> Div {
        let planner = cx.weak_entity();
        edit_keys(body, move |undo, cx| {
            let _ = planner.update(cx, |planner, cx| match undo {
                true => planner.undo(cx),
                false => planner.redo(cx),
            });
        })
    }
}

/// What the Inspector says of an item that the middle pane doesn't.
fn about_item(sections: &MassSections<PlanItem>, id: MassItemId) -> Option<Vec<String>> {
    let item = sections.item(id)?;
    let (section, at) = sections.sections().iter().find_map(|section| {
        let at = section.items().iter().position(|item| item.id() == id)?;
        Some((section, at))
    })?;
    let mut said = vec![format!(
        "{} of {} in {}.",
        at + 1,
        section.items().len(),
        section.label()
    )];
    if item.needs_review() {
        said.push("Marked for review.".to_owned());
    }
    if item.theme().is_some() {
        said.push("Uses its own Theme.".to_owned());
    }
    if matches!(item.header(), Some(HeaderChoice::Own(_))) {
        said.push("Has its own projected header.".to_owned());
    }
    Some(said)
}

impl Planner {
    fn item_parts(&self, item: &PlanItem, look: Look, cx: &App) -> Vec<Div> {
        let (kind, _) = items::kind_of(item.content());
        let row = |label: &'static str, value: String| {
            look.stack()
                .child(look.label(label))
                .child(div().child(value))
        };
        let outcome = items::outcome_word(item.inclusion().effective());
        let mut parts = vec![
            look.stack()
                .child(look.strong(item.title().for_operator().to_owned()))
                .child(look.meta(kind)),
            row(
                "Requirement",
                items::requirement_word(item.requirement()).to_owned(),
            ),
            row("In this Mass", outcome.to_owned()),
        ];
        let mut lines = look.stack().child(look.label("Content"));
        match item.content() {
            ItemContent::Song(content) => {
                if let Some(moment) = &content.moment {
                    lines = lines.child(div().child(format!("For: {moment}")));
                }
                let said = match &content.song {
                    None => "No Song chosen yet.".to_owned(),
                    Some(song) => {
                        let library = self.library.read(cx).library();
                        let title = content.identification.title.clone().or_else(|| {
                            let id = library.arrangement(song.arrangement()?).ok()?.song();
                            Some(library.song(id).ok()?.title().to_owned())
                        });
                        title.unwrap_or_else(|| "A Song is chosen.".to_owned())
                    }
                };
                lines = lines.child(div().child(said));
            }
            ItemContent::Reading { reading, .. } => {
                let named = [&reading.title, &reading.reference];
                let text = reading.text.as_ref().map(|text| text.for_operator());
                if named.iter().all(|part| part.is_none()) && text.is_none() {
                    lines = lines.child(div().child("No passage written yet."));
                }
                let named = named.into_iter().flatten();
                lines = lines.children(named.map(|part| div().child(part.clone())));
                lines = lines.children(text.map(|text| {
                    div()
                        .line_clamp(PASSAGE_LINES)
                        .child(SharedString::from(text.to_owned()))
                }));
            }
            ItemContent::Psalm { psalm, .. } => {
                let named = [&psalm.reference, &psalm.refrain];
                if named.iter().all(|part| part.is_none()) && psalm.verses.is_empty() {
                    lines = lines.child(div().child("No psalm written yet."));
                }
                let named = named.into_iter().flatten();
                lines = lines.children(named.map(|part| div().child(part.clone())));
                if !psalm.verses.is_empty() {
                    lines = lines.child(div().child(format!("Verses: {}", psalm.verses.len())));
                }
            }
            ItemContent::Response { source, .. } => {
                lines = lines.child(div().child(source_words(source)));
            }
            ItemContent::GeneralPresentation { context, source } => {
                lines = lines.child(div().child(source_words(source)));
                lines = lines.children(
                    context
                        .as_ref()
                        .map(|text| div().child(text.for_operator().to_owned())),
                );
            }
            ItemContent::Hold | ItemContent::Blackout => {
                lines = lines.child(div().child("Its title is a label only you see."));
            }
            ItemContent::CustomSequence(cues) => {
                lines = lines.child(div().child(format!("Cues: {}", cues.len())));
            }
        }
        parts.push(lines);
        parts
    }

    /// The Celebration and Mass, label by label, in one Tab stop.
    fn mass_details(
        &mut self,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let focus = self.details_focus.clone();
        let focused = focus.is_focused(window);
        let count = self.facts.details.len();
        let active = self.detail.min(count.saturating_sub(1));
        let cells: Vec<_> = self
            .facts
            .details
            .iter()
            .enumerate()
            .map(|(at, (label, value))| {
                let ring = focused && at == active;
                let seen = (at == active).then(|| {
                    let (focus, revealed) = (focus.clone(), self.revealed.clone());
                    let reveal = self.panes.details_reveal(look.slid);
                    canvas(
                        move |bounds, window, cx| {
                            if focus.is_focused(window) && revealed.get() != Some(at) {
                                revealed.set(Some(at));
                                reveal(bounds, window, cx);
                            }
                        },
                        |_, (), _, _| {},
                    )
                    .absolute()
                    .size_full()
                });
                let selector = format!("masses-plan-{label}-{value}");
                let name = format!("{label}: {value}");
                let ring_color = match ring {
                    true => rgb(look.palette.focus),
                    false => rgba(0),
                };
                div()
                    .id(SharedString::from(format!("masses-plan-detail-{label}")))
                    .debug_selector(move || selector)
                    .role(gpui::Role::ListItem)
                    .aria_label(name)
                    .relative()
                    .when(ring, |cell| cell.aria_active_descendant())
                    // Around the border, so that the whole ring is seen.
                    .children(seen)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .border_1()
                            .border_color(ring_color)
                            .child(look.meta(*label))
                            .child(value.clone()),
                    )
            })
            .collect();
        div()
            .id("masses-plan-details")
            .debug_selector(|| "masses-plan-details".into())
            .role(gpui::Role::List)
            .aria_label("Celebration and Mass details")
            .track_focus(&focus)
            .on_key_down(
                cx.listener(move |planner, event: &KeyDownEvent, window, cx| {
                    let stroke = &event.keystroke;
                    if !stroke.modifiers.modified() && planner.walk_details(&stroke.key, count, cx)
                    {
                        cx.stop_propagation();
                        window.prevent_default();
                    }
                }),
            )
            .flex()
            .flex_col()
            .gap(look.size(tokens::spacing::RELATED))
            .children(cells)
            .into_any_element()
    }

    /// Up, Down, Home and End on the details; whether the key was one.
    fn walk_details(&mut self, key: &str, count: usize, cx: &mut Context<Self>) -> bool {
        let last = count.saturating_sub(1);
        self.detail = match key {
            "down" => (self.detail + 1).min(last),
            "up" => self.detail.saturating_sub(1),
            "home" => 0,
            "end" => last,
            _ => return false,
        };
        self.revealed.set(None);
        cx.notify();
        true
    }

    /// The save state, its retry and the buttons of the panes with no room, for
    /// the page's header.
    pub(crate) fn header_parts(
        &self,
        environment: UiEnvironment,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let palette = tokens::palette(environment.appearance());
        let state = self.save_state(cx);
        let label = state.label();
        let color = match state {
            SaveState::CouldntSave => palette.warning,
            _ => palette.text_muted,
        };
        let mut parts = vec![
            div()
                .debug_selector(move || format!("plan-save-state-{label}"))
                .text_color(rgb(color))
                .child(label),
        ];
        if state == SaveState::CouldntSave && !self.is_conflicted() {
            let planner = cx.weak_entity();
            let retry = Button::new("masses-plan-save-retry", "Try again", environment)
                .on_surface(palette.surface)
                .on_activate(move |_, cx| {
                    let _ = planner.update(cx, |planner, cx| planner.retry_save(cx));
                });
            parts.push(div().debug_selector(|| "plan-retry".into()).child(retry));
        }
        parts.extend(self.openers(environment, cx));
        parts
    }

    /// Says that someone else saved first, and offers their state.
    pub(crate) fn conflict_banner(
        &self,
        environment: UiEnvironment,
        gutter: f32,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if !self.is_conflicted() {
            return None;
        }
        let palette = tokens::palette(environment.appearance());
        let gap = px(environment
            .preferences()
            .scale
            .apply(tokens::spacing::RELATED));
        let planner = cx.weak_entity();
        let reload = Button::new("masses-plan-reload", "Reload Mass", environment)
            .on_surface(palette.surface_secondary)
            .on_activate(move |_, cx| {
                let _ = planner.update(cx, |planner, cx| planner.reload(cx));
            });
        Some(
            div()
                .debug_selector(|| "plan-conflict".into())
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
                .child(reload),
        )
    }
}

/// Where a response or General Presentation takes its content from.
fn source_words<E, C>(source: &EntrySource<E, C>) -> &'static str {
    match source {
        EntrySource::Unset => "Nothing chosen yet.",
        EntrySource::Linked(_) => "Linked to a Library entry.",
        EntrySource::Changed { .. } => "Changed for this Mass.",
        EntrySource::Own(_) => "Written for this Mass only.",
    }
}
