//! The **Mass Theme** chooser: a slideover over the whole app where the Theme of
//! a Mass is chosen by looking at its own Slides (T3.11a, Decision 95).
//!
//! [`ThemeChooser`] holds what is staged: a Theme, and the items that give up
//! a Theme of their own. The plan changes only with **Apply**, in one step of
//! Undo. The planner holds the chooser while its slideover is up.

mod review;
mod view;
mod visit;

use std::{cell::RefCell, collections::HashMap, rc::Rc, sync::Arc};

use domain::{
    identity::{MassItemId, MassPlanId, RevisionId, ThemeId},
    mass_planning::{CuePlace, MassPlan, MassPlans, ThemeOwner, ThemeState},
    themes::ordo_black,
};
use gpui::{
    App, AppContext as _, Context, Entity, FocusHandle, Pixels, SharedString, Size, Subscription,
    Task, WeakEntity, Window,
};
use rendering::Frame;
use ui::{
    overlay::{Overlay, OverlayHost, Toast},
    primitives::{
        Availability,
        selection::{Choice, SelectionState},
    },
    scroll::Scroll,
};

use self::review::title_of;
pub(super) use self::visit::EditTheme;
pub(crate) use self::visit::ThemeVisit;
use super::{
    editing::{RETRY_BEFORE_CHOICE, StructureEditor as _},
    inspector::{self, Inspector, Scope},
    leaving::Then,
    planner::Planner,
    readiness::{ReadinessStore, Snapshot},
};
use crate::{
    songs::store::fresh_entity, themes::library::cards::DAMAGED, three_panes::PaneOwner as _,
};

pub(super) const TITLE: &str = "Mass Theme";
/// The title of the question asked before what was staged is dropped.
pub(super) const DISCARD_TITLE: &str = "Discard what you chose?";
/// Why **Apply** is off for a Mass that was archived meanwhile.
const HELD: &str = "This Mass was archived, so it can\u{2019}t be changed.";
/// The name of a Theme the Parish no longer has.
const GONE: &str = "Theme that no longer exists";
/// Said of a Theme that is missing or can't be read.
const UNUSABLE: &str = "It can\u{2019}t be used, so Ordo Black is drawn.";
/// Characters of a Theme's name the button has room for beside what it clears.
const NAMED_THEME: usize = 24;
/// How many items a line names before it only counts the rest.
const NAMED_ITEMS: usize = 3;

/// One Theme the Mass can have.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Row {
    /// `None` follows the Parish's Theme.
    theme: Option<ThemeId>,
    name: String,
    note: Option<String>,
    /// The Theme that is drawn for it.
    drawn: ThemeId,
}

/// A Theme staged in place of the one the Mass has; `None` is the Parish's.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Pick(Option<ThemeId>);

/// An owner with a Theme of its own, and which it is.
type Own = (ThemeOwner, ThemeId);

/// What a preview or a picture is of, so that it is made once.
type Staged = (Arc<MassPlans>, Option<Pick>, Vec<Own>);
type PictureKey = (ThemeId, RevisionId);

