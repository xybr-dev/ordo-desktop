//! Readiness of the stored Mass plans, without a screen.
//!
//! [`ReadinessStore`] reads the Library, templates, Themes and plans, says for
//! every plan what is known without measuring, and then makes the checks of the
//! plans it was asked for on one background task. Reading, drawing and judging
//! run off the GPUI thread. Dropping the store cancels the task.
//!
//! A check is kept under what it was made from, so edited words are unknown by
//! themselves and the same words are drawn once. A busy store or picture leaves
//! the answer unknown and is asked again, less often each time.

mod check;
mod load;
#[cfg(test)]
mod tests;

use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use domain::{
    identity::{ManagedAssetId, MassPlanId},
    mass_planning::{CelebrationReview, MassReview},
};
use gpui::{App, AppContext as _, AsyncApp, Context, EventEmitter, Task, WeakEntity};
use rendering::TemplateContent;
use storage::AssetReport;

use self::{
    check::{Job, Kept, Key, Pictures, ThemeMemo},
    load::Failure,
};
use super::slides::{PictureRead, read_picture};
#[cfg(test)]
use crate::themes::runtime::StoreFuture;

pub(crate) use check::Answer;
pub(in crate::masses) use load::{ReadinessSource, Snapshot, passing};

/// How long a busy store or picture is left before it is asked again: long
/// enough for a write to end, short enough that an operator does not wait.
pub(in crate::masses) const RETRY: Duration = Duration::from_secs(2);

/// The longest pause between tries: a store that stays away costs one read a
/// minute.
const LONGEST_RETRY: Duration = Duration::from_secs(60);

/// What a test breaks of what the store reads from.
#[cfg(test)]
#[derive(Clone, Copy)]
pub(in crate::masses) enum Fault {
    /// Reading the records fails for good.
    Records,
    /// No stored picture is found.
    Pictures,
    /// This Theme is listed as damaged.
    DamagedTheme(domain::identity::ThemeId),
    /// This Theme is no longer there.
    LostTheme(domain::identity::ThemeId),
}

#[cfg(test)]
struct Faulty(Rc<dyn ReadinessSource>, Fault);

#[cfg(test)]
impl ReadinessSource for Faulty {
    fn load(&self) -> load::Loading {
        match self.1 {
            Fault::Records => Box::pin(async {
                Err(Failure {
                    message: "a test broke the records".to_owned(),
                    passing: false,
                })
            }),
            Fault::Pictures => self.0.load(),
            Fault::DamagedTheme(id) | Fault::LostTheme(id) => {
                let damaged = matches!(self.1, Fault::DamagedTheme(_));
                let records = self.0.load();
                Box::pin(async move {
                    let mut records = records.await?;
                    records.themes.themes.retain(|held| held.theme.id() != id);
                    // An earlier fault may have listed it as damaged.
                    records.themes.damaged.retain(|held| held.id != id);
                    if damaged {
                        records.themes.damaged.push(storage::DamagedTheme {
                            id,
                            error: storage::StorageError::NotReady,
                            is_parish_default: false,
                            archived: false,
                        });
                    }
                    Ok(records)
                })
            }
        }
    }

    fn picture(&self, asset: ManagedAssetId) -> StoreFuture<Vec<u8>> {
        match self.1 {
            Fault::Pictures => Box::pin(async move {
                Err(storage::StorageError::NotFound {
                    kind: storage::RecordKind::ManagedAsset,
                    id: asset.entity(),
                })
            }),
            _ => self.0.picture(asset),
        }
    }

    fn verify(&self) -> StoreFuture<AssetReport> {
        self.0.verify()
    }
}

/// What a caller is told.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ReadinessEvent {
    /// The answer for this plan changed.
    Changed(MassPlanId),
}

/// What is known of one Mass before and after a change not saved yet.
pub(in crate::masses) struct Compared {
    pub plan: MassPlanId,
    /// `None` for a Mass that is past.
    pub before: Option<Answer>,
    pub after: Answer,
    /// What is unknown before will stay so.
    pub gave_up: bool,
}

/// What the task does next.
enum Step {
    Load,
    Measure(MassPlanId),
    Idle,
}

