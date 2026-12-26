//! The header's Theme button and the chooser itself: who has a Theme of its
//! own, the Themes with their pictures, and the preview.

use std::sync::Arc;

use domain::mass_planning::ThemeOwner;
use gpui::{
    AnyElement, App, Context, Div, Entity, FocusHandle, IntoElement, ParentElement as _, Pixels,
    Styled, Window, canvas, div, prelude::*, px, rgb,
};
use rendering::Frame;
use ui::{
    assets::icon,
    environment::UiEnvironment,
    primitives::{
        Availability,
        button::Button,
        radio::{RadioGroup, RadioOption},
    },
    tokens,
};

use super::{Planner, Row, ThemeChooser, own_themes, theme_name, title_of, visit::Way, who};
use crate::{
    canonical_views::live_viewport,
    masses::editing::StructureEditor as _,
    three_panes::{Look, reveal_part},
};

/// The header's button stops growing here, before the Interface scale.
const BUTTON_WIDTH: f32 = 240.0;
/// The narrowest the list may be beside the preview, before the Interface
/// scale. With less room the preview goes above it.
const LIST_WIDTH: f32 = 240.0;
/// With less height than this, before the Interface scale, what stands above
/// the rows scrolls with them, so that a whole row can be in view.
const FIXED_HEIGHT: f32 = 180.0;
/// The preview's width while there is room for it, at which its lines can be
/// read.
const PREVIEW_WIDTH: f32 = 380.0;
/// The most of the body's width the preview takes beside the list.
const PREVIEW_SHARE: f32 = 0.55;
/// What the preview has above and below its frame, before the Interface scale:
/// the walk, a line that may wrap, and the gaps.
const PREVIEW_CHROME: f32 = 84.0;
/// The least height of the frame, whatever else gives way.
const FRAME_HEIGHT: f32 = 90.0;
/// The narrowest the words beside **Review** may be, before the Interface scale.
const WORDS_WIDTH: f32 = 140.0;
/// The width of the picture in a row.
const PICTURE_WIDTH: f32 = 80.0;

impl Planner {
    /// The Mass's Theme and where it comes from, which opens the chooser.
    pub(in crate::masses) fn theme_button(
        &self,
        environment: UiEnvironment,
        cx: &mut Context<Self>,
    ) -> Div {
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let chosen = self.draft().session.read(cx).content().details.theme;
        let from = match chosen {
            Some(_) => "Mass Theme",
            None => "Parish\u{2019}s Theme",
        };
        let said = match self.readiness.read(cx).snapshot() {
            Some(snapshot) => {
                let id = chosen.unwrap_or(snapshot.parish_default);
                format!("{from}: {}", theme_name(&snapshot, id))
            }
            None => from.to_owned(),
        };
        let planner = cx.weak_entity();
        // The page says why a Mass can't be edited, so the header keeps its
        // height.
        let availability = match self.editable() {
            true => Availability::Available,
            false => Availability::Disabled,
        };
        let button = Button::new("plan-theme", said.clone(), environment)
            .icon(icon::PALETTE)
            .truncate()
            // What the cut leaves out.
            .tooltip(said.clone())
            .availability(availability)
            .on_surface(palette.surface)
            .track_focus(&self.theme_focus)
            .on_activate(move |window, cx| {
                if let Some(planner) = planner.upgrade() {
                    ThemeChooser::open(&planner, window, cx);
                }
            });
        let selector = format!("plan-theme-{said}");
        div()
            .debug_selector(move || selector)
            .flex_none()
            .flex()
            .max_w(px(scale.apply(BUTTON_WIDTH)))
            .child(button)
    }
}

