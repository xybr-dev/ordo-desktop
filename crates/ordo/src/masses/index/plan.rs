//! One Mass, opened from a list: its details and its outline, read only
//! (T3.7d). T3.8 turns it into the Mass Planner.
//!
//! The page is drawn from what [`super::store::MassesStore`] holds, so it
//! follows every change, and an answer that arrives after the page is left has
//! nothing to reopen. The list keeps its tab, groups, search and scroll while
//! the page is up.

use std::{cell::Cell, rc::Rc};

use domain::{
    identity::{CelebrationId, MassPlanId},
    mass_planning::{ItemContent, Outcome, PlanItem, PlanRecord, Requirement},
    mass_sections::MassSections,
};
use gpui::{
    AnyElement, App, AppContext as _, Context, Div, Entity, FocusHandle, FontWeight, IntoElement,
    KeyDownEvent, MouseButton, NavigationDirection, ParentElement, SharedString, Stateful, Styled,
    Subscription, WeakEntity, Window, div, prelude::*, px, rgb, rgba,
};
use ui::{
    assets::icon, environment::UiEnvironment, primitives::button::Button, scroll::Scroll, tokens,
};

use super::{
    Key, MassesEvent, MassesIndex, beside, model, standing,
    store::{Records, State},
};
use crate::{
    mass_structure::{Change, Described, Host, Mark, Outline},
    masses::shared::follow,
};

/// The least height the outline keeps under the details, before scaling.
const OUTLINE_HEIGHT: f32 = 180.0;
/// Wide enough for a date, so details do not break inside a value.
const DETAIL_WIDTH: f32 = 160.0;
const GONE: &str = "This Mass is no longer in the parish database.";
const UNREAD: &str = "This Mass can\u{2019}t be read.";
const ARCHIVED: &str = "This Mass is archived.";
const HELD: &str = "This Mass is archived with its Celebration.";
const PAST: &str = "This Mass is past.";

/// The page that is open.
pub(super) struct OpenPlan {
    pub plan: MassPlanId,
    /// The rows to focus on the way back, first choice first.
    back: Vec<Key>,
    /// Made the first time the plan can be read.
    outline: Option<(Entity<Outline<PlanItem>>, Subscription)>,
    /// Whether the next frame puts the keyboard on **Back**.
    focus: bool,
    scroll: Scroll,
    /// The details are one Tab stop; the arrows walk them.
    details_focus: FocusHandle,
    detail: usize,
    /// The detail last scrolled into view.
    revealed: Rc<Cell<Option<usize>>>,
}

