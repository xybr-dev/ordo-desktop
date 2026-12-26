//! The header's Theme button and the chooser itself: who has a Theme of its
//! own, the Themes with their pictures, and the preview.

use std::sync::Arc;

use gpui::{
    AnyElement, App, Context, Div, Entity, IntoElement as _, ParentElement as _, Styled as _,
    Window, canvas, div, prelude::*, px, rgb,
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

use super::{Planner, Row, ThemeChooser, own_themes, theme_name};
use crate::{
    canonical_views::live_viewport, masses::editing::StructureEditor as _, three_panes::Look,
};

/// The header's button stops growing here, before the Interface scale.
const BUTTON_WIDTH: f32 = 240.0;
/// The narrowest the Themes may be, before the Interface scale. With less room
/// the preview goes below them.
const LIST_WIDTH: f32 = 240.0;
/// The preview's least width, at which its lines can be read.
const PREVIEW_WIDTH: f32 = 380.0;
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
            .flex()
            .max_w(px(scale.apply(BUTTON_WIDTH)))
            .child(button)
    }
}

impl ThemeChooser {
    pub(super) fn body(
        &mut self,
        environment: UiEnvironment,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = Look::overlay(environment);
        let preview = self
            .preview
            .update(cx, |preview, cx| preview.preview(look, cx));
        let reveal = std::mem::take(&mut self.reveal);
        let staged = self.staged_theme();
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
        let list = look
            .stack()
            .flex_1()
            .min_w(look.size(LIST_WIDTH))
            .when(self.rows.is_empty(), |list| {
                list.child(look.meta("Reading the Themes\u{2026}"))
            })
            .child(themes);
        let beside = div()
            .debug_selector(|| "theme-preview".into())
            .flex_1()
            .min_w(px(PREVIEW_WIDTH))
            .child(preview);
        look.column()
            .children(self.overrides_line(look, cx))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .w_full()
                    .gap(look.size(tokens::spacing::GROUP))
                    .child(list)
                    .child(beside),
            )
            .into_any_element()
    }

    /// How many have a Theme of their own, what happens to them, and the way
    /// to review them.
    fn overrides_line(&self, look: Look, cx: &mut Context<Self>) -> Option<Div> {
        let count = own_themes(self.plan_held()?).len();
        let said = match count {
            0 => return None,
            1 => "1 item has a Theme of its own.".to_owned(),
            _ => format!("{count} items have a Theme of their own."),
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
            .min_w(look.size(LIST_WIDTH))
            .child(look.strong(said))
            .child(look.meta(taken));
        Some(
            div()
                .debug_selector(move || selector)
                .flex()
                .flex_wrap()
                .items_center()
                .w_full()
                .gap(look.size(tokens::spacing::RELATED))
                .child(words)
                .child(review),
        )
    }

    pub(super) fn picture_of(&self, row: &Row) -> Option<Arc<Frame>> {
        let snapshot = self.snapshot.as_ref()?;
        let key = (row.drawn, snapshot.drawn_theme(row.drawn).revision());
        self.pictures.get(&key)?.clone()
    }

    /// The sample in the Theme of `row`. With `reveal` it scrolls itself into
    /// view.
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
        let overlays = self.overlays.clone();
        let follow = reveal.then(|| {
            canvas(
                move |bounds, window, cx| overlays.reveal(bounds, window, cx),
                |_, (), _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        });
        div()
            .relative()
            .flex_none()
            .child(shown)
            .children(follow)
            .into_any_element()
    }
}
