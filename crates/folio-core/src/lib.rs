//! Core document model and conversion contracts for Folioforge.
//!
//! This crate must not depend on `folio-formats` or `folio-cli`.

/// Version of the Pandoc-compatible document representation implemented here.
pub const DOCUMENT_MODEL_VERSION: &str = "0.1.0";

pub mod media_types;
pub mod model;
pub mod named_file;
pub mod resource;
