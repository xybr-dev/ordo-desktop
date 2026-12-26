//! The review of a Liturgy import: which Masses a document goes to, and what
//! each of its entries does in each of them (Decision 289).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::civil::CivilDate;
use crate::identity::{CelebrationId, MassItemId, MassPlanId, MassSectionId, RevisionId};
use crate::mass_planning::{ItemContent, MassPlan, MassPlans, Outcome as Participation};
use crate::song_library::Language;

use super::matching::{File, match_plan};
use super::words::{ItemWords, Part};
use super::{EntryPlace, LiturgyDocument};

/// What the operator has chosen so far for one document. It is the only state
/// of a review; the rest is worked out again each time.
///
/// Answers to decisions apply only in the choices a review gave back, since
/// those know the document that was shown.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct LiturgyChoices {
    /// The document the choices were made on.
    document: Option<Arc<LiturgyDocument>>,
    /// The Celebration, and its date once a review has shown it.
    celebration: Option<(CelebrationId, Option<CivilDate>)>,
    language: Option<Language>,
    plans: BTreeMap<MassPlanId, bool>,
    decisions: BTreeMap<DecisionKey, Decision>,
}

pub(super) type DecisionKey = (MassPlanId, EntryPlace, Question);

impl LiturgyChoices {
    /// Takes this Celebration, or the proposed one again.
    pub fn choose_celebration(&mut self, celebration: Option<CelebrationId>) {
        self.celebration = celebration.map(|id| (id, None));
    }

    /// Says which language the entries are in that name none Ordo knows.
    pub fn choose_language(&mut self, language: Option<Language>) {
        self.language = language;
    }

    /// Copies into a plan, or leaves it out.
    pub fn choose_plan(&mut self, plan: MassPlanId, chosen: bool) {
        self.plans.insert(plan, chosen);
    }

    /// Answers a decision as the review shows it. An answer that is not one of
    /// its possible ones is dropped by the next review.
    pub fn answer(
        &mut self,
        plan: MassPlanId,
        entry: EntryPlace,
        decision: &Decision,
        answer: Answer,
    ) {
        let answered = Decision {
            answer: Some(answer),
            ..decision.clone()
        };
        self.decisions
            .insert((plan, entry, decision.question), answered);
    }

    /// Opens a decision again.
    pub fn withdraw(&mut self, plan: MassPlanId, entry: EntryPlace, question: Question) {
        self.decisions.remove(&(plan, entry, question));
    }
}

/// A choice that no longer applies.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DroppedChoice {
    /// The Celebration is gone, archived or on another date than when it was
    /// chosen.
    Celebration(CelebrationId),
    /// No entry lacks a language, or the file has other contents now.
    Language(Language),
    /// The plan is not offered any more.
    Plan(MassPlanId),
    /// The decision is not asked any more, or was about other words of the plan
    /// or the file.
    Decision {
        /// The plan.
        plan: MassPlanId,
        /// The entry.
        entry: EntryPlace,
        /// What was asked.
        question: Question,
    },
}

impl DroppedChoice {
    fn decision((plan, entry, question): DecisionKey) -> Self {
        Self::Decision {
            plan,
            entry,
            question,
        }
    }
}

/// The Celebration a document is reviewed for.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CelebrationMatch {
    /// The only one on the file's date.
    Proposed(CelebrationId),
    /// The operator's choice.
    Chosen {
        /// The Celebration.
        id: CelebrationId,
        /// Whether it is on another date than the file's, so that the readings
        /// may not suit it.
        other_date: bool,
    },
    /// The operator has to choose. These are on the file's date; there may be
    /// none.
    Ask(Vec<CelebrationId>),
}

impl CelebrationMatch {
    /// The Celebration, once there is one.
    pub fn id(&self) -> Option<CelebrationId> {
        match self {
            Self::Proposed(id) | Self::Chosen { id, .. } => Some(*id),
            Self::Ask(_) => None,
        }
    }
}

/// The one question about the entries whose language is not known.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LanguageQuestion {
    /// The entries, in order. They take part in no plan until it is answered.
    pub entries: Vec<EntryPlace>,
    /// The answer.
    pub answer: Option<Language>,
}

