//! Muse (Emacs Muse and Text::Amuse) [`reader`] and [`writer`].
mod builder;
mod grammar;
mod identifiers;
mod notes;
mod reader;
mod writer;

pub use reader::{MuseReader, READER_EXTENSIONS};
pub use writer::MuseWriter;
