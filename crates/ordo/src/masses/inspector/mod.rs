//! The Inspector of the planner's selected item or title Cue: its Cues one at
//! a time, each as the congregation will see it (T3.12a).
//!
//! [`Inspector`] walks the item's Cues of the plan as it is held, unsaved edits
//! and all, with what readiness has read. It reads no records itself. Listing,
//! dividing and drawing run on one task that it owns; a new question replaces
//! the task, so an answer to an older one never lands.

mod cues;
mod view;

use std::sync::Arc;

use domain::{
    identity::{ManagedAssetId, MassItemId, MassPlanId, ThemeId},
    mass_planning::{CuePart, CuePlace, MassPlans},
    themes::{Background, ContrastLevel, DegradedCause, TextRole, ThemeFinding},
};
use gpui::{
    App, AppContext as _, AsyncApp, Context, Entity, EventEmitter, FocusHandle, RenderImage,
    Subscription, Task, WeakEntity, Window,
};
use rendering::{
    Frame, ResolvedTheme, TargetDensity, TemplateContent, contrast_finding, render_template,
    resolve_theme,
};
use storage::AssetReport;
use ui::overlay::OverlayHost;

pub(super) use self::cues::CueRow;
use self::cues::{List, Screen, Shown};
use super::{
    readiness::{RETRY, ReadinessSource, ReadinessStore, Snapshot},
    slides::{Content, OnePicture, PictureRead, asset_of, over_background, read_picture},
};
use crate::plate_images::picture_image;

/// What the Inspector walks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Scope {
    Item(MassItemId),
    Title,
    /// Every Slide that follows the Mass Theme, starting at this item.
    Mass {
        from: Option<MassItemId>,
    },
}

/// How a part of an item shows the text being typed.
pub(super) enum Shows {
    /// The text is the part's own.
    Own,
    /// The text stands beside the part's own, as a reference under a passage.
    Beside,
    Not,
}

pub(super) type PartOf = Box<dyn Fn(CuePart) -> Shows>;

/// The walk went to another Cue, whose row is now to be brought into view. A row
/// that was chosen, or whose words are being typed, is in view already.
pub(super) struct Moved;

impl EventEmitter<Moved> for Inspector {}

/// What was last asked to be shown.
struct Asked {
    plan: MassPlanId,
    scope: Scope,
    plans: Arc<MassPlans>,
}

/// A Theme as it is drawn here: which, and a title Cue's own background.
type ThemeKey = (ThemeId, Option<Background>);

/// What was read or composed from one read of the records.
#[derive(Default)]
struct Kept {
    snapshot: Option<Arc<Snapshot>>,
    theme: Option<(ThemeKey, Arc<ResolvedTheme>)>,
    picture: Option<Picture>,
    report: Option<Arc<AssetReport>>,
}

/// The picture of an image Slide: which it is, how large, and its GPUI image.
type Picture = (ManagedAssetId, (u32, u32), Arc<RenderImage>);

/// Which text of a Slide doesn't fit. Of several, the first counts.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum TooLong {
    /// The words themselves, or a title.
    Body,
    Header,
    /// A reference, the credits, a caption or a footer.
    Footer,
}

impl TooLong {
    /// Where the renderer draws `role`.
    fn of(role: TextRole) -> Self {
        match role {
            TextRole::Label => Self::Header,
            TextRole::Meta | TextRole::Citation => Self::Footer,
            _ => Self::Body,
        }
    }
}

/// The frame of one Cue and what is wrong with it.
struct Drawn {
    place: CuePlace,
    /// Or why it can't be shown.
    frame: Result<Arc<Frame>, &'static str>,
    image: Option<Arc<RenderImage>>,
    too_long: Option<TooLong>,
    problems: Vec<&'static str>,
    missing: Option<String>,
}

/// What one frame is drawn from.
struct Job {
    place: CuePlace,
    content: Content,
    theme: ThemeKey,
    snapshot: Arc<Snapshot>,
    resolved: Option<Arc<ResolvedTheme>>,
    picture: Option<Picture>,
    report: Option<Arc<AssetReport>>,
}