/// The owner of the readiness task, its answers and the kept checks.
pub(crate) struct ReadinessStore {
    source: Rc<dyn ReadinessSource>,
    snapshot: Option<Arc<Snapshot>>,
    kept: Arc<Kept>,
    /// What reading each picture showed. One that could not be used is read
    /// again with the records, so that a restored file is noticed.
    pictures: Pictures,
    /// Which stored files are missing or changed, checked at most once for
    /// each read of the records.
    report: Option<Arc<AssetReport>>,
    /// How long the next try waits.
    pause: Duration,
    /// A failed read was already reported.
    logged: bool,
    answers: BTreeMap<MassPlanId, Answer>,
    /// Plans measured as far as they can be and still unknown.
    stuck: BTreeSet<MassPlanId>,
    /// The records cannot be read, and asking again would not help.
    broken: bool,
    /// The plans to measure, the one asked for last in front.
    wanted: Vec<MassPlanId>,
    done: BTreeSet<MassPlanId>,
    /// Plans with something that was busy, asked again after [`RETRY`].
    deferred: BTreeSet<MassPlanId>,
    stale: bool,
    presenting: bool,
    running: bool,
    _task: Option<Task<()>>,
    _retry: Option<Task<()>>,
    /// One entry for each Slide drawn, in order.
    #[cfg(test)]
    drawn: Vec<MassPlanId>,
}

impl EventEmitter<ReadinessEvent> for ReadinessStore {}

impl ReadinessStore {
    /// A store that reads nothing until it is asked.
    pub(crate) fn new(source: Rc<dyn ReadinessSource>) -> Self {
        Self {
            source,
            snapshot: None,
            kept: Arc::default(),
            pictures: Pictures::new(),
            report: None,
            pause: RETRY,
            logged: false,
            answers: BTreeMap::new(),
            stuck: BTreeSet::new(),
            broken: false,
            wanted: Vec::new(),
            done: BTreeSet::new(),
            deferred: BTreeSet::new(),
            stale: true,
            presenting: false,
            running: false,
            _task: None,
            _retry: None,
            #[cfg(test)]
            drawn: Vec::new(),
        }
    }

    /// Measures `plans` in this order, in place of any asked for earlier. A
    /// plan measured since the records were last read is not measured again.
    pub(crate) fn request(&mut self, plans: &[MassPlanId], cx: &mut Context<Self>) {
        let mut seen = BTreeSet::new();
        self.wanted = plans.to_vec();
        self.wanted.retain(|&plan| seen.insert(plan));
        self.wake(cx);
    }

    /// What is known of one plan; `None` before its records are read, and for
    /// a plan the Parish does not have.
    pub(crate) fn answer(&self, plan: MassPlanId) -> Option<&Answer> {
        self.answers.get(&plan)
    }

    /// What is known of the Masses `review` affects, as they are and as saving
    /// it would leave them, worked out off the GPUI thread. A Slide the change
    /// words anew is unknown, and nothing is said of a past Mass (Decision
    /// 285). `None` before the records are read; empty when they are not those
    /// the review was made from.
    pub(in crate::masses) fn compare(
        &self,
        review: CelebrationReview,
        cx: &App,
    ) -> Option<Task<Vec<Compared>>> {
        let snapshot = self.snapshot.clone()?;
        let (kept, pictures) = (self.kept.clone(), self.pictures.clone());
        let affected = review.affected().map(|mass| mass.plan);
        let gave_up: BTreeSet<_> = affected.filter(|plan| self.gave_up(*plan)).collect();
        Some(cx.background_spawn(async move {
            let Some(after) = snapshot.plans.after_review(&review) else {
                return Vec::new();
            };
            let library = snapshot.library();
            let answer =
                |plans, plan| check::answer(&snapshot, plans, &library, plan, &kept, &pictures);
            let known = |mass: &MassReview| {
                let plan = mass.plan;
                let held = snapshot.plans.plan(plan).ok()?;
                (held.revision() == mass.revision).then_some(())?;
                let before = match mass.past_before {
                    true => None,
                    false => Some(answer(&snapshot.plans, plan)?),
                };
                Some(Compared {
                    plan,
                    before,
                    after: answer(&after, plan)?,
                    gave_up: gave_up.contains(&plan),
                })
            };
            let affected = review.affected().filter(|mass| !mass.past_after);
            affected.filter_map(known).collect()
        }))
    }

