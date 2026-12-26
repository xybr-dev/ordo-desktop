//! How the list pane and the detail pane are drawn.

use gpui::{
    AnyElement, Context, Div, FontWeight, IntoElement, KeyDownEvent, ParentElement, Role,
    SharedString, Styled, Window, canvas, div, point, prelude::*, px, rgb,
};
use ui::{
    assets::icon,
    environment::UiEnvironment,
    overlay::Toast,
    primitives::{
        Availability,
        button::{Button, Tone},
        field::Field,
        list::{self, Badge, ListRow},
        record::Chip,
        selection::{Choice, Menu, Select, SelectionState},
    },
    tokens,
};

use storage::EntryLinked;

use super::{Action, Browser, EntryKind, Pane as _, State, Target, short};
use crate::{
    commands::registry::{EDIT_SESSION_CONTEXT, Redo, Undo},
    themes::library::view::reveal,
};

/// Said when the words a Mass asked for are not in the entry.
const WORDS_GONE: &str = "Those words aren\u{2019}t in the Library any more.";

/// What one row shows.
struct Row<K: EntryKind> {
    id: K::Id,
    title: String,
    detail: String,
    badges: Vec<String>,
}

fn plans(count: usize) -> String {
    match count {
        0 => "No Mass plans".to_owned(),
        1 => "1 Mass plan".to_owned(),
        n => format!("{n} Mass plans"),
    }
}

/// How many records link the entry, as its page says it.
fn linked(uses: Option<EntryLinked>) -> String {
    let Some(EntryLinked { now, ever }) = uses else {
        return "What links it couldn\u{2019}t be counted.".to_owned();
    };
    let (mass_plans, mass_templates) = (now.mass_plans, now.mass_templates);
    let mut parts = Vec::new();
    if mass_plans > 0 {
        parts.push(plans(mass_plans));
    }
    match mass_templates {
        0 => {}
        1 => parts.push("1 Mass template".to_owned()),
        n => parts.push(format!("{n} Mass templates")),
    }
    if parts.is_empty() && ever {
        return "Not linked in any current Mass plan or template. An earlier revision still links it."
            .to_owned();
    }
    if parts.is_empty() {
        return "Not linked in any Mass plan or template yet.".to_owned();
    }
    format!(
        "Linked in {}. Plans keep the revision they use until someone updates them.",
        parts.join(" and ")
    )
}

fn muted(text: impl Into<SharedString>, environment: UiEnvironment) -> Div {
    let palette = tokens::palette(environment.appearance());
    let scale = environment.preferences().scale;
    div()
        .text_size(px(scale.apply(tokens::typography::META.size)))
        .text_color(rgb(palette.text_muted))
        .child(text.into())
}

/// A short state block: a title and what follows it.
fn note(selector: &'static str, title: impl Into<SharedString>, environment: UiEnvironment) -> Div {
    let scale = environment.preferences().scale;
    div()
        .debug_selector(move || selector.into())
        .flex()
        .flex_col()
        .items_start()
        .w_full()
        .gap(px(scale.apply(tokens::spacing::RELATED)))
        .p(px(scale.apply(tokens::spacing::GROUP)))
        .child(div().font_weight(FontWeight::SEMIBOLD).child(title.into()))
}

fn wrapped_row(environment: UiEnvironment) -> Div {
    let scale = environment.preferences().scale;
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .w_full()
        .gap(px(scale.apply(tokens::spacing::RELATED)))
}