/// What the page says in place of, or above, the plan.
struct Page {
    title: SharedString,
    notices: Vec<(&'static str, SharedString)>,
    /// Whether reading the records again could help.
    retry: bool,
    /// Label and value; empty when the plan can't be shown.
    details: Vec<(&'static str, String)>,
    /// Whether there is an outline to draw.
    readable: bool,
    /// A past Mass says nothing of readiness (Decision 285).
    past: bool,
}

impl Page {
    fn unshown(title: impl Into<SharedString>, selector: &'static str, why: SharedString) -> Self {
        Self {
            title: title.into(),
            notices: vec![(selector, why)],
            retry: false,
            details: Vec::new(),
            readable: false,
            past: false,
        }
    }
}

impl MassesIndex {
    /// The Mass whose page is up.
    pub(crate) fn opened(&self) -> Option<MassPlanId> {
        self.opened.as_ref().map(|opened| opened.plan)
    }

    /// Opens the page of a Mass, unless something stands over the list.
    pub(super) fn open_plan(&mut self, plan: MassPlanId, cx: &mut Context<Self>) {
        if !self.clear(cx) {
            return;
        }
        let key = Key::Plan(plan);
        let mut back = vec![key];
        back.extend(beside(&self.order, &[key]));
        let records = self.store.read(cx).records();
        if let Some(celebration) = celebration_of(records, plan) {
            back.push(Key::Celebration(celebration));
        }
        self.opened = Some(OpenPlan {
            plan,
            back,
            outline: None,
            focus: true,
            scroll: Scroll::new(),
            details_focus: cx.focus_handle().tab_stop(true),
            detail: 0,
            // Focus by the pointer leaves the scroll where it is.
            revealed: Rc::new(Cell::new(Some(0))),
        });
        cx.emit(MassesEvent::Opened);
        cx.notify();
    }

    /// **Back**: returns to the list and to the row the page was opened from.
    pub(super) fn close_plan(&mut self, cx: &mut Context<Self>) {
        let Some(opened) = self.opened.take() else {
            return;
        };
        self.pending_focus = Some(opened.back);
        cx.emit(MassesEvent::Closed);
        cx.notify();
    }

    /// Drops the page without moving focus, as for another destination.
    pub(crate) fn leave_plan(&mut self) {
        self.opened = None;
    }

    /// Up, Down, Home and End on the details; whether the key was one.
    fn walk_details(&mut self, key: &str, count: usize, cx: &mut Context<Self>) -> bool {
        let Some(opened) = self.opened.as_mut() else {
            return false;
        };
        let last = count.saturating_sub(1);
        opened.detail = match key {
            "down" => (opened.detail + 1).min(last),
            "up" => opened.detail.saturating_sub(1),
            "home" => 0,
            "end" => last,
            _ => return false,
        };
        opened.revealed.set(None);
        cx.notify();
        true
    }

    /// The header and the body of the open page. `trailing` ends the header.
    pub(crate) fn render_plan(
        &mut self,
        trailing: AnyElement,
        environment: UiEnvironment,
        gutter: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (AnyElement, AnyElement) {
        self.check_date(window, cx);
        let Some(plan) = self.opened() else {
            return (div().into_any_element(), div().into_any_element());
        };
        let page = self.page_of(plan, cx);
        // The Mass on show goes first. An unreadable or gone one has no state.
        let shown = page.readable && !page.past;
        let known = shown.then(|| self.standing(plan, cx));
        let wanted = vec![plan];
        if shown && *self.asked.borrow() != wanted {
            self.asked.replace(wanted.clone());
            self.readiness
                .update(cx, |store, cx| store.request(&wanted, cx));
        }
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let gap = px(scale.apply(tokens::spacing::RELATED));
        let weak = cx.weak_entity();

        let back = weak.clone();
        let back = Button::new("masses-plan-back-button", "Masses", environment)
            .name("Back to Masses")
            .icon(icon::ARROW_LEFT)
            .quiet()
            .on_surface(palette.surface)
            .track_focus(&self.plan_back)
            .on_activate(move |_, cx| {
                let _ = back.update(cx, |index, cx| index.close_plan(cx));
            });
        let title = ui::primitives::truncated(
            div()
                .id("masses-plan-title")
                .debug_selector(|| "masses-plan-title".into())
                .flex_1()
                .min_w(px(scale.apply(DETAIL_WIDTH)))
                .line_clamp(2)
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(scale.apply(tokens::typography::TITLE.size)))
                .child(page.title.clone()),
            page.title,
            environment,
        );
        let header = div()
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
                div()
                    .debug_selector(|| "masses-plan-back".into())
                    .child(back),
            )
            .child(div().text_color(rgb(palette.text_muted)).child("/"))
            .child(title)
            .children(known.map(|known| {
                div()
                    .id("masses-plan-readiness")
                    .role(gpui::Role::Status)
                    .aria_label(format!("Readiness: {}", known.words()))
                    .flex_none()
                    .child(standing::plan_label(known, environment))
            }))
            .child(trailing);

        let mut retry = page.retry.then(|| {
            let store = self.store.clone();
            Button::new("masses-plan-retry", "Try again", environment)
                .on_surface(palette.surface_secondary)
                .on_activate(move |_, cx| store.update(cx, |store, cx| store.reload(cx)))
        });
        let notices: Vec<Div> = page
            .notices
            .into_iter()
            .map(|(selector, said)| {
                div()
                    .debug_selector(move || selector.into())
                    .flex_none()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(gap)
                    .px(px(gutter))
                    .py(gap)
                    .bg(rgb(palette.surface_secondary))
                    .child(said)
                    .children(retry.take())
            })
            .collect();
        let details = (!page.details.is_empty()).then(|| {
            let opened = self.opened.as_ref();
            let scroll = opened.map(|opened| opened.scroll.clone());
            let scroll = scroll.unwrap_or_default();
            let focus = opened.map(|opened| opened.details_focus.clone());
            let focus = focus.unwrap_or_else(|| cx.focus_handle());
            let active = opened.map_or(0, |opened| opened.detail);
            let revealed = opened.map(|opened| opened.revealed.clone());
            let revealed = revealed.unwrap_or_default();
            let focused = focus.is_focused(window);
            let count = page.details.len();
            let cells = page
                .details
                .into_iter()
                .enumerate()
                .map(|(at, (label, value))| {
                    let ring = focused && at == active;
                    let seen = (at == active).then(|| {
                        follow(at, focus.clone(), revealed.clone(), scroll.handle().clone())
                    });
                    let selector = format!("masses-plan-{label}-{value}");
                    let name = format!("{label}: {value}");
                    div()
                        .id(SharedString::from(format!("masses-plan-detail-{label}")))
                        .debug_selector(move || selector)
                        .role(gpui::Role::ListItem)
                        .aria_label(name)
                        .min_w(px(scale.apply(DETAIL_WIDTH)))
                        .relative()
                        .when(ring, |cell| cell.aria_active_descendant())
                        // Around the border, so that the whole ring is seen.
                        .children(seen)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .border_1()
                                .border_color(if ring { rgb(palette.focus) } else { rgba(0) })
                                .child(
                                    div()
                                        .text_color(rgb(palette.text_muted))
                                        .text_size(px(scale.apply(tokens::typography::META.size)))
                                        .child(label),
                                )
                                .child(value),
                        )
                });
            let list = div()
                .id("masses-plan-details-list")
                .role(gpui::Role::List)
                .aria_label("Celebration and Mass details")
                .track_focus(&focus)
                .on_key_down(cx.listener(move |index, event: &KeyDownEvent, window, cx| {
                    let stroke = &event.keystroke;
                    if !stroke.modifiers.modified() && index.walk_details(&stroke.key, count, cx) {
                        cx.stop_propagation();
                        window.prevent_default();
                    }
                }))
                .flex()
                .flex_wrap()
                .gap(px(scale.apply(tokens::spacing::GROUP)))
                .px(px(gutter))
                .py(gap)
                .children(cells);
            div()
                .relative()
                .flex()
                .flex_col()
                .min_h_0()
                .child(
                    scroll
                        .bounded(div().id("masses-plan-details"))
                        .debug_selector(|| "masses-plan-details".into())
                        .min_h_0()
                        .child(list),
                )
                .children(scroll.indicator("masses-plan-details", 0.0, window, cx, environment))
        });
        let outline = page
            .readable
            .then(|| self.outline_of(plan, cx))
            .flatten()
            .map(|outline| {
                let drawn =
                    outline.update(cx, |outline, cx| outline.render(environment, window, cx));
                div()
                    .flex_1()
                    .min_h(px(scale.apply(OUTLINE_HEIGHT)))
                    .border_t(px(tokens::border::SEPARATOR))
                    .border_color(rgb(palette.border))
                    .child(drawn)
            });
        let body = div()
            .id("masses-plan")
            .debug_selector(|| "masses-plan".into())
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(palette.background))
            .children(notices)
            .children(details)
            .children(outline);

