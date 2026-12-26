//! One Mass, opened from a list: the page around its planner (T3.7d, T3.8).
//!
//! The header and the notices are drawn from what
//! [`super::store::MassesStore`] holds, so they follow every change, and an
//! answer that arrives after the page is left has nothing to reopen. The list
//! keeps its tab, groups, search and scroll while the page is up. Every way out
//! goes through the planner's guard, so that nothing typed or moved is lost.

use std::rc::Rc;

use domain::identity::{CelebrationId, MassItemId, MassPlanId, ThemeId};
use domain::mass_planning::{CuePlace, PlanRecord};
use gpui::{
    AnyElement, App, Context, Div, Entity, FontWeight, IntoElement, KeyDownEvent, MouseButton,
    NavigationDirection, ParentElement, SharedString, Stateful, Styled, Subscription, Task,
    WeakEntity, Window, div, prelude::*, px, rgb,
};
use ui::{
    accessibility::RegionRegistry,
    assets::icon,
    environment::UiEnvironment,
    overlay::Toast,
    primitives::{button::Button, focus_visible},
    tokens,
};

use super::{
    Key, MassesEvent, MassesIndex, Then, beside, model, standing,
    store::{Records, State},
};
use crate::{
    edit_session::{NavigationGuard, SaveState},
    masses::{
        details::{EditCelebration, MassDetails, UndoShared},
        editing::{StructureEditor as _, edit_keys},
        item_editors::OpenInLibrary,
        leaving::LeaveGuard,
        planner::{Facts, Planner},
        theme_chooser::{EditTheme, ThemeChooser, ThemeVisit},
    },
    shell::{EDITOR_ACTIONS, MAIN_EDITOR},
    three_panes::PaneOwner,
};

/// The least width of the title before the header wraps, before scaling.
const TITLE_WIDTH: f32 = 160.0;
const GONE: &str = "This Mass is no longer in the parish database.";
const UNREAD: &str = "This Mass can\u{2019}t be read.";
const ARCHIVED: &str = "This Mass is archived.";
const HELD: &str = "This Mass is archived with its Celebration.";
const PAST: &str = "This Mass is past.";
/// Decision 37: what **Edit past plan** means.
const EDIT_PAST: &str = "Editing changes what is recorded as planned for this Mass; earlier \
    versions are kept.";
const NOT_PRESENTED: &str = "Couldn\u{2019}t save this Mass, so Present didn\u{2019}t start. \
    Save it or leave it, then press Present again.";
/// The same after a conflict, when saving again can't work.
const CONFLICT_NOT_PRESENTED: &str = "Couldn\u{2019}t save this Mass, so Present didn\u{2019}t \
    start. Reload it or leave it, then press Present again.";

/// The page that is open.
pub(super) struct OpenPlan {
    pub plan: MassPlanId,
    /// The rows to focus on the way back, first choice first.
    back: Vec<Key>,
    /// Made the first time the plan can be read.
    planner: Option<(Entity<Planner>, Subscription)>,
    /// Whether a frame still has to put the keyboard on **Back**.
    focus: bool,
    /// The item to select once the planner is made, and its Cue.
    select: Option<(MassItemId, Option<(CuePlace, usize)>)>,
}

/// What the page says in place of, or above, the plan.
struct Page {
    title: SharedString,
    notices: Vec<(&'static str, SharedString)>,
    /// Whether reading the records again could help.
    retry: bool,
    /// Label and value; empty when the plan can't be shown.
    details: Vec<(&'static str, String)>,
    /// Whether there are panes to draw.
    readable: bool,
    archived: bool,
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
            archived: false,
            past: false,
        }
    }
}

impl MassesIndex {
    /// The Mass whose page is up.
    pub(crate) fn opened(&self) -> Option<MassPlanId> {
        self.opened.as_ref().map(|opened| opened.plan)
    }

    /// The planner of the page that is up, once its plan could be read.
    pub(crate) fn planner(&self) -> Option<&Entity<Planner>> {
        let (planner, _) = self.opened.as_ref()?.planner.as_ref()?;
        Some(planner)
    }

