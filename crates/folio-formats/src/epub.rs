//! EPUB package reader and writer adapters.
mod mime;
mod reader;
mod walk;
pub mod writer;
pub use reader::EpubReader;
