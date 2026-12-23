//! JATS article and BITS book adapters.

mod reader;
#[cfg(test)]
mod reader_tests;
mod writer;

pub use reader::JatsReader;
pub use writer::{JatsProfile, JatsWriter};
