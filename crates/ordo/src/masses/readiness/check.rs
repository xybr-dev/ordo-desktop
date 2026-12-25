//! What a plan needs checked, how each check is drawn, and what it is kept
//! under.
//!
//! A Slide is drawn by the renderer that draws it for the congregation, and it
//! fits when that renderer reports no overflow.

use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
};

use domain::{
    civil::CivilDate,
    identity::{EntityId, ManagedAssetId, MassPlanId, RevisionId, ThemeId},
    mass_planning::{
        CueOutput, CuePlace, PictureCheck, PlanCue, Projected, Readiness, ReadinessChecks,
        ReadinessSources, SlideCheck, ThemeCheck, ThemeOwner, ThemeState, TitleAppearance,
    },
    themes::{Background, ContrastLevel, DegradedCause, Theme, ThemeFinding},
};
use gpui::{AppContext as _, AsyncApp};
use rendering::{
    BackgroundSource, DecodedImage, ForegroundImage, ResolvedTheme, TargetDensity, TemplateContent,
    TemplateKind, contrast_finding, render_template, resolve_theme,
};

use super::load::Snapshot;

/// The most checks kept: about a hundred plans of forty Slides. Each holds one
/// Slide's words, so this bounds them to a few megabytes.
const KEPT_LIMIT: usize = 4096;

/// What reading each picture showed.
pub(super) type Pictures = BTreeMap<ManagedAssetId, PictureCheck>;

/// What is known of one plan.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Answer {
    /// The plan is stored but cannot be read, so it has no state and is never
    /// ready.
    Unreadable,
    Known {
        readiness: Readiness,
        /// The characters no bundled font can draw, by the place of the Cue.
        missing: BTreeMap<CuePlace, String>,
    },
}

/// What one Cue shows, apart from its Theme.
struct Content {
    kind: TemplateKind,
    header: Option<String>,
    body: String,
    footer: Option<String>,
    image: Option<ManagedAssetId>,
}

/// The date of a title Cue. No other language has its month names yet.
fn written(date: CivilDate) -> String {
    format!("{} {} {}", date.day(), date.month_name(), date.year())
}

fn content(projected: &Projected<'_>) -> Content {
    let owned = |text: Option<&str>| text.map(str::to_owned);
    let slide = |kind, header: Option<&str>, body: String, footer: Option<&str>| Content {
        kind,
        header: owned(header),
        body,
        footer: owned(footer),
        image: None,
    };
    match *projected {
        Projected::CelebrationTitle { title, date } => Content {
            footer: Some(written(date)),
            ..slide(TemplateKind::CelebrationTitle, None, title.to_owned(), None)
        },
        Projected::SongIdentification { title, credits } => slide(
            TemplateKind::SongIdentification,
            None,
            title.to_owned(),
            credits,
        ),
        Projected::Lyrics { label, text } => slide(TemplateKind::Lyrics, label, text.body(), None),
        Projected::Response { header, text, .. } => {
            slide(TemplateKind::Response, header, text.body(), None)
        }
        Projected::ReadingIdentification { title, reference } => slide(
            TemplateKind::ReadingIdentification,
            None,
            title.unwrap_or_default().to_owned(),
            reference,
        ),
        Projected::ReadingPassage { reference, text } => {
            slide(TemplateKind::ReadingPassage, None, text.body(), reference)
        }
        Projected::Psalm {
            header,
            reference,
            text,
        } => slide(TemplateKind::Psalm, header, text.body(), reference),
        Projected::GeneralText {
            header,
            text,
            footer,
        } => slide(TemplateKind::GeneralText, header, text.body(), footer),
        Projected::GeneralImage {
            image,
            header,
            caption,
        } => Content {
            image: Some(image),
            ..slide(TemplateKind::GeneralImage, header, String::new(), caption)
        },
    }
}

/// One check a plan needs.
pub(super) struct Job {
    place: CuePlace,
    /// The Theme as the plan names it.
    theme: ThemeId,
    content: Content,
    /// The background of a title Cue that has its own, when the check is how
    /// the Theme's colors read on it.
    over: Option<Background>,
    /// Its contrast does not count for its Theme.
    apart: bool,
}

