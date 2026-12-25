//! How ready a Mass plan is, and what to look at (Decisions 35, 94, 129 and
//! 319).
//!
//! Readiness is worked out when asked and never stored, so nothing can mark a
//! plan as done. The Cues say what cannot be shown and
//! [`Finding`](crate::mass_planning::Finding) says what else to look at; no rule of
//! either is repeated here. What only a renderer or the disk can know is handed
//! in, and stays unknown until it is.

use std::collections::{BTreeMap, BTreeSet};

use crate::identity::{ArrangementId, ManagedAssetId, MassItemId, MassPlanId, ThemeId};
use crate::mass_planning::cue_flattening::{
    CueOutput, CuePart, CuePlace, LibraryContent, Loaded, PlanCue, Projected, SlidePosition,
    UnavailableReason,
};
use crate::mass_planning::interface::MassTemplates;
use crate::mass_planning::items::{ItemContent, PlanItem};
use crate::mass_planning::plans::{
    Finding, Gap, LinkedEntry, MassPlan, MassPlanError, MassPlans, ScheduleError, TitleAppearance,
};
use crate::mass_planning::templates::{Evaluation, Outcome, Requirement};
use crate::mass_planning::theme_resolution::{ThemeOwner, ThemeSource, ThemeState};
use crate::reusable_content::{PresentationFinding, ResponseFinding};
use crate::song_library::ArrangementLyrics;
use crate::themes::{Background, ContrastLevel, DegradedCause, ordo_black};

/// What drawing one Cue showed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SlideCheck {
    /// Everything fits, every piece of a divided text included.
    Fits,
    /// It is shown, but something does not fit.
    DoesNotFit,
    /// No Slide can be made of it.
    CannotDraw,
}

/// What reading one picture showed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PictureCheck {
    /// It can be drawn.
    Usable,
    /// It cannot.
    Unusable(DegradedCause),
}

/// What looking at one Theme showed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ThemeCheck {
    /// Its background picture. A Theme without one is usable.
    pub picture: PictureCheck,
    /// How its text reads on its background.
    pub contrast: ContrastLevel,
}

/// What was checked so far. What is not listed is unknown, which is never the
/// same as good.
///
/// The caller removes a check when what it was made from changes.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ReadinessChecks {
    /// By the place [`MassPlans::cues`] gives, where the piece is 0. One check
    /// covers every piece the text is divided into.
    pub slides: BTreeMap<CuePlace, SlideCheck>,
    /// Pictures of image Slides and of the title Cue.
    pub pictures: BTreeMap<ManagedAssetId, PictureCheck>,
    /// Themes the plan shows.
    pub themes: BTreeMap<ThemeId, ThemeCheck>,
}

/// A Library source a Mass item names.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum LibrarySource {
    /// An Arrangement.
    Arrangement(ArrangementId),
    /// A response, prayer or General Presentation.
    Entry(LinkedEntry),
}

/// What the Parish has besides its plans.
#[derive(Clone, Copy, Debug)]
pub struct ReadinessSources<'a> {
    /// The Library content the plan uses.
    pub library: &'a LibraryContent<'a>,
    /// What is archived. An Arrangement counts as archived with its Song.
    pub archived: &'a BTreeSet<LibrarySource>,
    /// The Mass templates.
    pub templates: &'a MassTemplates,
    /// The Theme of a plan without a Mass Theme.
    pub parish_default: ThemeId,
    /// The Themes the Parish has. What is not listed is missing, except the
    /// built-in one.
    pub themes: &'a BTreeMap<ThemeId, ThemeState>,
    /// What was measured and read so far.
    pub checks: &'a ReadinessChecks,
}

/// The assessment of a plan. It is never the operator's to set.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadinessState {
    /// Something that is meant to be shown cannot be.
    Incomplete,
    /// Everything can be shown, and something should be looked at.
    ReadyWithWarnings,
    /// Nothing needs attention.
    Ready,
}

/// How much a finding matters.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ReadinessGroup {
    /// Something that is meant to be shown cannot be.
    Incomplete,
    /// A warning. The plan can be presented as it is.
    Review,
}

/// Whose finding it is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadinessOwner {
    /// The plan as a whole, its title Cue included.
    Plan,
    /// One item.
    Item(MassItemId),
}

/// What is wrong with a Theme. All of these are warnings, because something
/// complete is drawn whatever happens (Decision 224).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ThemeProblem {
    /// It is archived. It is still shown.
    Archived,
    /// The Parish does not have it.
    Missing,
    /// It is stored but damaged.
    Unreadable,
    /// Its picture cannot be used, so its fallback color is shown.
    Picture(DegradedCause),
    /// Its text is hard to read on its background.
    LowContrast(ContrastLevel),
}

