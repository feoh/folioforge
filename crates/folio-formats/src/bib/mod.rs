//! BibTeX and BibLaTeX bibliography readers and writers.
//!
//! Entries are kept as CSL items in the document's `references` metadata.
//! Neither direction renders citations.

mod compose;
mod latex;
mod names;
mod parse;
mod reader;
mod reference;
mod sentence_case;
mod title_case;
mod writer;

use folio_core::model::MetaValue;
pub use reader::{BiblatexReader, BibtexReader};
pub use writer::{BiblatexWriter, BibtexWriter};

#[derive(Clone, Copy)]
enum Profile {
    Bibtex,
    Biblatex,
}

impl Profile {
    fn name(self) -> &'static str {
        match self {
            Self::Bibtex => "bibtex",
            Self::Biblatex => "biblatex",
        }
    }
}

/// A person in plain text, as `First von Last`, `von Last, First` or
/// `von Last, Jr, First`.
pub(crate) fn person_name(text: &str) -> MetaValue {
    names::plain_name(text)
}