/// The owner of the walk through one item's Cues.
pub(super) struct Inspector {
    readiness: Entity<ReadinessStore>,
    overlays: OverlayHost,
    asked: Option<Asked>,
    /// The Cues of what is asked for, or of the same item before its last edit.
    list: Option<Arc<List>>,
    /// Whether `list` answers what is asked now.
    listed: bool,
    /// The Cue the walk is at. It is the only record of which Cue is selected;
    /// the editors read it here.
    at: usize,
    /// The part being typed in, until its Cues are listed.
    sought: Option<PartOf>,
    /// Where the walk was before its item had only Cues that are loading, until
    /// they are read or the operator chooses one.
    left: Option<(CuePlace, usize)>,
    /// The last frame drawn, shown while its Cue is the one on screen.
    drawn: Option<Drawn>,
    /// Whether nothing has changed since `drawn` was drawn, so that what it
    /// says is still so.
    fresh: bool,
    kept: Kept,
    /// The width the pane gave the frame, once it was laid out.
    width: Option<f32>,
    /// **Previous Cue** and **Next Cue**.
    buttons: [FocusHandle; 2],
    #[cfg(test)]
    announced: Option<String>,
    _subscriptions: [Subscription; 2],
    work: Option<Task<()>>,
}

impl Inspector {
    pub(super) fn new(
        readiness: Entity<ReadinessStore>,
        overlays: OverlayHost,
        cx: &mut Context<Self>,
    ) -> Self {
        let observed = cx.observe(&readiness, |this: &mut Self, readiness, cx| {
            let snapshot = readiness.read(cx).snapshot();
            let same = match (&this.kept.snapshot, &snapshot) {
                (Some(held), Some(read)) => Arc::ptr_eq(held, read),
                (held, read) => held.is_none() && read.is_none(),
            };
            if !same {
                this.kept = Kept {
                    snapshot,
                    ..Kept::default()
                };
                this.listed = false;
                this.restart(cx);
            }
            cx.notify();
        });
        let released = cx.on_release(|this: &mut Self, cx| this.replace_drawn(None, cx));
        let kept = Kept {
            snapshot: readiness.read(cx).snapshot(),
            ..Kept::default()
        };
        Self {
            readiness,
            overlays,
            asked: None,
            list: None,
            listed: false,
            at: 0,
            sought: None,
            left: None,
            drawn: None,
            fresh: false,
            kept,
            width: None,
            buttons: [(); 2].map(|()| cx.focus_handle().tab_stop(true)),
            #[cfg(test)]
            announced: None,
            _subscriptions: [observed, released],
            work: None,
        }
    }

    /// What is being walked.
    pub(super) fn scope(&self) -> Option<Scope> {
        self.asked.as_ref().map(|asked| asked.scope)
    }

    /// Shows the Cues of a scope of `plan`, which comes as the planner holds it,
    /// unsaved edits and all, or nothing. Another scope starts at its first
    /// Cue; the same one keeps its place through an edit.
    pub(super) fn show(
        &mut self,
        plan: MassPlanId,
        asked: Option<(Scope, Arc<MassPlans>)>,
        cx: &mut Context<Self>,
    ) {
        let same = match (&self.asked, &asked) {
            (Some(held), Some((scope, plans))) => {
                held.scope == *scope && Arc::ptr_eq(&held.plans, plans)
            }
            (held, asked) => held.is_none() && asked.is_none(),
        };
        if same {
            return;
        }
        let before = self.scope();
        self.asked = asked.map(|(scope, plans)| Asked { plan, scope, plans });
        if before != self.scope() {
            self.list = None;
            self.at = 0;
            (self.sought, self.left) = (None, None);
            self.replace_drawn(None, cx);
        }
        self.listed = false;
        self.restart(cx);
        cx.notify();
    }

