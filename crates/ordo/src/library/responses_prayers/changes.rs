//! What differs between two states of a Response or prayer, in words, for its
//! History.

use domain::{
    identity::ExchangeId,
    projected_header::HeaderChoice,
    reusable_content::{Exchange, ResponseContent},
};
use storage::NamedContent;

use super::{prompt_speaker, response_speaker, role_name};

type Named = NamedContent<ResponseContent>;

/// One difference: the short line for its History row, and the whole of it.
type Change = (&'static str, String);

fn quoted(text: &str) -> String {
    if text.trim().is_empty() {
        "nothing".to_owned()
    } else {
        format!("\u{201c}{text}\u{201d}")
    }
}

fn header(header: &HeaderChoice) -> String {
    match header {
        HeaderChoice::Inherit => "the Mass plan default".to_owned(),
        HeaderChoice::Hide => "hidden".to_owned(),
        HeaderChoice::Own(text) => quoted(text),
    }
}

fn said(label: &str, version: &str, current: &str) -> String {
    format!("{label}: {version} in this version, {current} now.")
}

fn position(exchanges: &[Exchange], id: ExchangeId) -> Option<usize> {
    exchanges.iter().position(|held| held.id == id)
}

/// The differences of one exchange both states hold, numbered as the version
/// numbers it.
fn exchange(number: usize, was: &Exchange, is: &Exchange, found: &mut Vec<Change>) {
    let prompt = |held: &Exchange| {
        held.prompt.as_ref().map_or_else(
            || "no prompt".to_owned(),
            |prompt| quoted(prompt.text.for_operator()),
        )
    };
    if let (Some(a), Some(b)) = (&was.prompt, &is.prompt)
        && a.speaker != b.speaker
    {
        let label = format!("Exchange {number} prompt speaker");
        let line = said(&label, prompt_speaker(a.speaker), prompt_speaker(b.speaker));
        found.push(("Changed who speaks", line));
    }
    let (a, b) = (prompt(was), prompt(is));
    if a != b {
        let label = format!("Exchange {number} prompt");
        found.push(("Changed a prompt", said(&label, &a, &b)));
    }
    if was.response.speaker != is.response.speaker {
        let label = format!("Exchange {number} response speaker");
        let line = said(
            &label,
            response_speaker(was.response.speaker),
            response_speaker(is.response.speaker),
        );
        found.push(("Changed who speaks", line));
    }
    if was.response.text != is.response.text {
        let label = format!("Exchange {number} response");
        let line = said(
            &label,
            &quoted(&was.response.text),
            &quoted(&is.response.text),
        );
        found.push(("Changed a response", line));
    }
}

fn changes(version: &Named, current: &Named) -> Vec<Change> {
    let mut found = Vec::new();
    if version.name != current.name {
        let line = said("Name", &quoted(&version.name), &quoted(&current.name));
        found.push(("Renamed", line));
    }
    let (was, is) = (&version.content, &current.content);
    if was.role != is.role {
        let line = said("Liturgical role", role_name(was.role), role_name(is.role));
        found.push(("Changed the role", line));
    }
    if was.language != is.language {
        let line = said("Language", &was.language, &is.language);
        found.push(("Changed the language", line));
    }
    if was.header != is.header {
        let line = said("Response header", &header(&was.header), &header(&is.header));
        found.push(("Changed the header", line));
    }
    let (was, is) = (&was.exchanges, &is.exchanges);
    // The order of the exchanges both hold, as each state has it.
    let kept: Vec<&Exchange> = was
        .iter()
        .filter(|held| position(is, held.id).is_some())
        .collect();
    let now: Vec<ExchangeId> = is
        .iter()
        .filter(|held| position(was, held.id).is_some())
        .map(|held| held.id)
        .collect();
    for (at, held) in was.iter().enumerate() {
        let number = at + 1;
        let Some(to) = position(is, held.id) else {
            let line = format!(
                "Exchange {number} was removed after this version: {}.",
                quoted(&held.response.text)
            );
            found.push(("Removed an exchange", line));
            continue;
        };
        let order = kept.iter().position(|other| other.id == held.id);
        if order != now.iter().position(|id| *id == held.id) {
            let line = format!(
                "Exchange {number} of this version is now exchange {}.",
                to + 1
            );
            found.push(("Moved an exchange", line));
        }
        if let Some(other) = is.get(to) {
            exchange(number, held, other, &mut found);
        }
    }
    for (at, held) in is.iter().enumerate() {
        if position(was, held.id).is_none() {
            let line = format!(
                "Exchange {} was added after this version: {}.",
                at + 1,
                quoted(&held.response.text)
            );
            found.push(("Added an exchange", line));
        }
    }
    found
}

/// What one saved change was, in a few words.
pub(super) fn summary(before: &Named, after: &Named) -> &'static str {
    let found = changes(before, after);
    match found.first() {
        Some(&(first, _)) if found.iter().all(|(short, _)| *short == first) => first,
        _ => "Several changes",
    }
}

