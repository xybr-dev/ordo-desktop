//! The content of a Reading and of the Responsorial Psalm.

use crate::identity::PsalmVerseId;
use crate::mass_planning::plans::{Gap, MassPlanError};
use crate::private_text::PrivateText;
use crate::reusable_content::{
    Exchange, Response, ResponseFinding, ReusableContentError, check_exchanges, first_repeat,
    unless_blank,
};

/// What is said around a Reading. Exchange identities are unique across both
/// lists and no prompt is blank.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ReadingExchanges {
    /// Before the passage, in order.
    pub opening: Vec<Exchange>,
    /// After the passage, in order.
    pub closing: Vec<Exchange>,
}

impl ReadingExchanges {
    /// Whether there is none.
    pub fn is_empty(&self) -> bool {
        self.opening.is_empty() && self.closing.is_empty()
    }

    /// Every exchange, opening ones first.
    pub fn iter(&self) -> impl Iterator<Item = &Exchange> + Clone {
        self.opening.iter().chain(&self.closing)
    }

    pub(in crate::mass_planning) fn check(&self) -> Result<(), ReusableContentError> {
        check_exchanges(self.iter())
    }
}

/// What a Reading holds. A text that is present is not blank.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ReadingContent {
    /// The proclamation title.
    pub title: Option<String>,
    /// Where it is from.
    pub reference: Option<String>,
    /// The passage. It is private unless `projected` says otherwise.
    pub text: Option<PrivateText>,
    /// Whether the congregation is shown the passage.
    pub projected: bool,
    /// The congregation's acclamation between the title and the passage.
    pub acclamation: Option<Response>,
    /// What is said before and after.
    pub exchanges: ReadingExchanges,
}

impl ReadingContent {
    /// The passage, when the congregation is shown it.
    pub fn projected_passage(&self) -> Option<&str> {
        let text = self.text.as_ref().filter(|_| self.projected)?;
        Some(text.for_operator())
    }

    /// Whether it names no passage yet. Exchanges or an acclamation alone do
    /// not fill a slot.
    pub(super) fn is_empty(&self) -> bool {
        self.title.is_none() && self.reference.is_none() && self.text.is_none()
    }

    /// Whether it holds anything besides its exchanges.
    pub(in crate::mass_planning) fn is_authored(&self) -> bool {
        !self.is_empty() || self.acclamation.is_some() || self.projected
    }

    /// What is missing. A Reading nobody started lacks only the responses of
    /// its exchanges.
    pub(super) fn gaps(&self) -> Vec<Gap> {
        let mut gaps = Vec::new();
        if self.is_authored() {
            if self.title.is_none() && self.reference.is_none() {
                gaps.push(Gap::NoTitle);
            }
            if self.text.is_none() {
                gaps.push(Gap::NoPassage);
            }
        }
        let blank = self
            .exchanges
            .iter()
            .filter(|exchange| exchange.response.text.trim().is_empty())
            .map(|exchange| Gap::Response(ResponseFinding::BlankResponse(exchange.id)));
        gaps.extend(blank);
        gaps
    }

    pub(super) fn checked(mut self) -> Result<Self, ReusableContentError> {
        self.title = unless_blank(self.title);
        self.reference = unless_blank(self.reference);
        self.text = self.text.filter(|text| !text.is_blank());
        self.acclamation = self
            .acclamation
            .filter(|response| !response.text.trim().is_empty());
        self.exchanges.check()?;
        Ok(self)
    }
}

/// One verse of the Responsorial Psalm. It keeps its identity when it is edited
/// or moved.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PsalmVerse {
    /// Stable identity.
    pub id: PsalmVerseId,
    /// As typed. It may be blank while it is being written.
    pub text: PrivateText,
}

/// What the Responsorial Psalm holds. A reference or refrain that is present
/// is not blank, and verse identities are unique.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PsalmContent {
    /// Where it is from.
    pub reference: Option<String>,
    /// The congregation's refrain.
    pub refrain: Option<String>,
    /// The verses, in order. They are private unless `projected` says
    /// otherwise.
    pub verses: Vec<PsalmVerse>,
    /// Whether the congregation is shown the verses.
    pub projected: bool,
}

impl PsalmContent {
    /// The verses, when the congregation is shown them.
    pub fn projected_verses(&self) -> impl Iterator<Item = &str> {
        self.verses
            .iter()
            .filter(|_| self.projected)
            .map(|verse| verse.text.for_operator())
    }

    pub(super) fn is_empty(&self) -> bool {
        self.reference.is_none() && self.refrain.is_none() && self.verses.is_empty()
    }

    /// Whether it holds anything.
    pub(in crate::mass_planning) fn is_authored(&self) -> bool {
        !self.is_empty() || self.projected
    }

    /// What is missing.
    pub(super) fn gaps(&self) -> Vec<Gap> {
        let mut gaps = Vec::new();
        if !self.is_empty() && self.refrain.is_none() {
            gaps.push(Gap::NoRefrain);
        }
        if self.projected && self.verses.is_empty() {
            gaps.push(Gap::NoVerses);
        }
        let blank = self
            .verses
            .iter()
            .enumerate()
            .filter(|(_, verse)| verse.text.is_blank())
            .map(|(position, verse)| Gap::BlankVerse {
                verse: verse.id,
                position,
            });
        gaps.extend(blank);
        gaps
    }

    pub(super) fn checked(mut self) -> Result<Self, MassPlanError> {
        self.reference = unless_blank(self.reference);
        self.refrain = unless_blank(self.refrain);
        match first_repeat(self.verses.iter().map(|verse| verse.id)) {
            Some(id) => Err(MassPlanError::DuplicateVerse(id)),
            None => Ok(self),
        }
    }
}
