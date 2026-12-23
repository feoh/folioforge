//! EPUB package reader and writers.
mod chapters;
pub mod chunked_html;
mod highlighting;
mod html4;
mod media;
mod metadata;
mod mime;
mod navigation;
mod page;
mod raw_html;
mod reader;
mod relators;
mod walk;
pub mod writer;
mod xml;
pub use reader::EpubReader;
