//! The slideovers that make a Celebration, change its details and add a Mass,
//! and what they share: asking before typed text is dropped, and saying why a
//! save was refused.

mod add_mass;
mod celebration;

use std::{cell::Cell, rc::Rc};

use gpui::{
    App, Div, Entity, FontWeight, ParentElement as _, SharedString, Styled as _, Window, div,
    prelude::*, px, rgb,
};
use ui::{
    environment::UiEnvironment,
    overlay::{Overlay, OverlayHost},
    tokens,
};

pub(super) use add_mass::AddMassForm;
pub(super) use celebration::{Before, CelebrationForm};

/// Runs once the form in the way has been dropped.
pub(crate) type Then = Rc<dyn Fn(&mut Window, &mut App)>;

/// The title of the question asked before typed text is dropped.
pub(super) const DISCARD_TITLE: &str = "Discard what you typed?";

/// What a form tells whoever wants to close it.
pub(super) trait Fields: 'static {
    /// Whether something was typed or chosen that closing would lose.
    fn typed(&self, cx: &App) -> bool;

    /// Whether a save is in flight.
    fn saving(&self) -> bool;

    /// The sentence that says what is not saved.
    fn unsaved(&self) -> String;
}

/// Where a form's slideover is, and whether it is still open.
#[derive(Clone)]
pub(super) struct Surface {
    pub host: OverlayHost,
    id: Rc<Cell<usize>>,
    open: Rc<Cell<bool>>,
}

impl Surface {
    pub(super) fn new(host: OverlayHost) -> Self {
        Self {
            host,
            id: Rc::default(),
            open: Rc::new(Cell::new(true)),
        }
    }

    pub(super) fn is_open(&self) -> bool {
        self.open.get()
    }

    pub(super) fn close(&self, window: &mut Window, cx: &mut App) {
        self.host.close(self.id.get(), window, cx);
    }

    /// Opens `overlay` as the slideover of `form`: it asks before typed text
    /// is dropped and stays while a save is in flight.
    pub(super) fn open<T: Fields>(
        &self,
        overlay: Overlay,
        form: &Entity<T>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (form, asked, open) = (form.clone(), self.clone(), self.open.clone());
        let overlay = overlay
            .hold_dismissal(move |window, cx| {
                let form = form.read(cx);
                if form.saving() {
                    return true;
                }
                if !form.typed(cx) {
                    return false;
                }
                let unsaved = form.unsaved();
                asked.ask_discard(unsaved, None, window, cx);
                true
            })
            .on_close(move |_, _| open.set(false));
        self.id.set(self.host.open(overlay, window, cx));
    }

    /// Asks before the form is dropped, then runs `then`. **Keep editing**
    /// holds the focus, so Enter loses nothing.
    pub(super) fn ask_discard(
        &self,
        unsaved: String,
        then: Option<Then>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.host.top(cx).as_deref() == Some(DISCARD_TITLE) {
            return;
        }
        let keep = cx.focus_handle().tab_stop(true);
        let surface = self.clone();
        let overlay = Overlay::dialog(DISCARD_TITLE)
            .description(unsaved)
            .primary("Keep editing", |_, _| {})
            .primary_focus(&keep)
            .secondary("Discard", move |window, cx| {
                let (surface, then) = (surface.clone(), then.clone());
                // After this dialog has gone, so focus goes back past the form.
                window.defer(cx, move |window, cx| {
                    surface.close(window, cx);
                    if let Some(then) = &then {
                        then(window, cx);
                    }
                });
            });
        self.host.open(overlay, window, cx);
    }
}

/// The form the lists have open.
#[derive(Clone)]
pub(super) enum Form {
    Celebration(Entity<CelebrationForm>),
    AddMass(Entity<AddMassForm>),
}

impl Form {
    fn fields<'a>(&self, cx: &'a App) -> &'a dyn Fields {
        match self {
            Self::Celebration(form) => form.read(cx),
            Self::AddMass(form) => form.read(cx),
        }
    }

    pub(super) fn surface(&self, cx: &App) -> Surface {
        match self {
            Self::Celebration(form) => form.read(cx).surface().clone(),
            Self::AddMass(form) => form.read(cx).surface().clone(),
        }
    }

    /// The sentence that says what closing would lose, if anything.
    pub(super) fn unsaved(&self, cx: &App) -> Option<String> {
        let fields = self.fields(cx);
        let lost = self.surface(cx).is_open() && !fields.saving() && fields.typed(cx);
        lost.then(|| fields.unsaved())
    }
}

/// A small muted line under a control.
pub(super) fn hint(text: impl Into<SharedString>, environment: UiEnvironment) -> Div {
    let palette = tokens::palette(environment.appearance());
    let scale = environment.preferences().scale;
    div()
        .text_size(px(scale.apply(tokens::typography::META.size)))
        .text_color(rgb(palette.text_muted))
        .child(text.into())
}

/// Why the last save was refused, where the form is.
pub(super) fn failure(
    title: &'static str,
    reason: Option<SharedString>,
    environment: UiEnvironment,
) -> Option<impl IntoElement> {
    let palette = tokens::palette(environment.appearance());
    let scale = environment.preferences().scale;
    reason.map(|reason| {
        div()
            .debug_selector(|| "masses-form-error".into())
            .flex()
            .flex_col()
            .text_size(px(scale.apply(tokens::typography::META.size)))
            .text_color(rgb(palette.danger))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            .child(reason)
    })
}

/// The column a form's controls stand in.
pub(super) fn column(environment: UiEnvironment) -> Div {
    let scale = environment.preferences().scale;
    div()
        .flex()
        .flex_col()
        .w_full()
        .gap(px(scale.apply(tokens::spacing::GROUP)))
}

/// A control with what goes under it, or its own label over it.
pub(super) fn group(environment: UiEnvironment) -> Div {
    let scale = environment.preferences().scale;
    div()
        .flex()
        .flex_col()
        .w_full()
        .gap(px(scale.apply(tokens::spacing::RELATED_TIGHT)))
}