    /// Whether leaving now would drop an edit.
    pub(crate) fn plan_unsaved(&self, cx: &App) -> bool {
        self.planner()
            .is_some_and(|planner| planner.read(cx).save_state(cx) != SaveState::Saved)
    }

    /// Opens the page of a Mass, unless something stands over the list.
    pub(super) fn open_plan(&mut self, plan: MassPlanId, cx: &mut Context<Self>) {
        if self.clear(cx) {
            self.open_page(plan, cx);
        }
    }

    /// Opens the page of a Mass just made (Decision 84), while the form that
    /// made it may still be closing.
    pub(super) fn open_made(&mut self, plan: MassPlanId, cx: &mut Context<Self>) {
        if !self.presenting {
            self.open_page(plan, cx);
        }
    }

    /// Never takes the place of a page with an edit still to save.
    fn open_page(&mut self, plan: MassPlanId, cx: &mut Context<Self>) {
        if self.plan_unsaved(cx) {
            return;
        }
        self.leave_plan(cx);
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
            planner: None,
            focus: true,
            select: None,
        });
        cx.emit(MassesEvent::Opened);
        cx.notify();
    }

    /// **Back**: returns to the list and to the row the page was opened from,
    /// once what is pending is written.
    pub(super) fn close_plan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.plan_unsaved(cx) {
            self.close_now(cx);
            return;
        }
        let index = cx.weak_entity();
        let then: Then = Rc::new(move |_, cx| {
            let _ = index.update(cx, |index, cx| index.close_now(cx));
        });
        self.leave_then(then, false, window, cx);
    }

    /// Back on the list, with nothing left to save.
    pub(super) fn close_now(&mut self, cx: &mut Context<Self>) {
        let Some(opened) = self.opened.as_ref() else {
            return;
        };
        let back = opened.back.clone();
        self.leave_plan(cx);
        self.pending_focus = Some(back);
        cx.emit(MassesEvent::Closed);
        cx.notify();
    }

    /// Drops the page without moving focus, as for another destination. Ask
    /// [`Self::leave_then`] first while [`Self::plan_unsaved`].
    pub(crate) fn leave_plan(&mut self, cx: &mut Context<Self>) {
        let Some(opened) = self.opened.take() else {
            return;
        };
        self.theme_visit = None;
        // A press shows no focus ring, so the row left is marked too.
        self.selected = [Key::Plan(opened.plan)].into();
        if let Some((planner, _)) = opened.planner {
            planner.update(cx, |planner, cx| planner.leave(false, cx));
        }
    }

    /// Back from **Open in Library** or **Fix pagination**: the same Mass, on
    /// the same item and its Cue.
    pub(crate) fn come_back(&mut self, cx: &mut Context<Self>) {
        if let Some(visit) = self.theme_visit.take() {
            self.come_back_to_theme(visit, cx);
            return;
        }
        let Some((plan, item, cue)) = self.return_to.take() else {
            return;
        };
        // A Mass gone meanwhile has no row to take the keyboard from **Back**.
        let known = celebration_of(self.store.read(cx).records(), plan).is_some();
        self.open_page(plan, cx);
        // What was changed in the Library shows at once in the planner.
        self.refresh_readiness(cx);
        if known && let Some(opened) = &mut self.opened {
            opened.select = Some((item, cue));
            // The keyboard goes to the item's row, not to **Back**.
            opened.focus = false;
        }
    }

    /// Back from the Theme Editor: the same Mass, where the chooser goes up again
    /// once its page is drawn. A Mass that is gone or can't be read has none.
    fn come_back_to_theme(&mut self, mut visit: ThemeVisit, cx: &mut Context<Self>) {
        let plan = visit.plan();
        visit.read_after(self.readiness.read(cx).snapshot());
        self.open_page(plan, cx);
        // What was saved in the editor shows at once.
        self.refresh_readiness(cx);
        let readable = self.store.read(cx).records().plans.plan(plan).is_ok();
        if readable && let Some(opened) = &mut self.opened {
            opened.focus = false;
            self.theme_visit = Some(visit);
        }
    }

    /// The Theme Editor was opened from the chooser, which waits in `visit`.
    pub(crate) fn hold_theme_visit(&mut self, visit: ThemeVisit) {
        self.theme_visit = Some(visit);
    }

    /// The Theme Editor was left on `theme`.
    pub(crate) fn theme_edited(&mut self, theme: Option<ThemeId>) {
        if let Some(visit) = &mut self.theme_visit {
            visit.left_on(theme);
        }
    }

    /// The Theme Editor could not open once the page was left for it: the Mass
    /// and its chooser go up again.
    pub(crate) fn back_to_chooser(&mut self, visit: ThemeVisit, cx: &mut Context<Self>) {
        self.leave_plan(cx);
        self.come_back_to_theme(visit, cx);
    }

    /// Drops what is staged; the way back to the Mass stays.
    pub(crate) fn drop_staged_theme(&mut self) {
        if let Some(visit) = &mut self.theme_visit {
            visit.drop_staged();
        }
    }

    /// Going anywhere else than back to the Mass ends the visit.
    pub(crate) fn forget_theme_visit(&mut self) {
        self.theme_visit = None;
    }

    /// Puts the chooser that was left for the Theme Editor up again, over
    /// `planner`, once nothing else is up.
    fn resume_theme(&self, planner: &Entity<Planner>, window: &mut Window, cx: &mut Context<Self>) {
        if self.theme_visit.is_none() || self.overlays.depth(cx) > 0 {
            return;
        }
        let (index, planner) = (cx.weak_entity(), planner.clone());
        // Not while the page is being drawn.
        window.defer(cx, move |window, cx| {
            let visit = index.update(cx, |index, _| index.theme_visit.take());
            if let Ok(Some(visit)) = visit {
                ThemeChooser::resume(&planner, visit, window, cx);
            }
        });
    }

    /// On leaving for the Library: **Open in Library** of `item`, on the open
    /// page, keeps the way back to it.
    pub(crate) fn set_way_back(&mut self, item: Option<MassItemId>, cx: &App) {
        self.return_to = item.and_then(|item| {
            let inspector = self.planner().map(|planner| &planner.read(cx).inspector);
            let cue = inspector.and_then(|inspector| inspector.read(cx).stand(item));
            Some((self.opened()?, item, cue))
        });
    }

    /// Going anywhere else than the Library ends the way back.
    pub(crate) fn forget_way_back(&mut self) {
        self.return_to = None;
    }

    /// Writes a pending edit before **Present**, and then runs `again`; whether
    /// Present has to wait for that. A save that fails says so and presents
    /// nothing.
    pub(crate) fn flush_for_present(
        &mut self,
        again: Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.plan_unsaved(cx) {
            return false;
        }
        let Some(planner) = self.planner().cloned() else {
            return false;
        };
        let flush = planner.update(cx, |planner, cx| planner.request_navigation(cx));
        self.departing = Some(cx.spawn_in(window, async move |this, cx| {
            let guard = flush.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.departing = None;
                match guard {
                    NavigationGuard::Proceed => {
                        window.defer(cx, move |window, cx| again(window, cx));
                    }
                    NavigationGuard::Blocked => {
                        let conflicted = this
                            .planner()
                            .is_some_and(|planner| planner.read(cx).is_conflicted());
                        let why = match conflicted {
                            true => CONFLICT_NOT_PRESENTED,
                            false => NOT_PRESENTED,
                        };
                        this.overlays.notify(Toast::failure(why), cx);
                    }
                }
            });
        }));
        true
    }

    /// Ctrl+Z and redo on the page.
    fn plan_undo(&mut self, undo: bool, cx: &mut Context<Self>) {
        if let Some(planner) = self.planner() {
            planner.update(cx, |planner, cx| planner.step_back(undo, cx));
        }
    }

    /// The header and the body of the open page, in the `width` the workspace
    /// has. `trailing` ends the header.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_plan(
        &mut self,
        trailing: AnyElement,
        regions: &mut RegionRegistry,
        environment: UiEnvironment,
        gutter: f32,
        width: f32,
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

        let day = page.details.iter().find(|(label, _)| *label == "Mass date");
        let day = day.map_or("", |(_, day)| day.as_str());
        let name = format!("{}, {day}. Mass details", page.title);
        let facts = Facts {
            details: page.details,
            archived: page.archived,
            past: page.past,
        };
        let planner = page
            .readable
            .then(|| self.planner_of(plan, facts, window, cx))
            .flatten();
        if let Some(planner) = &planner {
            self.resume_theme(planner, window, cx);
        }
        let header_parts = planner.as_ref().map(|planner| {
            planner.update(cx, |planner, cx| {
                planner.arrange(width, scale, regions, window, cx);
                planner.header_parts(environment, cx)
            })
        });

        let back = weak.clone();
        let back = Button::new("masses-plan-back-button", "Masses", environment)
            .name("Back to Masses")
            .icon(icon::ARROW_LEFT)
            .quiet()
            .on_surface(palette.surface)
            .track_focus(&self.plan_back)
            .on_activate(move |window, cx| {
                let _ = back.update(cx, |index, cx| index.close_plan(window, cx));
            });
        let title = page.title.clone();
        let title = ui::primitives::truncated(
            div()
                .id("masses-plan-title")
                .debug_selector(|| "masses-plan-title".into())
                .flex_1()
                .min_w(px(scale.apply(TITLE_WIDTH)))
                .line_clamp(2)
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(scale.apply(tokens::typography::TITLE.size)))
                .child(title.clone()),
            title,
            environment,
        );
        let title = match &planner {
            Some(planner) => details_title(title, name, planner, environment, cx),
            None => title,
        };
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
            .children(header_parts.into_iter().flatten())
            .child(trailing);

        let mut retry = page.retry.then(|| {
            let store = self.store.clone();
            Button::new("masses-plan-retry", "Try again", environment)
                .on_surface(palette.surface_secondary)
                .on_activate(move |_, cx| store.update(cx, |store, cx| store.reload(cx)))
        });
        let locked = planner
            .as_ref()
            .filter(|planner| planner.read(cx).locked_as_past());
        // Whether anything above the panes can be pressed.
        let mut actions = locked.is_some();
        let mut edit_past = locked.map(|planner| {
            let planner = planner.downgrade();
            Button::new("masses-plan-edit-past", "Edit past plan", environment)
                .on_surface(palette.surface_secondary)
                .on_activate(move |_, cx| {
                    let _ = planner.update(cx, |planner, cx| planner.unlock(cx));
                })
        });
        let notices: Vec<Div> = page
            .notices
            .into_iter()
            .map(|(selector, said)| {
                let past = (selector == "masses-plan-past")
                    .then(|| edit_past.take())
                    .flatten();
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
                    .when_some(past, |notice, button| notice.child(EDIT_PAST).child(button))
            })
            .collect();
        let body = div()
            .id("masses-plan")
            .debug_selector(|| "masses-plan".into())
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(palette.background));
        let body = match planner {
            Some(planner) => {
                let banner = planner.update(cx, |planner, cx| {
                    planner.conflict_banner(environment, gutter, cx)
                });
                actions |= banner.is_some();
                let bar = div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .children(notices)
                    .children(banner);
                // Ahead of the panes in the F6 cycle, as it is on the page.
                let bar = match actions {
                    true => regions
                        .region(EDITOR_ACTIONS, window, cx)
                        .flex_none()
                        .child(bar)
                        .into_any_element(),
                    false => bar.into_any_element(),
                };
                let columns = planner.update(cx, |planner, cx| {
                    planner.columns(width, environment, gutter, regions, window, cx)
                });
                body.child(bar).child(columns).into_any_element()
            }
            None => regions
                .region(MAIN_EDITOR, window, cx)
                .size_full()
                .child(body.children(notices))
                .into_any_element(),
        };

        // Not while a surface over the page has the keyboard.
        if self.overlays.depth(cx) == 0
            && let Some(opened) = self.opened.as_mut()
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
        (header.into_any_element(), body)
    }

    /// The planner of the open page, made the first time its plan can be read,
    /// and told what the page knows now.
    fn planner_of(
        &mut self,
        plan: MassPlanId,
        facts: Facts,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<Planner>> {
        if let Some(planner) = self.planner().cloned() {
            planner.update(cx, |planner, cx| planner.set_facts(facts, cx));
            return Some(planner);
        }
        let store = self.store.clone();
        let library = self.library.clone();
        let readiness = self.readiness.clone();
        let overlays = self.overlays.clone();
        let planner = Planner::new(plan, store, library, readiness, overlays, facts, cx)?;
        planner.update(cx, |planner, cx| planner.open_facts(cx));
        let observer = cx.observe(&planner, |_, _, cx| cx.notify());
        let asked = cx.subscribe(&planner, |_, _, asked: &OpenInLibrary, cx| {
            cx.emit(MassesEvent::OpenEntry(asked.place, asked.item));
        });
        let celebration = cx.subscribe_in(
            &planner,
            window,
            |index, _, asked: &EditCelebration, window, cx| {
                let why = index.store.read(cx).not_editable(asked.0);
                match why {
                    Some(why) => index.say(Toast::failure(why), cx),
                    None => index.edit_details(asked.0, window, cx),
                }
            },
        );
        let undo = cx.subscribe(&planner, |index, planner, asked: &UndoShared, cx| {
            index.undo_shared(&planner, &asked.0, cx);
        });
        let themed = cx.subscribe(&planner, |_, _, asked: &EditTheme, cx| {
            cx.emit(MassesEvent::EditTheme(asked.0.clone()));
        });
        let undo = Subscription::join(undo, themed);
        let asked = Subscription::join(asked, Subscription::join(celebration, undo));
        if let Some(visit) = &self.theme_visit {
            visit.restore(&planner, cx);
        }
        let opened = self.opened.as_mut()?;
        if let Some((item, cue)) = opened.select.take() {
            planner.update(cx, |planner, cx| planner.come_back(item, cue, cx));
        }
        opened.planner = Some((planner.clone(), Subscription::join(observer, asked)));
        Some(planner)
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
            archived: archived.is_some(),
            notices: archived.into_iter().chain(past).collect(),
            retry: false,
            details: said,
            readable: true,
            past: is_past,
        }
    }
}

