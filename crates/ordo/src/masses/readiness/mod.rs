//! Readiness of the stored Mass plans, without a screen.
//!
//! [`ReadinessStore`] reads the Library, templates, Themes and plans, says for
//! every plan what is known without measuring, and then makes the checks of the
//! plans it was asked for on one background task. Reading, drawing and judging
//! run off the GPUI thread. Dropping the store cancels the task.
//!
//! A check is kept under what it was made from, so edited words are unknown by
//! themselves and the same words are drawn once. A busy store or picture leaves
//! the answer unknown and is asked again.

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
    mass_planning::PictureCheck,
    themes::DegradedCause,
};
use gpui::{AppContext as _, AsyncApp, Context, EventEmitter, Task, WeakEntity};
use rendering::{DecodedImage, MAXIMUM_IMAGE_PIXELS};

use self::{
    check::{Job, Kept, Key, Pictures, ThemeMemo},
    load::{ReadinessSource, Snapshot},
};
use crate::themes::runtime::decode_within;

pub(crate) use check::Answer;

/// How long a busy store or picture is left before it is asked again: long
/// enough for a write to end, short enough that an operator does not wait.
const RETRY: Duration = Duration::from_secs(2);

/// What a caller is told.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ReadinessEvent {
    /// The answer for this plan changed.
    Changed(MassPlanId),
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
    /// What reading each picture showed since the last read of the records, so
    /// that a restored file is noticed.
    pictures: Pictures,
    answers: BTreeMap<MassPlanId, Answer>,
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
            answers: BTreeMap::new(),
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

    /// Measures `plans` in this order, before any asked for earlier. A plan
    /// measured since the records were last read is not measured again.
    pub(crate) fn request(&mut self, plans: &[MassPlanId], cx: &mut Context<Self>) {
        let mut first: Vec<MassPlanId> = Vec::with_capacity(plans.len() + self.wanted.len());
        let mut seen = BTreeSet::new();
        for &plan in plans.iter().chain(&self.wanted) {
            if seen.insert(plan) {
                first.push(plan);
            }
        }
        self.wanted = first;
        self.wake(cx);
    }

    /// What is known of one plan; `None` before its records are read, and for
    /// a plan the Parish does not have.
    pub(crate) fn answer(&self, plan: MassPlanId) -> Option<&Answer> {
        self.answers.get(&plan)
    }

    /// Reads the records again, after a write to any of them.
    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        self.stale = true;
        self._retry = None;
        self.wake(cx);
    }

    /// Nothing is read or measured while a Presenter is open: it goes first.
    pub(crate) fn set_presenting(&mut self, presenting: bool, cx: &mut Context<Self>) {
        if self.presenting == presenting {
            return;
        }
        self.presenting = presenting;
        if presenting {
            self._task = None;
            self._retry = None;
            self.running = false;
            // A read cut short is made again.
            self.stale = true;
        } else {
            self.wake(cx);
        }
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
        self._retry = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(RETRY).await;
            let _ = this.update(cx, |this, cx| {
                this.deferred.clear();
                this.wake(cx);
            });
        }));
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
        Err(error) => Err(error),
    };
    let snapshot = match read {
        Ok(snapshot) => Arc::new(snapshot),
        Err(error) => {
            eprintln!("readiness could not read the records: {error}");
            let _ = this.update(cx, |this, cx| {
                this.stale = true;
                this.running = false;
                this.ask_again_later(cx);
            });
            return false;
        }
    };
    let Ok(kept) = this.update(cx, |this, _| {
        this.pictures.clear();
        this.done.clear();
        this.deferred.clear();
        this.kept.clone()
    }) else {
        return false;
    };
    let held = snapshot.clone();
    let known = cx
        .background_spawn(async move {
            let unmeasured = Pictures::new();
            held.plan_ids()
                .filter_map(|plan| {
                    check::answer(&held, plan, &kept, &unmeasured).map(|answer| (plan, answer))
                })
                .collect::<BTreeMap<_, _>>()
        })
        .await;
    this.update(cx, |this, cx| {
        this.snapshot = Some(snapshot);
        let gone: Vec<MassPlanId> = this
            .answers
            .keys()
            .copied()
            .filter(|plan| !known.contains_key(plan))
            .collect();
        for plan in gone {
            this.publish(plan, None, cx);
        }
        for (plan, answer) in known {
            this.publish(plan, Some(answer), cx);
        }
    })
    .is_ok()
}

