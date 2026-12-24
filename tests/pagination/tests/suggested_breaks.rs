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

/// Whether `new` is `old` with only line breaks added, each possibly in place of
/// whitespace.
fn only_breaks_added(old: &str, new: &str) -> bool {
    let mut old = old.chars().peekable();
    for character in new.chars() {
        if old.next_if_eq(&character).is_some() || matches!(character, '\r' | '\n') {
            continue;
        }
        while old.next_if(|next| next.is_whitespace()).is_some() {}
        if old.next_if_eq(&character).is_none() {
            return false;
        }
    }
    old.all(char::is_whitespace)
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