pub(super) struct ThemeChooser {
    planner: WeakEntity<Planner>,
    plan: MassPlanId,
    /// The item that was selected, where the preview starts.
    from: Option<MassItemId>,
    readiness: Entity<ReadinessStore>,
    overlays: OverlayHost,
    /// The slideover, and the review over it.
    surface: usize,
    review: Option<usize>,
    review_focus: FocusHandle,
    /// The button that opens the Theme Editor.
    edit_focus: FocusHandle,
    closed: bool,
    /// The plan as the planner holds it, and the Mass Theme it has.
    plans: Option<Arc<MassPlans>>,
    current: Option<ThemeId>,
    snapshot: Option<Arc<Snapshot>>,
    rows: Vec<Row>,
    choices: SelectionState,
    picked: Option<Pick>,
    /// Who gives up a Theme of its own.
    inherit: Vec<Own>,
    preview: Entity<Inspector>,
    previewed: Option<Staged>,
    /// What was staged and is no longer, because it changed meanwhile.
    dropped: Option<String>,
    /// After a return from the Theme Editor: the records from before it, where
    /// the preview was, whether the keyboard still has to go to its button,
    /// and whether the picked Theme is a copy made there.
    outdated: Option<Arc<Snapshot>>,
    resuming: Option<(CuePlace, usize)>,
    returned: bool,
    copied: bool,
    /// The sample in the Themes of the rows in view; `None` when it can't be
    /// drawn.
    pictures: HashMap<PictureKey, Option<Arc<Frame>>>,
    drawing: Option<(PictureKey, Task<()>)>,
    /// The rows' pictures that were in view or near it when last drawn, and
    /// those met so far by the frame being drawn.
    near: Vec<PictureKey>,
    meeting: Rc<RefCell<Vec<PictureKey>>>,
    /// The list's own scroll, under a preview that stays.
    scroll: Scroll,
    /// The room of the body, once it was laid out.
    room: Option<Size<Pixels>>,
    /// Set on opening, by a choice and by another size, so that the row of the
    /// staged Theme is scrolled into view.
    reveal: bool,
    _follow: [Subscription; 3],
}

impl ThemeChooser {
    /// Opens the chooser of `planner`, unless something stands over the page or
    /// the Mass can't be edited.
    pub(super) fn open(planner: &Entity<Planner>, window: &mut Window, cx: &mut App) {
        let held = planner.read(cx);
        let overlays = held.overlays().clone();
        if overlays.depth(cx) > 0 || !held.editable() {
            return;
        }
        Self::put_up(planner, Self::follow, window, cx);
    }

