//! Markdown reader profiles, the writers, and the format-registry adapters.

pub(crate) mod media;
pub(crate) mod parser;
pub(crate) mod reader;
pub mod writer;
pub(crate) mod yaml;

pub use yaml::normalize_and_mark;

pub use reader::MarkdownReader;
