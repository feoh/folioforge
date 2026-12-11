//! Native Pandoc XML AST reader and writer.
#[path = "xmlast/writer.rs"]
mod writer;

pub mod reader;
pub use writer::XmlAstWriter;