/// What one plan gets from the document.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlanReview {
    /// The plan.
    pub plan: MassPlanId,
    /// The revision that was looked at.
    pub revision: RevisionId,
    /// Whether its day is over.
    pub past: bool,
    /// Whether the document is copied into it.
    pub chosen: bool,
    /// The entries in its language, readings first. Empty unless chosen.
    pub entries: Vec<EntryReview>,
    /// Words that go although no entry stands for them: the template's exchanges
    /// when the file has its own, and in an item marked for review the title,
    /// reference, refrain and acclamation the file lacks.
    pub goes: Vec<(MassItemId, ItemWords)>,
    /// Words that stay beside those of the file, because it has none for them.
    /// The template's exchanges are not listed.
    pub stays: Vec<(MassItemId, ItemWords)>,
    /// The items the file has words for that are omitted from the Mass, or whose
    /// rule is undecided.
    pub not_in_mass: Vec<(MassItemId, Participation)>,
    pub(super) writes: Vec<Write>,
    /// The items whose review mark goes, because their passage is the file's.
    pub(super) reviewed: BTreeSet<MassItemId>,
    /// The section of the item to be added for each of these readings.
    pub(super) added: BTreeMap<EntryPlace, MassSectionId>,
    /// The places no entry has taken.
    pub(super) free: Vec<(MassItemId, Part)>,
}

impl PlanReview {
    /// The possible answers of one of its decisions.
    pub fn answers(&self, decision: &Decision) -> Vec<Answer> {
        let free = self.free.iter().copied();
        let taken = match decision.answer {
            Some(Answer::PutIn { item, part }) => Some((item, part)),
            _ => None,
        };
        let places = taken.into_iter().filter(|place| !self.free.contains(place));
        places
            .chain(free)
            .filter(|(_, part)| decision.parts.contains(part))
            .map(|(item, part)| Answer::PutIn { item, part })
            .chain(decision.others.iter().copied())
            .collect()
    }
}

/// An entry that goes nowhere, because no plan of the Celebration is in its
/// language, except an archived one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UnusedEntry {
    /// The entry.
    pub entry: EntryPlace,
    /// The display name of its language.
    pub language: &'static str,
}

/// What one entry does in one plan.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EntryReview {
    /// The entry.
    pub entry: EntryPlace,
    /// Where it goes, once that is known.
    pub place: Option<Slot>,
    /// What happens.
    pub outcome: Outcome,
    /// What was asked about it, answered or not.
    pub decisions: Vec<Decision>,
}

/// What an entry does to a plan.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome {
    /// It fills a place without words.
    New,
    /// It replaces exchanges that came with the template.
    ReplacesTemplate,
    /// It replaces words that Reuse marked for review.
    ReplacesReused,
    /// It replaces words written by hand, as the operator decided.
    ReplacesOwn,
    /// The plan has the same words.
    Unchanged,
    /// The operator keeps what is there.
    Kept,
    /// It is left out: by the operator, or with the reading it follows.
    LeftOut,
    /// One of its decisions is open.
    NeedsDecision,
    /// It depends on an open decision about this entry.
    WaitsFor(EntryPlace),
}

/// An item of a plan, or the one to be added for a reading.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Target {
    /// An item the plan has.
    Item(MassItemId),
    /// A new item for this reading.
    Added(EntryPlace),
}

/// One part of an item.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Slot {
    /// The item.
    pub target: Target,
    /// The part of it.
    pub part: Part,
}

/// What a decision is about. An entry is asked each at most once in a plan.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Question {
    /// Where the entry goes.
    Place,
    /// Whether to use an entry that has something no place takes.
    Entry,
    /// Whether to replace words written by hand.
    Replace,
}

/// Why the operator is asked.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reason {
    /// The role is none of the contract's.
    UnknownRole,
    /// Another reading in this language has the same role.
    RoleRepeated,
    /// The plan has no item for the reading.
    NoItem,
    /// Several items of the Mass have the role, and either none is empty or one
    /// has words of an earlier occasion. The same when all are left out.
    SeveralItems,
    /// The response does not say which reading it follows.
    FollowsNothing,
    /// The reading it follows is in another language.
    OtherLanguage,
    /// The item of the reading it follows has no such part.
    DoesNotFit,
    /// The reading has another refrain or acclamation.
    SecondOfItsKind,
    /// The plan keeps its own passage in place of the reading it follows, and
    /// has no words of its own here.
    ReadingKept,
    /// Ordo does not know who says the prompt. Using it takes the priest.
    UnknownPromptSpeaker,
    /// Ordo does not know who says the response. Using it takes all.
    UnknownSpeaker,
    /// It says who says a prompt but has none. Using it drops the speaker.
    PromptSpeakerWithoutPrompt,
    /// Its prompt has no place there and is dropped by using it.
    PromptWithoutPlace,
    /// The refrain of a Psalm has no speaker; using it drops that.
    SpeakerWithoutPlace,
    /// A Psalm has no title; using it drops that.
    TitleWithoutPlace,
    /// The words there were not marked by Reuse, so someone may have written
    /// them.
    ChangedByHand,
}