    /// Shows a new chooser once `arrange` has filled it.
    fn put_up(
        planner: &Entity<Planner>,
        arrange: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>),
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let held = planner.read(cx);
        let overlays = held.overlays().clone();
        // Where the keyboard goes back to when it closes.
        held.theme_focus.clone().focus(window, cx);
        let chooser = cx.new(|cx| Self::new(planner, window, cx));
        chooser.update(cx, |chooser, cx| arrange(chooser, window, cx));
        planner.update(cx, |planner, cx| {
            planner.theme_chooser = Some(chooser.clone());
            cx.notify();
        });
        let surface = overlays.open(Self::slideover(&chooser), window, cx);
        chooser.update(cx, |chooser, _| chooser.surface = surface);
        chooser
    }

    fn new(planner: &Entity<Planner>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let held = planner.read(cx);
        let (plan, readiness) = (held.plan(), held.readiness.clone());
        let overlays = held.overlays().clone();
        let from = held.outline().read(cx).selected();
        let preview = cx.new(|cx| Inspector::new(readiness.clone(), overlays.clone(), cx));
        let follow = [
            cx.observe_in(planner, window, |this: &mut Self, _, window, cx| {
                this.follow(window, cx);
            }),
            cx.observe_in(&readiness, window, |this: &mut Self, _, window, cx| {
                this.follow(window, cx);
            }),
            cx.observe(&preview, |_, _, cx| cx.notify()),
        ];
        Self {
            planner: planner.downgrade(),
            plan,
            from,
            readiness,
            overlays,
            surface: 0,
            review: None,
            review_focus: cx.focus_handle().tab_stop(true),
            edit_focus: cx.focus_handle().tab_stop(true),
            closed: false,
            plans: None,
            current: None,
            snapshot: None,
            rows: Vec::new(),
            choices: SelectionState::new(Vec::new(), None, cx),
            picked: None,
            inherit: Vec::new(),
            preview,
            previewed: None,
            dropped: None,
            outdated: None,
            resuming: None,
            returned: false,
            copied: false,
            pictures: HashMap::new(),
            drawing: None,
            near: Vec::new(),
            meeting: Rc::default(),
            scroll: Scroll::new(),
            room: None,
            reveal: true,
            _follow: follow,
        }
    }

    fn slideover(chooser: &Entity<Self>) -> Overlay {
        let (body, gate, named) = (chooser.clone(), chooser.clone(), chooser.clone());
        let (submit, held, closed) = (chooser.clone(), chooser.clone(), chooser.clone());
        Overlay::slideover(TITLE)
            .wide()
            .own_scroll()
            .description("For everything in this Mass without a Theme of its own")
            .body(move |environment, window, cx| {
                body.update(cx, |chooser, cx| chooser.body(environment, window, cx))
            })
            .primary_gated(
                "Apply",
                move |cx| gate.read(cx).availability(cx),
                move |window, cx| {
                    submit.update(cx, |chooser, cx| chooser.apply(window, cx));
                },
            )
            .primary_named(move |cx| named.read(cx).commit_label())
            .hold_dismissal(move |window, cx| {
                let staged = held.read(cx).is_staged();
                if staged {
                    Self::ask(&held, None, window, cx);
                }
                staged
            })
            .on_close(move |_, cx| {
                let planner = closed.update(cx, |chooser, _| {
                    chooser.closed = true;
                    chooser.planner.clone()
                });
                // It may close from inside the planner's own update.
                cx.defer(move |cx| {
                    let _ = planner.update(cx, |planner, cx| {
                        planner.theme_chooser = None;
                        cx.notify();
                    });
                });
            })
    }

    /// Closes the chooser, and the review with it, dropping what is staged.
    pub(super) fn close(chooser: &Entity<Self>, window: &mut Window, cx: &mut App) {
        let held = chooser.read(cx);
        let (host, review, surface) = (held.overlays.clone(), held.review, held.surface);
        if let Some(review) = review {
            host.close(review, window, cx);
        }
        host.close(surface, window, cx);
    }

    /// Whether the chooser stands in the way of `then`. With something staged
    /// it asks, and runs `then` if the operator lets it go; else it closes.
    pub(super) fn keep(
        chooser: &Entity<Self>,
        then: Then,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let held = chooser.read(cx);
        if held.closed {
            return false;
        }
        let staged = held.is_staged();
        match staged {
            true => Self::ask(chooser, Some(then), window, cx),
            false => Self::close(chooser, window, cx),
        }
        staged
    }

    /// Asks before what is staged is dropped. **Keep choosing** holds the
    /// focus, so Enter loses nothing.
    fn ask(chooser: &Entity<Self>, then: Option<Then>, window: &mut Window, cx: &mut App) {
        let host = chooser.read(cx).overlays.clone();
        let said = chooser.read(cx).unapplied().unwrap_or_default();
        let chooser = chooser.clone();
        let discard: Then = Rc::new(move |window, cx| {
            Self::close(&chooser, window, cx);
            if let Some(then) = &then {
                then(window, cx);
            }
        });
        ask_discard(&host, said, discard, window, cx);
    }

    /// What closing would lose, if anything.
    pub(super) fn unsaved(&self) -> Option<String> {
        self.unapplied().filter(|_| !self.closed)
    }

    /// One thing that is not applied yet, so that "Quitting discards it" can
    /// follow.
    fn unapplied(&self) -> Option<String> {
        unapplied(self.picked, &self.owners())
    }

    fn is_staged(&self) -> bool {
        self.picked.is_some() || !self.inherit.is_empty()
    }

    /// The Mass Theme as staged.
    fn staged_theme(&self) -> Option<ThemeId> {
        self.picked.map_or(self.current, |Pick(theme)| theme)
    }

    fn plan_held(&self) -> Option<&MassPlan> {
        self.plans.as_ref()?.plan(self.plan).ok()
    }

    /// Takes the plan and the records as they are now. What can no longer be
    /// applied to them is no longer staged.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.waits_for_records(cx) {
            cx.notify();
            return;
        }
        let before = self.plans.clone();
        let planner = self.planner.upgrade();
        if let Some(plans) = planner.and_then(|planner| planner.read(cx).held().cloned()) {
            self.plans = Some(plans);
        }
        let (current, own) = match self.plan_held() {
            Some(plan) => (plan.details().theme, own_themes(plan)),
            None => return,
        };
        self.current = current;
        let (kept, gone): (Vec<Own>, Vec<Own>) = std::mem::take(&mut self.inherit)
            .into_iter()
            .partition(|held| own.contains(held));
        self.inherit = kept;
        let mut dropped = before
            .as_ref()
            .and_then(|plans| lost(plans.plan(self.plan).ok()?, &gone));
        if self.picked.is_some_and(|Pick(theme)| theme == current) {
            self.picked = None;
            dropped.get_or_insert_default().push_str(
                "The Theme you chose was given to this Mass meanwhile, so it is not a change now. ",
            );
        }
        self.snapshot = self.readiness.read(cx).snapshot();
        if let Some(snapshot) = &self.snapshot {
            let rows = rows(snapshot, current);
            let listed = |theme: Option<ThemeId>| rows.iter().any(|row| row.theme == theme);
            if self.picked.is_some_and(|Pick(theme)| !listed(theme)) {
                self.picked = None;
                dropped
                    .get_or_insert_default()
                    .push_str("The Theme you chose is no longer offered, so it was dropped. ");
            }
            if rows != self.rows {
                let names = rows.iter().map(|row| Choice::new(row.name.clone()));
                self.choices.set_choices(names.collect(), window, cx);
                self.rows = rows;
            }
            let staged = self.staged_theme();
            let at = self.rows.iter().position(|row| row.theme == staged);
            if let Some(at) = at.filter(|at| self.choices.selected(cx) != Some(*at)) {
                self.choices.select(at, cx);
            }
        }
        if std::mem::take(&mut self.copied) && self.picked.is_some() {
            dropped
                .get_or_insert_default()
                .push_str("The copy you made in the Theme Editor is chosen now. ");
        }
        if let Some(dropped) = dropped {
            let said = dropped.trim_end().to_owned();
            self.overlays.announce_status(said.clone(), cx);
            self.dropped = Some(said);
        }
        self.draw_pictures(cx);
        self.restage(cx);
        self.focus_after_return(window, cx);
    }

    /// Shows the preview as **Apply** would leave the Mass.
    fn restage(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let Some(plans) = self.plans.clone() else {
            return;
        };
        let same = self
            .previewed
            .as_ref()
            .is_some_and(|(of, picked, inherit)| {
                Arc::ptr_eq(of, &plans) && *picked == self.picked && *inherit == self.inherit
            });
        if same {
            return;
        }
        let mut staged = (*plans).clone();
        let next = RevisionId::from_entity(fresh_entity());
        // A Mass that can't be changed is shown as it is.
        let _ = staged.set_mass_theme(self.plan, next, self.staged_theme(), &self.owners());
        self.previewed = Some((plans, self.picked, self.inherit.clone()));
        let (plan, scope) = (self.plan, Scope::Mass { from: self.from });
        let resuming = self.resuming.take();
        self.preview.update(cx, |preview, cx| {
            preview.show(plan, Some((scope, Arc::new(staged))), cx);
            if let Some(was) = resuming {
                preview.resume(was);
            }
        });
    }

    fn owners(&self) -> Vec<ThemeOwner> {
        self.inherit.iter().map(|(owner, _)| *owner).collect()
    }

    /// The picture a row shows.
    fn picture_key(row: &Row, snapshot: &Snapshot) -> PictureKey {
        (row.drawn, snapshot.drawn_theme(row.drawn).revision())
    }

    /// Draws the pictures the rows in view lack, one at a time, and lets go of
    /// those of the other rows.
    fn draw_pictures(&mut self, cx: &mut Context<Self>) {
        let Some(snapshot) = self.snapshot.clone() else {
            return;
        };
        let listed = |key: &PictureKey| {
            let mut rows = self.rows.iter();
            rows.any(|row| Self::picture_key(row, &snapshot) == *key)
        };
        let wanted: Vec<PictureKey> = self.near.iter().copied().filter(listed).collect();
        self.pictures.retain(|key, _| wanted.contains(key));
        let drawing = self.drawing.as_ref();
        if drawing.is_some_and(|(key, _)| wanted.contains(key)) {
            return;
        }
        let mut missing = wanted.into_iter();
        let next = missing.find(|key| !self.pictures.contains_key(key));
        self.drawing = next.map(|key| {
            let source = self.readiness.read(cx).source();
            let snapshot = snapshot.clone();
            let task = cx.spawn(async move |this, cx| {
                let frame = inspector::sample(key.0, snapshot, source.as_ref(), cx).await;
                let _ = this.update(cx, |this: &mut Self, cx| {
                    this.pictures.insert(key, frame);
                    this.drawing = None;
                    this.draw_pictures(cx);
                    cx.notify();
                });
            });
            (key, task)
        });
    }

    /// Stages the Theme of the row at `at`; the one the Mass has stages nothing.
    fn choose(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(at) else {
            return;
        };
        self.picked = (row.theme != self.current).then_some(Pick(row.theme));
        self.dropped = None;
        self.reveal = true;
        self.restage(cx);
    }

    /// Whether **Apply** can be taken, and why not when the Mass is held.
    fn availability(&self, cx: &App) -> Availability {
        let planner = self.planner.upgrade();
        if !planner.is_some_and(|planner| planner.read(cx).editable()) {
            return Availability::unavailable(HELD);
        }
        // Nothing is applied before the Themes are read.
        match self.is_staged() && self.snapshot.is_some() {
            true => Availability::Available,
            false => Availability::Disabled,
        }
    }

    /// What **Apply** says it takes.
    fn commit_label(&self) -> SharedString {
        let staged = self.picked.and_then(|Pick(theme)| {
            let row = self.rows.iter().find(|row| row.theme == theme)?;
            Some((theme, row.name.as_str()))
        });
        let clears = clears(&self.owners());
        let label = match staged {
            None => {
                return match clears {
                    Some(clears) => format!("Clear {clears}").into(),
                    None => "Apply".into(),
                };
            }
            Some((None, name)) => name.to_owned(),
            Some((Some(_), name)) => {
                let mut short: String = name.chars().take(NAMED_THEME).collect();
                if short.len() < name.len() {
                    short.push('\u{2026}');
                }
                format!("Apply \u{201c}{short}\u{201d}")
            }
        };
        match clears {
            Some(clears) => format!("{label} and clear {clears}").into(),
            None => label.into(),
        }
    }

    /// What is said once it is applied.
    fn done(&self) -> SharedString {
        let theme = self.snapshot.as_ref().zip(self.picked);
        let mut said = match theme {
            Some((_, Pick(None))) => "This Mass uses the Parish\u{2019}s Theme now.".to_owned(),
            Some((snapshot, Pick(Some(id)))) => {
                format!("The Mass Theme is now {}.", theme_name(snapshot, id))
            }
            None => String::new(),
        };
        let items = match who(&self.owners()) {
            None => return said.into(),
            Some((who, false)) => format!("{who} follows the Mass Theme now."),
            Some((who, true)) => format!("{who} follow the Mass Theme now."),
        };
        if !said.is_empty() {
            said.push(' ');
        }
        said.push_str(&items);
        said.into()
    }

    /// Saves what is staged as one step. The chooser stays when it is refused.
    fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let available = self.availability(cx).is_available();
        let Some(planner) = self.planner.upgrade().filter(|_| available) else {
            return;
        };
        let (theme, owners, done) = (self.staged_theme(), self.owners(), self.done());
        let taken = planner.update(cx, |planner, cx| {
            planner.apply_theme(theme, &owners, done, cx)
        });
        if taken {
            // It is the plan's now, so nothing is left to ask about.
            self.picked = None;
            self.inherit.clear();
            let (host, surface) = (self.overlays.clone(), self.surface);
            window.defer(cx, move |window, cx| host.close(surface, window, cx));
        }
    }
}

