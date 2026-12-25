//! Why a Celebration or Mass plan operation is refused.

use std::fmt;

use crate::identity::{
    CelebrationId, EntityId, MassItemId, MassPlanId, MassTemplateId, PsalmVerseId, SequenceCueId,
};
use crate::mass_planning::plans::links::LinkedEntry;
use crate::mass_planning::theme_resolution::ThemeOwner;
use crate::mass_sections::SectionError;
use crate::private_text::PrivateText;
use crate::reusable_content::ReusableContentError;
use crate::song_library::SongLibraryError;

/// A text that must not be blank when present.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlanField {
    /// The Presider.
    Presider,
    /// The location.
    Location,
    /// The private notes.
    Notes,
    /// The default Response header.
    ResponseHeader,
    /// The default Responsorial Psalm header.
    PsalmHeader,
    /// An item's own header.
    HeaderText,
    /// The title Cue's own title.
    CueTitle,
    /// An item's title.
    ItemTitle,
    /// The liturgical moment of a Song.
    Moment,
}

impl fmt::Display for PlanField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Presider => "Presider",
            Self::Location => "location",
            Self::Notes => "notes",
            Self::ResponseHeader => "Response header",
            Self::PsalmHeader => "Psalm header",
            Self::HeaderText => "item header",
            Self::CueTitle => "title Cue title",
            Self::ItemTitle => "item title",
            Self::Moment => "liturgical moment",
        })
    }
}

/// Why a schedule does not fit its Celebration's date.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScheduleError {
    /// The preceding day without Anticipated confirmed.
    PrecedingDayUnconfirmed,
    /// Anticipated on the Celebration's own date.
    AnticipatedOnTheDay,
    /// Neither the Celebration's date nor the preceding day.
    OtherDay,
}

impl fmt::Display for ScheduleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::PrecedingDayUnconfirmed => "the evening before must be confirmed as Anticipated",
            Self::AnticipatedOnTheDay => "a Mass on the Celebration's date is not Anticipated",
            Self::OtherDay => "a Mass is on the Celebration's date or the day before",
        })
    }
}

