//! How ready a Mass plan is, and what to look at (Decisions 35, 94, 129 and
//! 319).
//!
//! Readiness is worked out when asked and never stored, so nothing can mark a
//! plan as done. The Cues say what cannot be shown and
//! [`Finding`](crate::mass_planning::Finding) says what else to look at; no rule of
//! either is repeated here. What only a renderer or the disk can know is handed
//! in, and stays unknown until it is.

mod checks;
mod findings;

pub use checks::{
    LibrarySource, PictureCheck, ReadinessChecks, ReadinessSources, SlideCheck, ThemeCheck,
};
pub use findings::{
    Readiness, ReadinessCause, ReadinessCounts, ReadinessFinding, ReadinessGroup, ReadinessOwner,
    ReadinessState, ThemeProblem, Unchecked,
};

use crate::identity::{ManagedAssetId, MassItemId, MassPlanId, ThemeId};
use crate::mass_planning::cue_flattening::{
    CueOutput, CuePart, CuePlace, LibraryContent, Loaded, PlanCue, Projected, SlidePosition,
    UnavailableReason,
};
use crate::mass_planning::items::{ItemContent, PlanItem};
use crate::mass_planning::plans::{Finding, Gap, MassPlanError, MassPlans, TitleAppearance};
use crate::mass_planning::templates::{Outcome, Requirement};
use crate::mass_planning::theme_resolution::{ShownTheme, ThemeOwner, ThemeSource, ThemeState};
use crate::reusable_content::{PresentationFinding, ResponseFinding};
use crate::song_library::ArrangementLyrics;
use crate::themes::{Background, ContrastLevel, DegradedCause, ordo_black};