/// What a check is kept under: everything it was made from, and no place.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct Key {
    kind: u8,
    header: Option<String>,
    body: String,
    footer: Option<String>,
    image: Option<ManagedAssetId>,
    theme: ThemeId,
    revision: RevisionId,
    /// Whether the background picture was drawn, and not its fallback color.
    on_picture: bool,
    over: Option<String>,
}

fn asset_of(background: &Background) -> Option<ManagedAssetId> {
    match background {
        Background::Image { asset, .. } => Some(*asset),
        Background::Solid(_) => None,
    }
}

impl Key {
    /// The picture to paint behind the Slide, if it has one that can be used.
    pub(super) fn background_asset(
        &self,
        snapshot: &Snapshot,
        job: &Job,
    ) -> Option<ManagedAssetId> {
        self.on_picture
            .then(|| asset_of(job.background(snapshot)))
            .flatten()
    }
}

impl Job {
    fn background<'a>(&'a self, snapshot: &'a Snapshot) -> &'a Background {
        let theme = || snapshot.drawn_theme(self.theme).settings().background();
        self.over.as_ref().unwrap_or_else(theme)
    }

    /// The foreground picture of an image Slide.
    pub(super) fn image(&self) -> Option<ManagedAssetId> {
        self.content.image
    }

    /// Every picture this check reads.
    pub(super) fn pictures(&self, snapshot: &Snapshot) -> impl Iterator<Item = ManagedAssetId> {
        let behind = asset_of(self.background(snapshot));
        behind.into_iter().chain(self.content.image)
    }

    /// `None` while a picture it needs is unknown, and for an image Slide
    /// whose picture cannot be used, which is never drawn.
    pub(super) fn key(&self, snapshot: &Snapshot, pictures: &Pictures) -> Option<Key> {
        if let Some(image) = self.content.image
            && *pictures.get(&image)? != PictureCheck::Usable
        {
            return None;
        }
        let on_picture = match asset_of(self.background(snapshot)) {
            Some(asset) => *pictures.get(&asset)? == PictureCheck::Usable,
            None => false,
        };
        let theme = snapshot.drawn_theme(self.theme);
        Some(Key {
            kind: self.content.kind as u8,
            header: self.content.header.clone(),
            body: self.content.body.clone(),
            footer: self.content.footer.clone(),
            image: self.content.image,
            theme: theme.id(),
            revision: theme.revision(),
            on_picture,
            over: self.over.as_ref().map(|over| format!("{over:?}")),
        })
    }

    /// What the renderer is given; `picture` is the size of the foreground
    /// picture.
    pub(super) fn template(&self, picture: Option<(u32, u32)>) -> TemplateContent {
        let image = self.content.image.zip(picture);
        TemplateContent {
            kind: self.content.kind,
            header: self.content.header.clone(),
            body: self.content.body.clone(),
            footer: self.content.footer.clone(),
            image: image.map(|(id, (natural_width, natural_height))| ForegroundImage {
                id: id.to_string(),
                natural_width,
                natural_height,
            }),
        }
    }
}

/// The checks of one plan, in the order its Cues are presented.
pub(super) fn jobs(snapshot: &Snapshot, plan: MassPlanId) -> Vec<Job> {
    let library = snapshot.library();
    let (Ok(cues), Ok(stored)) = (
        snapshot.plans.cues(plan, &library),
        snapshot.plans.plan(plan),
    ) else {
        return Vec::new();
    };
    let state = |theme: ThemeId| {
        let listed = snapshot.states.get(&theme).copied();
        listed.unwrap_or(ThemeState::Missing)
    };
    let shown = stored.shown_themes(snapshot.parish_default, state);
    let title_background = match &stored.title_cue().appearance {
        TitleAppearance::Background(background) => Some(background),
        TitleAppearance::Inherit | TitleAppearance::Theme(_) => None,
    };
    let mut jobs = Vec::new();
    for cue in &cues {
        let CueOutput::Project(projected) = &cue.output else {
            continue;
        };
        let owner = match cue.place {
            CuePlace::CelebrationTitle => ThemeOwner::TitleCue,
            CuePlace::Item { item, .. } => ThemeOwner::Item(item),
        };
        let Some((_, theme)) = shown.iter().find(|(of, _)| *of == owner) else {
            continue;
        };
        let own = title_background.filter(|_| owner == ThemeOwner::TitleCue);
        let job = |over: Option<&Background>| Job {
            place: cue.place,
            theme: theme.theme,
            content: content(projected),
            over: over.cloned(),
            apart: own.is_some(),
        };
        jobs.push(job(None));
        if let Some(background) = own {
            jobs.push(job(Some(background)));
        }
    }
    jobs
}

