//! Where each entry of a document goes in one plan, and what it does there.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use crate::identity::{EntityId, MassItemId, MassSectionId};
use crate::mass_planning::{ItemContent, MassPlan, PlanItem, ReadingRole};
use crate::song_library::Language;

use super::review::{
    Answer, Answers, Decision, EntryReview, Outcome, PlanReview, Question, Reason, Slot, Target,
    Write,
};
use super::words::{
    Part, ReusedWords, Said, empty_item, first_verse, has_passage, is_blank, is_templates,
    left_out, reading_reasons, response_reasons, said_in, spelled,
};
use super::{EntryLanguage, EntryPlace, ImportReading, ImportResponse, LiturgyDocument, Named};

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
    /// Their passages, by their text or first verse.
    passages: BTreeMap<&'a str, Vec<MassItemId>>,
    /// What else they say and no entry has claimed, by its text.
    said: BTreeMap<&'a str, Vec<(Slot, Said<'a>)>>,
    /// The slots for one entry that have it.
    taken: BTreeSet<Slot>,
    added: BTreeMap<EntryPlace, MassSectionId>,
    placed: BTreeMap<EntryPlace, Placed>,
    outcomes: BTreeMap<EntryPlace, Outcome>,
    decisions: BTreeMap<EntryPlace, Vec<Decision>>,
}

/// Works out what the entries in the plan's language do in it.
pub(super) fn match_plan(
    file: &File<'_>,
    plan: &MassPlan,
    answers: &mut Answers,
    review: &mut PlanReview,
) {
    let mut matcher = Matcher::new(file, plan, answers);
    matcher.place_readings();
    matcher.place_responses();
    let mut used = Used::new();
    for (slot, entries) in matcher.groups() {
        if let Some(write) = matcher.decide(slot, entries, &mut used) {
            review.writes.push(write);
        }
    }
    matcher.reused_words(&used, review);
    matcher.finish(review);
}

