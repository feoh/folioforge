//! FictionBook 2 (FB2) reader and writer.

mod reader;
#[cfg(test)]
mod reader_tests;
pub mod writer;

pub use reader::Fb2Reader;