    /// Whether what is unknown of `plan` will stay so until something is saved.
    pub(crate) fn gave_up(&self, plan: MassPlanId) -> bool {
        self.broken || self.stuck.contains(&plan)
    }

    /// Whether the last read of the records failed, so that what is held is
    /// from before it.
    pub(in crate::masses) fn read_failed(&self) -> bool {
        self.logged || self.broken
    }

    /// Reads through a source with `fault` from now on, and reads again.
    #[cfg(test)]
    pub(in crate::masses) fn break_source(&mut self, fault: Fault, cx: &mut Context<Self>) {
        self.source = Rc::new(Faulty(self.source.clone(), fault));
        self.refresh(cx);
    }

    /// Reads from `source` the next time it reads.
    #[cfg(test)]
    pub(in crate::masses) fn replace_source(&mut self, source: Rc<dyn ReadinessSource>) {
        self.source = source;
    }

    /// Holds no records, as before the first read.
    #[cfg(test)]
    pub(in crate::masses) fn forget_records(&mut self) {
        self.snapshot = None;
    }

    /// The records as last read, for the Inspector, which reads none itself.
    pub(in crate::masses) fn snapshot(&self) -> Option<Arc<Snapshot>> {
        self.snapshot.clone()
    }

    /// Where the records and their pictures are read from.
    pub(in crate::masses) fn source(&self) -> Rc<dyn ReadinessSource> {
        self.source.clone()
    }

    /// Reads the records again, after a write to any of them. Every answer is
    /// unknown until then, so that none outlives what it was made from.
    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        self.forget_all(cx);
        self.stale = true;
        self._retry = None;
        self.pause = RETRY;
        self.wake(cx);
    }

    /// Nothing is read or measured while a Presenter is open: it goes first.
    pub(crate) fn set_presenting(&mut self, presenting: bool, cx: &mut Context<Self>) {
        if self.presenting == presenting {
            return;
        }
        self.presenting = presenting;
        if presenting {
            // Nothing is heard of a save while the store stands still.
            self.forget_all(cx);
            self._task = None;
            self._retry = None;
            self.running = false;
            // A read cut short is made again.
            self.stale = true;
        } else {
            self.wake(cx);
        }
    }

    /// Whether it stands still for a Presenter, for tests.
    #[cfg(test)]
    pub(crate) fn is_held(&self) -> bool {
        self.presenting
    }

    /// Whether the task has nothing left to do, for tests.
    #[cfg(test)]
    pub(crate) fn is_idle(&self) -> bool {
        !self.running
    }

    /// The plans a Slide was drawn for, in order, for tests.
    #[cfg(test)]
    pub(crate) fn drawn(&self) -> &[MassPlanId] {
        &self.drawn
    }

    fn wake(&mut self, cx: &mut Context<Self>) {
        if self.presenting || self.running {
            return;
        }
        self.running = true;
        self._task = Some(cx.spawn(async move |this, cx| run(this, cx).await));
    }

    fn front(&self) -> Option<MassPlanId> {
        self.wanted
            .iter()
            .copied()
            .find(|plan| !self.done.contains(plan) && !self.deferred.contains(plan))
    }

    fn next_step(&mut self, cx: &mut Context<Self>) -> Step {
        if self.stale || self.snapshot.is_none() {
            self.stale = false;
            return Step::Load;
        }
        if let Some(plan) = self.front() {
            return Step::Measure(plan);
        }
        if !self.deferred.is_empty() {
            self.ask_again_later(cx);
        }
        self.running = false;
        Step::Idle
    }

    fn ask_again_later(&mut self, cx: &mut Context<Self>) {
        let pause = self.pause;
        self.pause = (pause * 2).min(LONGEST_RETRY);
        self._retry = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(pause).await;
            let _ = this.update(cx, |this, cx| {
                this.deferred.clear();
                this.wake(cx);
            });
        }));
    }

    /// Makes unknown every answer for a plan that `keep` refuses.
    fn forget(&mut self, keep: impl Fn(MassPlanId) -> bool, cx: &mut Context<Self>) {
        let gone: Vec<MassPlanId> = self.answers.keys().copied().collect();
        for plan in gone.into_iter().filter(|&plan| !keep(plan)) {
            self.publish(plan, None, cx);
        }
    }

    fn forget_all(&mut self, cx: &mut Context<Self>) {
        self.stuck.clear();
        if std::mem::take(&mut self.broken) {
            self.tell_wanted(cx);
        }
        self.forget(|_| false, cx);
    }

    /// Says that the plans asked for may read differently.
    fn tell_wanted(&self, cx: &mut Context<Self>) {
        for &plan in &self.wanted {
            cx.emit(ReadinessEvent::Changed(plan));
        }
    }

    /// The records could not be read: what was answered may be out of date.
    fn failed(&mut self, failure: Failure, cx: &mut Context<Self>) {
        if !self.logged {
            eprintln!("readiness could not read the records: {}", failure.message);
            self.logged = true;
        }
        self.forget(|_| false, cx);
        self.stale = true;
        self.running = false;
        if failure.passing {
            self.ask_again_later(cx);
        } else {
            self.broken = true;
            self.tell_wanted(cx);
        }
        cx.notify();
    }

    fn publish(&mut self, plan: MassPlanId, answer: Option<Answer>, cx: &mut Context<Self>) {
        if self.answers.get(&plan) == answer.as_ref() {
            return;
        }
        match answer {
            Some(answer) => self.answers.insert(plan, answer),
            None => self.answers.remove(&plan),
        };
        cx.emit(ReadinessEvent::Changed(plan));
        cx.notify();
    }
}

