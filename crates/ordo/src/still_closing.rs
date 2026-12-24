//! The window shown when another Ordo holds the lock but has no window to
//! raise (Decision 318). It opens no store, worker or preferences.

use gpui::{
    App, AppContext, Bounds, Context, Render, TitlebarOptions, Window, WindowBounds, WindowOptions,
    div, prelude::*, px, rgb, size,
};
use ui::{
    environment::{UiEnvironment, UiPreferences},
    primitives::button::{Button, Tone},
    resolved_appearance, tokens,
};

/// Never an operator title, so a later start does not raise this window.
const TITLE: &str = "Ordo is still closing";
const HEADLINE: &str = "Ordo is still closing.";
const ADVICE: &str = "Wait a moment and open it again. If this keeps happening, \
                      end Ordo in Task Manager or restart the PC.";

struct StillClosingView;

impl Render for StillClosingView {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let environment = UiEnvironment::new(
            UiPreferences::default(),
            resolved_appearance(window.appearance()),
        );
        let palette = tokens::palette(environment.appearance());
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_start()
            .gap_3()
            .p_6()
            .bg(rgb(palette.background))
            .text_color(rgb(palette.text))
            .font_family(tokens::typography::OPERATOR_FAMILY)
            .child(
                div()
                    .debug_selector(|| "still-closing-headline".into())
                    .text_lg()
                    .child(HEADLINE),
            )
            .child(
                div()
                    .debug_selector(|| "still-closing-advice".into())
                    .w_full()
                    .child(ADVICE),
            )
            .child(
                Button::new("close", "Close", environment)
                    .tone(Tone::Primary)
                    .on_activate(|window, _| window.remove_window()),
            )
    }
}

/// Opens the window. Closing it, by either control, ends the application.
pub fn open_still_closing_window(cx: &mut App) -> Result<(), String> {
    ui::init(cx)?;
    let bounds = Bounds::centered(None, size(px(480.0), px(220.0)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some(TITLE.into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    cx.on_window_closed(|cx, _| cx.quit()).detach();
    cx.open_window(options, |_, cx| cx.new(|_| StillClosingView))
        .map(|_| ())
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Modifiers, TestAppContext, VisualTestContext};
    use platform::windows::OPERATOR_WINDOW_TITLES;

    #[gpui::test]
    fn the_still_closing_window_says_what_to_do_and_closes(cx: &mut TestAppContext) {
        cx.update(open_still_closing_window).unwrap();
        let window = cx.windows()[0];
        let mut visual = VisualTestContext::from_window(window, cx);
        visual.run_until_parked();

        assert!(visual.debug_bounds("still-closing-headline").is_some());
        assert!(visual.debug_bounds("still-closing-advice").is_some());
        let close = visual.debug_bounds("button-Close").unwrap();
        visual.simulate_click(close.center(), Modifiers::default());
        visual.run_until_parked();

        assert!(cx.windows().is_empty());
    }

    #[test]
    fn its_title_is_never_an_operator_title() {
        assert!(!OPERATOR_WINDOW_TITLES.contains(&TITLE));
    }
}
