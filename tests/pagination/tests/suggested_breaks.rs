//! Suggested slide breaks over the whole pagination corpus, with the real
//! canonical measurer (T3.1c).

use std::fs;
use std::path::PathBuf;

use domain::pagination::{PaginationInput, SlideKind, propose, suggested_breaks};
use rendering::{CanonicalMeasure, ResolvedTheme, canonical_metrics};
use serde_json::Value;

fn suggest(case: &Value, text: &str) -> Option<String> {
    let kind = match case["kind"].as_str() {
        Some("Lyrics") => SlideKind::Lyrics,
        Some("Response") => SlideKind::Response,
        Some("ReadingPassage") => SlideKind::ReadingPassage,
        Some("Psalm") => SlideKind::Psalm,
        Some("GeneralText") => SlideKind::GeneralText,
        other => panic!("unknown slide kind {other:?}"),
    };
    let inset = |at: usize| {
        u32::try_from(case["safe_inset"][at].as_u64().expect("an inset")).expect("a u32 inset")
    };
    let theme = ResolvedTheme::default().with_safe_insets(inset(0), inset(1));
    let metrics = canonical_metrics(kind, &theme).expect("valid metrics");
    let input = PaginationInput {
        kind,
        text,
        header: case["header"].as_str(),
        footer: case["footer"].as_str(),
        metrics: &metrics,
    };
    let proposed = propose(&input, &CanonicalMeasure::new(&theme));
    suggested_breaks(text, &proposed).map(|breaks| breaks.text().to_owned())
}

/// Whether `new` is `old` with only slide breaks added: a line break at the start
/// of a line, or a blank line in place of one run of spaces inside a line.
fn only_breaks_added(old: &str, new: &str) -> bool {
    let newline = if new.contains("\r\n") { "\r\n" } else { "\n" };
    let blank = newline.repeat(2);
    // Whitespace a break may replace; non-breaking spaces bind words.
    let spaces = |c: char| c.is_whitespace() && !"\r\n\u{a0}\u{2007}\u{202f}".contains(c);
    let (mut at, mut written) = (0, 0);
    while written < new.len() {
        let (rest, ahead) = (&old[at..], &new[written..]);
        let kept = ahead.chars().next().filter(|&c| rest.starts_with(c));
        let line_start = at == 0 || old[..at].ends_with('\n');
        if let Some(character) = kept {
            at += character.len_utf8();
            written += character.len_utf8();
        } else if line_start && ahead.starts_with(newline) {
            written += newline.len();
        } else if !line_start && ahead.starts_with(&blank) && rest.starts_with(spaces) {
            at += rest.len() - rest.trim_start_matches(spaces).len();
            written += blank.len();
            if old[at..].starts_with(['\r', '\n']) {
                return false;
            }
        } else {
            return false;
        }
    }
    at == old.len()
}

#[test]
fn suggested_breaks_only_add_breaks_and_a_second_run_adds_none() {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fixtures/pagination");
    let mut changed = 0;
    for entry in fs::read_dir(fixtures).expect("the fixture directory") {
        let path = entry.expect("an entry").path();
        let case: Value =
            serde_json::from_slice(&fs::read(&path).expect("a fixture")).expect("a JSON fixture");
        let text = case["text"].as_str().expect("text");
        let Some(new) = suggest(&case, text) else {
            continue;
        };
        changed += 1;
        let name = path.display();
        assert!(only_breaks_added(text, &new), "{name}: {new:?}");
        assert_eq!(
            text.split_whitespace().collect::<Vec<_>>(),
            new.split_whitespace().collect::<Vec<_>>(),
            "{name}: words merged or split"
        );
        assert_eq!(
            suggest(&case, &new),
            None,
            "{name}: a second run changed it"
        );
    }
    assert!(changed > 0, "no fixture exercised a suggestion");
}

#[test]
fn the_invariant_refuses_lost_or_moved_whitespace() {
    for (old, new) in [
        ("one two", "onetwo"),
        ("one  two", "one two"),
        ("one\ttwo", "one two"),
        ("one\ntwo", "onetwo"),
        ("one\r\ntwo", "one\ntwo"),
        ("one\n\n\ntwo", "one\n\ntwo"),
        ("one  \ntwo", "one\n\ntwo"),
        ("one\n  two", "one\n\ntwo"),
        ("one two\n", "one two"),
        ("one\u{a0}two", "one\n\ntwo"),
        ("one two", "one\ntwo"),
        ("onetwo", "one\n\ntwo"),
    ] {
        assert!(!only_breaks_added(old, new), "{old:?} -> {new:?}");
    }
    for (old, new) in [
        ("one\ntwo", "one\n\ntwo"),
        ("one\r\ntwo", "one\r\n\r\ntwo"),
        ("one  \n  two", "one  \n\n  two"),
        ("one, \t two", "one,\n\ntwo"),
        ("one, two", "one,\r\n\r\ntwo"),
    ] {
        assert!(only_breaks_added(old, new), "{old:?} -> {new:?}");
    }
}

#[test]
fn awkward_lyrics_gain_breaks_and_keep_every_other_character() {
    let long = "lanterns glow beside the harbor while paper boats drift past";
    // Five lines, one more than a slide holds, so a break is due.
    let five = "Ave Maria\ngratia plena\nDominus tecum\nbenedicta tu\nin mulieribus";
    for (name, text) in [
        (None, five.replace('\n', "\r\n")),
        (None, five.replace(' ', "\t")),
        (None, five.replace('\n', "  \n")),
        (None, five.replace('\n', "\n    ")),
        (None, format!("Sanctus\n\n\n\n{five}\n\n\nAmen\n")),
        (None, five.replace(' ', "\u{a0}")),
        (None, five.replace('a', "a\u{301}")),
        (None, five.replace(' ', " 🙏 ")),
        (Some("Verse 1"), five.to_owned()),
        (
            None,
            format!("{long}, {long}, \t {long}, {long}, {long}, {long}"),
        ),
        (
            Some("Koro"),
            format!("{long},  {long},\t{long},  \r\n  {long}, {long}, {long}  "),
        ),
    ] {
        let case = serde_json::json!({
            "kind": "Lyrics", "safe_inset": [120, 80], "header": name, "footer": null,
        });
        let new = suggest(&case, &text).unwrap_or_else(|| panic!("no break for {text:?}"));
        assert!(only_breaks_added(&text, &new), "{text:?} -> {new:?}");
        assert_eq!(suggest(&case, &new), None, "{new:?}");
    }
}
