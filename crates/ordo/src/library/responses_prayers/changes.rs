//! What differs between two states of a Response or prayer, in words, for its
//! History.

use domain::{
    identity::ExchangeId,
    projected_header::HeaderChoice,
    reusable_content::{Exchange, Prompt, ResponseContent},
};
use storage::NamedContent;

use super::{prompt_speaker, response_speaker, role_name};

type Named = NamedContent<ResponseContent>;

/// One difference: the short line for its History row, and the whole of it.
type Change = (&'static str, String);

fn quoted(text: &str) -> String {
    if text.is_empty() {
        "nothing".to_owned()
    } else if text.trim().is_empty() {
        "only blank space".to_owned()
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

/// A whole exchange: who asks what, and its response.
fn whole(held: &Exchange) -> String {
    let response = quoted(&held.response.text);
    held.prompt.as_ref().map_or_else(
        || response.clone(),
        |prompt| format!("{}, answered {response}", asked(prompt)),
    )
}

/// A prompt with who says it.
fn asked(prompt: &Prompt) -> String {
    let words = quoted(prompt.text.for_operator());
    format!("{} says {words}", prompt_speaker(prompt.speaker))
}

/// The differences of one exchange both states hold, numbered as the version
/// numbers it.
fn exchange(number: usize, was: &Exchange, is: &Exchange, found: &mut Vec<Change>) {
    // Who says it is told here when only one state has the prompt.
    let both = was.prompt.is_some() && is.prompt.is_some();
    let prompt = |held: &Exchange| {
        held.prompt.as_ref().map_or_else(
            || "no prompt".to_owned(),
            |prompt| {
                if both {
                    quoted(prompt.text.for_operator())
                } else {
                    asked(prompt)
                }
            },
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
    let kept: Vec<ExchangeId> = was
        .iter()
        .filter(|held| position(is, held.id).is_some())
        .map(|held| held.id)
        .collect();
    let now: Vec<ExchangeId> = is
        .iter()
        .filter(|held| position(was, held.id).is_some())
        .map(|held| held.id)
        .collect();
    if kept != now {
        let numbers: Vec<String> = now
            .iter()
            .filter_map(|&id| position(was, id))
            .map(|at| (at + 1).to_string())
            .collect();
        let line = format!(
            "Exchange order: this version\u{2019}s exchanges now run {}.",
            numbers.join(", ")
        );
        found.push(("Moved an exchange", line));
    }
    for (at, held) in was.iter().enumerate() {
        let number = at + 1;
        match position(is, held.id).and_then(|to| is.get(to)) {
            Some(other) => exchange(number, held, other, &mut found),
            None => {
                let line = format!(
                    "Exchange {number} was removed after this version: {}",
                    whole(held)
                );
                found.push(("Removed an exchange", line));
            }
        }
    }
    for (at, held) in is.iter().enumerate() {
        if position(was, held.id).is_none() {
            let line = format!(
                "Exchange {} was added after this version: {}",
                at + 1,
                whole(held)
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
        reusable_content::{LiturgicalRole, PromptSpeaker, Response, ResponseSpeaker},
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
                "Exchange order: this version\u{2019}s exchanges now run 2, 1.",
                "Exchange 2 prompt: Priest says \u{201c}Pray.\u{201d} in this version, no prompt now.",
                "Exchange 2 response speaker: All in this version, Choir now.",
                "Exchange 3 was removed after this version: Priest says \u{201c}Pray.\u{201d}, \
                 answered \u{201c}Three.\u{201d}",
                "Exchange 3 was added after this version: Priest says \u{201c}Pray.\u{201d}, \
                 answered \u{201c}Four.\u{201d}",
            ]
        );
        let moved = named(vec![held(2, "Two."), held(3, "Three."), held(1, "One.")]);
        assert_eq!(
            differences(&version, &moved),
            ["Exchange order: this version\u{2019}s exchanges now run 2, 3, 1."]
        );
        assert_eq!(summary(&version, &moved), "Moved an exchange");
        let longer = named(vec![held(1, "One."), held(2, "Two."), held(3, "Three!")]);
        assert_eq!(summary(&version, &longer), "Changed a response");
    }
}
