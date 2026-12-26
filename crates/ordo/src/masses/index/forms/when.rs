//! The date, the evening-before confirmation and the time of one Mass, shared
//! by **Add Mass** and **Reuse for another Celebration** (Decision 85).

use std::rc::Rc;

use domain::{
    civil::{CivilDate, CivilTime},
    mass_planning::Schedule,
};
use gpui::{
    AnyElement, App, Context, Div, ParentElement as _, SharedString, Styled as _, Window, div,
    prelude::*, rgb,
};
use ui::{
    assets::icon,
    environment::UiEnvironment,
    primitives::{
        button::Button,
        field::{Field, FieldState},
        radio::{RadioGroup, RadioOption},
        selection::{Choice, SelectionState},
    },
    tokens,
};

use super::{super::model, Fields, changed, group, hint};

pub(super) const ANTICIPATED: &str = "Anticipated Mass of this Celebration";

/// Finds one of a form's `When` again from inside an action.
pub(super) type Reach<T> = Rc<dyn Fn(&mut T) -> Option<&mut When>>;

/// When a Mass would be held, as far as the controls say.
pub(super) struct When {
    on: SelectionState,
    /// The evening before was asked for. Only the operator changes it, so it
    /// outlasts a date that is not typed yet.
    evening: bool,
    anticipated: bool,
    pub time: FieldState,
    /// The Celebration's date, then the day before where the calendar has one.
    dates: Vec<CivilDate>,
    /// What each of them is called.
    days: Vec<SharedString>,
}

fn days_of(date: Option<CivilDate>) -> (Vec<CivilDate>, Vec<SharedString>) {
    let dates: Vec<CivilDate> = date
        .into_iter()
        .chain(date.and_then(CivilDate::previous))
        .collect();
    let days = dates.iter().enumerate().map(|(at, date)| {
        let day = model::day(*date, true);
        match at {
            0 => SharedString::from(day),
            _ => format!("{day}, the evening before").into(),
        }
    });
    let days = days.collect();
    (dates, days)
}

/// `06:00 (6:00 AM)`: both clocks, so a morning is not taken for an evening.
pub(in crate::masses) fn both_clocks(time: CivilTime) -> String {
    let half = if time.hour() < 12 { "AM" } else { "PM" };
    let hour = (time.hour() + 11) % 12 + 1;
    format!("{time} ({hour}:{:02} {half})", time.minute())
}

/// What to say of a morning time typed for the evening before.
pub(in crate::masses) fn in_the_morning(time: CivilTime) -> Option<String> {
    if time.hour() >= 12 {
        return None;
    }
    let later = CivilTime::new(time.hour() + 12, time.minute()).ok()?;
    let hour = (time.hour() + 11) % 12 + 1;
    let typed = match time.minute() {
        0 => format!("{hour} PM"),
        minute => format!("{hour}:{minute:02} PM"),
    };
    Some(format!("That is in the morning. Type {typed} for {later}."))
}

impl When {
    /// `evening` preselects the evening before, which still has to be
    /// confirmed.
    pub(super) fn new(
        date: Option<CivilDate>,
        evening: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let (dates, days) = days_of(date);
        let choices = days.iter().cloned().map(Choice::new).collect();
        let at = usize::from(evening && days.len() > 1);
        Self {
            on: SelectionState::new(choices, Some(at), cx),
            evening,
            anticipated: false,
            time: FieldState::new(window, cx),
            dates,
            days,
        }
    }

    /// Moves to another Celebration date, keeping which of the two days was
    /// asked for. The confirmation was for the old date.
    pub(super) fn set_date(&mut self, date: Option<CivilDate>, window: &mut Window, cx: &mut App) {
        let (dates, days) = days_of(date);
        if dates == self.dates {
            return;
        }
        let at = usize::from(self.evening && days.len() > 1);
        let choices = days.iter().cloned().map(Choice::new).collect();
        self.on.set_choices(choices, window, cx);
        self.on.select(at, cx);
        self.anticipated = false;
        self.dates = dates;
        self.days = days;
    }

    /// The date chosen, confirmed or not.
    pub(super) fn date(&self, cx: &App) -> Option<CivilDate> {
        let at = usize::from(self.evening_before(cx));
        self.dates.get(at).copied()
    }

    pub(super) fn chosen_day(&self, cx: &App) -> Option<usize> {
        self.on.selected(cx)
    }

    pub(super) fn anticipated(&self) -> bool {
        self.anticipated
    }

