//! The stored form of one Response or prayer revision.
//!
//! One JSON object with a fixed key order and no whitespace, made from private
//! serde mirrors so the domain needs no serde. Only the exact bytes this build
//! writes are accepted, so an unknown field, name or version is damage and never
//! a default.

use domain::projected_header::HeaderChoice;
use domain::reusable_content::{
    Exchange, LiturgicalRole, Prompt, PromptSpeaker, Response, ResponseContent, ResponseSpeaker,
};
use serde::{Deserialize, Serialize};

use super::ResponseEntryContent;

/// The only document form this build writes and reads.
const SCHEMA_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema_version: u32,
    name: String,
    role: Role,
    language: String,
    header: Header,
    exchanges: Vec<StoredExchange>,
}

/// The content of an entry without its name, as a Mass item's own copy of it
/// is stored.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Body {
    role: Role,
    language: String,
    header: Header,
    exchanges: Vec<StoredExchange>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Role {
    Greeting,
    PenitentialAct,
    MemorialAcclamation,
    LordsPrayer,
    LambOfGod,
    Dismissal,
    Other,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Header {
    Inherit,
    Hide,
    Own(String),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredExchange {
    id: String,
    prompt: Option<StoredPrompt>,
    response: StoredResponse,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredPrompt {
    speaker: Asks,
    text: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredResponse {
    speaker: Answers,
    text: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Asks {
    Priest,
    Deacon,
    Lector,
    Cantor,
    Commentator,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Answers {
    All,
    Choir,
    Cantor,
}

fn exchange_of(exchange: &Exchange) -> StoredExchange {
    StoredExchange {
        id: exchange.id.to_string(),
        prompt: exchange.prompt.as_ref().map(|prompt| StoredPrompt {
            speaker: match prompt.speaker {
                PromptSpeaker::Priest => Asks::Priest,
                PromptSpeaker::Deacon => Asks::Deacon,
                PromptSpeaker::Lector => Asks::Lector,
                PromptSpeaker::Cantor => Asks::Cantor,
                PromptSpeaker::Commentator => Asks::Commentator,
            },
            text: prompt.text.clone(),
        }),
        response: StoredResponse {
            speaker: match exchange.response.speaker {
                ResponseSpeaker::All => Answers::All,
                ResponseSpeaker::Choir => Answers::Choir,
                ResponseSpeaker::Cantor => Answers::Cantor,
            },
            text: exchange.response.text.clone(),
        },
    }
}

fn exchange(stored: StoredExchange) -> Option<Exchange> {
    Some(Exchange {
        id: stored.id.parse().ok()?,
        prompt: stored.prompt.map(|prompt| Prompt {
            speaker: match prompt.speaker {
                Asks::Priest => PromptSpeaker::Priest,
                Asks::Deacon => PromptSpeaker::Deacon,
                Asks::Lector => PromptSpeaker::Lector,
                Asks::Cantor => PromptSpeaker::Cantor,
                Asks::Commentator => PromptSpeaker::Commentator,
            },
            text: prompt.text,
        }),
        response: Response {
            speaker: match stored.response.speaker {
                Answers::All => ResponseSpeaker::All,
                Answers::Choir => ResponseSpeaker::Choir,
                Answers::Cantor => ResponseSpeaker::Cantor,
            },
            text: stored.response.text,
        },
    })
}

pub(crate) fn body_of(content: &ResponseContent) -> Body {
    Body {
        role: match content.role {
            LiturgicalRole::Greeting => Role::Greeting,
            LiturgicalRole::PenitentialAct => Role::PenitentialAct,
            LiturgicalRole::MemorialAcclamation => Role::MemorialAcclamation,
            LiturgicalRole::LordsPrayer => Role::LordsPrayer,
            LiturgicalRole::LambOfGod => Role::LambOfGod,
            LiturgicalRole::Dismissal => Role::Dismissal,
            LiturgicalRole::Other => Role::Other,
        },
        language: content.language.clone(),
        header: match &content.header {
            HeaderChoice::Inherit => Header::Inherit,
            HeaderChoice::Hide => Header::Hide,
            HeaderChoice::Own(text) => Header::Own(text.clone()),
        },
        exchanges: content.exchanges.iter().map(exchange_of).collect(),
    }
}

/// The content of a stored body, or `None` when it is damaged. The domain's own
/// rules are the caller's to check.
pub(crate) fn content_of(body: Body) -> Option<ResponseContent> {
    Some(ResponseContent {
        role: match body.role {
            Role::Greeting => LiturgicalRole::Greeting,
            Role::PenitentialAct => LiturgicalRole::PenitentialAct,
            Role::MemorialAcclamation => LiturgicalRole::MemorialAcclamation,
            Role::LordsPrayer => LiturgicalRole::LordsPrayer,
            Role::LambOfGod => LiturgicalRole::LambOfGod,
            Role::Dismissal => LiturgicalRole::Dismissal,
            Role::Other => LiturgicalRole::Other,
        },
        language: body.language,
        header: match body.header {
            Header::Inherit => HeaderChoice::Inherit,
            Header::Hide => HeaderChoice::Hide,
            Header::Own(text) => HeaderChoice::Own(text),
        },
        exchanges: body
            .exchanges
            .into_iter()
            .map(exchange)
            .collect::<Option<_>>()?,
    })
}

/// The stored text of an entry's state, or `None` if it cannot be written.
pub(super) fn encode(state: &ResponseEntryContent) -> Option<String> {
    let body = body_of(&state.content);
    let document = Document {
        schema_version: SCHEMA_VERSION,
        name: state.name.clone(),
        role: body.role,
        language: body.language,
        header: body.header,
        exchanges: body.exchanges,
    };
    serde_json::to_string(&document).ok()
}

/// The state in a stored document, or `None` when it is damaged. The domain's
/// own rules are the caller's to check.
pub(super) fn decode(text: &str) -> Option<ResponseEntryContent> {
    let document: Document = serde_json::from_str(text).ok()?;
    if document.schema_version != SCHEMA_VERSION {
        return None;
    }
    let state = ResponseEntryContent {
        name: document.name,
        content: content_of(Body {
            role: document.role,
            language: document.language,
            header: document.header,
            exchanges: document.exchanges,
        })?,
    };
    // Only the canonical bytes are accepted.
    (encode(&state)? == text).then_some(state)
}
