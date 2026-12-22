//! WordprocessingML adapters: the DOCX reader and writer.
pub mod reader;
pub mod writer;

pub use reader::DocxReader;

#[cfg(test)]
mod writer_tests;
