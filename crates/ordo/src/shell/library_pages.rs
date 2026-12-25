//! The Library views of reusable entries, as the shell treats them alike:
//! hosting the list and the detail, and settling what is typed before the
//! window goes elsewhere.

use std::rc::Rc;

use gpui::{AnyElement, App, Entity, Window};
use ui::environment::UiEnvironment;

use crate::{
    library::browser::{Browser, EntryKind},
    masses::templates::Then,
};

pub(super) trait LibraryPage {
    /// The local view's name.
    fn name(&self) -> &'static str;
    /// Whether leaving now would lose a new entry's typed name.
    fn unsaved(&self, cx: &App) -> bool;
    /// Whether an open editor holds something not yet written.
    fn unsettled(&self, cx: &App) -> bool;
    /// Whether a new entry is being named.
    fn drafting(&self, cx: &App) -> bool;
    fn leave_then(&self, then: Then, quiet: bool, window: &mut Window, cx: &mut App);
    fn leave(&self, cx: &mut App);
    fn flush(&self, cx: &mut App);
    fn render_list(
        &self,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement;
    fn render_detail(
        &self,
        environment: UiEnvironment,
        gutter: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement;
}

impl<K: EntryKind> LibraryPage for Entity<Browser<K>> {
    fn name(&self) -> &'static str {
        K::TITLE
    }

    fn unsaved(&self, cx: &App) -> bool {
        self.read(cx).unsaved(cx)
    }

    fn unsettled(&self, cx: &App) -> bool {
        self.read(cx).unsettled(cx)
    }

    fn drafting(&self, cx: &App) -> bool {
        self.read(cx).drafting()
    }

    fn leave_then(&self, then: Then, quiet: bool, window: &mut Window, cx: &mut App) {
        self.update(cx, |browser, cx| {
            browser.leave_then(then, quiet, window, cx)
        });
    }

    fn leave(&self, cx: &mut App) {
        self.update(cx, |browser, cx| browser.leave(cx));
    }

    fn flush(&self, cx: &mut App) {
        self.update(cx, |browser, cx| browser.flush(cx));
    }

    fn render_list(
        &self,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        self.update(cx, |browser, cx| {
            browser.render_list(environment, window, cx)
        })
    }

    fn render_detail(
        &self,
        environment: UiEnvironment,
        gutter: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        self.update(cx, |browser, cx| {
            browser.render_detail(environment, gutter, window, cx)
        })
    }
}

/// Every page, in the order of the Library's tabs.
pub(super) type LibraryPages = [Rc<dyn LibraryPage>; 2];
