//! Textile [`reader`] and [`writer`].
mod ascii;
mod category;
pub(crate) mod entities;
mod html;
mod reader;
mod writer;

pub use reader::{TextileReader, read};
pub use writer::TextileWriter;