impl<K: EntryKind> Browser<K> {
    /// The list pane the shell hosts.
    pub(crate) fn render_list(
        &mut self,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !self.shown {
            self.shown = true;
            if self.state == State::Ready && self.load.is_none() {
                self.reload(cx);
            }
        }
        self.apply_focus(window, cx);
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let inset = px(scale.apply(tokens::spacing::CONTROL_INSET));
        let gap = px(scale.apply(tokens::spacing::RELATED));
        let ready = self.state == State::Ready;

        let weak = cx.weak_entity();
        let new = Button::new("reusable-new-button", "New", environment)
            .name(format!("New {}", K::NOUN))
            .icon(icon::PLUS)
            .tone(Tone::Primary)
            .on_surface(palette.surface)
            .track_focus(&self.new_focus)
            .on_activate(move |window, cx| {
                let _ = weak.update(cx, |this, cx| this.start_new(window, cx));
            });
        let new = if ready {
            new
        } else {
            new.availability(Availability::unavailable(
                "The parish library is not open yet",
            ))
        };
        let header = wrapped_row(environment)
            .justify_between()
            .child(
                div()
                    .text_size(px(scale.apply(tokens::typography::HEADING.size)))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(K::TITLE),
            )
            .child(div().debug_selector(|| "reusable-new".into()).child(new));
        let search = div()
            .debug_selector(|| "reusable-search".into())
            .w_full()
            .child(
                Field::new("reusable-search-field", "Search", &self.search, environment)
                    .placeholder(K::SEARCH_HINT)
                    .label_hidden()
                    .fill()
                    .on_surface(palette.surface),
            );
        let filters =
            K::filters()
                .into_iter()
                .zip(&self.filters)
                .enumerate()
                .map(|(at, (filter, state))| {
                    let weak = cx.weak_entity();
                    div()
                        .debug_selector(move || format!("reusable-filter-{at}"))
                        .child(
                            Select::new(("reusable-filter", at), filter.label, state, environment)
                                .value_only()
                                .on_surface(palette.surface)
                                .on_select(move |chosen, _, cx| {
                                    let option = chosen.and_then(|at| at.checked_sub(1));
                                    let _ = weak.update(cx, |this, cx| {
                                        this.choose_filter(at, option, cx);
                                    });
                                }),
                        )
                });
        let filters = wrapped_row(environment).children(filters.collect::<Vec<_>>());

        let shown = self.visible(cx).len() + self.visible_damaged(cx).len();
        let total = self.listing.entries.len() + self.listing.damaged.len();
        let narrowed = self.narrowed(cx);
        let clear = narrowed.then(|| {
            let weak = cx.weak_entity();
            Button::new("reusable-clear-button", "Clear", environment)
                .quiet()
                .on_surface(palette.surface)
                .on_activate(move |window, cx| {
                    let _ = weak.update(cx, |this, cx| this.clear_by_hand(window, cx));
                })
        });
        let archived = self.show_archived;
        let weak = cx.weak_entity();
        let toggle = Button::new("reusable-archived-button", "Show archived", environment)
            .current(archived)
            .icon(icon::CHECK)
            .icon_hidden(!archived)
            .on_surface(palette.surface)
            .on_activate(move |_, cx| {
                let _ = weak.update(cx, |this, cx| this.set_show_archived(!archived, cx));
            });
        let footer = wrapped_row(environment)
            .children((total > 0).then(|| muted(format!("{shown} shown"), environment)))
            .children(clear)
            .child(toggle)
            .child(muted("Name A\u{2013}Z", environment));
        let head = div()
            .flex()
            .flex_col()
            .gap(gap)
            .w_full()
            .p(inset)
            .bg(rgb(palette.surface))
            .border_b(px(tokens::border::SEPARATOR))
            .border_color(rgb(palette.border))
            .child(header)
            .child(search)
            .child(filters)
            .child(footer);

        let body = self.render_rows(shown, total, environment, cx);
        let scroll = self.list_scroll.clone();
        div()
            .debug_selector(|| "reusable-list".into())
            .relative()
            .size_full()
            .child(
                scroll
                    .bounded(div().id("reusable-list-scroll"))
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(div().flex_none().w_full().child(head))
                    .child(div().flex_none().w_full().child(body)),
            )
            .children(scroll.indicator("reusable-list", 0.0, window, cx, environment))
            .into_any_element()
    }

    /// The rows, or the one state that replaces them.
    fn render_rows(
        &mut self,
        shown: usize,
        total: usize,
        environment: UiEnvironment,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match self.state.clone() {
            State::Loading => {
                note("reusable-loading", "Loading\u{2026}", environment).into_any_element()
            }
            State::Unavailable(message) => {
                let weak = cx.weak_entity();
                let retry = self.can_retry(cx).then(|| {
                    Button::new("reusable-retry", "Try again", environment).on_activate(
                        move |_, cx| {
                            let _ = weak.update(cx, |this, cx| this.reload(cx));
                        },
                    )
                });
                note("reusable-unavailable", message, environment)
                    .children(retry)
                    .into_any_element()
            }
            State::Ready if total == 0 => note("reusable-empty", K::EMPTY_TITLE, environment)
                .child(muted(
                    "Entries you create here can be linked into any Mass.",
                    environment,
                ))
                .into_any_element(),
            State::Ready if shown == 0 && self.narrowed(cx) => {
                let weak = cx.weak_entity();
                let text = self.search.value(cx);
                let text = text.trim();
                let line = if text.is_empty() {
                    "Nothing matches these filters.".to_owned()
                } else {
                    format!("Nothing matches \u{201c}{text}\u{201d}.")
                };
                note("reusable-no-match", "Nothing matches", environment)
                    .child(muted(line, environment))
                    .child(
                        Button::new(
                            "reusable-no-match-clear",
                            "Clear search and filters",
                            environment,
                        )
                        .on_activate(move |window, cx| {
                            let _ = weak.update(cx, |this, cx| this.clear_by_hand(window, cx));
                        }),
                    )
                    .into_any_element()
            }
            State::Ready if shown == 0 => note(
                "reusable-archived-only",
                "Every entry is archived",
                environment,
            )
            .child(muted("Show archived to look at them.", environment))
            .into_any_element(),
            State::Ready => self.rows(environment, cx),
        }
    }

