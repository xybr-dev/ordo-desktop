//! The stored form of one Celebration revision.
//!
//! One JSON object with a fixed key order and no whitespace. Reading accepts
//! only the exact bytes this build writes and only what the domain accepts, so
//! anything else is damage and never a default.

use domain::civil::CivilDate;
use domain::identity::{CelebrationId, RevisionId};
use domain::mass_planning::{
    Celebration, CelebrationDetails, HydrateCelebration, LiturgicalColor, MassPlanError, MassPlans,
};
use domain::song_library::ArchiveState;
use serde::{Deserialize, Serialize};

use crate::mass_templates::content::{Day, SeasonName, day, liturgical_day, season, season_name};

/// The only document form this build writes and reads.
const SCHEMA_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema_version: u32,
    date: String,
    title: String,
    season: Option<SeasonName>,
    color: Option<Color>,
    day: Option<Day>,
    tags: Vec<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Color {
    White,
    Red,
    Green,
    Violet,
    Rose,
    Black,
    Gold,
}

fn color_name(color: LiturgicalColor) -> Color {
    match color {
        LiturgicalColor::White => Color::White,
        LiturgicalColor::Red => Color::Red,
        LiturgicalColor::Green => Color::Green,
        LiturgicalColor::Violet => Color::Violet,
        LiturgicalColor::Rose => Color::Rose,
        LiturgicalColor::Black => Color::Black,
        LiturgicalColor::Gold => Color::Gold,
    }
}

fn liturgical_color(color: Color) -> LiturgicalColor {
    match color {
        Color::White => LiturgicalColor::White,
        Color::Red => LiturgicalColor::Red,
        Color::Green => LiturgicalColor::Green,
        Color::Violet => LiturgicalColor::Violet,
        Color::Rose => LiturgicalColor::Rose,
        Color::Black => LiturgicalColor::Black,
        Color::Gold => LiturgicalColor::Gold,
    }
}

/// The stored text of a Celebration state, or `None` if it cannot be written.
pub(super) fn encode(details: &CelebrationDetails) -> Option<String> {
    let document = Document {
        schema_version: SCHEMA_VERSION,
        date: details.date.to_string(),
        title: details.title.clone(),
        season: details.season.as_ref().map(season_name),
        color: details.color.map(color_name),
        day: details.day.as_ref().map(day),
        tags: details.tags.clone(),
    };
    serde_json::to_string(&document).ok()
}

/// The content of a stored document, or `None` when it is damaged.
pub(super) fn decode(text: &str) -> Option<CelebrationDetails> {
    let document: Document = serde_json::from_str(text).ok()?;
    if document.schema_version != SCHEMA_VERSION {
        return None;
    }
    let details = CelebrationDetails {
        date: CivilDate::parse(&document.date).ok()?,
        title: document.title,
        season: document.season.map(season),
        color: document.color.map(liturgical_color),
        day: document.day.map(liturgical_day),
        tags: document.tags,
    };
    // Only the canonical bytes are accepted.
    (encode(&details)? == text).then_some(details)
}

/// The domain's view of a stored state, so that reads and writes apply its own
/// rules.
pub(super) fn checked(
    id: CelebrationId,
    revision: RevisionId,
    details: CelebrationDetails,
    archive_state: ArchiveState,
) -> Result<Celebration, MassPlanError> {
    let stored = HydrateCelebration {
        id,
        revision,
        details,
        archive_state,
    };
    let library =
        MassPlans::hydrate(vec![stored], Vec::new(), Vec::new()).map_err(|error| error.cause)?;
    library.celebration(id).cloned()
}
