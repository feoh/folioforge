//! Native Pandoc XML AST reader and writer.
#[path = "xmlast/mod.rs"]
mod writer;

pub mod reader;
pub use writer::XmlAstWriter;