    fn rows(&mut self, environment: UiEnvironment, cx: &mut Context<Self>) -> AnyElement {
        let palette = tokens::palette(environment.appearance());
        let mut rows: Vec<Row<K>> = self
            .visible(cx)
            .into_iter()
            .map(|entry| {
                let mut badges = vec![entry.uses.map_or_else(
                    || "Use count unknown".to_owned(),
                    |uses| plans(uses.now.mass_plans),
                )];
                if K::is_incomplete(&entry.content) {
                    badges.push("Incomplete".to_owned());
                }
                if entry.archived {
                    badges.push("Archived".to_owned());
                }
                Row {
                    id: entry.id,
                    title: entry.name.clone(),
                    detail: self.meta_line(entry),
                    badges,
                }
            })
            .collect();
        rows.extend(self.visible_damaged(cx).into_iter().map(|entry| {
            let id = entry.id.to_string();
            Row {
                id: entry.id,
                title: "This entry can\u{2019}t be read".to_owned(),
                detail: format!("Entry {}", short(&id)),
                badges: entry
                    .archived
                    .then(|| "Archived".to_owned())
                    .into_iter()
                    .collect(),
            }
        }));
        let selected = self.selected.filter(|_| self.draft.is_none());
        let scroll = self.list_scroll.handle().clone();
        let rows = rows
            .into_iter()
            .enumerate()
            .map(|(at, row)| {
                let id = row.id;
                let handle = self
                    .row_focus
                    .entry(id)
                    .or_insert_with(|| cx.focus_handle().tab_stop(true))
                    .clone();
                let weak = cx.weak_entity();
                let badges = row
                    .badges
                    .into_iter()
                    .map(|badge| Badge::new(badge, environment))
                    .collect::<Vec<_>>();
                let item = ListRow::new(("reusable-row", at), row.title, environment)
                    .detail(row.detail)
                    .badges(badges)
                    .stacked()
                    .selected(selected == Some(id))
                    .on_surface(palette.background)
                    .track_focus(&handle)
                    .on_activate(move |window, cx| {
                        let _ = weak.update(cx, |this, cx| this.choose(id, window, cx));
                    });
                let revealed = self.revealed.clone();
                let scroll = scroll.clone();
                // Keyboard focus may land on a row outside the pane.
                let follow = canvas(
                    move |bounds, window, _| {
                        if handle.is_focused(window) && revealed.get() != Some(id) {
                            revealed.set(Some(id));
                            reveal(scroll.clone(), bounds, window);
                        }
                    },
                    |_, (), _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full();
                div().relative().w_full().child(item).child(follow)
            })
            .collect::<Vec<_>>();
        list::arrows(div().id("reusable-rows"))
            .flex()
            .flex_col()
            .w_full()
            .children(rows)
            .into_any_element()
    }

    fn apply_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Nothing behind an open surface may take the keyboard from it.
        if self.overlays.depth(cx) > 0 {
            return;
        }
        // Whether the entry still has the words is known after the read.
        if self.words.is_some() && self.load.is_some() {
            return;
        }
        let Some(mut target) = self.pending.take() else {
            return;
        };
        if let Target::Linked(id) = target {
            self.bring_into_view(id, window, cx);
            // Its words take the keyboard instead.
            if self.words.is_some() && self.entry(id).is_some() {
                return;
            }
            if self.words.take().is_some() && self.state == State::Ready {
                self.words_gone(window, cx);
            }
            target = Target::Row(id);
        }
        self.revealed.set(None);
        let handle = match target {
            Target::Name => self.name.focus_handle(cx),
            Target::Row(id) if self.visible_ids(cx).contains(&id) => self
                .row_focus
                .entry(id)
                .or_insert_with(|| cx.focus_handle().tab_stop(true))
                .clone(),
            Target::Row(_) | Target::Linked(_) | Target::New => self.new_focus.clone(),
        };
        // Drawn by this very frame, so focus moves after it.
        window
            .spawn(cx, async move |cx| {
                cx.update(|window, cx| handle.focus(window, cx)).ok();
            })
            .detach();
    }