impl Planner {
    /// Sets the Mass Theme and removes the overrides of `inherit` as one step
    /// of Undo. Says why when it is refused.
    fn apply_theme(
        &mut self,
        theme: Option<ThemeId>,
        inherit: &[ThemeOwner],
        done: SharedString,
        cx: &mut Context<Self>,
    ) -> bool {
        let content = self.draft().session.read(cx).content();
        let next = self.named(
            content,
            |plans, plan, next| plans.set_mass_theme(plan, next, theme, inherit),
            cx,
        );
        let Some(next) = next else {
            let why = "The Theme couldn\u{2019}t be applied to this Mass.";
            self.overlays().clone().notify(Toast::failure(why), cx);
            return false;
        };
        self.commit_undoably(next, done, None, RETRY_BEFORE_CHOICE, cx)
    }
}

/// Asks before what is staged is dropped, and runs `discard` when it is.
/// **Keep choosing** holds the focus, so Enter loses nothing.
pub(super) fn ask_discard(
    host: &OverlayHost,
    said: String,
    discard: Then,
    window: &mut Window,
    cx: &mut App,
) {
    if host.top(cx).as_deref() == Some(DISCARD_TITLE) {
        return;
    }
    let keep = cx.focus_handle().tab_stop(true);
    let dialog = Overlay::dialog(DISCARD_TITLE)
        .description(said)
        .primary("Keep choosing", |_, _| {})
        .primary_focus(&keep)
        .secondary("Discard", move |window, cx| {
            let discard = discard.clone();
            // After this dialog has gone, so focus goes back past it.
            window.defer(cx, move |window, cx| discard(window, cx));
        });
    host.open(dialog, window, cx);
}

