//! The content of a Reading and of the Responsorial Psalm.

use crate::private_text::PrivateText;
use crate::reusable_content::{
    Exchange, Response, ReusableContentError, check_exchanges, unless_blank,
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

    /// Whether it names no passage yet. Exchanges alone do not fill a slot.
    pub(super) fn is_empty(&self) -> bool {
        self.reference.is_none() && self.text.is_none()
    }

    /// Whether it holds anything besides its exchanges.
    pub(in crate::mass_planning) fn is_authored(&self) -> bool {
        !self.is_empty() || self.title.is_some() || self.acclamation.is_some() || self.projected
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

/// What the Responsorial Psalm holds. A reference or refrain that is present
/// is not blank.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PsalmContent {
    /// Where it is from.
    pub reference: Option<String>,
    /// The congregation's refrain.
    pub refrain: Option<String>,
    /// The verses, in order. They are private unless `projected` says
    /// otherwise, and one may be blank while it is being written.
    pub verses: Vec<PrivateText>,
    /// Whether the congregation is shown the verses.
    pub projected: bool,
}

impl PsalmContent {
    /// The verses, when the congregation is shown them.
    pub fn projected_verses(&self) -> impl Iterator<Item = &str> {
        self.verses
            .iter()
            .filter(|_| self.projected)
            .map(PrivateText::for_operator)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.reference.is_none() && self.refrain.is_none() && self.verses.is_empty()
    }

    /// Whether it holds anything.
    pub(in crate::mass_planning) fn is_authored(&self) -> bool {
        !self.is_empty() || self.projected
    }

    pub(super) fn checked(mut self) -> Self {
        self.reference = unless_blank(self.reference);
        self.refrain = unless_blank(self.refrain);
        self
    }
}
