//! The header's **Mass details** button and what stands in the slideover.

use domain::{
    civil::{CivilDate, CivilTime},
    mass_planning::{Celebration, CelebrationDetails},
    song_library::languages,
};
use gpui::{
    AnyElement, App, Context, Div, ParentElement as _, Window, canvas, div, prelude::*, rgb,
};
use storage::MassPlanContent;
use ui::{
    assets::icon,
    environment::UiEnvironment,
    primitives::{
        button::Button,
        field::Field,
        radio::{RadioGroup, RadioOption},
        selection::{Choice, Combobox, Select},
        text_area::TextArea,
    },
    tokens,
};

use super::{
    MassDetails, NOT_ASSIGNED, NameSlot, Planner, TITLE, TextSlot, UNDO_LANGUAGE, back_steps,
};
use crate::{
    library::binding::Input,
    masses::{
        editing::{StructureEditor as _, edit_keys},
        index::{both_clocks, in_the_morning, model},
        templates::cards,
    },
    three_panes::Look,
};

/// The rows the notes start with, and where they begin to scroll.
const NOTES_ROWS: (usize, usize) = (3, 10);
const NOT_SET: &str = "Not set";
const UNDO_SHARED: &str = "Ctrl+Z doesn\u{2019}t take back a change to the Celebration. To undo \
    one, edit it again.";
const UNDO_LAST_SHARED: &str = "Ctrl+Z takes back the last change to the Celebration.";
const PAST: &str = "This Mass is past, so its details can\u{2019}t be changed here. Choose Edit \
    past plan on its page first.";
const ARCHIVED: &str = "This Mass is archived, so its details can\u{2019}t be changed.";
const HELD: &str = "This Mass is archived with its Celebration, so its details can\u{2019}t be \
    changed.";

impl Planner {
    /// Opens **Mass details**, also of a Mass that can only be read.
    pub(in crate::masses) fn details_button(
        &self,
        environment: UiEnvironment,
        cx: &mut Context<Self>,
    ) -> Div {
        let planner = cx.weak_entity();
        let opener = self.details_button_focus.clone();
        let button = Button::new("plan-mass-details", TITLE, environment)
            .icon(icon::FILE_TEXT)
            .on_surface(tokens::palette(environment.appearance()).surface)
            .track_focus(&self.details_button_focus)
            .on_activate(move |window, cx| {
                if let Some(planner) = planner.upgrade() {
                    MassDetails::open(&planner, &opener, window, cx);
                }
            });
        div()
            .debug_selector(|| "plan-mass-details".into())
            .flex_none()
            .child(button)
    }
}

/// One value that is only shown.
fn line(name: &'static str, value: impl Into<String>, look: Look) -> Div {
    let value = value.into();
    let selector = format!("mass-details-{name}-{value}");
    div()
        .debug_selector(move || selector)
        .flex()
        .flex_col()
        .child(look.meta(name))
        .child(value)
}

fn dates_of(celebration: &Celebration) -> Vec<CivilDate> {
    let date = celebration.details().date;
    std::iter::once(date).chain(date.previous()).collect()
}