async fn run(this: WeakEntity<ReadinessStore>, cx: &mut AsyncApp) {
    loop {
        let Ok((step, source)) =
            this.update(cx, |this, cx| (this.next_step(cx), this.source.clone()))
        else {
            return;
        };
        let going = match step {
            Step::Idle => false,
            Step::Load => load(&this, source.as_ref(), cx).await,
            Step::Measure(plan) => measure(&this, source.as_ref(), plan, cx).await,
        };
        if !going {
            return;
        }
    }
}

/// Reads the records and publishes what is known of every plan without
/// measuring. `false` ends the task.
async fn load(
    this: &WeakEntity<ReadinessStore>,
    source: &dyn ReadinessSource,
    cx: &mut AsyncApp,
) -> bool {
    let read = match source.load().await {
        Ok(records) => {
            cx.background_spawn(async move { Snapshot::build(records) })
                .await
        }
        Err(failure) => Err(failure),
    };
    let snapshot = match read {
        Ok(snapshot) => Arc::new(snapshot),
        Err(failure) => {
            let _ = this.update(cx, |this, cx| this.failed(failure, cx));
            return false;
        }
    };
    let Ok((kept, pictures)) = this.update(cx, |this, _| {
        this.logged = false;
        this.pause = RETRY;
        this.pictures.retain(|_, seen| seen.is_ok());
        this.report = None;
        this.done.clear();
        this.deferred.clear();
        (this.kept.clone(), this.pictures.clone())
    }) else {
        return false;
    };
    let held = snapshot.clone();
    let known = cx
        .background_spawn(async move {
            let library = held.library();
            held.plan_ids()
                .filter_map(|plan| {
                    check::answer(&held, &held.plans, &library, plan, &kept, &pictures)
                        .map(|answer| (plan, answer))
                })
                .collect::<BTreeMap<_, _>>()
        })
        .await;
    this.update(cx, |this, cx| {
        // Saved during the read: it is read again before anything is said.
        if this.stale {
            return;
        }
        this.stuck.clear();
        this.broken = false;
        this.snapshot = Some(snapshot);
        // The Inspector draws from them, whether or not an answer changed.
        cx.notify();
        this.forget(|plan| known.contains_key(&plan), cx);
        for (plan, answer) in known {
            this.publish(plan, Some(answer), cx);
        }
    })
    .is_ok()
}

/// Reads one picture and records what it showed.
async fn see_picture(
    this: &WeakEntity<ReadinessStore>,
    source: &dyn ReadinessSource,
    asset: ManagedAssetId,
    cx: &mut AsyncApp,
) -> PictureRead {
    let mut report = this
        .update(cx, |this, _| this.report.clone())
        .ok()
        .flatten();
    let read = read_picture(source, asset, &mut report, cx).await;
    let size = match &read {
        PictureRead::Seen(seen) => Some(
            seen.as_ref()
                .map(|pixels| (pixels.width(), pixels.height()))
                .map_err(|cause| *cause),
        ),
        PictureRead::Later | PictureRead::Never => None,
    };
    let _ = this.update(cx, |this, _| {
        this.report = report;
        if let Some(size) = size {
            this.pictures.insert(asset, size);
        }
    });
    read
}