/// Why there is a finding.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadinessCause {
    /// No item gives a Cue.
    EmptyPlan,
    /// The content cannot be shown. An item nobody filled, a Song slot
    /// included, is [`UnavailableReason::NothingChosen`].
    Unavailable(UnavailableReason),
    /// No Slide can be made of the content.
    CannotDraw,
    /// The picture of an image Slide cannot be used.
    PictureUnusable {
        /// The picture.
        image: ManagedAssetId,
        /// Why.
        cause: DegradedCause,
    },
    /// The schedule does not fit the Celebration's date.
    ScheduleMismatch(ScheduleError),
    /// The plan was made without a template, and its language has none that
    /// fits the Celebration and no fallback.
    NoTemplate,
    /// A rule now gives this result, which is not the one the plan holds.
    RuleChanged(Evaluation),
    /// The item has a review mark.
    NeedsReview,
    /// Something is not written yet that the congregation would not see.
    Unwritten(Gap),
    /// The Library source is archived. It is still shown (Decision 150).
    ArchivedSource(LibrarySource),
    /// Something does not fit on its Slide.
    DoesNotFit,
    /// The title Cue's own picture cannot be used, so its fallback color is
    /// shown.
    TitlePicture(DegradedCause),
    /// Of a Theme the plan shows.
    Theme {
        /// The Theme.
        theme: ThemeId,
        /// What is wrong with it.
        problem: ThemeProblem,
    },
}

impl ReadinessCause {
    /// How much it matters.
    pub fn group(&self) -> ReadinessGroup {
        match self {
            Self::EmptyPlan
            | Self::Unavailable(_)
            | Self::CannotDraw
            | Self::PictureUnusable { .. } => ReadinessGroup::Incomplete,
            Self::ScheduleMismatch(_)
            | Self::NoTemplate
            | Self::RuleChanged(_)
            | Self::NeedsReview
            | Self::Unwritten(_)
            | Self::ArchivedSource(_)
            | Self::DoesNotFit
            | Self::TitlePicture(_)
            | Self::Theme { .. } => ReadinessGroup::Review,
        }
    }
}

/// One thing to look at.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReadinessFinding {
    /// Whose it is.
    pub owner: ReadinessOwner,
    /// Where to look first. `None` is the plan as a whole. An item that gives no
    /// Cue there still has the place.
    pub place: Option<CuePlace>,
    /// Why.
    pub cause: ReadinessCause,
    /// How often it occurs: the parts of the item it affects, or for a Theme
    /// the items that show it, the title Cue among them. At least 1.
    pub count: usize,
}

/// Something that has to be checked before the plan can be called ready.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Unchecked {
    /// Whether the Cue at this place can be drawn and fits.
    Slide(CuePlace),
    /// Whether this picture can be used.
    Picture(ManagedAssetId),
    /// The picture and contrast of this Theme.
    Theme(ThemeId),
}

/// How many findings a plan has in each group.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ReadinessCounts {
    /// Incomplete presentation.
    pub incomplete: usize,
    /// Review recommended.
    pub review: usize,
}

/// What is known of a plan's readiness.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Readiness {
    /// Incomplete ones first; in each group those of the plan, then those of
    /// the items in outline order.
    pub findings: Vec<ReadinessFinding>,
    /// What is still unknown, each once.
    pub unchecked: Vec<Unchecked>,
}

impl Readiness {
    /// The assessment, or `None` while something unknown could still make the
    /// plan incomplete or give a warning. A plan known to be incomplete is so
    /// whatever else is found.
    pub fn state(&self) -> Option<ReadinessState> {
        let counts = self.counts();
        if counts.incomplete > 0 {
            Some(ReadinessState::Incomplete)
        } else if !self.unchecked.is_empty() {
            None
        } else if counts.review > 0 {
            Some(ReadinessState::ReadyWithWarnings)
        } else {
            Some(ReadinessState::Ready)
        }
    }

    /// How many findings each group has so far.
    pub fn counts(&self) -> ReadinessCounts {
        let incomplete = self
            .findings
            .iter()
            .filter(|finding| finding.cause.group() == ReadinessGroup::Incomplete)
            .count();
        ReadinessCounts {
            incomplete,
            review: self.findings.len() - incomplete,
        }
    }
}