impl<'a, 'b> Matcher<'a, 'b> {
    fn new(file: &'b File<'a>, plan: &'a MassPlan, answers: &'b mut Answers) -> Self {
        let mut passages: BTreeMap<&str, Vec<MassItemId>> = BTreeMap::new();
        let mut said: BTreeMap<&str, Vec<_>> = BTreeMap::new();
        let mut items = BTreeMap::new();
        for item in plan.items().filter(|item| item.is_reading()) {
            items.insert(item.id(), item);
            if let Some(text) = first_verse(item.content()) {
                passages.entry(text).or_default().push(item.id());
            }
            for part in Part::OF_RESPONSES {
                let slot = Slot {
                    target: Target::Item(item.id()),
                    part,
                };
                for words in said_in(item.content(), part) {
                    said.entry(words.text).or_default().push((slot, words));
                }
            }
        }
        Self {
            file,
            plan,
            answers,
            items,
            passages,
            said,
            taken: BTreeSet::new(),
            added: BTreeMap::new(),
            placed: BTreeMap::new(),
            outcomes: BTreeMap::new(),
            decisions: BTreeMap::new(),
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
                let slot = Slot {
                    target: Target::Added(entry),
                    part: Part::Passage,
                };
                self.put(entry, slot);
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

    /// The item with this role. Of several, the one that has the reading, else
    /// the first empty one.
    fn item_for(&self, role: ReadingRole, reading: &ImportReading) -> Result<Slot, Reason> {
        let with_role: Vec<&PlanItem> = self
            .plan
            .items()
            .filter(|item| match item.content() {
                ItemContent::Reading { role: held, .. } => *held == Some(role),
                ItemContent::Psalm { .. } => role == ReadingRole::ResponsorialPsalm,
                _ => false,
            })
            .collect();
        let found = match with_role.as_slice() {
            [] => return Err(Reason::NoItem),
            [only] => Some(only),
            several => {
                let mut all = several.iter();
                let has = all.find(|item| has_passage(item.content(), reading));
                has.or_else(|| {
                    let mut all = several.iter();
                    all.find(|item| is_blank(item.content(), Part::Passage))
                })
            }
        };
        let item = found.ok_or(Reason::SeveralItems)?;
        Ok(Slot {
            target: Target::Item(item.id()),
            part: Part::Passage,
        })
    }

    /// A free item that has the reading already, so that nothing is asked.
    fn item_with(&self, reading: &ImportReading) -> Option<Slot> {
        let verses = reading.verses();
        let first = verses.first().map(|verse| verse.for_operator());
        let texts = [Some(reading.text.for_operator()), first];
        let with_text = texts
            .into_iter()
            .flatten()
            .filter_map(|text| self.passages.get(text));
        with_text.flatten().find_map(|id| {
            let slot = Slot {
                target: Target::Item(*id),
                part: Part::Passage,
            };
            let content = self.items.get(id)?.content();
            (self.is_free(slot) && has_passage(content, reading)).then_some(slot)
        })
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
                Ok(Placed::At(slot)) => {
                    self.put(entry, slot);
                    claim(&mut self.said, response, |held| held == slot);
                }
                Ok(placed) => {
                    self.placed.insert(entry, placed);
                }
                Err(reason) => asked.push((entry, response, reason)),
            }
        }
        for (entry, response, reason) in asked {
            let parts = match response.role {
                Named::Known(place) => vec![Part::from(place)],
                Named::Other(_) => Part::OF_RESPONSES.to_vec(),
            };
            let free = |slot: Slot| parts.contains(&slot.part) && !self.taken.contains(&slot);
            if let Some(slot) = claim(&mut self.said, response, free) {
                self.put(entry, slot);
            } else {
                self.ask_place(entry, reason, parts, vec![Answer::LeaveOut]);
            }
        }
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
            Some(Placed::At(slot)) => slot.target,
            Some(Placed::LeftOut) => return Ok(Placed::LeftOut),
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

    /// The entries of each slot, in the file's order.
    fn groups(&self) -> Used {
        let mut groups = Used::new();
        for (entry, placed) in &self.placed {
            if let Placed::At(slot) = placed {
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
    fn decide(&mut self, slot: Slot, entries: Vec<EntryPlace>, used: &mut Used) -> Option<Write> {
        let content = self.content(slot.target)?;
        let part = slot.part;
        if self.has(&content, part, &entries) {
            self.resolve(&entries, Outcome::Unchanged);
            used.insert(slot, entries);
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
            used.insert(slot, taking);
            return None;
        }
        let first = *taking.first()?;
        used.insert(slot, taking.clone());
        let marked = matches!(slot.target, Target::Item(id) if self.is_marked(id));
        let outcome = if self.has(&content, part, &taking) {
            Outcome::Unchanged
        } else if is_blank(&content, part) {
            Outcome::New
        } else if marked {
            Outcome::ReplacesReused
        } else if is_templates(&content, part) {
            Outcome::New
        } else {
            let Target::Item(item) = slot.target else {
                return None;
            };
            let decision = Decision {
                question: Question::Replace,
                reasons: vec![Reason::ChangedByHand],
                answer: None,
                held: Some((item, spelled(&content, part))),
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
                response.map(|response| response_reasons(response, part))
            }
        };
        found.unwrap_or_default()
    }

    /// Lists what becomes of the other words of each item that is written to
    /// and loses its review mark. A reading of the file replaces them all but
    /// the exchanges; without one they stay.
    fn reused_words(&self, used: &Used, review: &mut PlanReview) {
        let written: BTreeSet<Target> = review.writes.iter().map(|it| it.slot.target).collect();
        for item in self.plan.items() {
            let target = Target::Item(item.id());
            if !item.needs_review() || !written.contains(&target) {
                continue;
            }
            let content = item.content();
            let passage = Slot {
                target,
                part: Part::Passage,
            };
            let reading = match used.get(&passage).map(Vec::as_slice) {
                Some([EntryPlace::Reading(at), ..]) => self.file.document.readings.get(*at),
                _ => None,
            };
            let missing = reading.map(|reading| left_out(content, reading));
            let missing = missing.into_iter().flatten();
            review
                .emptied
                .extend(missing.map(|words| (item.id(), words)));
            for part in Part::all_of(content).iter().copied() {
                let stays = !used.contains_key(&Slot { target, part })
                    && !is_blank(content, part)
                    && !is_templates(content, part);
                if !stays {
                    continue;
                }
                match part {
                    Part::Refrain if reading.is_some() => {
                        review.emptied.push((item.id(), ReusedWords::Refrain));
                    }
                    Part::Acclamation if reading.is_some() => {
                        review.emptied.push((item.id(), ReusedWords::Acclamation));
                    }
                    part => review.keeps_reused.push((item.id(), part)),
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

/// Finds the response among the words the plan has, in a slot that `fits`. Each
/// of them is found once.
fn claim(
    said: &mut BTreeMap<&str, Vec<(Slot, Said<'_>)>>,
    response: &ImportResponse,
    fits: impl Fn(Slot) -> bool,
) -> Option<Slot> {
    let held = said.get_mut(response.text.as_str())?;
    let at = held
        .iter()
        .position(|(slot, said)| fits(*slot) && *said == Said::by(response, slot.part))?;
    Some(held.swap_remove(at).0)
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