impl ThemeChooser {
    /// The list with a scroll of its own, and the preview, which stays in view:
    /// beside the list, or above it where there is no room for both.
    pub(super) fn body(
        &mut self,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = Look::overlay(environment);
        let preview = self
            .preview
            .update(cx, |preview, cx| preview.preview(look, cx));
        let gap = look.size(tokens::spacing::GROUP);
        let beside = self
            .room
            .is_none_or(|room| room.width >= look.size(LIST_WIDTH) + gap + px(PREVIEW_WIDTH));
        let width = self.room.map_or(px(PREVIEW_WIDTH), |room| {
            let (width, height) = match beside {
                true => (room.width * PREVIEW_SHARE, room.height),
                false => (room.width, room.height * 0.5),
            };
            let frame = (height - look.size(PREVIEW_CHROME)).max(px(FRAME_HEIGHT));
            width.min(frame * (16.0 / 9.0))
        });
        let preview = div()
            .debug_selector(|| "theme-preview".into())
            .flex_none()
            .w(width)
            .child(preview);
        let tight = self
            .room
            .is_some_and(|room| room.height < look.size(FIXED_HEIGHT));
        let overrides = self.overrides_line(look, cx);
        let above: Vec<Div> = overrides.into_iter().chain(self.notes(look)).collect();
        let (fixed, scrolled) = match tight && !self.rows.is_empty() {
            true => (Vec::new(), above),
            false => (above, Vec::new()),
        };
        // Under the rows where there is room for it, else after the last.
        let (under, last) = match beside && !tight {
            true => (self.edit_row(look, cx), None),
            false => (None, self.edit_row(look, cx)),
        };
        let list = look
            .stack()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .gap(look.size(tokens::spacing::RELATED))
            .children(fixed)
            .child(self.list(scrolled, last, look, window, cx))
            .children(under);
        let parts = match beside {
            true => [list, preview],
            false => [preview, list],
        };
        look.column()
            .relative()
            .flex_1()
            .min_h_0()
            .child(self.measure(cx))
            .child(
                div()
                    .flex()
                    .when(!beside, Styled::flex_col)
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .gap(gap)
                    .children(parts),
            )
            .into_any_element()
    }