/// One thing to decide about an entry in a plan. Its possible answers are
/// [`PlanReview::answers`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Decision {
    /// What it is about.
    pub question: Question,
    /// Why it is asked.
    pub reasons: Vec<Reason>,
    /// The operator's answer.
    pub answer: Option<Answer>,
    /// The item whose words would be replaced, as it was shown. An answer does
    /// not outlive a change of it.
    pub(super) held: Option<(MassItemId, ItemContent)>,
    /// The parts of an item it may be put in.
    pub(super) parts: Vec<Part>,
    /// The answers besides putting it somewhere.
    pub(super) others: Vec<Answer>,
}

impl Decision {
    /// Whether an answer to `self` is one to `other`.
    pub(super) fn asks_the_same(&self, other: &Self) -> bool {
        self.question == other.question && self.reasons == other.reasons && self.held == other.held
    }
}

/// An answer to a [`Decision`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Answer {
    /// Use the file's words.
    UseFile,
    /// Keep what the plan has.
    Keep,
    /// Put it in this item.
    PutIn {
        /// The item.
        item: MassItemId,
        /// The part of it.
        part: Part,
    },
    /// Add an item for it to this section, before the first reading that comes
    /// later in the Mass, else at the end.
    AddTo(MassSectionId),
    /// Leave it out of this plan.
    LeaveOut,
}

/// The entries that become one part of an item, in order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Write {
    pub(super) slot: Slot,
    pub(super) entries: Vec<EntryPlace>,
}

/// The answers given earlier, and those of them that still apply.
pub(super) struct Answers {
    given: BTreeMap<DecisionKey, Decision>,
    kept: BTreeMap<DecisionKey, Decision>,
}

impl Answers {
    /// The earlier answer to `decision`, when it was asked the same.
    pub(super) fn given(
        &self,
        plan: MassPlanId,
        entry: EntryPlace,
        decision: &Decision,
    ) -> Option<Answer> {
        let given = self.given.get(&(plan, entry, decision.question))?;
        given.answer.filter(|_| given.asks_the_same(decision))
    }

    /// Keeps an answered decision, whose answer still applies.
    pub(super) fn keep(&mut self, plan: MassPlanId, entry: EntryPlace, decision: &Decision) {
        let key = (plan, entry, decision.question);
        self.given.remove(&key);
        self.kept.insert(key, decision.clone());
    }
}

/// What a valid document would do to the Masses of one Celebration.
///
/// Making it changes nothing. After any choice, or when the plans changed, it
/// is made again from [`Self::choices`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LiturgyReview {
    pub(super) document: Arc<LiturgyDocument>,
    celebration: CelebrationMatch,
    /// The date of the Celebration.
    pub(super) date: Option<CivilDate>,
    language: Option<LanguageQuestion>,
    plans: Vec<PlanReview>,
    unused: Vec<UnusedEntry>,
    choices: LiturgyChoices,
    dropped: Vec<DroppedChoice>,
}