/// The page's title as a second way into Mass details, called `name`.
fn details_title(
    title: Stateful<Div>,
    name: String,
    planner: &Entity<Planner>,
    environment: UiEnvironment,
    cx: &App,
) -> Stateful<Div> {
    let palette = tokens::palette(environment.appearance());
    let opener = planner.read(cx).details_title_focus.clone();
    let title = title
        .role(gpui::Role::Button)
        .aria_label(name)
        .track_focus(&opener)
        .cursor_pointer()
        .hover(|style| style.underline());
    let planner = planner.downgrade();
    focus_visible(title, environment, palette.surface).on_click(move |_, window, cx| {
        if let Some(planner) = planner.upgrade() {
            MassDetails::open(&planner, &opener, window, cx);
        }
    })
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
    let edited = index.clone();
    let element = edit_keys(element, move |undo, cx| {
        let _ = edited.update(cx, |index, cx| index.plan_undo(undo, cx));
    });
    element
        // The Enter that opened the page must not reach **Back** as it
        // repeats: its release would close the page again.
        .capture_key_down(|event: &KeyDownEvent, window, cx| {
            if event.is_held && event.keystroke.key == "enter" {
                cx.stop_propagation();
                window.prevent_default();
            }
        })
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            let stroke = &event.keystroke;
            if stroke.key == "left" && stroke.modifiers.alt {
                cx.stop_propagation();
                let _ = keyed.update(cx, |index, cx| index.close_plan(window, cx));
            }
        })
        .on_mouse_down(
            MouseButton::Navigate(NavigationDirection::Back),
            move |_, window, cx| {
                let _ = index.update(cx, |index, cx| index.close_plan(window, cx));
            },
        )
}

impl LeaveGuard for MassesIndex {
    type Editor = Planner;

    fn open_editor(&self) -> Option<Entity<Planner>> {
        self.planner().cloned()
    }

    fn departing(&mut self) -> &mut Option<Task<()>> {
        &mut self.departing
    }

    fn end_visit(
        &mut self,
        planner: &Entity<Planner>,
        discard: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        planner.update(cx, |planner, cx| {
            planner.close_side(window, cx);
            planner.leave(discard, cx);
        });
    }
}