impl MassPlans {
    /// How ready one plan is, from what is known now.
    ///
    /// An item that is left out gives nothing, except that its rule now says
    /// otherwise. An optional item nobody filled gives nothing.
    pub fn readiness(
        &self,
        id: MassPlanId,
        sources: &ReadinessSources,
    ) -> Result<Readiness, MassPlanError> {
        let plan = self.plan(id)?;
        let mut found = Collector {
            checks: sources.checks,
            found: Vec::new(),
            unchecked: Vec::new(),
        };
        let known = self.findings(id)?;
        for finding in &known {
            if let Finding::ScheduleMismatch(cause) = finding {
                found.add_plan(None, ReadinessCause::ScheduleMismatch(*cause));
            }
        }
        if plan.template().is_none() {
            let context = self.celebration(plan.celebration())?.context();
            let ranking = sources.templates.rank(plan.language(), context);
            if ranking.preselected.is_none() {
                found.add_plan(None, ReadinessCause::NoTemplate);
            }
        }
        if plan.title_cue().enabled {
            found.title(&plan.title_cue().appearance);
        }

        let items: Vec<&PlanItem> = plan
            .sections()
            .sections()
            .iter()
            .flat_map(|section| section.items())
            .collect();
        let mut projected = BTreeMap::new();
        let mut empty = true;
        for item in &items {
            let cues = plan.item_cues(item.id(), sources.library)?;
            empty &= cues.is_empty();
            let shown = |cue: &&PlanCue| matches!(cue.output, CueOutput::Project(_));
            if let Some(cue) = cues.iter().find(shown) {
                projected.insert(item.id(), cue.place);
            }
            found.item(item, &known, &cues, sources);
        }
        if empty {
            found.add_plan(None, ReadinessCause::EmptyPlan);
        }
        found.themes(plan, &projected, sources);
        Ok(found.finish(&items))
    }
}

/// A finding while its other occurrences are still looked for.
struct Found {
    finding: ReadinessFinding,
    /// The part whose content is at fault, when the cause does not say.
    source: Option<CuePart>,
    /// The last part counted. The Cues of a part follow each other.
    last: Option<CuePart>,
}

struct Collector<'a> {
    checks: &'a ReadinessChecks,
    found: Vec<Found>,
    unchecked: Vec<Unchecked>,
}