/// What to do with one job.
enum Next {
    /// Boxed, for its size beside the others.
    Draw(Box<(Key, TemplateContent)>),
    Skip,
    /// The records changed or another plan was asked for.
    Stop,
}

/// Makes the checks of one plan that are not kept yet, one at a time, and
/// publishes its answer. `false` ends the task.
async fn measure(
    this: &WeakEntity<ReadinessStore>,
    source: &dyn ReadinessSource,
    plan: MassPlanId,
    cx: &mut AsyncApp,
) -> bool {
    let Ok(Some(snapshot)) = this.update(cx, |this, _| this.snapshot.clone()) else {
        return false;
    };
    let held = snapshot.clone();
    let jobs: Arc<Vec<Job>> = cx
        .background_spawn(async move {
            Arc::new(check::jobs(&held, &held.plans, &held.library(), plan))
        })
        .await;
    let mut themes = ThemeMemo::default();
    let mut busy = false;
    // A picture known as usable turned out not to be: the plan is measured
    // again, on what is drawn without it.
    let mut again = false;
    let assets: BTreeSet<ManagedAssetId> = jobs
        .iter()
        .flat_map(|job| job.pictures(&snapshot))
        .collect();
    for asset in assets {
        let Ok(known) = this.update(cx, |this, _| this.pictures.contains_key(&asset)) else {
            return false;
        };
        if !known {
            busy |= matches!(
                see_picture(this, source, asset, cx).await,
                PictureRead::Later
            );
        }
    }
    for job in jobs.iter() {
        let Ok(next) = this.update(cx, |this, _| {
            if this.stale || this.front() != Some(plan) {
                return Next::Stop;
            }
            match job.key(&snapshot, &this.pictures) {
                Some(key) if !Arc::make_mut(&mut this.kept).touch(&key) => {
                    Next::Draw(Box::new((key, job.template(&this.pictures))))
                }
                _ => Next::Skip,
            }
        }) else {
            return false;
        };
        let (key, content) = match next {
            Next::Draw(check) => *check,
            Next::Skip => continue,
            Next::Stop => return true,
        };
        let theme = match themes.get(&snapshot, job) {
            Some(theme) => theme,
            None => {
                // The pixels live only until the Theme is composed.
                let mut behind = None;
                if let Some(asset) = key.background_asset(&snapshot, job) {
                    match see_picture(this, source, asset, cx).await {
                        PictureRead::Seen(Ok(pixels)) => behind = Some(pixels),
                        PictureRead::Seen(Err(_)) => {
                            again = true;
                            continue;
                        }
                        PictureRead::Later => {
                            busy = true;
                            continue;
                        }
                        PictureRead::Never => continue,
                    }
                }
                let Some(theme) = themes.resolve(&snapshot, job, behind, cx).await else {
                    continue;
                };
                theme
            }
        };
        let drawn = cx
            .background_spawn(async move { check::draw(&content, &theme) })
            .await;
        let kept = this.update(cx, |this, _| {
            Arc::make_mut(&mut this.kept).insert(key, drawn);
            #[cfg(test)]
            this.drawn.push(plan);
        });
        if kept.is_err() {
            return false;
        }
    }
    let Ok((kept, pictures)) =
        this.update(cx, |this, _| (this.kept.clone(), this.pictures.clone()))
    else {
        return false;
    };
    let answer = cx
        .background_spawn(async move {
            let library = snapshot.library();
            check::answer(&snapshot, &snapshot.plans, &library, plan, &kept, &pictures)
        })
        .await;
    this.update(cx, |this, cx| {
        if this.stale {
            return;
        }
        let unknown = matches!(answer, Some(Answer::Known { state: None, .. }));
        this.publish(plan, answer, cx);
        if busy {
            this.deferred.insert(plan);
        } else if !again {
            this.done.insert(plan);
            if unknown && this.stuck.insert(plan) {
                cx.emit(ReadinessEvent::Changed(plan));
            }
        }
    })
    .is_ok()
}