    /// Goes to the next Cue, or the one before, and stops at both ends.
    fn step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(list) = &self.list else {
            return;
        };
        let to = match forward {
            true => Some(self.at + 1),
            false => self.at.checked_sub(1),
        };
        let Some((to, entry)) = to.and_then(|to| Some((to, list.entries.get(to)?))) else {
            return;
        };
        let count = list.entries.len();
        let said = format!("{}: {}", self.position(list, to), entry.kind);
        // A button that ends the walk can't keep the keyboard.
        let end = if forward { to + 1 == count } else { to == 0 };
        let [previous, next] = &self.buttons;
        let (pressed, other) = match forward {
            true => (next, previous),
            false => (previous, next),
        };
        if end && pressed.is_focused(window) {
            other.clone().focus(window, cx);
        }
        #[cfg(test)]
        {
            self.announced = Some(said.clone());
        }
        self.overlays.announce_status(said, cx);
        self.go_to(to, cx);
    }

    /// The Cues of `item` and which of them is selected, or why there are none.
    pub(super) fn rows(
        &self,
        item: MassItemId,
        cx: &App,
    ) -> Result<(Vec<CueRow>, usize), &'static str> {
        if self.scope() != Some(Scope::Item(item)) {
            return Err(view::LOADING);
        }
        let list = self.list.as_ref();
        match list.filter(|list| !list.entries.is_empty()) {
            Some(list) => Ok((list.rows(), self.at)),
            None => Err(self.without_cues(cx)),
        }
    }

    /// How many Slides `part` of `item` makes, once they are listed.
    pub(super) fn slides_of(&self, item: MassItemId, part: CuePart) -> Option<usize> {
        let list = self.list.as_ref()?;
        let of_part = |entry: &&cues::Entry| {
            matches!(entry.shown, Shown::Slide(_))
                && matches!(entry.place, CuePlace::Item { item: of, part: held, .. }
                    if of == item && held == part)
        };
        let count = list.entries.iter().filter(of_part).count();
        (count > 0).then_some(count)
    }

    /// The selected Cue.
    pub(super) fn place(&self) -> Option<CuePlace> {
        let entry = self.list.as_ref()?.entries.get(self.at)?;
        Some(entry.place)
    }

    /// The selected Cue and its text that is too long, when its Slide was last
    /// seen not to fit. While it is drawn again that still stands, so its
    /// button keeps the keyboard.
    pub(super) fn unfit(&self) -> Option<(CuePlace, TooLong)> {
        let entry = self.list.as_ref()?.entries.get(self.at)?;
        let drawn = self.drawn.as_ref()?;
        let shown = matches!(entry.shown, Shown::Slide(_)) && drawn.place == entry.place;
        let too_long = drawn.too_long.filter(|_| shown && drawn.frame.is_ok())?;
        Some((entry.place, too_long))
    }

    /// The selected Cue of `item` and its position, to come back to.
    pub(super) fn stand(&self, item: MassItemId) -> Option<(CuePlace, usize)> {
        let place = self.place()?;
        matches!(place, CuePlace::Item { item: of, .. } if of == item).then_some((place, self.at))
    }

    /// The selected Cue of whatever is walked and its position, to come back to.
    pub(super) fn stood(&self) -> Option<(CuePlace, usize)> {
        self.left.or_else(|| Some((self.place()?, self.at)))
    }

    /// Starts the walk just asked for at the Cue that was selected before, or
    /// at the nearest, once its Cues are listed.
    pub(super) fn resume(&mut self, was: (CuePlace, usize)) {
        self.left = Some(was);
    }

    /// Goes to the Cue at `to`, if there is one, and asks for its row.
    pub(super) fn go_to(&mut self, to: usize, cx: &mut Context<Self>) {
        let list = self.list.as_ref();
        if list.is_some_and(|list| to < list.entries.len()) {
            self.stand_at(to, cx);
            cx.emit(Moved);
        }
    }

    /// Selects the Cue at `place`, chosen by its row.
    pub(super) fn choose(&mut self, place: CuePlace, cx: &mut Context<Self>) {
        let list = self.list.as_ref();
        let at = list.and_then(|list| list.entries.iter().position(|held| held.place == place));
        if let Some(at) = at {
            self.stand_at(at, cx);
        }
    }

    /// Selects the first Cue of the part of `item` being typed in, unless the
    /// selected Cue shows the text too. A part that gets its first words has no
    /// Cue until they are listed.
    pub(super) fn seek(&mut self, item: MassItemId, part: PartOf, cx: &mut Context<Self>) {
        if self.scope() != Some(Scope::Item(item)) {
            return;
        }
        self.sought = Some(part);
        if let Some(at) = self.sought_at() {
            self.stand_at(at, cx);
        }
    }

    fn sought_at(&self) -> Option<usize> {
        let (sought, list) = self.sought.as_ref().zip(self.list.as_ref())?;
        let shows = |entry: &cues::Entry| match entry.place {
            CuePlace::Item { part, .. } => sought(part),
            CuePlace::CelebrationTitle => Shows::Not,
        };
        let current = list.entries.get(self.at).map(shows);
        if matches!(current, Some(Shows::Own | Shows::Beside)) {
            return Some(self.at);
        }
        let mut entries = list.entries.iter();
        entries.position(|entry| matches!(shows(entry), Shows::Own))
    }

    fn stand_at(&mut self, at: usize, cx: &mut Context<Self>) {
        (self.sought, self.left) = (None, None);
        if self.at != at {
            self.at = at;
            self.restart(cx);
            cx.notify();
        }
    }

    /// Where in the walk the Cue at `at` is. A walk through a Mass leaves
    /// Cues out, so it names the item and counts that item's Slides alone.
    fn position(&self, list: &List, at: usize) -> String {
        let mass = self
            .asked
            .as_ref()
            .filter(|asked| matches!(asked.scope, Scope::Mass { .. }));
        let Some((asked, entry)) = mass.zip(list.entries.get(at)) else {
            return format!("Cue {} of {}", at + 1, list.entries.len());
        };
        let item = |place: &CuePlace| match place {
            CuePlace::Item { item, .. } => Some(*item),
            CuePlace::CelebrationTitle => None,
        };
        let of = item(&entry.place);
        let plan = asked.plans.plan(asked.plan).ok();
        let named = of.and_then(|id| plan?.sections().item(id));
        let title = match named {
            Some(item) => item.title().for_operator().to_owned(),
            None if entry.kind == cues::SAMPLE => cues::SAMPLE.to_owned(),
            None => "Celebration title".to_owned(),
        };
        let same = |entry: &&cues::Entry| item(&entry.place) == of;
        let count = list.entries.iter().filter(same).count();
        let before = list.entries.iter().take(at).filter(same).count();
        match count {
            1 => title,
            _ => format!("{title}, Slide {} of {count}", before + 1),
        }
    }

    /// Lists again if it must and draws the current Cue, in place of any
    /// earlier work.
    fn restart(&mut self, cx: &mut Context<Self>) {
        self.fresh = false;
        self.work = Some(cx.spawn(async move |this, cx| work(this, cx).await));
    }

    fn to_list(&self) -> Option<(Arc<MassPlans>, MassPlanId, Scope, Arc<Snapshot>)> {
        if self.listed {
            return None;
        }
        let asked = self.asked.as_ref()?;
        let snapshot = self.kept.snapshot.clone()?;
        Some((asked.plans.clone(), asked.plan, asked.scope, snapshot))
    }

    fn take(&mut self, list: Option<List>, cx: &mut Context<Self>) {
        let entry = self
            .list
            .as_ref()
            .and_then(|list| list.entries.get(self.at));
        let stood = entry.map(|entry| (entry.place, self.at));
        let was = self.left.take().or(stood);
        let loading = list.as_ref().is_some_and(List::is_loading);
        if loading {
            self.left = was;
        }
        self.at = match (was, &list) {
            (Some((was, at)), Some(list)) => cues::nearest(&list.places(), was, at),
            (None, Some(list)) => list.start,
            (_, None) => 0,
        };
        self.list = list.map(Arc::new);
        self.listed = true;
        if !loading {
            if let Some(at) = self.sought_at() {
                self.at = at;
            }
            self.sought = None;
        }
        cx.notify();
    }

    /// The frame to draw now, if the current Cue shows one.
    fn job(&self) -> Option<Job> {
        let list = self.list.as_ref()?;
        let Some(Screen::Slide(place, content)) = list.screen(self.at) else {
            return None;
        };
        let line = list.theme.as_ref()?;
        let theme = (line.id, line.over.clone());
        let resolved = self.kept.theme.as_ref().filter(|(of, _)| *of == theme);
        let picture = self.kept.picture.clone();
        Some(Job {
            place,
            content: content.clone(),
            resolved: resolved.map(|(_, resolved)| resolved.clone()),
            theme,
            snapshot: self.kept.snapshot.clone()?,
            picture: picture.filter(|(asset, ..)| content.image == Some(*asset)),
            report: self.kept.report.clone(),
        })
    }

    fn take_drawn(&mut self, job: Job, drawn: Drawn, cx: &mut Context<Self>) {
        self.kept.report = job.report;
        self.kept.theme = job.resolved.map(|resolved| (job.theme, resolved));
        if job.picture.is_some() {
            self.kept.picture = job.picture;
        }
        self.replace_drawn(Some(drawn), cx);
        self.fresh = true;
        cx.notify();
    }

    /// Whether what is not read yet may never be: the records asked for can't
    /// be read, or what is held is from before a read that failed.
    fn unread(&self, cx: &App) -> bool {
        let readiness = self.readiness.read(cx);
        let gave_up = |asked: &Asked| readiness.gave_up(asked.plan);
        readiness.read_failed() || self.asked.as_ref().is_some_and(gave_up)
    }

    /// Takes a picture's texture back once its frame is gone.
    fn replace_drawn(&mut self, drawn: Option<Drawn>, cx: &mut App) {
        let old = std::mem::replace(&mut self.drawn, drawn);
        let Some(image) = old.and_then(|old| old.image) else {
            return;
        };
        let new = self.drawn.as_ref().and_then(|drawn| drawn.image.as_ref());
        if new.is_some_and(|new| Arc::ptr_eq(new, &image)) {
            return;
        }
        // Deferred: a window that is painting now cannot release its atlas.
        cx.defer(move |cx| cx.drop_image(image, None));
    }
}