impl Collector<'_> {
    fn add(&mut self, owner: ReadinessOwner, place: Option<CuePlace>, cause: ReadinessCause) {
        self.push(owner, place, cause, None, None);
    }

    fn add_plan(&mut self, place: Option<CuePlace>, cause: ReadinessCause) {
        self.add(ReadinessOwner::Plan, place, cause);
    }

    fn push(
        &mut self,
        owner: ReadinessOwner,
        place: Option<CuePlace>,
        cause: ReadinessCause,
        source: Option<CuePart>,
        last: Option<CuePart>,
    ) {
        self.found.push(Found {
            finding: ReadinessFinding {
                owner,
                place,
                cause,
                count: 1,
            },
            source,
            last,
        });
    }

    /// Something wrong with one Cue of an item, counted once for each part.
    fn add_cue(&mut self, cue: &PlanCue, cause: ReadinessCause, source: Option<CuePart>) {
        let CuePlace::Item { item, part, .. } = cue.place else {
            return self.add_plan(Some(cue.place), cause);
        };
        let owner = ReadinessOwner::Item(item);
        let same = |found: &&mut Found| {
            found.finding.owner == owner && found.finding.cause == cause && found.source == source
        };
        if let Some(found) = self.found.iter_mut().find(same) {
            found.finding.count += usize::from(found.last != Some(part));
            found.last = Some(part);
            return;
        }
        self.push(owner, Some(cue.place), cause, source, Some(part));
    }

    fn not_checked(&mut self, what: Unchecked) {
        if !self.unchecked.contains(&what) {
            self.unchecked.push(what);
        }
    }

    /// Why a picture cannot be used, if that is known.
    fn unusable(&mut self, image: ManagedAssetId) -> Option<DegradedCause> {
        match self.checks.pictures.get(&image) {
            Some(PictureCheck::Usable) => None,
            Some(PictureCheck::Unusable(cause)) => Some(*cause),
            None => {
                self.not_checked(Unchecked::Picture(image));
                None
            }
        }
    }

    /// What drawing the Cue at a place found wrong, if that is known.
    fn drawn(&mut self, place: CuePlace) -> Option<ReadinessCause> {
        match self.checks.slides.get(&place) {
            Some(SlideCheck::Fits) => None,
            Some(SlideCheck::DoesNotFit) => Some(ReadinessCause::DoesNotFit),
            Some(SlideCheck::CannotDraw) => Some(ReadinessCause::CannotDraw),
            None => {
                self.not_checked(Unchecked::Slide(place));
                None
            }
        }
    }

    fn title(&mut self, appearance: &TitleAppearance) {
        let place = CuePlace::CelebrationTitle;
        if let Some(cause) = self.drawn(place) {
            self.add_plan(Some(place), cause);
        }
        if let TitleAppearance::Background(Background::Image { asset, .. }) = appearance
            && let Some(cause) = self.unusable(*asset)
        {
            self.add_plan(Some(place), ReadinessCause::TitlePicture(cause));
        }
    }

    fn item(
        &mut self,
        item: &PlanItem,
        known: &[Finding],
        cues: &[PlanCue],
        sources: &ReadinessSources,
    ) {
        let owner = ReadinessOwner::Item(item.id());
        let at = |part| {
            Some(CuePlace::Item {
                item: item.id(),
                part,
                slide: SlidePosition::default(),
            })
        };
        let nobody_filled = item.content().is_empty();
        let optional = *item.requirement() == Requirement::Optional;
        let idle = item.inclusion().effective() == Outcome::Omitted || (optional && nobody_filled);
        let explained = |gap: Gap| {
            let reason = UnavailableReason::Lacks(gap);
            cues.iter()
                .any(|cue| cue.output == CueOutput::Unavailable(reason))
        };
        for finding in known {
            match *finding {
                Finding::RuleChanged { item: id, now } if id == item.id() => {
                    self.add(owner, at(CuePart::Whole), ReadinessCause::RuleChanged(now));
                }
                Finding::NeedsReview(id) if id == item.id() && !idle => {
                    self.add(owner, at(CuePart::Whole), ReadinessCause::NeedsReview);
                }
                // An item nobody filled lacks everything, which its Cue says.
                Finding::Incomplete { item: id, gap }
                    if id == item.id() && !idle && !nobody_filled && !explained(gap) =>
                {
                    self.add(owner, at(part_of(gap)), ReadinessCause::Unwritten(gap));
                }
                // The Cues of an empty or unresolved item say so themselves.
                _ => {}
            }
        }
        if !idle
            && let Some(source) = source_of(item)
            && sources.archived.contains(&source)
        {
            let cause = ReadinessCause::ArchivedSource(source);
            self.add(owner, at(CuePart::Whole), cause);
        }
        for cue in cues {
            self.cue(item, cue, sources.library);
        }
    }

    fn cue(&mut self, item: &PlanItem, cue: &PlanCue, library: &LibraryContent) {
        let shown = match &cue.output {
            CueOutput::Unavailable(reason) => {
                return self.add_cue(cue, ReadinessCause::Unavailable(*reason), None);
            }
            CueOutput::Project(shown) => shown,
            _ => return,
        };
        if let Projected::GeneralImage { image, .. } = shown
            && let Some(cause) = self.unusable(*image)
        {
            let image = *image;
            return self.add_cue(cue, ReadinessCause::PictureUnusable { image, cause }, None);
        }
        if let Some(cause) = self.drawn(cue.place) {
            self.add_cue(cue, cause, content_part(item, cue.place, shown, library));
        }
    }

    /// One finding for each problem of a Theme, however many items show it. A
    /// Theme that only content without a Slide would take gives none.
    fn themes(
        &mut self,
        plan: &MassPlan,
        projected: &BTreeMap<MassItemId, CuePlace>,
        sources: &ReadinessSources,
    ) {
        let state = |theme| {
            let listed = sources.themes.get(&theme);
            listed.copied().unwrap_or(ThemeState::Missing)
        };
        for (owner, shown) in plan.shown_themes(sources.parish_default, state) {
            let (own, place) = match owner {
                ThemeOwner::TitleCue if plan.title_cue().enabled => {
                    (ReadinessOwner::Plan, CuePlace::CelebrationTitle)
                }
                ThemeOwner::TitleCue => continue,
                ThemeOwner::Item(id) => match projected.get(&id) {
                    Some(place) => (ReadinessOwner::Item(id), *place),
                    None => continue,
                },
            };
            let owner = match shown.source {
                ThemeSource::Override => own,
                ThemeSource::MassTheme | ThemeSource::ParishDefault => ReadinessOwner::Plan,
            };
            for problem in self.theme_problems(shown.theme, shown.state) {
                let theme = shown.theme;
                let cause = ReadinessCause::Theme { theme, problem };
                let same = |found: &&mut Found| found.finding.cause == cause;
                match self.found.iter_mut().find(same) {
                    Some(found) => {
                        found.finding.count += 1;
                        // What is inherited is changed for the plan as a whole.
                        if owner == ReadinessOwner::Plan {
                            found.finding.owner = owner;
                        }
                    }
                    None => self.add(owner, Some(place), cause),
                }
            }
        }
    }

    fn theme_problems(&mut self, theme: ThemeId, state: ThemeState) -> Vec<ThemeProblem> {
        let mut problems = Vec::new();
        match state {
            ThemeState::Missing => return vec![ThemeProblem::Missing],
            ThemeState::Unreadable => return vec![ThemeProblem::Unreadable],
            ThemeState::Archived => problems.push(ThemeProblem::Archived),
            ThemeState::Available => {}
        }
        // The built-in Theme has no picture and cannot be changed.
        if theme == ordo_black().id() {
            return problems;
        }
        let Some(check) = self.checks.themes.get(&theme) else {
            self.not_checked(Unchecked::Theme(theme));
            return problems;
        };
        if let PictureCheck::Unusable(cause) = check.picture {
            problems.push(ThemeProblem::Picture(cause));
        }
        if check.contrast != ContrastLevel::Good {
            problems.push(ThemeProblem::LowContrast(check.contrast));
        }
        problems
    }

    /// The findings in the order they are listed.
    fn finish(self, items: &[&PlanItem]) -> Readiness {
        let mut findings: Vec<ReadinessFinding> =
            self.found.into_iter().map(|found| found.finding).collect();
        // Stable, so the findings of one owner stay as they were found. The
        // plan has no position, which sorts first.
        findings.sort_by_key(|finding| {
            let position = match finding.owner {
                ReadinessOwner::Plan => None,
                ReadinessOwner::Item(id) => items.iter().position(|item| item.id() == id),
            };
            (finding.cause.group(), position)
        });
        Readiness {
            findings,
            unchecked: self.unchecked,
        }
    }
}

