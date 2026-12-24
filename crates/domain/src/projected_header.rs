//! The projected header setting that Library entries and Mass items share.

/// Which header a response or Responsorial Psalm projects.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum HeaderChoice {
    /// The plan's default.
    #[default]
    Inherit,
    /// None.
    Hide,
    /// This text, which is not blank.
    Own(String),
}
