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

impl HeaderChoice {
    /// The header to show when `default` is the plan's.
    pub(crate) fn over<'a>(&'a self, default: Option<&'a str>) -> Option<&'a str> {
        match self {
            Self::Own(text) => Some(text),
            Self::Inherit => default,
            Self::Hide => None,
        }
    }
}