fn source_of(item: &PlanItem) -> Option<LibrarySource> {
    let arrangement = item.arrangement().map(LibrarySource::Arrangement);
    arrangement.or_else(|| item.linked_entry().map(LibrarySource::Entry))
}

/// The part of an item where a gap is filled.
fn part_of(gap: Gap) -> CuePart {
    match gap {
        Gap::NoPassage => CuePart::Passage,
        Gap::BlankVerse { verse, .. } => CuePart::Verse(verse),
        Gap::BlankCue { cue, .. } => CuePart::SequenceCue(cue),
        Gap::Response(ResponseFinding::BlankResponse(exchange)) => CuePart::Response(exchange),
        Gap::Presentation(
            PresentationFinding::BlankBody(slide) | PresentationFinding::NoImage(slide),
        ) => CuePart::Slide(slide),
        Gap::NoTitle
        | Gap::EmptySequence
        | Gap::NoLyrics(_)
        | Gap::NoRefrain
        | Gap::NoVerses
        | Gap::Response(ResponseFinding::NoExchange)
        | Gap::Presentation(PresentationFinding::NoSlide) => CuePart::Whole,
    }
}

/// The first part of the item that shows the same authored text, so that a
/// refrain or a section used again is one finding (Decision 129).
fn content_part(
    item: &PlanItem,
    place: CuePlace,
    shown: &Projected,
    library: &LibraryContent,
) -> Option<CuePart> {
    let CuePlace::Item { part, .. } = place else {
        return None;
    };
    Some(match (part, shown) {
        (_, Projected::ReadingIdentification { .. }) => CuePart::ReadingIdentification,
        (CuePart::RefrainAfter(_), _) => CuePart::OpeningRefrain,
        (CuePart::Occurrence(id), _) => {
            let first = lyrics_of(item, library).and_then(|lyrics| {
                let sung = &lyrics.sequence;
                let section = sung.iter().find(|placed| placed.id == id)?.section;
                sung.iter().find(|placed| placed.section == section)
            });
            first.map_or(part, |placed| CuePart::Occurrence(placed.id))
        }
        _ => part,
    })
}

/// The lyrics a Song item presents.
fn lyrics_of<'a>(
    item: &'a PlanItem,
    library: &LibraryContent<'a>,
) -> Option<&'a ArrangementLyrics> {
    let ItemContent::Song(content) = item.content() else {
        return None;
    };
    content
        .lyrics()
        .or_else(|| match library.arrangements.get(&item.arrangement()?)? {
            Loaded::Found(song) => Some(song.lyrics),
            Loaded::Unreadable => None,
        })
}
