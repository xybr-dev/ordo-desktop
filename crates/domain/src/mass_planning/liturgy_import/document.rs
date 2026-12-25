//! The typed document a Liturgy import file holds.

use crate::civil::CivilDate;
use crate::identity::EntityId;
use crate::mass_planning::ReadingRole;
use crate::pagination::slides;
use crate::private_text::PrivateText;
use crate::reusable_content::{PromptSpeaker, ResponseSpeaker};
use crate::song_library::import::resolve_language;
use crate::song_library::{Language, canonical};

/// The readings and responses of one Celebration, as a file carries them.
///
/// Its identities are the file's own and name nothing in the Parish. Every text
/// is as authored, and the reader of the file lets no blank one in. [`validate_liturgy`](super::validate_liturgy) says whether
/// it can be reviewed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LiturgyDocument {
    /// The stable identity of the document.
    pub id: EntityId,
    /// Where the texts came from. Information only: no rule reads it.
    pub source: Option<String>,
    /// The Celebration the texts are for.
    pub celebration: LiturgyCelebration,
    /// The readings, in the file's order.
    pub readings: Vec<ImportReading>,
    /// The responses, in the file's order.
    pub responses: Vec<ImportResponse>,
}

impl LiturgyDocument {
    /// The reading that `response` follows, when it names one of this document.
    pub fn followed_by(&self, response: &ImportResponse) -> Option<&ImportReading> {
        let follows = response.follows?;
        self.readings.iter().find(|reading| reading.id == follows)
    }
}

/// What a file says of its Celebration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LiturgyCelebration {
    /// The file's identity for it, not one of the Parish's Celebrations.
    pub id: EntityId,
    /// Its day.
    pub date: CivilDate,
    /// Its title.
    pub title: String,
}

/// One reading of a [`LiturgyDocument`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ImportReading {
    /// Its identity, unique among the document's readings and responses.
    pub id: EntityId,
    /// Which reading it is.
    pub role: Named<ReadingRole>,
    /// Its language; `None` when the file does not say.
    pub language: Option<EntryLanguage>,
    /// Where it is from.
    pub citation: Option<String>,
    /// The proclamation title.
    pub title: Option<String>,
    /// The passage. It is private, as the passage of a Mass plan is.
    pub text: PrivateText,
}

impl ImportReading {
    /// The paragraphs of the text, which are its verses when the reading is
    /// used as a Psalm. The caller decides that; the role is not looked at.
    ///
    /// Lines end at LF or CRLF, and white-space-only lines separate two verses.
    /// A verse leaves out its last line's break.
    pub fn verses(&self) -> Vec<PrivateText> {
        let text = self.text.for_operator();
        slides(text)
            .into_iter()
            .filter_map(|paragraph| text.get(paragraph.range))
            .map(|verse| PrivateText::from(verse.trim_end_matches('\r')))
            .collect()
    }
}

/// One response of a [`LiturgyDocument`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ImportResponse {
    /// Its identity, unique among the document's readings and responses.
    pub id: EntityId,
    /// Where in a reading it belongs.
    pub role: Named<ResponsePlace>,
    /// Its language; `None` when the file does not say.
    pub language: Option<EntryLanguage>,
    /// The identity of the reading it belongs to.
    pub follows: Option<EntityId>,
    /// Who says the prompt; `None` when the file does not say.
    pub prompt_speaker: Option<Named<PromptSpeaker>>,
    /// The words it answers, for the operator only.
    pub prompt: Option<PrivateText>,
    /// Who says the response; `None` when the file does not say.
    pub speaker: Option<Named<ResponseSpeaker>>,
    /// What the congregation says.
    pub text: String,
}

/// The part of a reading a response is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResponsePlace {
    /// The refrain of the Psalm.
    PsalmRefrain,
    /// Between the title and the passage.
    Acclamation,
    /// Before the passage.
    Opening,
    /// After the passage.
    Closing,
}

/// A role or speaker, as a file names it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Named<T> {
    /// One of the contract's names, matched exactly.
    Known(T),
    /// Any other name, as written. What it means is never guessed.
    Other(String),
}

impl Named<ReadingRole> {
    /// The role of a reading that a file calls `name`.
    pub fn from_name(name: String) -> Self {
        Self::Known(match name.as_str() {
            "first-reading" => ReadingRole::FirstReading,
            "responsorial-psalm" => ReadingRole::ResponsorialPsalm,
            "second-reading" => ReadingRole::SecondReading,
            "gospel-acclamation" => ReadingRole::GospelAcclamation,
            "gospel" => ReadingRole::Gospel,
            _ => return Self::Other(name),
        })
    }
}

impl Named<ResponsePlace> {
    /// The role of a response that a file calls `name`.
    pub fn from_name(name: String) -> Self {
        Self::Known(match name.as_str() {
            "psalm-refrain" => ResponsePlace::PsalmRefrain,
            "acclamation" => ResponsePlace::Acclamation,
            "opening" => ResponsePlace::Opening,
            "closing" => ResponsePlace::Closing,
            _ => return Self::Other(name),
        })
    }
}

impl Named<PromptSpeaker> {
    /// The speaker of a prompt that a file calls `name`.
    pub fn from_name(name: String) -> Self {
        Self::Known(match name.as_str() {
            "priest" => PromptSpeaker::Priest,
            "deacon" => PromptSpeaker::Deacon,
            "lector" => PromptSpeaker::Lector,
            "cantor" => PromptSpeaker::Cantor,
            "commentator" => PromptSpeaker::Commentator,
            _ => return Self::Other(name),
        })
    }
}

impl Named<ResponseSpeaker> {
    /// The speaker of a response that a file calls `name`.
    pub fn from_name(name: String) -> Self {
        Self::Known(match name.as_str() {
            "all" => ResponseSpeaker::All,
            "choir" => ResponseSpeaker::Choir,
            "cantor" => ResponseSpeaker::Cantor,
            _ => return Self::Other(name),
        })
    }
}

/// The language a file gives an entry.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EntryLanguage {
    /// One of Ordo's languages.
    Listed(Language),
    /// Any other value, as written.
    NotUnderstood(String),
}

/// Each language a file may name by code: its display name and ISO 639 codes.
const LANGUAGE_CODES: [(&str, &[&str]); 15] = [
    ("Cebuano", &["ceb"]),
    ("English", &["en", "eng"]),
    ("Tagalog", &["tl", "tgl", "fil"]),
    ("Latin", &["la", "lat"]),
    ("Hiligaynon", &["hil"]),
    ("Waray", &["war"]),
    ("Ilocano", &["ilo"]),
    ("Kapampangan", &["pam"]),
    ("Bikol", &["bik", "bcl"]),
    ("Pangasinan", &["pag"]),
    ("Chavacano", &["cbk"]),
    ("Spanish", &["es", "spa"]),
    ("Italian", &["it", "ita"]),
    ("Korean", &["ko", "kor"]),
    ("Chinese (Mandarin)", &["zh", "zho", "cmn"]),
];

impl EntryLanguage {
    /// The language `written` means: a code, or a name of one of Ordo's
    /// languages, ignoring case and outer white space.
    pub fn named(written: String) -> Self {
        let code = written.trim();
        let name = LANGUAGE_CODES
            .iter()
            .find(|(_, codes)| codes.iter().any(|known| known.eq_ignore_ascii_case(code)))
            .map(|(name, _)| *name)
            .or_else(|| resolve_language(&written));
        match name.and_then(canonical) {
            Some(language) => Self::Listed(*language),
            None => Self::NotUnderstood(written),
        }
    }
}
