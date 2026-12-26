//! Where each entry of a document goes in one plan, and what it does there.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use crate::identity::{EntityId, MassItemId, MassSectionId};
use crate::mass_planning::{
    ItemContent, MassPlan, Outcome as Participation, PlanItem, ReadingRole,
};
use crate::song_library::Language;

use super::review::{
    Answer, Answers, Decision, EntryReview, Outcome, PlanReview, Question, Reason, Slot, Target,
    UnusedEntry, Write,
};
use super::words::{
    ItemWords, Part, Said, empty_item, has_passage, is_blank, is_templates, left_out,
    reading_reasons, reading_role, response_reasons, said_in,
};
use super::{
    EntryLanguage, EntryPlace, ImportReading, ImportResponse, LiturgyDocument, Named, ResponsePlace,
};

/// A document with the language of each entry worked out.
pub(super) struct File<'a> {
    document: &'a LiturgyDocument,
    /// The entries whose language is not known, in order.
    pub(super) unknown: Vec<EntryPlace>,
    readings: Vec<Option<&'static str>>,
    responses: Vec<Option<&'static str>>,
    /// The position of each reading.
    positions: BTreeMap<EntityId, usize>,
}

impl<'a> File<'a> {
    pub(super) fn new(document: &'a LiturgyDocument, answer: Option<Language>) -> Self {
        let mut unknown = Vec::new();
        let mut language = |entry, written: &Option<EntryLanguage>| match written {
            Some(EntryLanguage::Listed(language)) => Some(language.name()),
            _ => {
                unknown.push(entry);
                answer.map(|language| language.name())
            }
        };
        let readings = document.readings.iter().enumerate();
        let positions = readings.clone().map(|(at, reading)| (reading.id, at));
        let readings = readings
            .map(|(at, reading)| language(EntryPlace::Reading(at), &reading.language))
            .collect();
        let responses = document.responses.iter().enumerate();
        let responses = responses
            .map(|(at, response)| language(EntryPlace::Response(at), &response.language))
            .collect();
        Self {
            document,
            unknown,
            readings,
            responses,
            positions: positions.collect(),
        }
    }

    /// Whether an entry is in this language.
    pub(super) fn has(&self, language: &str) -> bool {
        let mut all = self.readings.iter().chain(&self.responses);
        all.any(|entry| *entry == Some(language))
    }

    /// The entries in a language that none of `plans` has.
    pub(super) fn outside(&self, plans: &[&MassPlan]) -> Vec<UnusedEntry> {
        let known: BTreeSet<&str> = plans.iter().map(|plan| plan.language()).collect();
        let readings = self.readings.iter().enumerate();
        let readings = readings.map(|(at, language)| (EntryPlace::Reading(at), *language));
        let responses = self.responses.iter().enumerate();
        let responses = responses.map(|(at, language)| (EntryPlace::Response(at), *language));
        readings
            .chain(responses)
            .filter_map(|(entry, language)| Some((entry, language?)))
            .filter(|(_, language)| !known.contains(language))
            .map(|(entry, language)| UnusedEntry { entry, language })
            .collect()
    }

    fn readings_in(&self, language: &str) -> impl Iterator<Item = (usize, &'a ImportReading)> {
        let all = self.document.readings.iter().zip(&self.readings);
        all.enumerate()
            .filter(move |(_, (_, entry))| **entry == Some(language))
            .map(|(at, (reading, _))| (at, reading))
    }

    fn responses_in(&self, language: &str) -> impl Iterator<Item = (usize, &'a ImportResponse)> {
        let all = self.document.responses.iter().zip(&self.responses);
        all.enumerate()
            .filter(move |(_, (_, entry))| **entry == Some(language))
            .map(|(at, (response, _))| (at, response))
    }
}

/// The content an item added for `entry` starts with; `None` when it is not a
/// reading with a known role.
pub(super) fn added_item(document: &LiturgyDocument, entry: EntryPlace) -> Option<ItemContent> {
    Some(empty_item(role_of(document, entry)?))
}