async fn work(this: WeakEntity<Inspector>, cx: &mut AsyncApp) {
    let Ok(question) = this.update(cx, |this, _| this.to_list()) else {
        return;
    };
    if let Some((plans, plan, scope, snapshot)) = question {
        let list = cx
            .background_spawn(async move { cues::list(&plans, plan, scope, &snapshot) })
            .await;
        if this.update(cx, |this, cx| this.take(list, cx)).is_err() {
            return;
        }
    }
    loop {
        let asked = this.update(cx, |this, cx| {
            Some((this.job()?, this.readiness.read(cx).source()))
        });
        let Ok(Some((mut job, source))) = asked else {
            return;
        };
        if let Some(drawn) = compose(&mut job, source.as_ref(), cx).await {
            let _ = this.update(cx, |this, cx| this.take_drawn(job, drawn, cx));
            return;
        }
        cx.background_executor().timer(RETRY).await;
    }
}

/// The sample Slide in one Theme, drawn as a Cue's is; `None` when it can't be.
/// It asks again while the Theme's picture is busy.
pub(super) async fn sample(
    theme: ThemeId,
    snapshot: Arc<Snapshot>,
    source: &dyn ReadinessSource,
    cx: &mut AsyncApp,
) -> Option<Arc<Frame>> {
    let mut job = Job {
        place: CuePlace::CelebrationTitle,
        content: cues::sample(),
        theme: (theme, None),
        snapshot,
        resolved: None,
        picture: None,
        report: None,
    };
    loop {
        if let Some(drawn) = compose(&mut job, source, cx).await {
            return drawn.frame.ok();
        }
        cx.background_executor().timer(RETRY).await;
    }
}