/// One thing that is staged and not applied, if anything is.
fn unapplied(picked: Option<Pick>, inherit: &[ThemeOwner]) -> Option<String> {
    Some(match (picked, clears(inherit)) {
        (None, None) => return None,
        (Some(_), None) => "The Theme you chose for this Mass isn\u{2019}t applied yet.".to_owned(),
        (None, Some(clears)) => format!("Clearing {clears} isn\u{2019}t applied yet."),
        (Some(_), Some(clears)) => {
            format!("The change of Theme, with {clears} cleared, isn\u{2019}t applied yet.")
        }
    })
}

/// Whether the title is among `owners`, and how many items are.
fn counted(owners: &[ThemeOwner]) -> (bool, usize) {
    let title = owners.contains(&ThemeOwner::TitleCue);
    (title, owners.len() - usize::from(title))
}

/// `owners` as the subject of a sentence, and whether it is a plural.
fn who(owners: &[ThemeOwner]) -> Option<(String, bool)> {
    let title = "The Celebration title";
    Some(match counted(owners) {
        (false, 0) => return None,
        (true, 0) => (title.to_owned(), false),
        (false, 1) => ("1 item".to_owned(), false),
        (false, count) => (format!("{count} items"), true),
        (true, 1) => (format!("{title} and 1 item"), true),
        (true, count) => (format!("{title} and {count} items"), true),
    })
}