/// Every difference between a version and the current state.
pub(super) fn differences(version: &Named, current: &Named) -> Vec<String> {
    let found = changes(version, current).into_iter();
    found.map(|(_, line)| line).collect()
}

#[cfg(test)]
mod tests {
    use domain::{
        identity::EntityId,
        private_text::PrivateText,
        reusable_content::{LiturgicalRole, Prompt, PromptSpeaker, Response, ResponseSpeaker},
    };

    use super::*;

    fn held(n: u8, response: &str) -> Exchange {
        Exchange {
            id: ExchangeId::from_entity(EntityId::from_random_bytes([n; 16])),
            prompt: Some(Prompt {
                speaker: PromptSpeaker::Priest,
                text: PrivateText::from("Pray."),
            }),
            response: Response {
                speaker: ResponseSpeaker::All,
                text: response.to_owned(),
            },
        }
    }

    fn named(exchanges: Vec<Exchange>) -> Named {
        NamedContent {
            name: "Amen".to_owned(),
            content: ResponseContent {
                role: LiturgicalRole::Greeting,
                language: "English".to_owned(),
                header: HeaderChoice::Inherit,
                exchanges,
            },
        }
    }

    #[test]
    fn name_role_language_and_header_are_said_in_words() {
        let version = named(vec![held(1, "Amen.")]);
        let mut current = version.clone();
        current.name = "Great Amen".to_owned();
        current.content.role = LiturgicalRole::Dismissal;
        current.content.language = "Cebuano".to_owned();
        current.content.header = HeaderChoice::Hide;
        assert_eq!(
            differences(&version, &current),
            [
                "Name: \u{201c}Amen\u{201d} in this version, \u{201c}Great Amen\u{201d} now.",
                "Liturgical role: Greeting in this version, Dismissal now.",
                "Language: English in this version, Cebuano now.",
                "Response header: the Mass plan default in this version, hidden now.",
            ]
        );
        assert_eq!(summary(&version, &current), "Several changes");
    }

    #[test]
    fn each_exchange_says_who_speaks_and_what_was_added_removed_or_moved() {
        let version = named(vec![held(1, "One."), held(2, "Two."), held(3, "Three.")]);
        let mut second = held(2, "Two.");
        second.response.speaker = ResponseSpeaker::Choir;
        second.prompt = None;
        let current = named(vec![second, held(1, "One."), held(4, "Four.")]);
        assert_eq!(
            differences(&version, &current),
            [
                "Exchange 1 of this version is now exchange 2.",
                "Exchange 2 of this version is now exchange 1.",
                "Exchange 2 prompt: \u{201c}Pray.\u{201d} in this version, no prompt now.",
                "Exchange 2 response speaker: All in this version, Choir now.",
                "Exchange 3 was removed after this version: \u{201c}Three.\u{201d}.",
                "Exchange 3 was added after this version: \u{201c}Four.\u{201d}.",
            ]
        );
        let longer = named(vec![held(1, "One."), held(2, "Two."), held(3, "Three!")]);
        assert_eq!(summary(&version, &longer), "Changed a response");
    }
}