impl LiturgyReview {
    /// Reviews `document` against the plans as they are now. `today` is the
    /// local date.
    ///
    /// `plans` holds no damaged plan, so none is offered.
    pub fn new(
        document: &Arc<LiturgyDocument>,
        plans: &MassPlans,
        today: CivilDate,
        mut choices: LiturgyChoices,
    ) -> Self {
        let mut dropped = Vec::new();
        let seen = choices.document.replace(Arc::clone(document));
        if seen.as_ref().is_some_and(|seen| seen != document) {
            dropped.extend(choices.language.take().map(DroppedChoice::Language));
        }
        if seen.as_ref() != Some(document) {
            let answered = std::mem::take(&mut choices.decisions).into_keys();
            dropped.extend(answered.map(DroppedChoice::decision));
        }
        let celebration = match_celebration(document, plans, &mut choices, &mut dropped);
        let file = File::new(document, choices.language);
        let language = (!file.unknown.is_empty()).then(|| LanguageQuestion {
            entries: file.unknown.clone(),
            answer: choices.language,
        });
        if language.is_none() {
            dropped.extend(choices.language.take().map(DroppedChoice::Language));
        }

        let offered: Vec<&MassPlan> = celebration
            .id()
            .into_iter()
            .flat_map(|id| plans.plans_of(id))
            .filter(|plan| !plan.archive_state().is_archived() && file.has(plan.language()))
            .collect();
        choices.plans.retain(|id, _| {
            let stays = offered.iter().any(|plan| plan.id() == *id);
            if !stays {
                dropped.push(DroppedChoice::Plan(*id));
            }
            stays
        });
        let unused = match celebration.id() {
            Some(_) => file.outside(&offered),
            None => Vec::new(),
        };
        let mut answers = Answers {
            given: std::mem::take(&mut choices.decisions),
            kept: BTreeMap::new(),
        };
        let mut reviews: Vec<PlanReview> = Vec::with_capacity(offered.len());
        for plan in offered {
            let past = plan.schedule().date < today;
            let mut review = PlanReview {
                plan: plan.id(),
                revision: plan.revision(),
                past,
                chosen: choices.plans.get(&plan.id()).copied().unwrap_or(!past),
                entries: Vec::new(),
                goes: Vec::new(),
                stays: Vec::new(),
                not_in_mass: Vec::new(),
                writes: Vec::new(),
                reviewed: BTreeSet::new(),
                added: BTreeMap::new(),
                free: Vec::new(),
            };
            if review.chosen {
                match_plan(&file, plan, &mut answers, &mut review);
            }
            reviews.push(review);
        }
        choices.decisions = answers.kept;
        for (key, decision) in answers.given {
            // A plan left out for now is not looked at, so its answers wait.
            if reviews.iter().any(|it| it.plan == key.0 && !it.chosen) {
                choices.decisions.insert(key, decision);
            } else {
                dropped.push(DroppedChoice::decision(key));
            }
        }
        Self {
            document: Arc::clone(document),
            date: celebration
                .id()
                .and_then(|id| Some(plans.celebration(id).ok()?.details().date)),
            celebration,
            language,
            plans: reviews,
            unused,
            choices,
            dropped,
        }
    }

    /// The Celebration.
    pub fn celebration(&self) -> &CelebrationMatch {
        &self.celebration
    }

    /// The question about entries without a known language, answered or not.
    pub fn language(&self) -> Option<&LanguageQuestion> {
        self.language.as_ref()
    }

    /// The Celebration's plans that are not archived and in the language of an
    /// entry, in identity order.
    pub fn plans(&self) -> &[PlanReview] {
        &self.plans
    }

    /// The entries no plan gets, in order. Empty while the Celebration is not
    /// chosen; an entry without a known language is asked about instead.
    pub fn unused(&self) -> &[UnusedEntry] {
        &self.unused
    }

    /// The choices that apply.
    pub fn choices(&self) -> &LiturgyChoices {
        &self.choices
    }

    /// The choices it was given that do not apply any more.
    pub fn dropped(&self) -> &[DroppedChoice] {
        &self.dropped
    }

    /// How many entries of the chosen plans have an open decision. The
    /// Celebration and the language are asked apart.
    pub fn open_decisions(&self) -> usize {
        let entries = self.plans.iter().flat_map(|plan| &plan.entries);
        entries
            .filter(|entry| entry.outcome == Outcome::NeedsDecision)
            .count()
    }

    /// Whether nothing is left to choose or decide. At least one plan has to be
    /// chosen.
    pub fn is_settled(&self) -> bool {
        let language = self.language.as_ref();
        self.celebration.id().is_some()
            && language.is_none_or(|question| question.answer.is_some())
            && self.plans.iter().any(|plan| plan.chosen)
            && self.open_decisions() == 0
    }
}

/// The operator's Celebration when it can still be used, else the only one on
/// the file's date.
fn match_celebration(
    document: &LiturgyDocument,
    plans: &MassPlans,
    choices: &mut LiturgyChoices,
    dropped: &mut Vec<DroppedChoice>,
) -> CelebrationMatch {
    let date = document.celebration.date;
    let active = || {
        plans
            .celebrations()
            .filter(|celebration| !celebration.archive_state().is_archived())
    };
    if let Some((id, shown)) = choices.celebration.take() {
        let chosen = active().find(|celebration| celebration.id() == id);
        let now = chosen.map(|celebration| celebration.details().date);
        if let Some(now) = now.filter(|now| shown.is_none_or(|shown| shown == *now)) {
            choices.celebration = Some((id, Some(now)));
            return CelebrationMatch::Chosen {
                id,
                other_date: now != date,
            };
        }
        dropped.push(DroppedChoice::Celebration(id));
    }
    let on_date: Vec<CelebrationId> = active()
        .filter(|celebration| celebration.details().date == date)
        .map(|celebration| celebration.id())
        .collect();
    match on_date.as_slice() {
        [only] => CelebrationMatch::Proposed(*only),
        _ => CelebrationMatch::Ask(on_date),
    }
}
