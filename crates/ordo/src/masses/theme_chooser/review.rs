//! **Theme Overrides**: the slideover over the chooser with every item that has
//! a Theme of its own, beside the one it would inherit under what is staged.

use domain::mass_planning::{MassPlan, OverrideReview, ThemeOwner};
use gpui::{
    AnyElement, App, Context, Entity, IntoElement as _, ParentElement as _, Role, SharedString,
    Styled as _, Window, div, prelude::*, px, rgb,
};
use ui::{environment::UiEnvironment, overlay::Overlay, primitives::button::Button, tokens};

use super::{Own, ThemeChooser, own_themes, theme_name};
use crate::three_panes::Look;

const TITLE: &str = "Theme Overrides";

impl ThemeChooser {
    pub(super) fn open_review(chooser: &Entity<Self>, window: &mut Window, cx: &mut App) {
        let held = chooser.read(cx);
        if held.review.is_some() {
            return;
        }
        let host = held.overlays.clone();
        // Where Back returns the keyboard to.
        held.review_focus.clone().focus(window, cx);
        let (body, closed) = (chooser.clone(), chooser.clone());
        let overlay = Overlay::slideover(TITLE)
            .back("Back to Mass Theme")
            .description("Items with a Theme of their own, in Mass order")
            .body(move |environment, _, cx| {
                body.update(cx, |chooser, cx| chooser.review_body(environment, cx))
            })
            .on_close(move |_, cx| {
                closed.update(cx, |chooser, cx| {
                    chooser.review = None;
                    cx.notify();
                });
            });
        let review = host.open(overlay, window, cx);
        chooser.update(cx, |chooser, _| chooser.review = Some(review));
    }

    /// Stages that `own` gives up its Theme, or takes that back.
    fn toggle(&mut self, own: Own, cx: &mut Context<Self>) {
        self.dropped = None;
        match self.inherit.iter().position(|held| *held == own) {
            Some(at) => {
                self.inherit.remove(at);
            }
            None => {
                let listed = self.plan_held().map(own_themes).unwrap_or_default();
                if listed.contains(&own) {
                    self.inherit.push(own);
                }
            }
        }
        self.restage(cx);
    }

    /// The same for all of them at once.
    fn toggle_all(&mut self, cx: &mut Context<Self>) {
        self.dropped = None;
        let all = self.plan_held().map(own_themes).unwrap_or_default();
        self.inherit = match self.inherit.len() < all.len() {
            true => all,
            false => Vec::new(),
        };
        self.restage(cx);
    }

    fn review_body(&mut self, environment: UiEnvironment, cx: &mut Context<Self>) -> AnyElement {
        let look = Look::overlay(environment);
        let Some((plan, snapshot)) = self.plan_held().zip(self.snapshot.as_deref()) else {
            return look.meta("Loading\u{2026}").into_any_element();
        };
        let staged = self.staged_theme();
        let review = plan.review_theme_overrides(staged, snapshot.parish_default, |id| {
            snapshot.theme_state(id)
        });
        let count = review.len();
        let rows = review.into_iter().map(|held| {
            let OverrideReview {
                owner,
                now,
                inherited,
            } = held;
            let title = title_of(plan, owner);
            let names = [now, inherited].map(|shown| theme_name(snapshot, shown.theme));
            self.review_row((owner, now.theme), title, names, look, cx)
        });
        let rows: Vec<_> = rows.collect();
        let all = (count > 1).then(|| {
            let label = match self.inherit.len() < count {
                true => "Use the Mass Theme for all",
                false => "Keep every Theme",
            };
            let chooser = cx.weak_entity();
            let button = Button::new("theme-own-all", label, environment)
                .on_surface(look.surface())
                .on_activate(move |_, cx| {
                    let _ = chooser.update(cx, ThemeChooser::toggle_all);
                });
            div().flex().child(button)
        });
        look.column()
            .children(all)
            .when(count == 0, |column| {
                column.child(look.meta("No item has a Theme of its own."))
            })
            .child(
                look.stack()
                    .id("theme-overrides")
                    .role(Role::List)
                    .aria_label("Items with a Theme of their own")
                    .gap(look.size(tokens::spacing::GROUP))
                    .children(rows),
            )
            .into_any_element()
    }

    /// One item: its Theme now, the one it would inherit, and which it gets.
    fn review_row(
        &self,
        own: Own,
        title: String,
        [now, inherited]: [String; 2],
        look: Look,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let taken = self.inherit.contains(&own);
        let (label, state) = match taken {
            true => ("Keep its own", "Will follow the Mass Theme."),
            false => ("Use the Mass Theme", "Keeps its own Theme."),
        };
        let chooser = cx.weak_entity();
        let id = SharedString::from(format!("theme-own-{}", own.0));
        let button = Button::new(id.clone(), label, look.environment)
            .name(format!("{label}: {title}"))
            .on_surface(look.surface())
            .on_activate(move |_, cx| {
                let _ = chooser.update(cx, |chooser, cx| chooser.toggle(own, cx));
            });
        let compared = format!("{now} \u{2192} {inherited}");
        let selector = format!("theme-row-{title}-{compared}-{state}");
        let pressed = format!("theme-toggle-{title}");
        let spoken = format!("{title}. Its Theme is {now}. Without it: {inherited}. {state}");
        look.stack()
            .id(SharedString::from(format!("row-{id}")))
            .debug_selector(move || selector)
            .role(Role::ListItem)
            .aria_label(SharedString::from(spoken))
            .border_b(px(tokens::border::SEPARATOR))
            .border_color(rgb(look.palette.border))
            .pb(look.size(tokens::spacing::RELATED))
            .child(look.strong(title))
            .child(compared)
            .child(look.meta(state))
            .child(
                div()
                    .flex()
                    .child(div().debug_selector(move || pressed).child(button)),
            )
            .into_any_element()
    }
}

/// What the outline calls the owner of an override.
pub(super) fn title_of(plan: &MassPlan, owner: ThemeOwner) -> String {
    match owner {
        ThemeOwner::TitleCue => "Celebration title".to_owned(),
        ThemeOwner::Item(id) => {
            let item = plan.sections().item(id);
            item.map_or_else(String::new, |item| item.title().for_operator().to_owned())
        }
    }
}