/// The known role of a reading.
pub(super) fn role_of(document: &LiturgyDocument, entry: EntryPlace) -> Option<ReadingRole> {
    let EntryPlace::Reading(at) = entry else {
        return None;
    };
    match document.readings.get(at)?.role {
        Named::Known(role) => Some(role),
        Named::Other(_) => None,
    }
}

/// Where an entry stands.
#[derive(Clone, Copy)]
enum Placed {
    At(Slot),
    LeftOut,
    Asked,
    WaitsFor(EntryPlace),
}

/// The entries that go to each slot and are not left out.
type Used = BTreeMap<Slot, Vec<EntryPlace>>;

struct Matcher<'a, 'b> {
    file: &'b File<'a>,
    plan: &'a MassPlan,
    answers: &'b mut Answers,
    /// The Readings and Psalms.
    items: BTreeMap<MassItemId, &'a PlanItem>,
    /// The slots for one entry that have it.
    taken: BTreeSet<Slot>,
    added: BTreeMap<EntryPlace, MassSectionId>,
    placed: BTreeMap<EntryPlace, Placed>,
    outcomes: BTreeMap<EntryPlace, Outcome>,
    decisions: BTreeMap<EntryPlace, Vec<Decision>>,
    used: Used,
}

/// Works out what the entries in the plan's language do in it.
pub(super) fn match_plan(
    file: &File<'_>,
    plan: &MassPlan,
    answers: &mut Answers,
    review: &mut PlanReview,
) {
    let mut matcher = Matcher::new(file, plan, answers);
    // What becomes of a reading decides what is asked about its responses.
    matcher.place_readings();
    matcher.decide_all(true, review);
    matcher.place_responses();
    matcher.decide_all(false, review);
    matcher.list_words(review);
    matcher.finish(review);
}

impl<'a, 'b> Matcher<'a, 'b> {
    fn new(file: &'b File<'a>, plan: &'a MassPlan, answers: &'b mut Answers) -> Self {
        let readings = plan.items().filter(|item| item.is_reading());
        let items = readings.map(|item| (item.id(), item)).collect();
        Self {
            file,
            plan,
            answers,
            items,
            taken: BTreeSet::new(),
            added: BTreeMap::new(),
            placed: BTreeMap::new(),
            outcomes: BTreeMap::new(),
            decisions: BTreeMap::new(),
            used: Used::new(),
        }
    }