/// What drawing one check showed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Drawn {
    Slide {
        fits: bool,
        missing: String,
        contrast: ContrastLevel,
    },
    CannotDraw,
}

/// Draws one Slide and judges it. It shapes text and reads pixels, so it runs
/// off the GPUI thread.
pub(super) fn draw(content: &TemplateContent, theme: &ResolvedTheme) -> Drawn {
    let Ok((frame, diagnostics)) = render_template(content, theme, TargetDensity::SCALE_100) else {
        return Drawn::CannotDraw;
    };
    let mut fits = true;
    let mut missing = String::new();
    for finding in diagnostics.findings {
        match finding {
            ThemeFinding::Overflow { .. } => fits = false,
            ThemeFinding::MissingCharacters { characters } => missing = characters,
            _ => {}
        }
    }
    let contrast = match contrast_finding(&frame) {
        Some(ThemeFinding::LowContrast { level, .. }) => level,
        _ => ContrastLevel::Good,
    };
    Drawn::Slide {
        fits,
        missing,
        contrast,
    }
}

/// The one picture behind a Theme's text.
struct OnePicture(Option<Arc<DecodedImage>>);

impl BackgroundSource for OnePicture {
    fn load(&self, _: ManagedAssetId) -> Result<Arc<DecodedImage>, DegradedCause> {
        self.0.clone().ok_or(DegradedCause::Missing)
    }
}

/// The Themes resolved while one plan is measured, each composed once.
#[derive(Default)]
pub(super) struct ThemeMemo(BTreeMap<(ThemeId, Option<String>), Arc<ResolvedTheme>>);

impl ThemeMemo {
    /// The Theme a job is drawn in, over its own background if it has one.
    pub(super) async fn resolve(
        &mut self,
        snapshot: &Snapshot,
        job: &Job,
        picture: Option<Arc<DecodedImage>>,
        cx: &mut AsyncApp,
    ) -> Option<Arc<ResolvedTheme>> {
        let drawn = snapshot.drawn_theme(job.theme);
        let key = (
            drawn.id(),
            job.over.as_ref().map(|over| format!("{over:?}")),
        );
        if let Some(theme) = self.0.get(&key) {
            return Some(theme.clone());
        }
        let theme = match &job.over {
            None => drawn.clone(),
            // Only the look is used, so the Theme's identity is a stand-in.
            Some(over) => Theme::new(
                ThemeId::from_entity(EntityId::from_random_bytes([7; 16])),
                "Title Cue",
                drawn.settings().with_background(over.clone()),
                drawn.revision(),
            )
            .ok()?,
        };
        let resolved = cx
            .background_spawn(
                async move { Arc::new(resolve_theme(&theme, &OnePicture(picture)).theme) },
            )
            .await;
        self.0.insert(key, resolved.clone());
        Some(resolved)
    }
}

/// The checks made, the oldest forgotten first.
#[derive(Clone, Default)]
pub(super) struct Kept {
    checks: BTreeMap<Key, Drawn>,
    order: VecDeque<Key>,
}

impl Kept {
    pub(super) fn get(&self, key: &Key) -> Option<&Drawn> {
        self.checks.get(key)
    }

    pub(super) fn insert(&mut self, key: Key, drawn: Drawn) {
        if self.checks.insert(key.clone(), drawn).is_none() {
            self.order.push_back(key);
        }
        while self.checks.len() > KEPT_LIMIT {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.checks.remove(&oldest);
        }
    }
}

