//! Text that only the operator reads.

use std::fmt;

/// Words that are never projected by themselves: prompts, labels, delivery
/// context, and a passage or verses the congregation is not shown.
///
/// It does not turn into ordinary text, so it cannot be passed where projected
/// text is expected:
///
/// ```compile_fail
/// use domain::private_text::PrivateText;
///
/// fn project(_: &str) {}
///
/// project(&PrivateText::from("Wait for the choir"));
/// ```
///
/// Showing it to the operator is asked for by name:
///
/// ```
/// use domain::private_text::PrivateText;
///
/// fn show_operator(_: &str) {}
///
/// show_operator(PrivateText::from("Wait for the choir").for_operator());
/// ```
///
/// There is no other way to its words. It cannot be written out:
///
/// ```compile_fail
/// println!("{}", domain::private_text::PrivateText::from("Wait"));
/// ```
///
/// It cannot be borrowed as text:
///
/// ```compile_fail
/// fn project(_: impl AsRef<str>) {}
///
/// project(domain::private_text::PrivateText::from("Wait"));
/// ```
///
/// It cannot become a `String`:
///
/// ```compile_fail
/// fn project(_: impl Into<String>) {}
///
/// project(domain::private_text::PrivateText::from("Wait"));
/// ```
#[derive(Clone, Default, Eq, PartialEq)]
pub struct PrivateText(String);

impl fmt::Debug for PrivateText {
    /// Leaves the words out, so that they reach no log or message.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PrivateText(..)")
    }
}

impl PrivateText {
    /// The words, for a surface only the operator sees.
    pub fn for_operator(&self) -> &str {
        &self.0
    }

    /// Whether there is nothing to read.
    pub fn is_blank(&self) -> bool {
        self.0.trim().is_empty()
    }
}

impl From<String> for PrivateText {
    fn from(text: String) -> Self {
        Self(text)
    }
}

impl From<&str> for PrivateText {
    fn from(text: &str) -> Self {
        Self(text.to_owned())
    }
}
