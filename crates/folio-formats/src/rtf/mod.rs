//! RTF reader and writer.

mod charset;
mod reader;
mod tokens;
pub(crate) mod writer;

pub use reader::RtfReader;
pub use writer::RtfWriter;

const FORMAT: &str = "rtf";