impl MassPlans {
    /// How ready one plan is, from what is known now.
    ///
    /// An item that is left out gives nothing, except that its rule now says
    /// otherwise. An optional item nobody wrote anything for gives nothing.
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
        let cues = self.cues(id, sources.library)?;
        let state = |theme| {
            let listed = sources.themes.get(&theme);
            listed.copied().unwrap_or(ThemeState::Missing)
        };
        let mut outline = Vec::new();
        let mut empty = true;
        for (owner, shown) in plan.shown_themes(sources.parish_default, state) {
            let own: Vec<&PlanCue> = cues
                .iter()
                .filter(|cue| match cue.place {
                    CuePlace::CelebrationTitle => owner == ThemeOwner::TitleCue,
                    CuePlace::Item { item, .. } => owner == ThemeOwner::Item(item),
                })
                .collect();
            match owner {
                ThemeOwner::TitleCue => {
                    for cue in own {
                        found.title(cue, &plan.title_cue().appearance, shown);
                    }
                }
                ThemeOwner::Item(id) => {
                    empty &= own.is_empty();
                    outline.push(id);
                    if let Some(item) = plan.sections().item(id) {
                        found.item(item, shown, &known, &own, sources);
                    }
                }
            }
        }
        if empty {
            found.add_plan(None, ReadinessCause::EmptyPlan);
            let context = self.celebration(plan.celebration())?.context();
            let ranking = sources.templates.rank(plan.language(), context);
            if plan.template().is_none() && ranking.preselected.is_none() {
                found.add_plan(None, ReadinessCause::NoTemplate);
            }
        }
        Ok(found.finish(&outline))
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
    checks: &'a dyn ReadinessChecks,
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
        match self.checks.picture(image) {
            Some(PictureCheck::Usable) => None,
            Some(PictureCheck::Unusable(cause)) => Some(cause),
            None => {
                self.not_checked(Unchecked::Picture(image));
                None
            }
        }
    }

    /// What drawing a Cue found wrong, as far as that is known.
    fn drawn(&mut self, cue: &PlanCue, theme: ThemeId) -> Vec<ReadinessCause> {
        match self.checks.slide(cue, theme) {
            Some(SlideCheck::Drawn {
                fits,
                missing_characters,
            }) => {
                let large = (!fits).then_some(ReadinessCause::DoesNotFit);
                let missing = missing_characters.then_some(ReadinessCause::MissingCharacters);
                large.into_iter().chain(missing).collect()
            }
            Some(SlideCheck::CannotDraw) => vec![ReadinessCause::CannotDraw],
            None => {
                self.not_checked(Unchecked::Slide(cue.place));
                Vec::new()
            }
        }
    }

    fn title(&mut self, cue: &PlanCue, appearance: &TitleAppearance, shown: ShownTheme) {
        for cause in self.drawn(cue, shown.theme) {
            self.add_plan(Some(cue.place), cause);
        }
        let own_background = match appearance {
            TitleAppearance::Background(background) => Some(background),
            TitleAppearance::Inherit | TitleAppearance::Theme(_) => None,
        };
        if let Some(background) = own_background {
            if let Background::Image { asset, .. } = background
                && let Some(cause) = self.unusable(*asset)
            {
                self.add_plan(Some(cue.place), ReadinessCause::TitlePicture(cause));
            }
            match self.checks.title_contrast(cue, shown.theme, background) {
                Some(ContrastLevel::Good) => {}
                Some(level) => {
                    self.add_plan(Some(cue.place), ReadinessCause::TitleContrast(level));
                }
                None => self.not_checked(Unchecked::TitleContrast),
            }
        }
        self.theme(ReadinessOwner::Plan, None, shown, own_background.is_none());
    }

    fn item(
        &mut self,
        item: &PlanItem,
        shown: ShownTheme,
        known: &[Finding],
        cues: &[&PlanCue],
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
        let hidden_words = optional && nobody_filled && has_words_around(item.content());
        let idle = item.inclusion().effective() == Outcome::Omitted
            || (optional && nobody_filled && !hidden_words);
        let operators_choice = item.inclusion().operator().is_some();
        let explained = |gap: Gap| {
            let reason = UnavailableReason::Lacks(gap);
            cues.iter()
                .any(|cue| cue.output == CueOutput::Unavailable(reason))
        };
        for finding in known {
            match *finding {
                Finding::RuleChanged { item: id, now } if id == item.id() && !operators_choice => {
                    self.add(owner, at(CuePart::Whole), ReadinessCause::RuleChanged(now));
                }
                Finding::NeedsReview(id) if id == item.id() && !idle => {
                    self.add(owner, at(CuePart::Whole), ReadinessCause::NeedsReview);
                }
                // An item nobody filled lacks everything, which is said once.
                Finding::Incomplete { item: id, gap }
                    if id == item.id() && !idle && !nobody_filled && !explained(gap) =>
                {
                    self.add(owner, at(part_of(gap)), ReadinessCause::Unfinished(gap));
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
        if !idle && hidden_words {
            self.add(
                owner,
                at(CuePart::Whole),
                ReadinessCause::WrittenButNotShown,
            );
        }
        for cue in cues {
            self.cue(item, cue, shown.theme, sources.library);
        }
        let projects = |cue: &&&PlanCue| matches!(cue.output, CueOutput::Project(_));
        if let Some(cue) = cues.iter().find(projects) {
            self.theme(owner, Some(cue.place), shown, true);
        }
    }

    fn cue(&mut self, item: &PlanItem, cue: &PlanCue, theme: ThemeId, library: &LibraryContent) {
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
        for cause in self.drawn(cue, theme) {
            self.add_cue(cue, cause, content_part(item, cue.place, shown, library));
        }
    }

    /// One finding for each problem of a Theme, however many items show it.
    /// `own` is what shows it here, at `place`.
    fn theme(
        &mut self,
        own: ReadinessOwner,
        place: Option<CuePlace>,
        shown: ShownTheme,
        on_its_background: bool,
    ) {
        // What is inherited is changed for the plan as a whole.
        let (owner, place) = match shown.source {
            ThemeSource::Override => (own, place),
            ThemeSource::MassTheme | ThemeSource::ParishDefault => (ReadinessOwner::Plan, None),
        };
        for problem in self.theme_problems(shown, on_its_background) {
            let theme = shown.theme;
            let cause = ReadinessCause::Theme { theme, problem };
            let same = |found: &&mut Found| found.finding.cause == cause;
            match self.found.iter_mut().find(same) {
                Some(found) => {
                    found.finding.count += 1;
                    if owner == ReadinessOwner::Plan {
                        found.finding.owner = owner;
                        found.finding.place = None;
                    }
                }
                None => self.add(owner, place, cause),
            }
        }
    }

    fn theme_problems(&mut self, shown: ShownTheme, on_its_background: bool) -> Vec<ThemeProblem> {
        let mut problems = Vec::new();
        match shown.state {
            ThemeState::Missing => return vec![ThemeProblem::Missing],
            ThemeState::Unreadable => return vec![ThemeProblem::Unreadable],
            ThemeState::Archived => problems.push(ThemeProblem::Archived),
            ThemeState::Available => {}
        }
        // The built-in Theme has no picture and cannot be changed.
        if !on_its_background || shown.theme == ordo_black().id() {
            return problems;
        }
        let Some(check) = self.checks.theme(shown.theme) else {
            self.not_checked(Unchecked::Theme(shown.theme));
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
    fn finish(self, outline: &[MassItemId]) -> Readiness {
        let mut findings: Vec<ReadinessFinding> =
            self.found.into_iter().map(|found| found.finding).collect();
        // Stable, so the findings of one owner stay as they were found. The
        // plan has no position, which sorts first.
        findings.sort_by_key(|finding| {
            let position = match finding.owner {
                ReadinessOwner::Plan => None,
                ReadinessOwner::Item(id) => outline.iter().position(|item| *item == id),
            };
            (finding.cause.group(), position)
        });
        Readiness {
            findings,
            unchecked: self.unchecked,
        }
    }
}

/// Whether a Reading has an acclamation, or exchanges the operator wrote.
fn has_words_around(content: &ItemContent) -> bool {
    match content {
        ItemContent::Reading {
            own_exchanges,
            reading,
            ..
        } => reading.acclamation.is_some() || (*own_exchanges && !reading.exchanges.is_empty()),
        _ => false,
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