/// Why a Celebration or Mass plan operation was refused.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MassPlanError {
    /// No Celebration has this identity.
    UnknownCelebration(CelebrationId),
    /// A Celebration already has this identity.
    DuplicateCelebration(CelebrationId),
    /// No plan has this identity.
    UnknownPlan(MassPlanId),
    /// A plan already has this identity.
    DuplicatePlan(MassPlanId),
    /// It is archived and read-only until restored.
    Archived(PlanRecord),
    /// It is archived already.
    AlreadyArchived(PlanRecord),
    /// It is not archived, so it cannot be restored or deleted.
    NotArchived(PlanRecord),
    /// A Celebration is deleted only once it has no plan.
    CelebrationHasPlans(CelebrationId),
    /// The Celebration title is blank.
    BlankTitle,
    /// An applicability tag is blank.
    BlankTag,
    /// Two tags differ only in case or spacing.
    DuplicateTag,
    /// A text is present but blank.
    BlankField(PlanField),
    /// The language is not in Ordo's list. Carries the value as given.
    UnlistedLanguage(String),
    /// The schedule does not fit the Celebration's date.
    Schedule(ScheduleError),
    /// An edit names the current revision.
    RevisionUnchanged,
    /// The template is archived.
    ArchivedTemplate(MassTemplateId),
    /// A derivation needs a template in another language.
    SameLanguageTemplate,
    /// Reuse needs a different Celebration.
    SameCelebration,
    /// Reuse names no plan.
    NothingToReuse,
    /// A plan to reuse has changed since the operator was shown it.
    StaleSource(MassPlanId),
    /// The new schedule of a plan to reuse does not fit the Celebration.
    ReuseSchedule {
        /// The plan to copy.
        source: MassPlanId,
        /// Why it does not fit.
        cause: ScheduleError,
    },
    /// The source plan, or what rules know of its Celebration, changed after
    /// the derivation was made.
    StaleDerivation,
    /// No item of the plan has this identity.
    UnknownItem(MassItemId),
    /// A section or item change was refused.
    Section(SectionError),
    /// A copy was offered an identity already in use.
    DuplicateIdentity(EntityId),
    /// Only responses, prayers and the Responsorial Psalm choose a header.
    HeaderNotAllowed(MassItemId),
    /// It has no Theme of its own to remove.
    NoThemeOverride(ThemeOwner),
    /// The title Cue's own background must be an image.
    TitleBackgroundNotImage,
    /// The item has no review mark.
    NotMarked(MassItemId),
    /// No Reading of the plan has a review mark.
    NoMarkedReading,
    /// A section edit changed an item's review mark.
    ReviewMarkChanged(MassItemId),
    /// A section edit changed what kind of item it is.
    KindChanged(MassItemId),
    /// A section edit changed the title or content of an item that stays.
    ContentChanged(MassItemId),
    /// This kind of item cannot have its requirement.
    RequirementNotAllowed(MassItemId),
    /// The item's requirement cannot give that automatic result.
    ImpossibleResult(MassItemId),
    /// The Readings needing review are not the ones the operator was shown.
    StaleReviewList,
    /// No rule gives a result different from the one the plan holds.
    NoNewResult,
    /// An item links an entry the caller does not know.
    UnknownEntry {
        /// The entry.
        entry: LinkedEntry,
        /// The title of the item that links it.
        item: PrivateText,
    },
    /// An item follows an entry the plan has no binding for.
    MissingBinding(LinkedEntry),
    /// A binding no item follows.
    UnusedBinding(LinkedEntry),
    /// No item of the plan follows the entry.
    NotBound(LinkedEntry),
    /// The binding is already at that revision.
    LinkUpToDate(LinkedEntry),
    /// The item links no Library entry.
    NoLibraryEntry(MassItemId),
    /// The item already has its own copy, or content for this Mass only.
    ChangedForThisMass(MassItemId),
    /// The item has no copy of its own.
    NotChanged(MassItemId),
    /// The content given is not that of the revision the item shows.
    StaleContent(MassItemId),
    /// The content is not of the kind the item holds.
    ContentNotAllowed(MassItemId),
    /// The item has no Arrangement to copy.
    NoArrangement(MassItemId),
    /// Lyrics for one Mass break the rules of an Arrangement.
    SongLyrics(SongLibraryError),
    /// Two verses of a Psalm have this identity.
    DuplicateVerse(PsalmVerseId),
    /// Two Cues of a Custom sequence have this identity.
    DuplicateCue(SequenceCueId),
    /// The item links a Library entry or an Arrangement, so it has no content
    /// for this Mass only.
    LinksEntry(MassItemId),
    /// The entry's rules refuse the content.
    Content(ReusableContentError),
}

