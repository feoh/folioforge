//! txt2tags [`reader`] and [`writer`].
mod builder;
mod parser;
mod reader;
mod uri;
mod writer;

pub use reader::T2tReader;
pub use writer::T2tWriter;
