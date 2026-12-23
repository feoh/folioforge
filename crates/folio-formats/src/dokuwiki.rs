//! Native reader and writer for DokuWiki syntax.
mod blocks;
pub(crate) mod builder;
pub(crate) mod entities;
mod inlines;
mod links;
mod reader;
pub(crate) mod uri;
mod writer;

pub use reader::DokuWikiReader;
pub use writer::DokuWikiWriter;