/// The Themes of their own that `owners` give up.
fn clears(owners: &[ThemeOwner]) -> Option<String> {
    Some(match counted(owners) {
        (false, 0) => return None,
        (true, 0) => "the title\u{2019}s Theme".to_owned(),
        (false, 1) => "1 item Theme".to_owned(),
        (false, count) => format!("{count} item Themes"),
        (true, 1) => "the title\u{2019}s and 1 item Theme".to_owned(),
        (true, count) => format!("the title\u{2019}s and {count} item Themes"),
    })
}

/// What became of the staged removals `gone`, named as they were in `plan`.
fn lost(plan: &MassPlan, gone: &[Own]) -> Option<String> {
    let named = gone.iter().take(NAMED_ITEMS);
    let names: Vec<String> = named
        .map(|(owner, _)| format!("\u{201c}{}\u{201d}", title_of(plan, *owner)))
        .collect();
    let more = match gone.len().saturating_sub(NAMED_ITEMS) {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    let names = names.join(", ");
    (!gone.is_empty()).then(|| {
        format!("Changed meanwhile, so what you chose for it was dropped: {names}{more}. ")
    })
}

/// Who has a Theme of its own in `plan`, in order, and which.
fn own_themes(plan: &MassPlan) -> Vec<Own> {
    let available = |_| ThemeState::Available;
    let review = plan.review_theme_overrides(None, ordo_black().id(), available);
    let own = review.iter().map(|held| (held.owner, held.now.theme));
    own.collect()
}

/// What the Mass can have: the Parish's Theme, Ordo Black, those in the
/// Library by name, and the one it has now even when it is no longer offered.
fn rows(snapshot: &Snapshot, current: Option<ThemeId>) -> Vec<Row> {
    let black = ordo_black().id();
    let mut offered: Vec<_> = snapshot.offered_themes().collect();
    offered.sort_by_cached_key(|theme| (theme.name().to_lowercase(), theme.id()));
    let mut themes = vec![black];
    themes.extend(offered.iter().map(|theme| theme.id()));
    if let Some(current) = current.filter(|current| !themes.contains(current)) {
        themes.insert(0, current);
    }
    let parish = Row {
        theme: None,
        name: "Use the Parish\u{2019}s Theme".to_owned(),
        note: Some(format!(
            "Now: {}",
            theme_name(snapshot, snapshot.parish_default)
        )),
        drawn: snapshot.drawn_theme(snapshot.parish_default).id(),
    };
    let named = themes.into_iter().map(|id| {
        let drawn = snapshot.drawn_theme(id).id();
        let note = if drawn != id {
            Some(UNUSABLE)
        } else if is_archived(snapshot, id) {
            Some("Archived. This Mass keeps it until you choose another.")
        } else {
            None
        };
        Row {
            theme: Some(id),
            name: bare_name(snapshot, id),
            note: note.map(str::to_owned),
            drawn,
        }
    });
    std::iter::once(parish).chain(named).collect()
}

/// What an item can have: the Mass Theme, then the Themes the Mass is offered,
/// and `own` even when it is no longer offered.
pub(super) fn item_choices(
    snapshot: &Snapshot,
    own: Option<ThemeId>,
) -> Vec<(Option<ThemeId>, String)> {
    let follow = (None, "Use the Mass Theme".to_owned());
    let offered = rows(snapshot, own).into_iter().filter_map(|row| row.theme);
    let named = offered.map(|id| (Some(id), theme_name(snapshot, id)));
    std::iter::once(follow).chain(named).collect()
}

/// What the operator is to know of a Theme that an item shows.
pub(super) fn trouble(snapshot: &Snapshot, id: ThemeId) -> Option<&'static str> {
    if snapshot.drawn_theme(id).id() != id {
        return Some(UNUSABLE);
    }
    is_archived(snapshot, id).then_some("Archived. It stays until another is chosen.")
}