    /// Says that the words asked for from elsewhere can't be shown.
    fn words_gone(&self, window: &mut Window, cx: &mut Context<Self>) {
        let browser = cx.entity();
        window.defer(cx, move |_, cx| {
            browser.update(cx, |this, cx| {
                this.overlays.notify(Toast::failure(WORDS_GONE), cx);
                cx.notify();
            });
        });
    }

    /// The detail pane: the new entry, the selected one, or what to do.
    pub(crate) fn render_detail(
        &mut self,
        environment: UiEnvironment,
        gutter: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let scale = environment.preferences().scale;
        self.follow_selection(cx);
        if self.drawn != self.selected {
            self.drawn = self.selected;
            self.detail_scroll
                .handle()
                .set_offset(point(px(0.0), px(0.0)));
        }
        let page = if self.draft.is_some() {
            self.draft_page(environment, cx)
        } else {
            match self.selected {
                Some(id) if self.entry(id).is_some() => {
                    self.entry_page(id, environment, window, cx)
                }
                Some(id) if self.holds(id) => self.damaged_page(id, environment, cx),
                _ => muted("Select an entry to read it.", environment).into_any_element(),
            }
        };
        let scroll = self.detail_scroll.clone();
        div()
            .debug_selector(|| "reusable-detail".into())
            .relative()
            .size_full()
            .child(
                scroll
                    .bounded(div().id("reusable-detail-scroll"))
                    .size_full()
                    .p(px(gutter))
                    .child(div().w_full().max_w(px(scale.apply(960.0))).child(page)),
            )
            .children(scroll.indicator("reusable-detail", 0.0, window, cx, environment))
            .into_any_element()
    }

    fn action(
        &self,
        id: K::Id,
        action: Action,
        environment: UiEnvironment,
        cx: &Context<Self>,
    ) -> Button {
        let weak = cx.weak_entity();
        Button::new(
            SharedString::from(format!("reusable-{}-{id}", action.label())),
            action.label(),
            environment,
        )
        .on_activate(move |window, cx| {
            let _ = weak.update(cx, |this, cx| this.act_on(id, action, window, cx));
        })
    }

