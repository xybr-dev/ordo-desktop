//! One Mass, opened from a list: its details and its outline, read only
//! (T3.7d). T3.8 turns it into the Mass Planner.
//!
//! The page is drawn from what [`super::store::MassesStore`] holds, so it
//! follows every change, and an answer that arrives after the page is left has
//! nothing to reopen. The list keeps its tab, groups, search and scroll while
//! the page is up.

use std::rc::Rc;

use domain::{
    identity::{CelebrationId, MassPlanId},
    mass_planning::{ItemContent, Outcome, PlanItem, PlanRecord, Requirement},
    mass_sections::MassSections,
};
use gpui::{
    AnyElement, App, AppContext as _, Context, Div, Entity, FontWeight, IntoElement, KeyDownEvent,
    MouseButton, NavigationDirection, ParentElement, SharedString, Stateful, Styled, Subscription,
    WeakEntity, Window, div, prelude::*, px, rgb,
};
use ui::{
    assets::icon, environment::UiEnvironment, primitives::button::Button, scroll::Scroll, tokens,
};

use super::{
    Key, MassesEvent, MassesIndex, beside, model,
    store::{Records, State},
};
use crate::mass_structure::{Change, Described, Host, Mark, Outline};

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
}

/// What the page says in place of, or above, the plan.
struct Page {
    title: SharedString,
    notice: Option<(&'static str, SharedString)>,
    /// Label and value; empty when the plan can't be shown.
    details: Vec<(&'static str, String)>,
    sections: Option<MassSections<PlanItem>>,
}

impl Page {
    fn unshown(title: impl Into<SharedString>, selector: &'static str, why: SharedString) -> Self {
        Self {
            title: title.into(),
            notice: Some((selector, why)),
            details: Vec::new(),
            sections: None,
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
        let title = page.title.clone();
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
            .child(
                div()
                    .debug_selector(|| "masses-plan-title".into())
                    .flex_1()
                    .min_w(px(scale.apply(DETAIL_WIDTH)))
                    .line_clamp(2)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(scale.apply(tokens::typography::TITLE.size)))
                    .child(title),
            )
            .child(trailing);
        let header = back_gestures(header.id("masses-plan-header"), weak.clone());

        let notice = page.notice.map(|(selector, said)| {
            div()
                .debug_selector(move || selector.into())
                .flex_none()
                .px(px(gutter))
                .py(gap)
                .bg(rgb(palette.surface_secondary))
                .child(said)
        });
        let details = (!page.details.is_empty()).then(|| {
            let cells = page.details.into_iter().map(|(label, value)| {
                let selector = format!("masses-plan-{label}-{value}");
                let name = format!("{label}: {value}");
                div()
                    .id(SharedString::from(format!("masses-plan-detail-{label}")))
                    .debug_selector(move || selector)
                    .role(gpui::Role::ListItem)
                    .aria_label(name)
                    .flex()
                    .flex_col()
                    .min_w(px(scale.apply(DETAIL_WIDTH)))
                    .child(
                        div()
                            .text_color(rgb(palette.text_muted))
                            .text_size(px(scale.apply(tokens::typography::META.size)))
                            .child(label),
                    )
                    .child(value)
            });
            let list = div()
                .id("masses-plan-details-list")
                .role(gpui::Role::List)
                .aria_label("Celebration and Mass details")
                .flex()
                .flex_wrap()
                .gap(px(scale.apply(tokens::spacing::GROUP)))
                .px(px(gutter))
                .py(gap)
                .children(cells);
            let scroll = self.opened.as_ref().map(|opened| opened.scroll.clone());
            let scroll = scroll.unwrap_or_default();
            div()
                .relative()
                .flex()
                .flex_col()
                .min_h_0()
                .child(
                    scroll
                        .bounded(div().id("masses-plan-details"))
                        .min_h_0()
                        .child(list),
                )
                .children(scroll.indicator("masses-plan-details", 0.0, window, cx, environment))
        });
        let outline = page
            .sections
            .and_then(|sections| self.outline_of(plan, sections, cx))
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
            .children(notice)
            .children(details)
            .children(outline);
        let body = back_gestures(body, weak);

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
                return Page::unshown("Mass", "masses-plan-unavailable", message.clone());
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
        let notice = if found.archive_state().is_archived() {
            Some(("masses-plan-archived", ARCHIVED.into()))
        } else if celebration.archive_state().is_archived() {
            Some(("masses-plan-archived", HELD.into()))
        } else if self.today.is_some_and(|today| about.date < today) {
            Some(("masses-plan-past", PAST.into()))
        } else {
            None
        };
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
            notice,
            details: said,
            sections: Some(found.sections().clone()),
        }
    }

    /// The outline of the open page, made once over `first`.
    fn outline_of(
        &mut self,
        plan: MassPlanId,
        first: MassSections<PlanItem>,
        cx: &mut Context<Self>,
    ) -> Option<Entity<Outline<PlanItem>>> {
        let store = self.store.downgrade();
        let opened = self.opened.as_mut()?;
        if opened.outline.is_none() {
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

/// Alt+Left and the mouse's Back button leave the page.
fn back_gestures(element: Stateful<Div>, index: WeakEntity<MassesIndex>) -> Stateful<Div> {
    let keyed = index.clone();
    element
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