    fn content(&self, target: Target) -> Option<Cow<'a, ItemContent>> {
        match target {
            Target::Item(id) => Some(Cow::Borrowed(self.items.get(&id)?.content())),
            Target::Added(entry) => added_item(self.file.document, entry).map(Cow::Owned),
        }
    }

    fn fits(&self, slot: Slot) -> bool {
        let content = self.content(slot.target);
        content.is_some_and(|content| Part::all_of(&content).contains(&slot.part))
    }

    fn is_free(&self, slot: Slot) -> bool {
        self.fits(slot) && !self.taken.contains(&slot)
    }

    fn put(&mut self, entry: EntryPlace, slot: Slot) {
        if !slot.part.is_list() {
            self.taken.insert(slot);
        }
        self.placed.insert(entry, Placed::At(slot));
    }

    /// Asks where an entry goes. `others` are the answers besides an item.
    fn ask_place(
        &mut self,
        entry: EntryPlace,
        reason: Reason,
        parts: Vec<Part>,
        others: Vec<Answer>,
    ) {
        let mut decision = Decision {
            question: Question::Place,
            reasons: vec![reason],
            answer: None,
            held: None,
            parts,
            others,
        };
        let given = self.answers.given(self.plan.id(), entry, &decision);
        let given = given.filter(|answer| match *answer {
            Answer::PutIn { item, part } => {
                let target = Target::Item(item);
                decision.parts.contains(&part) && self.is_free(Slot { target, part })
            }
            other => decision.others.contains(&other),
        });
        self.keep(entry, &mut decision, given);
        match given {
            Some(Answer::PutIn { item, part }) => {
                let target = Target::Item(item);
                self.put(entry, Slot { target, part });
            }
            Some(Answer::AddTo(section)) => {
                self.added.insert(entry, section);
                self.put(entry, passage_of(Target::Added(entry)));
            }
            Some(_) => {
                self.placed.insert(entry, Placed::LeftOut);
            }
            None => {
                self.placed.insert(entry, Placed::Asked);
            }
        }
        self.decisions.entry(entry).or_default().push(decision);
    }

    /// Asks one of the questions about words, and gives the answer.
    fn ask_words(&mut self, entry: EntryPlace, mut decision: Decision) -> Option<Answer> {
        let given = self.answers.given(self.plan.id(), entry, &decision);
        let given = given.filter(|answer| decision.others.contains(answer));
        self.keep(entry, &mut decision, given);
        self.decisions.entry(entry).or_default().push(decision);
        given
    }

    fn keep(&mut self, entry: EntryPlace, decision: &mut Decision, given: Option<Answer>) {
        decision.answer = given;
        if given.is_some() {
            self.answers.keep(self.plan.id(), entry, decision);
        }
    }

    /// Entries whose place the file says go first, so that nothing the operator
    /// put somewhere takes it.
    fn place_readings(&mut self) {
        let mine: Vec<_> = self.file.readings_in(self.plan.language()).collect();
        let mut seen = Vec::new();
        let mut repeated = Vec::new();
        for (_, reading) in &mine {
            if let Named::Known(role) = reading.role {
                let roles = if seen.contains(&role) {
                    &mut repeated
                } else {
                    &mut seen
                };
                if !roles.contains(&role) {
                    roles.push(role);
                }
            }
        }
        let mut asked = Vec::new();
        for (at, reading) in mine {
            let entry = EntryPlace::Reading(at);
            let found = match reading.role {
                Named::Other(_) => Err(Reason::UnknownRole),
                Named::Known(role) if repeated.contains(&role) => Err(Reason::RoleRepeated),
                Named::Known(role) => self.item_for(role, reading),
            };
            match found {
                Ok(slot) => self.put(entry, slot),
                Err(reason) => asked.push((entry, reading, reason)),
            }
        }
        for (entry, reading, reason) in asked {
            if let Some(slot) = self.item_with(reading) {
                self.put(entry, slot);
                continue;
            }
            let sections = self.plan.sections().sections().iter();
            let sections = sections.filter(|_| reason == Reason::NoItem);
            let others = sections
                .map(|section| Answer::AddTo(section.id()))
                .chain([Answer::LeaveOut])
                .collect();
            self.ask_place(entry, reason, vec![Part::Passage], others);
        }
    }

    /// The item with this role. Of several that take part in the Mass, the one
    /// that has the reading, else the first empty one unless another has words
    /// marked for review.
    fn item_for(&self, role: ReadingRole, reading: &ImportReading) -> Result<Slot, Reason> {
        let items = self.plan.items();
        let with_role: Vec<&PlanItem> = items
            .filter(|item| reading_role(item.content()) == Some(role))
            .collect();
        let taking_part: Vec<&PlanItem> = with_role
            .iter()
            .copied()
            .filter(|item| item.inclusion().effective() == Participation::Included)
            .collect();
        let blank = |item: &&PlanItem| is_blank(item.content(), Part::Passage);
        let found = match (with_role.as_slice(), taking_part.as_slice()) {
            ([], _) => return Err(Reason::NoItem),
            ([only], _) | (_, [only]) => Some(*only),
            (_, several) => {
                let mut all = several.iter().copied();
                let has = all.find(|item| has_passage(item.content(), reading));
                let reused = several
                    .iter()
                    .any(|item| item.needs_review() && !blank(item));
                let empty = several.iter().copied().find(blank);
                has.or(empty.filter(|_| !reused))
            }
        };
        let item = found.ok_or(Reason::SeveralItems)?;
        Ok(passage_of(Target::Item(item.id())))
    }

    /// A free item that has the reading already, so that nothing is asked.
    fn item_with(&self, reading: &ImportReading) -> Option<Slot> {
        let has = |item: &&PlanItem| {
            self.is_free(passage_of(Target::Item(item.id())))
                && has_passage(item.content(), reading)
        };
        let found = self.plan.items().find(has)?;
        Some(passage_of(Target::Item(found.id())))
    }

    fn place_responses(&mut self) {
        let mine: Vec<_> = self.file.responses_in(self.plan.language()).collect();
        let mut alike: BTreeMap<(EntityId, Part), usize> = BTreeMap::new();
        for (_, response) in &mine {
            if let (Named::Known(place), Some(reading)) = (&response.role, response.follows) {
                *alike.entry((reading, Part::from(*place))).or_default() += 1;
            }
        }
        let mut asked = Vec::new();
        for (at, response) in mine {
            let entry = EntryPlace::Response(at);
            match self.place_of(response, &alike) {
                Ok(Placed::At(slot)) => self.put(entry, slot),
                Ok(placed) => {
                    self.placed.insert(entry, placed);
                }
                Err(reason) => asked.push((entry, response, reason)),
            }
        }
        let mut unplaced = asked.iter().map(|(entry, ..)| *entry).collect();
        self.put_unchanged(&mut unplaced);
        for (entry, response, reason) in asked {
            if unplaced.contains(&entry) {
                let parts = parts_of(response).to_vec();
                self.ask_place(entry, reason, parts, vec![Answer::LeaveOut]);
            }
        }
    }

    /// Puts responses in a part that says exactly what they and the entries
    /// there already say, so that nothing is asked. A part that would change in
    /// any way takes none.
    fn put_unchanged(&mut self, unplaced: &mut BTreeSet<EntryPlace>) {
        let there = self.groups(false);
        for item in self.plan.items() {
            for part in Part::OF_RESPONSES {
                let target = Target::Item(item.id());
                let slot = Slot { target, part };
                let held = said_in(item.content(), part);
                if held.is_empty() || unplaced.is_empty() || self.taken.contains(&slot) {
                    continue;
                }
                let placed = there.get(&slot).map_or(&[][..], Vec::as_slice);
                if let Some(found) = self.filling(&held, slot, placed, unplaced) {
                    for entry in found {
                        unplaced.remove(&entry);
                        self.put(entry, slot);
                    }
                }
            }
        }
    }

    /// The entries of `unplaced` that, among those `placed`, say `held` in the
    /// file's order.
    fn filling(
        &self,
        held: &[Said<'_>],
        slot: Slot,
        placed: &[EntryPlace],
        unplaced: &BTreeSet<EntryPlace>,
    ) -> Option<Vec<EntryPlace>> {
        let Slot { target, part } = slot;
        let document = self.file.document;
        let mut all: Vec<(EntryPlace, bool)> = placed.iter().map(|entry| (*entry, true)).collect();
        if said_by(document, part, placed).eq(held.iter().copied()) {
            return None;
        }
        all.extend(unplaced.iter().map(|entry| (*entry, false)));
        all.sort_unstable();
        let mut left = held.iter();
        let mut next = left.next();
        let mut found = Vec::new();
        for (entry, is_placed) in all {
            let EntryPlace::Response(at) = entry else {
                continue;
            };
            let response = document.responses.get(at)?;
            let fits = is_placed
                || (parts_of(response).contains(&part) && self.may_stand_in(target, response));
            if fits && next == Some(&Said::by(response, part)) {
                next = left.next();
                if !is_placed {
                    found.push(entry);
                }
            } else if is_placed {
                return None;
            }
        }
        next.is_none().then_some(found)
    }

    /// Where the file says a response goes, or why it has to be asked.
    fn place_of(
        &self,
        response: &ImportResponse,
        alike: &BTreeMap<(EntityId, Part), usize>,
    ) -> Result<Placed, Reason> {
        let Named::Known(place) = response.role else {
            return Err(Reason::UnknownRole);
        };
        let part = Part::from(place);
        let follows = response.follows.ok_or(Reason::FollowsNothing)?;
        let at = self.file.positions.get(&follows);
        let at = *at.ok_or(Reason::FollowsNothing)?;
        let reading = EntryPlace::Reading(at);
        let target = match self.placed.get(&reading) {
            Some(Placed::LeftOut) => return Ok(Placed::LeftOut),
            Some(Placed::At(slot)) => match self.outcomes.get(&reading) {
                Some(Outcome::LeftOut) => return Ok(Placed::LeftOut),
                Some(Outcome::NeedsDecision) | None => return Ok(Placed::WaitsFor(reading)),
                Some(_) => slot.target,
            },
            Some(_) => return Ok(Placed::WaitsFor(reading)),
            None if self.file.readings.get(at) == Some(&None) => {
                return Ok(Placed::WaitsFor(reading));
            }
            None => return Err(Reason::OtherLanguage),
        };
        let slot = Slot { target, part };
        if !self.fits(slot) {
            return Err(Reason::DoesNotFit);
        }
        if !part.is_list() && alike.get(&(follows, part)).is_some_and(|count| *count > 1) {
            return Err(Reason::SecondOfItsKind);
        }
        Ok(Placed::At(slot))
    }

    /// Works out the outcomes for all passages, or for all other parts.
    fn decide_all(&mut self, passages: bool, review: &mut PlanReview) {
        for (slot, entries) in self.groups(passages) {
            if let Some(write) = self.decide(slot, entries, review) {
                review.writes.push(write);
            }
        }
    }

    /// The entries of each passage or of each other part, in the file's order.
    fn groups(&self, passages: bool) -> Used {
        let mut groups = Used::new();
        for (entry, placed) in &self.placed {
            if let Placed::At(slot) = placed
                && (slot.part == Part::Passage) == passages
            {
                groups.entry(*slot).or_default().push(*entry);
            }
        }
        groups
    }

    /// Whether the plan says in `slot` what `entries` say.
    fn has(&self, content: &ItemContent, part: Part, entries: &[EntryPlace]) -> bool {
        let document = self.file.document;
        if let [EntryPlace::Reading(at)] = entries {
            let reading = document.readings.get(*at);
            return reading.is_some_and(|reading| has_passage(content, reading));
        }
        said_in(content, part)
            .into_iter()
            .eq(said_by(document, part, entries))
    }

    /// Works out the outcome of the entries of one slot, and what to write.
    fn decide(
        &mut self,
        slot: Slot,
        entries: Vec<EntryPlace>,
        review: &mut PlanReview,
    ) -> Option<Write> {
        let content = self.content(slot.target)?;
        let part = slot.part;
        if self.has(&content, part, &entries) {
            self.resolve(&entries, Outcome::Unchanged);
            self.used.insert(slot, entries);
            return None;
        }
        let mut taking = Vec::new();
        let mut open = None;
        for entry in entries {
            let reasons = self.reasons(&content, part, entry);
            let answer = if reasons.is_empty() {
                Some(Answer::UseFile)
            } else {
                let decision = Decision {
                    question: Question::Entry,
                    reasons,
                    answer: None,
                    held: None,
                    parts: Vec::new(),
                    others: vec![Answer::UseFile, Answer::LeaveOut],
                };
                self.ask_words(entry, decision)
            };
            match answer {
                Some(Answer::UseFile) => taking.push(entry),
                Some(_) => self.resolve(&[entry], Outcome::LeftOut),
                None => {
                    self.resolve(&[entry], Outcome::NeedsDecision);
                    open = open.or(Some(entry));
                }
            }
        }
        if let Some(open) = open {
            self.resolve(&taking, Outcome::WaitsFor(open));
            taking.push(open);
            self.used.insert(slot, taking);
            return None;
        }
        let first = *taking.first()?;
        self.used.insert(slot, taking.clone());
        let marked = matches!(slot.target, Target::Item(id) if self.is_marked(id));
        let outcome = if self.has(&content, part, &taking) {
            Outcome::Unchanged
        } else if is_blank(&content, part) {
            Outcome::New
        } else if is_templates(&content, part) {
            if let Target::Item(item) = slot.target {
                review.goes.push((item, part.into()));
            }
            Outcome::ReplacesTemplate
        } else if marked {
            Outcome::ReplacesReused
        } else {
            let Target::Item(item) = slot.target else {
                return None;
            };
            let decision = Decision {
                question: Question::Replace,
                reasons: vec![Reason::ChangedByHand],
                answer: None,
                held: Some((item, content.into_owned())),
                parts: Vec::new(),
                others: vec![Answer::UseFile, Answer::Keep],
            };
            match self.ask_words(first, decision) {
                Some(Answer::UseFile) => Outcome::ReplacesOwn,
                Some(_) => Outcome::Kept,
                None => {
                    self.resolve(&taking, Outcome::WaitsFor(first));
                    self.resolve(&[first], Outcome::NeedsDecision);
                    return None;
                }
            }
        };
        self.resolve(&taking, outcome);
        let writes = !matches!(outcome, Outcome::Unchanged | Outcome::Kept);
        writes.then_some(Write {
            slot,
            entries: taking,
        })
    }

    fn resolve(&mut self, entries: &[EntryPlace], outcome: Outcome) {
        let entries = entries.iter().map(|entry| (*entry, outcome));
        self.outcomes.extend(entries);
    }

    fn is_marked(&self, item: MassItemId) -> bool {
        self.items
            .get(&item)
            .is_some_and(|item| item.needs_review())
    }

    fn reasons(&self, content: &ItemContent, part: Part, entry: EntryPlace) -> Vec<Reason> {
        let document = self.file.document;
        let found = match entry {
            EntryPlace::Reading(at) => {
                let reading = document.readings.get(at);
                reading.map(|reading| reading_reasons(content, reading))
            }
            EntryPlace::Response(at) => {
                let response = document.responses.get(at);
                response.map(|response| {
                    let mut reasons = response_reasons(response, part);
                    let free = is_blank(content, part) || is_templates(content, part);
                    if free && self.follows_kept(entry, response) {
                        reasons.insert(0, Reason::ReadingKept);
                    }
                    reasons
                })
            }
        };
        found.unwrap_or_default()
    }

    /// Whether the file lets a response stand in this item: one that follows a
    /// reading of this plan stands only where that reading is.
    fn may_stand_in(&self, target: Target, response: &ImportResponse) -> bool {
        let follows = response.follows.as_ref();
        let at = follows.and_then(|id| self.file.positions.get(id));
        match at.and_then(|at| self.placed.get(&EntryPlace::Reading(*at))) {
            Some(Placed::At(slot)) => slot.target == target,
            Some(_) => false,
            None => true,
        }
    }

    /// Whether the file puts the response beside a reading in whose place the
    /// plan keeps its own. One the operator put somewhere is not asked again.
    fn follows_kept(&self, entry: EntryPlace, response: &ImportResponse) -> bool {
        let follows = response.follows.as_ref();
        let at = follows.and_then(|id| self.file.positions.get(id));
        let reading = at.map(|at| EntryPlace::Reading(*at));
        let outcome = reading.and_then(|reading| self.outcomes.get(&reading));
        outcome == Some(&Outcome::Kept) && !self.decisions.contains_key(&entry)
    }

    /// Lists the items that do not take part, and what becomes of the words no
    /// entry stands for in each item that changes.
    ///
    /// In an item marked for review a reading of the file replaces everything
    /// but the exchanges. Anywhere else nothing the file lacks is touched.
    fn list_words(&self, review: &mut PlanReview) {
        let written: BTreeSet<Target> = review.writes.iter().map(|it| it.slot.target).collect();
        let filled: BTreeSet<Target> = self.used.keys().map(|slot| slot.target).collect();
        for item in self.plan.items() {
            let target = Target::Item(item.id());
            let takes_part = item.inclusion().effective();
            if filled.contains(&target) && takes_part != Participation::Included {
                review.not_in_mass.push((item.id(), takes_part));
            }
            let content = item.content();
            let entry = self.used.get(&passage_of(target));
            let entry = entry.and_then(|entries| entries.first());
            let outcome = entry.and_then(|entry| self.outcomes.get(entry));
            // Words beside a reused passage that is the file's already stay too.
            let changes = written.contains(&target);
            let same = outcome == Some(&Outcome::Unchanged);
            let old = item.needs_review() && same;
            if !(changes || old) {
                continue;
            }
            let reading = match (entry, outcome) {
                (_, Some(Outcome::Kept | Outcome::NeedsDecision)) => None,
                (Some(EntryPlace::Reading(at)), _) => self.file.document.readings.get(*at),
                _ => None,
            };
            let whole = changes && item.needs_review() && reading.is_some();
            if whole {
                review.reviewed.insert(item.id());
            }
            // A title or reference beside the same passage belongs to it.
            let beside = item.needs_review() || !same;
            let missing = reading.filter(|_| beside);
            let missing = missing.map(|reading| left_out(content, reading));
            let others = Part::all_of(content).iter().copied().filter(|part| {
                let slot = Slot {
                    target,
                    part: *part,
                };
                !self.used.contains_key(&slot)
                    && !is_blank(content, *part)
                    && !is_templates(content, *part)
            });
            let missing = missing.into_iter().flatten();
            for words in missing.chain(others.map(ItemWords::from)) {
                let exchanges = matches!(words, ItemWords::Opening | ItemWords::Closing);
                if whole && !exchanges {
                    review.goes.push((item.id(), words));
                } else {
                    review.stays.push((item.id(), words));
                }
            }
        }
    }

    fn finish(mut self, review: &mut PlanReview) {
        for item in self.plan.items() {
            let target = Target::Item(item.id());
            let parts = Part::all_of(item.content()).iter().copied();
            let free = parts.filter(|part| {
                !self.taken.contains(&Slot {
                    target,
                    part: *part,
                })
            });
            review.free.extend(free.map(|part| (item.id(), part)));
        }
        for (entry, placed) in &self.placed {
            let (place, outcome) = match placed {
                Placed::At(slot) => (Some(*slot), self.outcomes.get(entry).copied()),
                Placed::LeftOut => (None, Some(Outcome::LeftOut)),
                Placed::Asked => (None, None),
                Placed::WaitsFor(other) => (None, Some(Outcome::WaitsFor(*other))),
            };
            review.entries.push(EntryReview {
                entry: *entry,
                place,
                outcome: outcome.unwrap_or(Outcome::NeedsDecision),
                decisions: self.decisions.remove(entry).unwrap_or_default(),
            });
        }
        review.added = self.added;
    }
}

/// The passage of an item.
fn passage_of(target: Target) -> Slot {
    Slot {
        target,
        part: Part::Passage,
    }
}

/// The parts a response may be put in.
fn parts_of(response: &ImportResponse) -> &'static [Part] {
    match response.role {
        Named::Known(ResponsePlace::PsalmRefrain) => &[Part::Refrain],
        Named::Known(ResponsePlace::Acclamation) => &[Part::Acclamation],
        Named::Known(ResponsePlace::Opening) => &[Part::Opening],
        Named::Known(ResponsePlace::Closing) => &[Part::Closing],
        Named::Other(_) => &Part::OF_RESPONSES,
    }
}

/// What the responses among `entries` say in `part`.
pub(super) fn said_by<'a>(
    document: &'a LiturgyDocument,
    part: Part,
    entries: &[EntryPlace],
) -> impl Iterator<Item = Said<'a>> {
    let responses = entries.iter().filter_map(move |entry| match entry {
        EntryPlace::Response(at) => document.responses.get(*at),
        EntryPlace::Reading(_) => None,
    });
    responses.map(move |response| Said::by(response, part))
}