/// What is known for one plan, as the domain asks for it.
struct PlanChecks<'a> {
    snapshot: &'a Snapshot,
    kept: &'a Kept,
    pictures: &'a Pictures,
    jobs: &'a [Job],
}

impl PlanChecks<'_> {
    fn drawn(&self, job: &Job) -> Option<&Drawn> {
        self.kept.get(&job.key(self.snapshot, self.pictures)?)
    }

    fn job(&self, place: CuePlace, over: bool) -> Option<&Job> {
        self.jobs
            .iter()
            .find(|job| job.place == place && job.over.is_some() == over)
    }
}

/// How bad a contrast is.
fn rank(level: ContrastLevel) -> u8 {
    match level {
        ContrastLevel::Good => 0,
        ContrastLevel::Warning => 1,
        ContrastLevel::TooLow => 2,
    }
}

impl ReadinessChecks for PlanChecks<'_> {
    fn slide(&self, cue: &PlanCue, _: ThemeId) -> Option<SlideCheck> {
        Some(match self.drawn(self.job(cue.place, false)?)? {
            Drawn::Slide { fits, missing, .. } => SlideCheck::Drawn {
                fits: *fits,
                missing_characters: !missing.is_empty(),
            },
            Drawn::CannotDraw => SlideCheck::CannotDraw,
        })
    }

    fn picture(&self, image: ManagedAssetId) -> Option<PictureCheck> {
        self.pictures.get(&image).copied()
    }

    fn theme(&self, theme: ThemeId) -> Option<ThemeCheck> {
        let background = self.snapshot.drawn_theme(theme).settings().background();
        let picture = match asset_of(background) {
            Some(asset) => *self.pictures.get(&asset)?,
            None => PictureCheck::Usable,
        };
        let mut contrast = ContrastLevel::Good;
        for job in self.jobs {
            let unusable = job.content.image.is_some_and(|image| {
                matches!(self.pictures.get(&image), Some(PictureCheck::Unusable(_)))
            });
            if job.theme != theme || job.apart || unusable {
                continue;
            }
            if let Drawn::Slide { contrast: own, .. } = self.drawn(job)?
                && rank(*own) > rank(contrast)
            {
                contrast = *own;
            }
        }
        Some(ThemeCheck { picture, contrast })
    }

    fn title_contrast(&self, title: &PlanCue, _: ThemeId, _: &Background) -> Option<ContrastLevel> {
        match self.drawn(self.job(title.place, true)?)? {
            Drawn::Slide { contrast, .. } => Some(*contrast),
            // The Cue's own check says it cannot be drawn.
            Drawn::CannotDraw => Some(ContrastLevel::Good),
        }
    }
}

/// What is known of one plan; `None` for a plan there is not.
pub(super) fn answer(
    snapshot: &Snapshot,
    plan: MassPlanId,
    kept: &Kept,
    pictures: &Pictures,
) -> Option<Answer> {
    if snapshot.damaged.contains(&plan) {
        return Some(Answer::Unreadable);
    }
    snapshot.plans.plan(plan).ok()?;
    let jobs = jobs(snapshot, plan);
    let checks = PlanChecks {
        snapshot,
        kept,
        pictures,
        jobs: &jobs,
    };
    let library = snapshot.library();
    let sources = ReadinessSources {
        library: &library,
        archived: &snapshot.archived,
        templates: &snapshot.templates,
        parish_default: snapshot.parish_default,
        themes: &snapshot.states,
        checks: &checks,
    };
    let Ok(readiness) = snapshot.plans.readiness(plan, &sources) else {
        return Some(Answer::Unreadable);
    };
    let missing = jobs
        .iter()
        .filter(|job| job.over.is_none())
        .filter_map(|job| match checks.drawn(job)? {
            Drawn::Slide { missing, .. } if !missing.is_empty() => {
                Some((job.place, missing.clone()))
            }
            _ => None,
        })
        .collect();
    Some(Answer::Known { readiness, missing })
}