        if let Some(opened) = self.opened.as_mut()
            && std::mem::take(&mut opened.focus)
        {
            let handle = self.plan_back.clone();
            // **Back** is drawn by this very render, so focus moves after it.
            window
                .spawn(cx, async move |cx| {
                    cx.update(|window, cx| handle.focus(window, cx)).ok();
                })
                .detach();
        }
        (header.into_any_element(), body.into_any_element())
    }

    /// What the page of `plan` says now.
    fn page_of(&self, plan: MassPlanId, cx: &App) -> Page {
        let store = self.store.read(cx);
        match store.state() {
            State::Loading => {
                return Page::unshown(
                    "Mass",
                    "masses-plan-loading",
                    "Loading Masses\u{2026}".into(),
                );
            }
            State::Unavailable(message) => {
                let page = Page::unshown("Mass", "masses-plan-unavailable", message.clone());
                return Page {
                    retry: store.can_retry(cx),
                    ..page
                };
            }
            State::Ready => {}
        }
        let records = store.records();
        let celebration =
            celebration_of(records, plan).and_then(|id| records.plans.celebration(id).ok());
        let Ok(found) = records.plans.plan(plan) else {
            let title = celebration.map_or("Mass", |found| found.details().title.as_str());
            return match records.stamp(PlanRecord::Plan(plan)) {
                Some(_) => Page::unshown(title.to_owned(), "masses-plan-damaged", UNREAD.into()),
                None => Page::unshown("Mass", "masses-plan-gone", GONE.into()),
            };
        };
        let Some(celebration) = celebration else {
            return Page::unshown("Mass", "masses-plan-damaged", UNREAD.into());
        };
        let about = celebration.details();
        let schedule = found.schedule();
        let details = found.details();
        let choir = details
            .choir
            .map(|id| model::choir_name(&self.choirs(cx), id));
        let archived = if found.archive_state().is_archived() {
            Some(("masses-plan-archived", ARCHIVED.into()))
        } else if celebration.archive_state().is_archived() {
            Some(("masses-plan-archived", HELD.into()))
        } else {
            None
        };
        let is_past = self.today.is_some_and(|today| about.date < today);
        let past = is_past.then(|| ("masses-plan-past", PAST.into()));
        let mut said = vec![
            ("Celebration", about.title.clone()),
            ("Celebration date", model::day(about.date, true)),
        ];
        said.extend(
            about
                .season
                .map(|season| ("Season", model::season(season).to_owned())),
        );
        said.extend(
            about
                .color
                .map(|color| ("Color", model::color(color).0.to_owned())),
        );
        let or = |value: Option<String>, none: &str| value.unwrap_or_else(|| none.to_owned());
        let anticipated = if schedule.anticipated { "Yes" } else { "No" };
        said.extend([
            ("Mass date", model::day(schedule.date, true)),
            ("Time", schedule.time.to_string()),
            ("Language", found.language().to_owned()),
            ("Choir", or(choir, model::NO_CHOIR)),
            ("Presider", or(details.presider.clone(), "No presider")),
            ("Location", or(details.location.clone(), "No location")),
            ("Anticipated", anticipated.to_owned()),
        ]);
        Page {
            title: format!("{} \u{b7} {}", about.title, schedule.time).into(),
            notices: archived.into_iter().chain(past).collect(),
            retry: false,
            details: said,
            readable: true,
            past: is_past,
        }
    }

    /// The outline of the open page, made the first time it is drawn.
    fn outline_of(
        &mut self,
        plan: MassPlanId,
        cx: &mut Context<Self>,
    ) -> Option<Entity<Outline<PlanItem>>> {
        let store = self.store.downgrade();
        let records = self.store.read(cx).records();
        let opened = self.opened.as_mut()?;
        if opened.outline.is_none() {
            // What it shows should the plan stop being readable.
            let first: MassSections<PlanItem> = records.plans.plan(plan).ok()?.sections().clone();
            let host = Host {
                title: "Mass outline".into(),
                sections: Rc::new(move |cx: &App| {
                    let now = store.upgrade().and_then(|store| {
                        let records = store.read(cx).records();
                        let found = records.plans.plan(plan).ok()?;
                        Some(found.sections().clone())
                    });
                    now.unwrap_or_else(|| first.clone())
                }),
                describe: Rc::new(describe),
                retitle: Rc::new(|_: &PlanItem, _: &str| {
                    Err("This outline can\u{2019}t be changed".into())
                }),
                additions: Vec::new(),
                apply: Rc::new(|_: Change<PlanItem>, _: &mut App| false),
            };
            let outline = cx.new(|cx| Outline::new(host, cx).read_only());
            let observer = cx.observe(&outline, |_, _, cx| cx.notify());
            opened.outline = Some((outline, observer));
        }
        opened.outline.as_ref().map(|(outline, _)| outline.clone())
    }
}