impl fmt::Display for MassPlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownCelebration(id) => write!(f, "no Celebration has identity {id}"),
            Self::DuplicateCelebration(id) => {
                write!(f, "a Celebration with identity {id} already exists")
            }
            Self::UnknownPlan(id) => write!(f, "no Mass plan has identity {id}"),
            Self::DuplicatePlan(id) => write!(f, "a Mass plan with identity {id} already exists"),
            Self::Archived(record) => write!(f, "{record} is archived and read-only"),
            Self::AlreadyArchived(record) => write!(f, "{record} is already archived"),
            Self::NotArchived(record) => write!(f, "{record} is not archived"),
            Self::CelebrationHasPlans(id) => write!(f, "Celebration {id} still has Mass plans"),
            Self::BlankTitle => f.write_str("the Celebration title is blank"),
            Self::BlankTag => f.write_str("a tag is blank"),
            Self::DuplicateTag => f.write_str("a tag is repeated"),
            Self::BlankField(field) => write!(f, "the {field} is blank"),
            Self::UnlistedLanguage(language) => {
                write!(f, "{language:?} is not in Ordo's list of languages")
            }
            Self::Schedule(cause) => cause.fmt(f),
            Self::RevisionUnchanged => f.write_str("the change needs a new revision"),
            Self::ArchivedTemplate(id) => write!(f, "template {id} is archived"),
            Self::SameLanguageTemplate => {
                f.write_str("the template is in the source plan's language")
            }
            Self::SameCelebration => f.write_str("reuse needs a different Celebration"),
            Self::NothingToReuse => f.write_str("no Mass plan was chosen to reuse"),
            Self::StaleSource(id) => write!(f, "Mass plan {id} changed; look at it again"),
            Self::ReuseSchedule { source, cause } => {
                write!(f, "Mass plan {source} cannot be reused then: {cause}")
            }
            Self::StaleDerivation => {
                f.write_str("the plan or Celebration changed after the summary")
            }
            Self::UnknownItem(id) => write!(f, "no item has identity {id}"),
            Self::Section(cause) => cause.fmt(f),
            Self::DuplicateIdentity(id) => write!(f, "identity {id} is already in use"),
            Self::HeaderNotAllowed(id) => write!(f, "item {id} has no header to change"),
            Self::NoThemeOverride(owner) => write!(f, "{owner} has no Theme of its own"),
            Self::TitleBackgroundNotImage => f.write_str("the title background must be an image"),
            Self::NotMarked(id) => write!(f, "item {id} does not need review"),
            Self::NoMarkedReading => f.write_str("no reading needs review"),
            Self::ReviewMarkChanged(id) => {
                write!(f, "item {id} keeps its review mark until it is reviewed")
            }
            Self::KindChanged(id) => write!(f, "item {id} cannot become another kind of item"),
            Self::ContentChanged(id) => {
                write!(f, "a section edit cannot change what item {id} holds")
            }
            Self::RequirementNotAllowed(id) => {
                write!(f, "item {id} cannot have that requirement")
            }
            Self::ImpossibleResult(id) => {
                write!(f, "item {id} cannot have that automatic result")
            }
            Self::StaleReviewList => {
                f.write_str("the readings needing review changed; look at them again")
            }
            Self::NoNewResult => f.write_str("there is no new rule result to accept"),
            Self::UnknownEntry { .. } => {
                f.write_str("the Library entry of an item cannot be found")
            }
            Self::MissingBinding(_) => f.write_str("a linked entry has no bound revision"),
            Self::UnusedBinding(_) => f.write_str("a bound entry is not linked by any item"),
            Self::NotBound(_) => f.write_str("no item follows that Library entry"),
            Self::LinkUpToDate(_) => f.write_str("the plan already uses that revision"),
            Self::NoLibraryEntry(id) => write!(f, "item {id} links no Library entry"),
            Self::ChangedForThisMass(id) => {
                write!(f, "item {id} is already changed for this Mass")
            }
            Self::NotChanged(id) => write!(f, "item {id} is not changed for this Mass"),
            Self::StaleContent(id) => {
                write!(f, "item {id} now shows another revision; look at it again")
            }
            Self::ContentNotAllowed(id) => write!(f, "item {id} cannot hold that content"),
            Self::NoArrangement(id) => write!(f, "item {id} has no Song to change"),
            Self::SongLyrics(cause) => cause.fmt(f),
            Self::DuplicateVerse(id) => write!(f, "verse identity {id} is used twice"),
            Self::DuplicateCue(id) => write!(f, "Cue identity {id} is used twice"),
            Self::LinksEntry(id) => write!(f, "item {id} is linked to the Library"),
            Self::Content(cause) => cause.fmt(f),
        }
    }
}

impl std::error::Error for MassPlanError {}

/// One Celebration or Mass plan.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlanRecord {
    /// A Celebration.
    Celebration(CelebrationId),
    /// A Mass plan.
    Plan(MassPlanId),
}

impl fmt::Display for PlanRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Celebration(id) => write!(f, "Celebration {id}"),
            Self::Plan(id) => write!(f, "Mass plan {id}"),
        }
    }
}

/// A stored Celebration or Mass plan that breaks a rule.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlanHydrationError {
    /// The record at fault.
    pub record: PlanRecord,
    /// The rule it breaks.
    pub cause: MassPlanError,
}

impl fmt::Display for PlanHydrationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let cause = &self.cause;
        match self.record {
            PlanRecord::Celebration(id) => {
                write!(f, "stored Celebration {id} is invalid: {cause}")
            }
            PlanRecord::Plan(id) => write!(f, "stored Mass plan {id} is invalid: {cause}"),
        }
    }
}

impl std::error::Error for PlanHydrationError {}
