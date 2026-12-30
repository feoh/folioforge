//! Reasons a conversion stops, with the exit status Pandoc 3.14 gives them.

use folio_core::named_file::FetchError;
use std::path::Path;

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

/// A file that an option or the document names cannot be read.
pub(crate) fn fetch(name: &Path, kind: &str, error: FetchError) -> Failure {
    let name = name.display();
    match error {
        FetchError::Remote => remote(&name.to_string()),
        FetchError::Missing(path) => not_found(&path),
        FetchError::TooLarge => {
            Failure::new(1, format!("{kind} {name} exceeds the limit for its size"))
        }
        FetchError::Unreadable(error) => {
            Failure::new(1, format!("cannot read {kind} {name}: {error}"))
        }
    }
}

/// A file would have to be fetched.
pub(crate) fn remote(name: &str) -> Failure {
    Failure::new(
        61,
        format!("Could not fetch {name}: only local files are read"),
    )
}

/// A file the conversion needs is not where it was looked for. Pandoc opens an
/// absolute path itself, so its absence is an ordinary failure.
pub(crate) fn not_found(path: &Path) -> Failure {
    let name = path.display();
    if path.is_absolute() || path.starts_with("/") {
        return Failure::new(1, format!("{name}: there is no such file"));
    }
    Failure::new(99, format!("File '{name}' not found in resource path"))
}
