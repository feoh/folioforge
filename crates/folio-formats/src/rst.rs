//! reStructuredText [`reader`] and [`writer`].
mod reader;
mod writer;

pub use reader::{MAX_EXPANDED_BYTES, RstReader};
pub(crate) use reader::{escape_uri, is_uri};
pub use writer::RstWriter;
