//! reStructuredText [`reader`] and [`writer`].
mod reader;
mod writer;

pub(crate) use reader::{escape_uri, is_uri};
pub use reader::{MAX_EXPANDED_BYTES, RstReader};
pub use writer::RstWriter;
