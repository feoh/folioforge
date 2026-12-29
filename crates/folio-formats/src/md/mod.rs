//! Markdown reader profiles, the writers, and the format-registry adapters.

pub(crate) mod media;
pub(crate) mod parser;
pub(crate) mod reader;
pub mod writer;
pub(crate) mod yaml;

pub use yaml::{WholeNumbers, normalize_plain_numbers};

pub use reader::MarkdownReader;