/// The Celebration of a plan, readable or damaged.
fn celebration_of(records: &Records, plan: MassPlanId) -> Option<CelebrationId> {
    let readable = records
        .plans
        .plan(plan)
        .ok()
        .map(|found| found.celebration());
    let mut damaged = records.list.plans.damaged.iter();
    readable.or_else(|| damaged.find(|found| found.id == plan)?.celebration)
}

/// Alt+Left and the mouse's Back button leave the page. `element` holds
/// everything the shell draws while the page is up, so that they are heard
/// wherever the keyboard is.
pub(crate) fn back_gestures(
    element: Stateful<Div>,
    index: WeakEntity<MassesIndex>,
) -> Stateful<Div> {
    let keyed = index.clone();
    element
        // The Enter that opened the page must not reach **Back** as it
        // repeats: its release would close the page again.
        .capture_key_down(|event: &KeyDownEvent, window, cx| {
            if event.is_held && event.keystroke.key == "enter" {
                cx.stop_propagation();
                window.prevent_default();
            }
        })
        .on_key_down(move |event: &KeyDownEvent, _, cx| {
            let stroke = &event.keystroke;
            if stroke.key == "left" && stroke.modifiers.alt {
                cx.stop_propagation();
                let _ = keyed.update(cx, |index, cx| index.close_plan(cx));
            }
        })
        .on_mouse_down(
            MouseButton::Navigate(NavigationDirection::Back),
            move |_, _, cx| {
                let _ = index.update(cx, |index, cx| index.close_plan(cx));
            },
        )
}