/// Draws the Slide of `job` as the congregation's renderer does, off the GPUI
/// thread; `None` when a picture is busy.
async fn compose(job: &mut Job, source: &dyn ReadinessSource, cx: &mut AsyncApp) -> Option<Drawn> {
    let place = job.place;
    let cannot = |why: &'static str| {
        Some(Drawn {
            place,
            frame: Err(why),
            image: None,
            too_long: None,
            problems: Vec::new(),
            missing: None,
        })
    };
    if let Some(asset) = job.content.image
        && job.picture.is_none()
    {
        match read_picture(source, asset, &mut job.report, cx).await {
            PictureRead::Seen(Ok(pixels)) => {
                let size = (pixels.width(), pixels.height());
                let image = cx
                    .background_spawn(async move { picture_image(&pixels) })
                    .await;
                let Some(image) = image else {
                    return cannot("Its picture is damaged.");
                };
                job.picture = Some((asset, size, image));
            }
            PictureRead::Seen(Err(DegradedCause::Missing)) => {
                return cannot("Its picture is missing.");
            }
            PictureRead::Seen(Err(_)) => return cannot("Its picture is damaged."),
            PictureRead::Later => return None,
            PictureRead::Never => return cannot("Its picture can\u{2019}t be read."),
        }
    }
    let (id, over) = &job.theme;
    let Some(look) = over_background(job.snapshot.drawn_theme(*id), over.as_ref()) else {
        return cannot("Can\u{2019}t draw this slide.");
    };
    let pictured = asset_of(look.settings().background());
    let theme = match job.resolved.clone() {
        Some(theme) => theme,
        None => {
            let mut behind = None;
            if let Some(asset) = pictured {
                match read_picture(source, asset, &mut job.report, cx).await {
                    // Without it the congregation gets the fallback color too.
                    PictureRead::Seen(seen) => behind = seen.ok(),
                    PictureRead::Later => return None,
                    PictureRead::Never => {}
                }
            }
            let resolved = cx
                .background_spawn(async move {
                    Arc::new(resolve_theme(&look, &OnePicture(behind)).theme)
                })
                .await;
            job.resolved = Some(resolved.clone());
            resolved
        }
    };
    // The congregation gets the fallback color in its place.
    let lost = pictured.is_some() && theme.plate().is_none();
    let size = job.picture.as_ref().map(|(_, size, _)| *size);
    let image = job.picture.as_ref().map(|(.., image)| image.clone());
    let template = job.content.template(|_| size);
    let drawn = cx
        .background_spawn(async move { render(place, &template, &theme) })
        .await;
    match drawn {
        Some(mut drawn) => {
            if lost {
                drawn
                    .problems
                    .push("Its background picture can\u{2019}t be used.");
            }
            Some(Drawn { image, ..drawn })
        }
        None => cannot("Can\u{2019}t draw this slide."),
    }
}