impl MassDetails {
    pub(super) fn body(
        &mut self,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = Look::overlay(environment);
        let column = look
            .column()
            .debug_selector(|| "mass-details".into())
            .id("mass-details")
            .role(gpui::Role::Group)
            .aria_label(TITLE)
            .track_focus(&self.focus);
        // Ctrl+Z works here as it does on the page.
        let column = edit_keys(column, back_steps(self.planner.clone()));
        let Some(planner) = self.planner.upgrade() else {
            return column.into_any_element();
        };
        let held = planner.read(cx);
        let editable = held.editable();
        let past = held.locked_as_past();
        let plans = held.held().cloned();
        let plan = held.plan();
        let content = held.draft().session.read(cx).content().clone();
        let found = plans.as_ref().and_then(|plans| {
            let plan = plans.plan(plan).ok()?;
            let celebration = plans.celebration(plan.celebration()).ok()?;
            Some((celebration, plan.archive_state().is_archived()))
        });
        let Some((celebration, archived)) = found else {
            return column
                .child(look.meta("The Celebration of this Mass can\u{2019}t be read."))
                .into_any_element();
        };
        let why = match (past, archived) {
            (true, _) => PAST,
            (false, true) => ARCHIVED,
            (false, false) => HELD,
        };
        let failed = self.failed_save(look, cx);
        let shared = self.shared(celebration, editable, look, cx);
        let own = match editable {
            true => self.own(&content, celebration, look, window, cx),
            false => self.own_read(&content, look, cx),
        };
        let why = (!editable).then(|| {
            div()
                .debug_selector(|| "mass-details-read-only".into())
                .child(
                    div()
                        .debug_selector(move || format!("mass-details-why-{why}"))
                        .child(why),
                )
        });
        column
            .children(why)
            .children(failed)
            .child(shared)
            .child(own)
            .into_any_element()
    }

    /// That the last save failed, with a way to try again.
    fn failed_save(&mut self, look: Look, cx: &mut Context<Self>) -> Option<Div> {
        if !self.save_failed(cx) {
            return None;
        }
        let planner = self.planner.upgrade()?;
        let conflicted = planner.read(cx).is_conflicted();
        let said = match conflicted {
            true => Planner::WORDS.changed_elsewhere,
            false => "The Mass couldn\u{2019}t be saved. What you typed is kept.",
        };
        let retry = (!conflicted).then(|| {
            let retry = Button::new("mass-details-retry", "Try again", look.environment)
                .on_surface(look.surface())
                .on_activate(move |_, cx| planner.update(cx, |planner, cx| planner.retry_save(cx)));
            div()
                .debug_selector(|| "mass-details-retry".into())
                .child(retry)
        });
        let notice = look
            .stack()
            .items_start()
            .child(div().text_color(rgb(look.palette.warning)).child(said))
            .children(retry);
        Some(self.part("mass-details-failed", notice, cx))
    }

    /// What the Celebration shares among its Masses. It is changed in the
    /// editor of the Celebration.
    fn shared(
        &mut self,
        celebration: &Celebration,
        editable: bool,
        look: Look,
        cx: &mut Context<Self>,
    ) -> Div {
        let owner = match self.masses {
            0 | 1 => "Of the Celebration. Any Mass added to it shares these.".to_owned(),
            count => format!("Of the Celebration, shared by its {count} Masses."),
        };
        let lines = Self::shared_lines(celebration.details());
        let lines = lines.map(|(name, value)| line(name, value, look));
        let id = celebration.id();
        let planner = self.planner.upgrade();
        let undo = match planner.is_some_and(|planner| planner.read(cx).undoes_shared(cx)) {
            true => UNDO_LAST_SHARED,
            false => UNDO_SHARED,
        };
        let edit = editable.then(|| {
            let details = cx.weak_entity();
            let button = Button::new(
                "mass-details-celebration",
                "Edit the Celebration",
                look.environment,
            )
            .on_surface(look.surface())
            .on_activate(move |window, cx| {
                if let Some(details) = details.upgrade() {
                    Self::edit_celebration(&details, id, window, cx);
                }
            });
            let edit = look.stack().items_start().child(button).child(
                look.meta(undo)
                    .debug_selector(move || format!("mass-details-undo-{undo}")),
            );
            self.part("mass-details-edit-celebration", edit, cx)
        });
        look.stack()
            .debug_selector(|| "mass-details-shared".into())
            .child(look.strong("Celebration"))
            .child(look.meta(owner))
            .children(lines)
            .children(edit)
    }