    fn entry_page(
        &mut self,
        id: K::Id,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(entry) = self.entry(id) else {
            return div().into_any_element();
        };
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let (name, archived, uses) = (entry.name.clone(), entry.archived, entry.uses);
        let incomplete = K::is_incomplete(&entry.content);
        let actions = if archived {
            vec![
                Action::Duplicate,
                Action::Restore,
                Action::Delete,
                Action::History,
            ]
        } else {
            vec![Action::Duplicate, Action::Archive, Action::History]
        };
        let told = self.described(id);
        let choices: Vec<Choice> = actions
            .iter()
            .map(|action| Choice::new(action.label()))
            .collect();
        let key = SharedString::from(format!("reusable-menu-{id}"));
        let state = SelectionState::keyed(key.clone(), choices.clone(), None, window, cx);
        state.set_choices(choices, window, cx);
        let weak = cx.weak_entity();
        let menu = Menu::new(key, format!("More actions for {told}"), &state, environment)
            .icon(icon::ELLIPSIS)
            .on_surface(palette.background)
            .on_select(move |chosen, window, cx| {
                if let Some(action) = chosen.and_then(|at| actions.get(at).copied()) {
                    let _ = weak.update(cx, |this, cx| this.act_on(id, action, window, cx));
                }
            });
        let title = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(muted(K::NOUN, environment))
            .child(
                div()
                    .id("reusable-name")
                    .debug_selector(|| "reusable-name".into())
                    .role(Role::Heading)
                    .aria_label(SharedString::from(name.clone()))
                    .w_full()
                    .text_size(px(scale.apply(tokens::typography::TITLE.size)))
                    .child(name.clone()),
            );
        let history = div().debug_selector(|| "reusable-history".into()).child(
            self.action(id, Action::History, environment, cx)
                .name(format!("History of {}", self.described(id)))
                .on_surface(palette.background),
        );
        let head = div()
            .flex()
            .items_start()
            .w_full()
            .gap(px(scale.apply(tokens::spacing::RELATED)))
            .child(title)
            .child(history)
            .child(menu);
        let chips = wrapped_row(environment)
            .children(
                incomplete.then(|| Chip::new("Incomplete", environment).icon(icon::TRIANGLE_ALERT)),
            )
            .children(archived.then(|| Chip::new("Archived", environment)));
        let banner = archived.then(|| {
            wrapped_row(environment)
                .debug_selector(|| "reusable-archived".into())
                .child(muted(
                    "Archived. Inspect only; Mass plans that use it keep it.",
                    environment,
                ))
                .child(
                    self.action(id, Action::Restore, environment, cx)
                        .name(format!("Restore {told}"))
                        .on_surface(palette.background),
                )
        });
        let scroll = self.detail_scroll.handle().clone();
        let page = match self.editor_for(id, window, cx) {
            Some(editor) => {
                let asked = self.words.take().filter(|(of, _)| *of == id);
                let (found, page) = editor.update(cx, |editor, cx| {
                    let found = asked.is_none_or(|(_, words)| editor.focus_words(words, cx));
                    (found, editor.render_pane(environment, &scroll, window, cx))
                });
                if !found {
                    self.pending = Some(Target::Row(id));
                    self.words_gone(window, cx);
                }
                page
            }
            None => muted("Loading\u{2026}", environment).into_any_element(),
        };
        let status = self.save_status(environment, cx);
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(scale.apply(tokens::spacing::GROUP)))
            // Ctrl+Z in a text field is the field's own.
            .key_context(EDIT_SESSION_CONTEXT)
            .on_action(cx.listener(|this, _: &Undo, window, cx| this.step(true, window, cx)))
            .on_action(cx.listener(|this, _: &Redo, window, cx| this.step(false, window, cx)))
            .child(head)
            .child(chips)
            .children(status)
            .children(banner)
            .child(muted(linked(uses), environment).debug_selector(|| "reusable-uses".into()))
            .child(page)
            .into_any_element()
    }

    fn damaged_page(
        &self,
        id: K::Id,
        environment: UiEnvironment,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = tokens::palette(environment.appearance());
        let archived = self
            .listing
            .damaged
            .iter()
            .any(|entry| entry.id == id && entry.archived);
        let actions = if archived {
            vec![Action::Restore, Action::Delete, Action::History]
        } else {
            vec![Action::Archive, Action::History]
        };
        let buttons = actions
            .into_iter()
            .map(|action| {
                self.action(id, action, environment, cx)
                    .on_surface(palette.background)
            })
            .collect::<Vec<_>>();
        note(
            "reusable-damaged",
            "This entry can\u{2019}t be read",
            environment,
        )
        .child(muted(
            if archived {
                "It is archived: choose Restore here before restoring a version from History. It \
                 can also be deleted."
            } else {
                "History may hold a version to restore. It can still be archived or deleted."
            },
            environment,
        ))
        .child(wrapped_row(environment).children(buttons))
        .into_any_element()
    }

    fn draft_page(&self, environment: UiEnvironment, cx: &mut Context<Self>) -> AnyElement {
        let Some(draft) = &self.draft else {
            return div().into_any_element();
        };
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let weak = cx.weak_entity();
        let create = Button::new("reusable-create-button", "Create entry", environment)
            .tone(Tone::Primary)
            .on_surface(palette.background)
            .on_activate(move |window, cx| {
                let _ = weak.update(cx, |this, cx| this.submit_draft(window, cx));
            });
        let create = if draft.saving {
            create.availability(Availability::Disabled)
        } else if self.name.value(cx).trim().is_empty() {
            create.availability(Availability::unavailable("Type a name first."))
        } else {
            create
        };
        let weak = cx.weak_entity();
        let cancel = Button::new("reusable-cancel-button", "Cancel", environment)
            .on_surface(palette.background)
            .on_activate(move |window, cx| {
                let _ = weak.update(cx, |this, cx| this.cancel_draft(window, cx));
            });
        let name = Field::new("reusable-name-field", "Name", &self.name, environment).fill();
        div()
            .debug_selector(|| "reusable-draft".into())
            .flex()
            .flex_col()
            .w_full()
            .gap(px(scale.apply(tokens::spacing::GROUP)))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.modifiers.modified() {
                    return;
                }
                match event.keystroke.key.as_str() {
                    "escape" => this.cancel_draft(window, cx),
                    // Only from the name: a button takes its own Enter.
                    "enter" if this.name.focus_handle(cx).is_focused(window) => {
                        this.submit_draft(window, cx);
                    }
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(muted(format!("New {}", K::NOUN), environment))
            .child(if draft.saving {
                name.read_only("Saving\u{2026}")
            } else {
                name
            })
            .child(muted("Not saved until it has a name.", environment))
            .child(wrapped_row(environment).child(create).child(cancel))
            .into_any_element()
    }
}
