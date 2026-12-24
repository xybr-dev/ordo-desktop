//! The content of a Response or prayer entry.

use crate::identity::ExchangeId;
use crate::private_text::PrivateText;
use crate::projected_header::HeaderChoice;
use crate::reusable_content::error::ReusableContentError;
use crate::reusable_content::response_entry::ResponseFinding;
use crate::reusable_content::saved::first_repeat;
use crate::song_library::{Language, canonical};

/// The purpose a Response or prayer serves in the Mass.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum LiturgicalRole {
    Greeting,
    PenitentialAct,
    MemorialAcclamation,
    LordsPrayer,
    LambOfGod,
    Dismissal,
    Other,
}

impl LiturgicalRole {
    /// Every role, in picker order.
    pub const ALL: [Self; 7] = [
        Self::Greeting,
        Self::PenitentialAct,
        Self::MemorialAcclamation,
        Self::LordsPrayer,
        Self::LambOfGod,
        Self::Dismissal,
        Self::Other,
    ];
}

/// Who says the private prompt.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum PromptSpeaker {
    #[default]
    Priest,
    Deacon,
    Lector,
    Cantor,
    Commentator,
}

impl PromptSpeaker {
    /// Every prompt speaker, in picker order.
    pub const ALL: [Self; 5] = [
        Self::Priest,
        Self::Deacon,
        Self::Lector,
        Self::Cantor,
        Self::Commentator,
    ];
}

/// Who says the projected response.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum ResponseSpeaker {
    #[default]
    All,
    Choir,
    Cantor,
}

impl ResponseSpeaker {
    /// Every response speaker, in picker order.
    pub const ALL: [Self; 3] = [Self::All, Self::Choir, Self::Cantor];
}

/// The operator-only words that call for a response. The text is not blank.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Prompt {
    pub speaker: PromptSpeaker,
    /// As typed.
    pub text: PrivateText,
}

/// The projected words. The text may be blank while it is being written.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Response {
    pub speaker: ResponseSpeaker,
    /// As typed.
    pub text: String,
}

/// An optional prompt and the response to it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Exchange {
    pub id: ExchangeId,
    pub prompt: Option<Prompt>,
    pub response: Response,
}

/// Everything a Response or prayer entry's revision holds besides its name.
///
/// Inside an entry the language is a listed display name, an own header and
/// every prompt are not blank, and exchange identities are unique.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResponseContent {
    pub role: LiturgicalRole,
    pub language: String,
    pub header: HeaderChoice,
    pub exchanges: Vec<Exchange>,
}

impl ResponseContent {
    /// What is missing, in exchange order.
    pub fn findings(&self) -> Vec<ResponseFinding> {
        if self.exchanges.is_empty() {
            return vec![ResponseFinding::NoExchange];
        }
        self.exchanges
            .iter()
            .filter(|exchange| exchange.response.text.trim().is_empty())
            .map(|exchange| ResponseFinding::BlankResponse(exchange.id))
            .collect()
    }

    /// The content as an entry keeps it, or why no entry can hold it.
    pub(crate) fn checked(mut self) -> Result<Self, ReusableContentError> {
        let Some(language) = canonical(&self.language).map(Language::name) else {
            return Err(ReusableContentError::UnlistedLanguage(self.language));
        };
        self.language = language.to_owned();
        if matches!(&self.header, HeaderChoice::Own(text) if text.trim().is_empty()) {
            return Err(ReusableContentError::BlankHeader);
        }
        check_exchanges(self.exchanges.iter())?;
        Ok(self)
    }
}

/// Refuses an identity used twice and a prompt with blank text.
pub(crate) fn check_exchanges<'a>(
    exchanges: impl Iterator<Item = &'a Exchange> + Clone,
) -> Result<(), ReusableContentError> {
    if let Some(id) = first_repeat(exchanges.clone().map(|exchange| exchange.id)) {
        return Err(ReusableContentError::DuplicateExchange(id));
    }
    let blank_prompt = exchanges
        .filter_map(|exchange| exchange.prompt.as_ref().map(|prompt| (exchange.id, prompt)))
        .find(|(_, prompt)| prompt.text.is_blank());
    match blank_prompt {
        Some((id, _)) => Err(ReusableContentError::BlankPrompt(id)),
        None => Ok(()),
    }
}
