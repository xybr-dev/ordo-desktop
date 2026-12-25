//! The typed document a Liturgy import file holds.

use crate::civil::CivilDate;
use crate::identity::EntityId;
use crate::mass_planning::ReadingRole;
use crate::pagination::slides;
use crate::private_text::PrivateText;
use crate::song_library::import::resolve_language;
use crate::song_library::{Language, canonical};

/// The readings and responses of one Celebration, as a file carries them.
///
/// Its identities are the file's own and name nothing in the Parish. Every text
/// is as authored. [`validate_liturgy`](super::validate_liturgy) says whether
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
    pub role: EntryRole<ReadingRole>,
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
    /// The verses of a Responsorial Psalm: the paragraphs of its text, each
    /// without its last line's break. Any other reading has none.
    pub fn verses(&self) -> Vec<PrivateText> {
        if self.role != EntryRole::Known(ReadingRole::ResponsorialPsalm) {
            return Vec::new();
        }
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
    pub role: EntryRole<ResponsePlace>,
    /// Its language; `None` when the file does not say.
    pub language: Option<EntryLanguage>,
    /// The identity of the reading it belongs to.
    pub follows: Option<EntityId>,
    /// The words it answers, for the operator only.
    pub prompt: Option<PrivateText>,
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

/// The role a file gives an entry.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EntryRole<T> {
    /// One of the contract's names, matched exactly.
    Known(T),
    /// Any other role, as written. Where it goes is never guessed.
    Other(String),
}

impl EntryRole<ReadingRole> {
    /// The role a reading's file name for it means.
    pub fn named(name: String) -> Self {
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

impl EntryRole<ResponsePlace> {
    /// The role a response's file name for it means.
    pub fn named(name: String) -> Self {
        Self::Known(match name.as_str() {
            "psalm-refrain" => ResponsePlace::PsalmRefrain,
            "acclamation" => ResponsePlace::Acclamation,
            "opening" => ResponsePlace::Opening,
            "closing" => ResponsePlace::Closing,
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

/// The ISO 639 codes a file may use, with the display name each stands for.
const LANGUAGE_CODES: [(&str, &str); 25] = [
    ("ceb", "Cebuano"),
    ("en", "English"),
    ("eng", "English"),
    ("tl", "Tagalog"),
    ("tgl", "Tagalog"),
    ("fil", "Tagalog"),
    ("la", "Latin"),
    ("lat", "Latin"),
    ("hil", "Hiligaynon"),
    ("war", "Waray"),
    ("ilo", "Ilocano"),
    ("pam", "Kapampangan"),
    ("bik", "Bikol"),
    ("bcl", "Bikol"),
    ("pag", "Pangasinan"),
    ("cbk", "Chavacano"),
    ("es", "Spanish"),
    ("spa", "Spanish"),
    ("it", "Italian"),
    ("ita", "Italian"),
    ("ko", "Korean"),
    ("kor", "Korean"),
    ("zh", "Chinese (Mandarin)"),
    ("zho", "Chinese (Mandarin)"),
    ("cmn", "Chinese (Mandarin)"),
];

impl EntryLanguage {
    /// The language `written` means: a code, or a name of one of Ordo's
    /// languages, ignoring case.
    pub fn named(written: String) -> Self {
        let code = LANGUAGE_CODES
            .iter()
            .find(|(code, _)| code.eq_ignore_ascii_case(&written));
        let name = code
            .map(|(_, name)| *name)
            .or_else(|| resolve_language(&written));
        match name.and_then(canonical) {
            Some(language) => Self::Listed(*language),
            None => Self::NotUnderstood(written),
        }
    }
}