/// What reading one picture showed, and its pixels when it can be used; `None`
/// when it could not be asked for, which says nothing of the picture.
async fn read_picture(
    source: &dyn ReadinessSource,
    asset: ManagedAssetId,
    cx: &mut AsyncApp,
) -> Option<(PictureCheck, Option<Arc<DecodedImage>>)> {
    let bytes = match source.picture(asset).await {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(cause)) => return Some((PictureCheck::Unusable(cause), None)),
        Err(error) => {
            eprintln!("readiness could not read a picture: {error}");
            return None;
        }
    };
    let decoded: Result<DecodedImage, DegradedCause> = cx
        .background_spawn(async move { decode_within(&bytes, MAXIMUM_IMAGE_PIXELS) })
        .await;
    Some(match decoded {
        Ok(pixels) => (PictureCheck::Usable, Some(Arc::new(pixels))),
        Err(cause) => (PictureCheck::Unusable(cause), None),
    })
}

/// The pictures and resolved Themes held while one plan is measured.
#[derive(Default)]
struct Held {
    pixels: BTreeMap<ManagedAssetId, Arc<DecodedImage>>,
    themes: ThemeMemo,
}

impl Held {
    /// The pixels of `asset`, read now if they are not held. `None` when there
    /// are none to use or the picture is busy; the second value says busy.
    async fn pixels(
        &mut self,
        this: &WeakEntity<ReadinessStore>,
        source: &dyn ReadinessSource,
        asset: ManagedAssetId,
        cx: &mut AsyncApp,
    ) -> (Option<Arc<DecodedImage>>, bool) {
        if let Some(pixels) = self.pixels.get(&asset) {
            return (Some(pixels.clone()), false);
        }
        let Some((check, pixels)) = read_picture(source, asset, cx).await else {
            return (None, true);
        };
        let _ = this.update(cx, |this, _| this.pictures.insert(asset, check));
        if let Some(pixels) = &pixels {
            self.pixels.insert(asset, pixels.clone());
        }
        (pixels, false)
    }
}

/// What to do with one job.
enum Next {
    Draw(Key),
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
    let held_snapshot = snapshot.clone();
    let jobs: Arc<Vec<Job>> = cx
        .background_spawn(async move { Arc::new(check::jobs(&held_snapshot, plan)) })
        .await;
    let mut held = Held::default();
    let mut busy = false;
    let assets: BTreeSet<ManagedAssetId> = jobs
        .iter()
        .flat_map(|job| job.pictures(&snapshot))
        .collect();
    for asset in assets {
        let Ok(known) = this.update(cx, |this, _| this.pictures.contains_key(&asset)) else {
            return false;
        };
        if !known {
            busy |= held.pixels(this, source, asset, cx).await.1;
        }
    }
    for job in jobs.iter() {
        let Ok(next) = this.update(cx, |this, _| {
            if this.stale || this.front() != Some(plan) {
                return Next::Stop;
            }
            match job.key(&snapshot, &this.pictures) {
                Some(key) if this.kept.get(&key).is_none() => Next::Draw(key),
                _ => Next::Skip,
            }
        }) else {
            return false;
        };
        let key = match next {
            Next::Draw(key) => key,
            Next::Skip => continue,
            Next::Stop => return true,
        };
        let mut picture = None;
        if let Some(asset) = job.image() {
            let (pixels, was_busy) = held.pixels(this, source, asset, cx).await;
            busy |= was_busy;
            let Some(pixels) = pixels else { continue };
            picture = Some((pixels.width(), pixels.height()));
        }
        let mut background = None;
        if let Some(asset) = key.background_asset(&snapshot, job) {
            let (pixels, was_busy) = held.pixels(this, source, asset, cx).await;
            busy |= was_busy;
            if pixels.is_none() {
                continue;
            }
            background = pixels;
        }
        let Some(theme) = held.themes.resolve(&snapshot, job, background, cx).await else {
            continue;
        };
        let content = job.template(picture);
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
        .background_spawn(async move { check::answer(&snapshot, plan, &kept, &pictures) })
        .await;
    this.update(cx, |this, cx| {
        if this.stale {
            return;
        }
        this.publish(plan, answer, cx);
        if busy {
            this.deferred.insert(plan);
        } else {
            this.done.insert(plan);
        }
    })
    .is_ok()
}