/// How an item of a plan reads in the outline.
fn describe(item: &PlanItem) -> Described {
    let parts = item.parts();
    let (kind, icon) = match &parts.content {
        ItemContent::Song(_) => ("Song", icon::MIC),
        ItemContent::Reading { .. } => ("Reading", icon::FILE_TEXT),
        ItemContent::Psalm { .. } => ("Responsorial Psalm", icon::FILE_TEXT),
        ItemContent::Response { .. } => ("Response sequence", icon::LIST),
        ItemContent::GeneralPresentation { .. } => ("General Presentation", icon::LAYOUT_GRID),
        ItemContent::Hold => ("Hold", icon::SQUARE),
        ItemContent::Blackout => ("Blackout", icon::SQUARE),
        ItemContent::CustomSequence(_) => ("Custom sequence", icon::LIST),
    };
    let mark = match item.inclusion().effective() {
        Outcome::Included => None,
        Outcome::Omitted => Some(Mark {
            reason: "Omitted".into(),
            omitted: true,
        }),
        Outcome::Unresolved => Some(Mark {
            reason: "Unresolved".into(),
            omitted: false,
        }),
    };
    let note = match item.requirement() {
        Requirement::Optional => Some("Optional"),
        Requirement::Conditional(_) => Some("Conditional"),
        Requirement::Required | Requirement::Always => None,
    };
    Described {
        title: item.title().for_operator().to_owned().into(),
        kind,
        icon,
        note: note.filter(|_| mark.is_none()),
        mark,
    }
}
