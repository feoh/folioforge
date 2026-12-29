//! CommonMark-family input and output adapters.
mod attributes;
mod blocks;
pub(crate) mod closing;
pub(crate) mod east_asian;
pub(crate) mod emoji;
pub(crate) mod entities;
pub(crate) use entities::named_entity;
mod inlines;
pub(crate) mod media;
mod reader;
mod scan;
mod source_pos;

pub use reader::CommonMarkReader;
use reader::Extensions;
pub(crate) use scan::{decode_entity, rebase_target};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Profile {
    CommonMark,
    CommonMarkX,
    Gfm,
}

/// The text of a named character reference such as `amp`.
pub(crate) fn decode_named_entity(name: &str) -> Option<String> {
    let reference = format!("&{name};");
    scan::decode_entity(&reference)
        .filter(|(_, length)| *length == reference.len())
        .map(|(text, _)| text)
}
