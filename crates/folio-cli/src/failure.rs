//! Reasons a conversion stops, with the exit status Pandoc 3.14 gives them.

/// A message and an exit status.
#[derive(Debug)]
pub(crate) struct Failure {
    pub message: String,
    pub status: i32,
    /// Whether to point to `--help`.
    pub suggest_help: bool,
}

impl Failure {
    pub(crate) fn new(status: i32, message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            status,
            suggest_help: false,
        }
    }
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self::new(1, message)
    }
}

/// The command line itself is wrong.
pub(crate) fn usage(message: impl Into<String>) -> Failure {
    Failure {
        suggest_help: true,
        ..Failure::new(6, message)
    }
}

/// The value of an option is wrong.
pub(crate) fn option(message: impl Into<String>) -> Failure {
    Failure::new(6, message)
}

/// The conversion asks for a filter.
pub(crate) fn filter(name: &str) -> Failure {
    Failure::new(
        83,
        format!("cannot run filter {name:?}: Folioforge does not support filters or Lua scripts"),
    )
}

/// A format is a Lua script.
pub(crate) fn lua_format(name: &str) -> Failure {
    Failure::new(
        84,
        format!("cannot use {name:?}: Folioforge does not support Lua formats"),
    )
}

/// Whether Pandoc would fetch a file with this name. Drive letters are no
/// schemes.
pub(crate) fn is_address(name: &str) -> bool {
    name.starts_with("//")
        || name.split_once(':').is_some_and(|(scheme, _)| {
            scheme.len() > 1
                && scheme.starts_with(|first: char| first.is_ascii_alphabetic())
                && scheme
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric() || "+-.".contains(character))
                && !scheme.eq_ignore_ascii_case("file")
        })
}

/// A file the conversion needs is not where it was looked for.
pub(crate) fn not_found(name: &str) -> Failure {
    if is_address(name) {
        return Failure::new(
            61,
            format!("Could not fetch {name}: only local files are read"),
        );
    }
    Failure::new(99, format!("File '{name}' not found in resource path"))
}
