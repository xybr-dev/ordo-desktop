//! How History says what differs between two states of an entry.

/// One difference: the short line for its History row, and the whole of it.
pub(crate) type Change = (&'static str, String);

pub(crate) fn quoted(text: &str) -> String {
    if text.is_empty() {
        "nothing".to_owned()
    } else if text.trim().is_empty() {
        "only blank space".to_owned()
    } else {
        format!("\u{201c}{text}\u{201d}")
    }
}

pub(crate) fn said(label: &str, version: &str, current: &str) -> String {
    format!("{label}: {version} in this version, {current} now.")
}