fn is_archived(snapshot: &Snapshot, id: ThemeId) -> bool {
    snapshot.theme_state(id) == ThemeState::Archived
}

fn bare_name(snapshot: &Snapshot, id: ThemeId) -> String {
    let drawn = snapshot.drawn_theme(id);
    if drawn.id() == id {
        return drawn.name().to_owned();
    }
    let name = match snapshot.theme_state(id) {
        ThemeState::Unreadable => DAMAGED,
        _ => GONE,
    };
    name.to_owned()
}

/// What a Theme is called where a Mass or an item has it.
pub(super) fn theme_name(snapshot: &Snapshot, id: ThemeId) -> String {
    let mut name = bare_name(snapshot, id);
    if is_archived(snapshot, id) {
        name.push_str(" (archived)");
    }
    name
}

#[cfg(test)]
impl ThemeChooser {
    pub(super) fn preview(&self) -> &Entity<Inspector> {
        &self.preview
    }

    /// Why the Mass can't be changed, when **Apply** says so.
    pub(super) fn held(&self, cx: &App) -> Option<SharedString> {
        self.availability(cx).reason().cloned()
    }

    /// How many of the rows have their picture, and how many rows there are.
    pub(super) fn pictured(&self) -> (usize, usize) {
        let drawn = self
            .rows
            .iter()
            .filter(|row| self.picture_of(row).is_some());
        (drawn.count(), self.rows.len())
    }
}
