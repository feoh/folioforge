//! CommonMark-family input and output adapters.
mod attributes;
mod blocks;
pub(crate) mod east_asian;
pub(crate) mod emoji;
mod entities;
mod inlines;
mod reader;
mod scan;

pub use reader::CommonMarkReader;
use reader::Extensions;
pub(crate) use scan::decode_entity;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Profile {
    CommonMark,
    CommonMarkX,
    Gfm,
}
