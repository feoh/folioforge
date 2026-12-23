//! Native reader and writer for MediaWiki syntax.
mod dialect;
mod inlines;
mod languages;
mod lexicon;
mod reader;
mod table;
mod writer;

pub use reader::MediaWikiReader;
pub use writer::MediaWikiWriter;
