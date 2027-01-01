//! Format readers, writers, and their registry.
//!
//! This crate may depend on `folio-core`, but not on `folio-cli`.

/// Number of input format names in the pinned Pandoc 3.14 reference inventory.
pub const REFERENCE_INPUT_FORMAT_COUNT: usize = 52;
/// Number of output format names in the pinned Pandoc 3.14 reference inventory.
pub const REFERENCE_OUTPUT_FORMAT_COUNT: usize = 77;

mod ansi;
pub mod ascii;
pub mod asciidoc;
pub mod bbcode;
pub mod beamer;
pub mod bib;
mod clock;
pub mod common;
pub mod context;
pub mod creole;
pub mod csl;
pub mod data_files;
pub mod delim;
pub mod djot;
pub mod docbook;
pub mod docx;
pub mod dokuwiki;
pub mod endnote;
pub mod epub;
pub mod extensions;
pub mod fb2;
pub mod haddock;
pub mod highlight;
pub mod html;
pub mod icml;
mod image_size;
pub mod ipynb;
pub mod jats;
pub mod jira;
/// Versioned Pandoc JSON interchange reader and writer.
pub mod json;
mod language;
pub mod latex;
pub mod layout;
#[cfg(test)]
mod linear_time;
pub mod man;
pub mod markdown;
pub mod math;
mod math_ends;
pub mod md;
pub mod mdoc;
pub mod mediawiki;
pub mod ms;
mod muse;
pub mod native;
pub mod notices;
pub mod odt;
pub mod office_package;
mod office_parts;
pub mod opendocument;
pub mod opml;
pub mod org;
pub mod package;
pub mod passes;
pub mod pdf;
pub mod plain;
pub mod pod;
pub mod pptx;
pub mod registry;
mod repetition;
pub mod ris;
pub mod roff;
pub mod rst;
pub mod rtf;
pub mod slides;
mod source_place;
pub mod t2t;
mod tab_options;
mod table_fill;
pub mod tei;
pub mod template;
mod tex_layout;
pub mod texinfo;
pub mod texmath;
pub mod textile;
pub mod tiki;
pub mod twiki;
pub mod typst;
pub mod vimdoc;
pub mod vimwiki;
pub mod walk;
mod wiki;
pub mod word_parts;
pub mod writer;
pub mod xlsx;
pub(crate) mod xml_doc;
pub(crate) mod xml_tree;
pub mod xmlast;
pub mod xwiki;
pub mod zimwiki;

/// Metadata values accepted by templates and the document interchange model.
pub use folio_core::model::MetaValue;
/// Per-conversion capability context used by reader and writer adapters.
pub use folio_core::resource::{ConversionContext, ResourceOptions};