    pub(super) fn evening_before(&self, cx: &App) -> bool {
        self.on.selected(cx) == Some(1)
    }

    /// When the Mass would be held, or what is still to say.
    pub(super) fn schedule(&self, cx: &App) -> Result<Schedule, &'static str> {
        let time = self.time.value(cx);
        if time.trim().is_empty() {
            return Err("Type the time first");
        }
        let time = CivilTime::from_typed(&time).map_err(|_| "Type a time like 6:00 PM or 18:00")?;
        let evening = self.evening_before(cx);
        if evening && !self.anticipated {
            return Err("Confirm Anticipated for the evening before");
        }
        let date = self
            .date(cx)
            .ok_or("Type the Celebration\u{2019}s date first")?;
        Ok(Schedule {
            date,
            time,
            anticipated: evening,
        })
    }

    /// The date, and the confirmation the evening before needs. `id` names the
    /// controls and `reach` finds this value again.
    pub(super) fn render_date<T: Fields>(
        &self,
        id: &str,
        reach: Reach<T>,
        environment: UiEnvironment,
        cx: &mut Context<T>,
    ) -> AnyElement {
        let surface = tokens::palette(environment.appearance()).surface;
        let selector = format!("{id}-date");
        if self.days.is_empty() {
            return group(environment)
                .debug_selector(move || selector)
                .child(hint(
                    "Type the Celebration\u{2019}s date first.",
                    environment,
                ))
                .into_any_element();
        }
        let options = self.days.iter().map(|label| RadioOption {
            label: label.clone(),
            description: None,
            badge: None,
        });
        let weak = cx.weak_entity();
        let back = reach.clone();
        let dates = RadioGroup::new(
            SharedString::from(selector.clone()),
            "Date",
            options.collect(),
            &self.on,
            environment,
        )
        .on_surface(surface)
        .on_select(move |at, _, cx| {
            let _ = weak.update(cx, |form, cx| {
                if let Some(when) = back(form) {
                    when.evening = at == 1;
                    // The confirmation was for the evening before.
                    when.anticipated &= when.evening;
                }
                changed(form, cx);
            });
        });
        let confirm = self.evening_before(cx).then(|| {
            let weak = cx.weak_entity();
            let (name, said) = match self.anticipated {
                true => (
                    "confirmed",
                    "Shows as Anticipated and uses this Celebration\u{2019}s readings.",
                ),
                false => (
                    "not confirmed",
                    "Ordo doesn\u{2019}t decide this from the time. Confirm it to plan the evening \
                     before.",
                ),
            };
            let button = SharedString::from(format!("{id}-anticipated"));
            let toggle = Button::new(button, ANTICIPATED, environment)
                .name(format!("{ANTICIPATED}, {name}"))
                .icon(icon::CHECK)
                .icon_hidden(!self.anticipated)
                .on_surface(surface)
                .on_activate(move |_, cx| {
                    let _ = weak.update(cx, |form, cx| {
                        if let Some(when) = reach(form) {
                            when.anticipated = !when.anticipated;
                        }
                        changed(form, cx);
                    });
                });
            group(environment)
                .child(div().flex().child(toggle))
                .child(hint(said, environment))
        });
        group(environment)
            .debug_selector(move || selector)
            .child(hint("Date", environment))
            .child(dates)
            .children(confirm)
            .into_any_element()
    }

    /// The time, how it will be stored, and a warning for a morning on the
    /// evening before.
    pub(super) fn render_time(
        &self,
        id: &str,
        label: impl Into<SharedString>,
        environment: UiEnvironment,
        cx: &App,
    ) -> Div {
        let palette = tokens::palette(environment.appearance());
        let time = CivilTime::from_typed(&self.time.value(cx)).ok();
        let said = match time {
            Some(time) => format!("Will be stored as {}.", both_clocks(time)),
            None => "Such as 6, 6:00 PM or 18:00.".to_owned(),
        };
        let morning = time.filter(|_| self.evening_before(cx));
        let morning = morning.and_then(in_the_morning);
        let selector = format!("{id}-morning");
        let morning = morning.map(|said| {
            div()
                .debug_selector(move || selector)
                .text_color(rgb(palette.warning))
                .child(said)
        });
        let field = SharedString::from(format!("{id}-time-field"));
        let selector = format!("{id}-time");
        group(environment)
            .debug_selector(move || selector)
            .child(
                Field::new(field, label, &self.time, environment)
                    .placeholder("18:00")
                    .on_surface(palette.surface),
            )
            .child(hint(said, environment))
            .children(morning)
    }
}
