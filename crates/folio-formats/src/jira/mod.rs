//! Native reader and writer for Jira wiki markup.
mod dialect;
mod entities;
mod inline;
mod reader;
mod writer;

pub use reader::{JiraReader, MAX_SOURCE_BYTES, read, read_with_options};
pub use writer::JiraWriter;
