//! Format readers, writers, and their registry.
//!
//! This crate may depend on `folio-core`, but not on `folio-cli`.

/// Number of input format names in the pinned Pandoc 3.14 reference inventory.
pub const REFERENCE_INPUT_FORMAT_COUNT: usize = 52;
/// Number of output format names in the pinned Pandoc 3.14 reference inventory.
pub const REFERENCE_OUTPUT_FORMAT_COUNT: usize = 77;