/// One frame and what is wrong with it; `None` when it can't be drawn.
fn render(place: CuePlace, content: &TemplateContent, theme: &ResolvedTheme) -> Option<Drawn> {
    let (frame, diagnostics) = render_template(content, theme, TargetDensity::SCALE_100).ok()?;
    let mut too_long: Option<TooLong> = None;
    let mut missing = None;
    for finding in diagnostics.findings {
        match finding {
            ThemeFinding::Overflow { role } => {
                let text = TooLong::of(role);
                too_long = Some(too_long.map_or(text, |held| held.min(text)));
            }
            ThemeFinding::MissingCharacters { characters } => {
                missing = Some(format!("Characters no font has: {characters}"));
            }
            _ => {}
        }
    }
    let mut problems = Vec::new();
    if let Some(ThemeFinding::LowContrast { level, .. }) = contrast_finding(&frame) {
        match level {
            ContrastLevel::Good => {}
            ContrastLevel::Warning => problems.push("Low contrast"),
            ContrastLevel::TooLow => problems.push("Very low contrast"),
        }
    }
    Some(Drawn {
        place,
        frame: Ok(Arc::new(frame)),
        image: None,
        too_long,
        problems,
        missing,
    })
}

#[cfg(test)]
impl Inspector {
    /// Where the walk is and what stands in the frame's place, once that Cue's
    /// frame is drawn. The text is that of the frame's own lines.
    pub(super) fn seen(&self) -> Option<(usize, usize, &'static str, String)> {
        let list = self.list.as_ref().filter(|_| self.listed)?;
        let entry = list.entries.get(self.at)?;
        let screen = match list.screen(self.at)? {
            Screen::Slide(place, _) => {
                let drawn = self.drawn.as_ref().filter(|_| self.fresh);
                let drawn = drawn.filter(|drawn| drawn.place == place)?;
                match &drawn.frame {
                    Ok(frame) => {
                        let lines = frame
                            .header_lines()
                            .iter()
                            .chain(frame.body_lines())
                            .chain(frame.footer_lines());
                        let text: Vec<&str> = lines.map(|line| line.text.as_str()).collect();
                        format!("slide: {}", text.join(" / "))
                    }
                    Err(_) if matches!(entry.shown, cues::Shown::Wait) => "as it is".to_owned(),
                    Err(why) => format!("cannot: {why}"),
                }
            }
            Screen::Black => "black".to_owned(),
            Screen::AsItIs => "as it is".to_owned(),
            Screen::Cannot(why) => format!("cannot: {why}"),
            Screen::Loading => "loading".to_owned(),
        };
        Some((self.at + 1, list.entries.len(), entry.kind, screen))
    }

    /// What the Slides of the walk say, apart from those of a picture alone.
    pub(super) fn bodies(&self) -> std::collections::BTreeSet<String> {
        let entries = self.list.iter().flat_map(|list| &list.entries);
        let bodies = entries.filter_map(|entry| match &entry.shown {
            Shown::Slide(content) => Some(content.body.clone()),
            _ => None,
        });
        bodies.filter(|body| !body.is_empty()).collect()
    }

    /// The frame last drawn.
    pub(super) fn drawn_frame(&self) -> Option<Arc<Frame>> {
        self.drawn.as_ref()?.frame.clone().ok()
    }

    pub(super) fn announced(&self) -> Option<&str> {
        self.announced.as_deref()
    }

    /// The button of the walk that holds the keyboard.
    pub(super) fn focused_button(&self, window: &Window) -> Option<&'static str> {
        let [previous, next] = &self.buttons;
        match (previous.is_focused(window), next.is_focused(window)) {
            (true, _) => Some("Previous Cue"),
            (_, true) => Some("Next Cue"),
            _ => None,
        }
    }
}