    /// What the Masses share, by name.
    pub(in crate::masses) fn shared_lines(
        about: &CelebrationDetails,
    ) -> [(&'static str, String); 6] {
        let season = about.season.map_or(NOT_SET, cards::season_label);
        let color = about.color.map_or(NOT_SET, |color| model::color(color).0);
        let day = about.day.map_or(NOT_SET, cards::day_label);
        let tags = match about.tags.is_empty() {
            true => "None".to_owned(),
            false => about.tags.join(", "),
        };
        [
            ("Title", about.title.clone()),
            ("Celebration date", model::day(about.date, true)),
            ("Season", season.to_owned()),
            ("Liturgical color", color.to_owned()),
            ("Kind of day", day.to_owned()),
            ("Tags", tags),
        ]
    }

    fn own_heading(look: Look) -> Div {
        look.stack()
            .child(look.strong("This Mass"))
            .child(look.meta("Changing these changes no other Mass."))
    }

    fn choir_name(&self, content: &MassPlanContent, cx: &App) -> String {
        let library = self.library.read(cx).library();
        let choir = content.details.choir;
        choir.map_or_else(
            || NOT_ASSIGNED.to_owned(),
            |id| {
                let choir = library.choir(id);
                choir
                    .map_or("Unknown choir", |choir| choir.name())
                    .to_owned()
            },
        )
    }

    pub(super) fn own_lines(
        &self,
        content: &MassPlanContent,
        cx: &App,
    ) -> [(&'static str, String); 8] {
        let details = &content.details;
        let or = |text: &Option<String>| text.clone().unwrap_or_else(|| NOT_ASSIGNED.to_owned());
        let anticipated = match content.schedule.anticipated {
            true => "Yes",
            false => "No",
        };
        let notes = details.notes.clone().unwrap_or_else(|| "None".to_owned());
        [
            ("Mass date", model::day(content.schedule.date, true)),
            ("Time", both_clocks(content.schedule.time)),
            ("Anticipated", anticipated.to_owned()),
            ("Language", content.language.clone()),
            ("Choir", self.choir_name(content, cx)),
            ("Presider", or(&details.presider)),
            ("Location", or(&details.location)),
            ("Private notes", notes),
        ]
    }

    fn own_read(&self, content: &MassPlanContent, look: Look, cx: &App) -> Div {
        let lines = self.own_lines(content, cx);
        look.stack()
            .debug_selector(|| "mass-details-own".into())
            .child(Self::own_heading(look))
            .children(lines.map(|(name, value)| line(name, value, look)))
    }

    fn own(
        &mut self,
        content: &MassPlanContent,
        celebration: &Celebration,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        self.follow_names(&content.details, window, cx);
        let day = self.day_part(content, celebration, look, window, cx);
        let time = self.time_part(content, look, window, cx);
        let language = self.language_part(content, look, cx);
        let choir = self.choir_part(content, look, cx);
        let presider = self.name_part(NameSlot::Presider, look, cx);
        let location = self.name_part(NameSlot::Location, look, cx);
        let notes = self.notes_part(content, look, window, cx);
        look.column()
            .debug_selector(|| "mass-details-own".into())
            .child(Self::own_heading(look))
            .child(day)
            .child(time)
            .child(language)
            .child(choir)
            .child(presider)
            .child(location)
            .child(notes)
    }

    /// The Celebration's day or the evening before. Choosing the evening is the
    /// operator's word that the Mass is anticipated (Decision 85).
    fn day_part(
        &mut self,
        content: &MassPlanContent,
        celebration: &Celebration,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let schedule = content.schedule;
        let dates = dates_of(celebration);
        let named: Vec<String> = dates
            .iter()
            .enumerate()
            .map(|(at, date)| match at {
                0 => model::day(*date, true),
                _ => format!("{}, as an Anticipated Mass", model::day(*date, true)),
            })
            .collect();
        let fits = |at: &usize| dates.get(*at) == Some(&schedule.date);
        let at = usize::from(schedule.anticipated);
        let at = Some(at).filter(fits);
        // A date that no longer fits leaves nothing chosen.
        if at.is_none() && self.day.selected(cx).is_some() {
            self.day.set_choices(Vec::new(), window, cx);
        }
        let choices = named.iter().cloned().map(Choice::new).collect();
        self.day.set_choices(choices, window, cx);
        if let Some(at) = at.filter(|at| self.day.selected(cx) != Some(*at)) {
            self.day.select(at, cx);
        }
        let options = named.into_iter().map(|label| RadioOption {
            label: label.into(),
            description: None,
            badge: None,
        });
        let details = cx.weak_entity();
        let list = RadioGroup::new(
            "mass-details-day",
            "Date",
            options.collect(),
            &self.day,
            look.environment,
        )
        .on_surface(look.surface())
        .on_select(move |at, _, cx| {
            if let Some(date) = dates.get(at).copied() {
                let _ = details.update(cx, |details, cx| details.choose_day(date, at == 1, cx));
            }
        });
        let mismatch = at.is_none().then(|| {
            let date = model::day(schedule.date, true);
            div()
                .debug_selector(|| "mass-details-mismatch".into())
                .text_color(rgb(look.palette.warning))
                .child(format!(
                    "Now on {date}, which no longer fits the Celebration. Choose a date first: \
                     a time you type is saved with it."
                ))
        });
        let part = look
            .stack()
            .child(look.label("Date"))
            .child(list)
            .children(mismatch);
        self.part("mass-details-date", part, cx)
    }

    fn time_part(
        &mut self,
        content: &MassPlanContent,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let slot = TextSlot::Time;
        let (input, _) = self.texts.bind(slot, slot.stored(content), window, cx);
        let typed = CivilTime::from_typed(&input.value(cx)).ok();
        let stored = typed == Some(content.schedule.time);
        let said = match typed {
            Some(time) if stored => format!("Stored as {}.", both_clocks(time)),
            Some(_) => "Not saved yet. Choose a date above first.".to_owned(),
            None => "Not saved yet. Type a time like 6:00 PM or 18:00.".to_owned(),
        };
        let selector = format!("mass-details-time-{said}");
        let morning = typed.filter(|_| content.schedule.anticipated);
        let morning = morning.and_then(in_the_morning).map(|said| {
            div()
                .debug_selector(|| "mass-details-morning".into())
                .text_color(rgb(look.palette.warning))
                .child(said)
        });
        let field = match &input {
            Input::Line(state) => Some(
                Field::new("mass-details-time-field", "Time", state, look.environment)
                    .on_surface(look.surface()),
            ),
            Input::Area(_) => None,
        };
        let said = look
            .meta(said)
            .debug_selector(move || selector)
            .when(!stored, |said| said.text_color(rgb(look.palette.warning)));
        let part = look.stack().children(field).child(said).children(morning);
        self.part("mass-details-time", part, cx)
    }

    fn language_part(
        &mut self,
        content: &MassPlanContent,
        look: Look,
        cx: &mut Context<Self>,
    ) -> Div {
        // A choice shows only once it was confirmed.
        let mut listed = languages().iter();
        let at = listed.position(|each| each.name() == content.language);
        if let Some(at) = at.filter(|at| self.language.selected(cx) != Some(*at)) {
            self.language.select(at, cx);
        }
        let details = cx.weak_entity();
        let current = content.language.clone();
        let list = Select::new(
            "mass-details-language",
            "Language",
            &self.language,
            look.environment,
        )
        .on_surface(look.surface())
        .on_select(move |at, window, cx| {
            let language = at.and_then(|at| languages().get(at)).map(|at| at.name());
            let Some(language) = language.filter(|language| *language != current) else {
                return;
            };
            let _ = details.update(cx, |_, cx| {
                cx.notify();
                // After the list has given the keyboard back.
                cx.defer_in(window, move |_, window, cx| {
                    let details = cx.entity();
                    window.defer(cx, move |window, cx| {
                        Self::ask_language(&details, language, window, cx);
                    });
                });
            });
        });
        let marked = self.marked.as_ref();
        let marked = marked.filter(|marked| marked.language == content.language);
        let changes = self.planner.upgrade();
        let changes = changes.map(|planner| planner.read(cx).change_count(cx));
        let marked = marked.map(|marked| {
            // Ctrl+Z takes back the latest change only.
            let said = match Some(marked.changes) == changes {
                true => format!("{} {UNDO_LANGUAGE}", marked.said),
                false => marked.said.clone(),
            };
            let selector = format!("mass-details-marked-{said}");
            look.meta(said).debug_selector(move || selector)
        });
        let part = look.stack().child(list).children(marked);
        self.part("mass-details-language", part, cx)
    }

    fn choir_part(&mut self, content: &MassPlanContent, look: Look, cx: &mut Context<Self>) -> Div {
        let choir = content.details.choir;
        let at = match choir {
            None => Some(0),
            Some(choir) => {
                let at = self.choirs.iter().position(|each| *each == choir);
                at.map(|at| at + 1)
            }
        };
        if let Some(at) = at.filter(|at| self.choir.selected(cx) != Some(*at)) {
            self.choir.select(at, cx);
        }
        let details = cx.weak_entity();
        let list = Select::new("mass-details-choir", "Choir", &self.choir, look.environment)
            .on_surface(look.surface())
            .on_select(move |at, _, cx| {
                if let Some(at) = at {
                    let _ = details.update(cx, |details, cx| details.choose_choir(at, cx));
                }
            });
        // A Choir the Library doesn't have is on no list.
        let unknown = at
            .is_none()
            .then(|| look.meta("The choir of this Mass is no longer in the Library."));
        let part = look.stack().child(list).children(unknown);
        self.part("mass-details-choir", part, cx)
    }

    fn name_part(&mut self, slot: NameSlot, look: Look, cx: &mut Context<Self>) -> Div {
        let key = slot.key();
        let label = match slot {
            NameSlot::Presider => "Presider",
            NameSlot::Location => "Location",
        };
        let state = &self.names[slot as usize].state;
        let details = cx.weak_entity();
        let field = Combobox::new(key, label, state, look.environment)
            .on_surface(look.surface())
            .on_select(move |_, window, cx| {
                let _ = details.update(cx, |details, cx| details.name_picked(slot, window, cx));
            });
        self.part(key, div().child(field), cx)
    }

    fn notes_part(
        &mut self,
        content: &MassPlanContent,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let slot = TextSlot::Notes;
        let (input, _) = self.texts.bind(slot, slot.stored(content), window, cx);
        let area = match &input {
            Input::Area(state) => Some(
                TextArea::new(
                    "mass-details-notes-field",
                    "Private notes",
                    state,
                    look.environment,
                )
                .rows(NOTES_ROWS.0, NOTES_ROWS.1)
                .on_surface(look.surface()),
            ),
            Input::Line(_) => None,
        };
        let part = look
            .stack()
            .children(area)
            .child(look.meta("For the operator only. The congregation never sees them."));
        self.part("mass-details-notes", part, cx)
    }

    /// A control that is scrolled into view when the keyboard comes to it.
    fn part(&mut self, name: &'static str, content: Div, cx: &mut Context<Self>) -> Div {
        let handle = self.parts.entry(name).or_insert_with(|| cx.focus_handle());
        let (handle, marker) = (handle.clone(), handle.clone());
        let (revealed, overlays) = (self.revealed.clone(), self.overlays.clone());
        let follow = canvas(
            move |bounds, window, cx| {
                if marker.contains_focused(window, cx) && revealed.replace(Some(name)) != Some(name)
                {
                    overlays.reveal(bounds, window, cx);
                }
            },
            |_, (), _, _| {},
        );
        div()
            .debug_selector(move || name.into())
            .relative()
            .track_focus(&handle)
            .child(follow.absolute().top_0().left_0().size_full())
            .child(content)
    }
}