    /// Notes the room there is, for the size of the preview.
    fn measure(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let chooser = cx.weak_entity();
        let held = self.room;
        let differs = |a: Pixels, b: Pixels| (a - b).abs() >= px(0.5);
        canvas(
            move |bounds, window, cx| {
                let now = bounds.size;
                let same = held.is_some_and(|held| {
                    !differs(held.width, now.width) && !differs(held.height, now.height)
                });
                if same {
                    return;
                }
                window.defer(cx, move |_, cx| {
                    let _ = chooser.update(cx, |chooser, cx| {
                        chooser.room = Some(now);
                        chooser.reveal = true;
                        cx.notify();
                    });
                });
            },
            |_, (), _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    /// The Themes between `above` and `below` in one scroll, or why there are
    /// none.
    fn list(
        &mut self,
        above: Vec<Div>,
        below: Option<Div>,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.rows.is_empty() {
            return self.unread(look, cx);
        }
        let environment = look.environment;
        let reveal = std::mem::take(&mut self.reveal);
        let staged = self.staged_theme();
        self.meeting.borrow_mut().clear();
        let mut options = Vec::with_capacity(self.rows.len());
        let mut pictures = Vec::with_capacity(self.rows.len());
        for row in &self.rows {
            let current = row.theme == self.current;
            options.push(RadioOption {
                label: row.name.clone().into(),
                description: row.note.clone().map(Into::into),
                badge: current.then(|| "Current".into()),
            });
            pictures.push(self.picture(row, reveal && row.theme == staged, look));
        }
        let chooser = cx.weak_entity();
        let themes = RadioGroup::new(
            "mass-theme",
            "Theme of this Mass",
            options,
            &self.choices,
            environment,
        )
        .pictures(pictures)
        .on_surface(look.surface())
        .on_select(move |at, _, cx| {
            let _ = chooser.update(cx, |chooser, cx| chooser.choose(at, cx));
        });
        let indicator = self
            .scroll
            .indicator("mass-theme-list", 0.0, window, cx, environment);
        let list = self
            .scroll
            .bounded(div().id("mass-theme-list"))
            .debug_selector(|| "theme-list".into())
            .flex_1()
            .w_full()
            .min_h_0()
            // Room for the focus ring, and for the indicator beside the rows.
            .p(look.size(tokens::spacing::RELATED_TIGHT))
            .pr(look.size(tokens::spacing::GROUP))
            .children((!above.is_empty()).then(|| {
                look.stack()
                    .relative()
                    .gap(look.size(tokens::spacing::RELATED))
                    .pb(look.size(tokens::spacing::RELATED))
                    .children(above)
                    .child(self.in_view(&self.review_focus))
            }))
            .child(themes)
            .children(below.map(|below| {
                div()
                    .relative()
                    .pt(look.size(tokens::spacing::RELATED))
                    .child(below)
                    .child(self.in_view(&self.edit_focus))
            }))
            .child(self.met(cx));
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(list)
            .children(indicator)
            .into_any_element()
    }

    /// Scrolls what is above or below the rows into view when the keyboard comes
    /// to `focus`, its button.
    fn in_view(&self, focus: &FocusHandle) -> impl IntoElement + use<> {
        let (focus, scroll) = (focus.clone(), self.scroll.handle().clone());
        canvas(
            move |bounds, window, cx| {
                if focus.is_focused(window) && window.last_input_was_keyboard() {
                    window.defer(cx, move |window, _| reveal_part(scroll, bounds, window));
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    /// Said in the list's place until the Themes are read. When they can't be,
    /// they can be asked for again.
    fn unread(&self, look: Look, cx: &mut Context<Self>) -> AnyElement {
        if !self.readiness.read(cx).read_failed() {
            return look.meta("Reading the Themes\u{2026}").into_any_element();
        }
        let readiness = self.readiness.clone();
        let again = Button::new("theme-read-again", "Try again", look.environment)
            .on_surface(look.surface())
            .on_activate(move |_, cx| {
                readiness.update(cx, |store, cx| store.refresh(cx));
            });
        look.stack()
            .debug_selector(|| "theme-unread".into())
            .items_start()
            .gap(look.size(tokens::spacing::RELATED))
            .child("The Themes can\u{2019}t be read, so none can be chosen.")
            .child(again)
            .into_any_element()
    }

    /// Drawn after the rows: takes which pictures they met in view.
    fn met(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let chooser = cx.weak_entity();
        let (held, meeting) = (self.near.clone(), self.meeting.clone());
        canvas(
            move |_, window, cx| {
                let near = meeting.borrow().clone();
                if near == held {
                    return;
                }
                window.defer(cx, move |_, cx| {
                    let _ = chooser.update(cx, |chooser, cx| {
                        chooser.near = near;
                        chooser.draw_pictures(cx);
                        cx.notify();
                    });
                });
            },
            |_, (), _, _| {},
        )
    }

    /// What the operator has to know before choosing: what was dropped, and
    /// that the preview does not start where they were.
    fn notes(&self, look: Look) -> Option<Div> {
        let elsewhere = self.from.and_then(|id| {
            let (plan, owner) = (self.plan_held()?, ThemeOwner::Item(id));
            let is_own = own_themes(plan).iter().any(|(of, _)| *of == owner);
            (is_own && !self.owners().contains(&owner)).then(|| {
                let title = title_of(plan, owner);
                format!(
                    "\u{201c}{title}\u{201d} has a Theme of its own, so the preview starts \
                     elsewhere."
                )
            })
        });
        if elsewhere.is_none() && self.dropped.is_none() {
            return None;
        }
        let dropped = self.dropped.clone().map(|said| {
            look.meta(said)
                .debug_selector(|| "theme-dropped".into())
                .text_color(rgb(look.palette.warning))
        });
        let elsewhere =
            elsewhere.map(|said| look.meta(said).debug_selector(|| "theme-elsewhere".into()));
        Some(look.stack().children(dropped).children(elsewhere))
    }

    /// How many have a Theme of their own, what happens to them, and the way
    /// to review them.
    fn overrides_line(&self, look: Look, cx: &mut Context<Self>) -> Option<Div> {
        let own = own_themes(self.plan_held()?);
        let count = own.len();
        let owners: Vec<ThemeOwner> = own.iter().map(|(owner, _)| *owner).collect();
        let said = match who(&owners)? {
            (who, false) => format!("{who} has a Theme of its own."),
            (who, true) => format!("{who} have a Theme of their own."),
        };
        let taken = match self.inherit.len() {
            0 => "What you choose here doesn\u{2019}t change that.".to_owned(),
            taken => format!("{taken} of {count} will follow the Mass Theme."),
        };
        let selector = format!("theme-own-{count}-{}", self.inherit.len());
        let chooser: Entity<Self> = cx.entity();
        let review = Button::new("theme-review", "Review", look.environment)
            .on_surface(look.surface())
            .track_focus(&self.review_focus)
            .on_activate(move |window: &mut Window, cx: &mut App| {
                Self::open_review(&chooser, window, cx);
            });
        let words = look
            .stack()
            .flex_1()
            .min_w(look.size(WORDS_WIDTH))
            .child(look.strong(said))
            .child(look.meta(taken));
        Some(
            div()
                .debug_selector(move || selector)
                .flex_none()
                .flex()
                .flex_wrap()
                .items_center()
                .w_full()
                .gap(look.size(tokens::spacing::RELATED))
                .child(words)
                .child(review),
        )
    }

    /// The way to the Theme Editor, and what there is to know of it. A Mass that
    /// can't be edited has none.
    fn edit_row(&self, look: Look, cx: &mut Context<Self>) -> Option<Div> {
        let parish = self
            .snapshot
            .as_ref()
            .filter(|_| self.staged_theme().is_none());
        // The row of the Parish's Theme doesn't name what the button opens.
        let opens = parish.map(|snapshot| {
            let name = theme_name(snapshot, snapshot.parish_default);
            format!("Opens {name}, the Parish\u{2019}s Theme.")
        });
        let (label, said, availability) = match self.way_to_editor(cx)? {
            Way::Edit => ("Edit selected theme", opens, Availability::Available),
            Way::View => (
                "View selected theme",
                Some("Ordo Black is built in. It can only be viewed and duplicated.".to_owned()),
                Availability::Available,
            ),
            Way::Closed(why) => (
                "Edit selected theme",
                Some(why.to_owned()),
                Availability::Disabled,
            ),
        };
        let chooser = cx.weak_entity();
        let button = Button::new("theme-edit", label, look.environment)
            .quiet()
            .on_surface(look.surface())
            .availability(availability)
            .track_focus(&self.edit_focus)
            .on_activate(move |_, cx| {
                let _ = chooser.update(cx, |chooser, cx| chooser.edit_theme(cx));
            });
        let said = said.map(|said| {
            let selector = format!("theme-edit-said-{said}");
            div()
                .debug_selector(|| "theme-edit-said".into())
                .flex_1()
                .min_w(look.size(WORDS_WIDTH))
                .child(look.meta(said).debug_selector(|| selector))
        });
        Some(
            div()
                .flex_none()
                .flex()
                .flex_wrap()
                .items_center()
                .w_full()
                .gap(look.size(tokens::spacing::RELATED))
                .child(button)
                .children(said),
        )
    }

    pub(super) fn picture_of(&self, row: &Row) -> Option<Arc<Frame>> {
        let snapshot = self.snapshot.as_ref()?;
        self.pictures
            .get(&Self::picture_key(row, snapshot))?
            .clone()
    }

    /// The sample in the Theme of `row`, which tells when it is in view or a
    /// row away from it. With `reveal` the list scrolls to the row.
    fn picture(&self, row: &Row, reveal: bool, look: Look) -> AnyElement {
        let shown = match self.picture_of(row) {
            Some(frame) => live_viewport(Some(frame), None, PICTURE_WIDTH, None, look.environment),
            // Not black, which would be taken for a Theme.
            None => div()
                .w(px(PICTURE_WIDTH))
                .h(px(PICTURE_WIDTH * 9.0 / 16.0))
                .rounded(px(tokens::radius::SLIDE_VIEWPORT))
                .bg(rgb(look.palette.surface_secondary))
                .into_any_element(),
        };
        let key = self
            .snapshot
            .as_ref()
            .map(|snapshot| Self::picture_key(row, snapshot));
        let (scroll, meeting) = (self.scroll.handle().clone(), self.meeting.clone());
        // The picture is as tall as what is in the row, less this.
        let inset = look.size(tokens::spacing::RELATED) + px(2.0);
        let watch = canvas(
            move |bounds, window, cx| {
                let (row, view) = (bounds.dilate(inset), scroll.bounds());
                let near = row.bottom() > view.top() - row.size.height
                    && row.top() < view.bottom() + row.size.height;
                let mut met = meeting.borrow_mut();
                if let Some(key) = key.filter(|key| near && !met.contains(key)) {
                    met.push(key);
                }
                if reveal {
                    window.defer(cx, move |window, _| reveal_part(scroll, row, window));
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        div()
            .relative()
            .flex_none()
            .self_stretch()
            .child(shown)
            .child(watch)
            .into_any_element()
    }
}
