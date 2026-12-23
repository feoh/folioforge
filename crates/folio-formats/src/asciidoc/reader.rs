//! AsciiDoc reader.
//!
//! The grammar follows Pandoc's reader rather than Asciidoctor: markup that is
//! not well formed is text, and cross references keep the identifiers they
//! name.

mod attributes;
mod blocks;
mod header;
mod inlines;
mod session;
mod tables;

use crate::registry::{FormatError, FormatOptions, Reader};
use folio_core::model::Document;
use folio_core::resource::ConversionContext;
use session::{Session, failure};
use std::borrow::Cow;

/// Maximum size of a primary AsciiDoc source, before reader expansion.
pub const MAX_SOURCE_BYTES: usize = 1024 * 1024;
const EXTENSIONS: &[&str] = &[
    "ascii_identifiers",
    "auto_identifiers",
    "east_asian_line_breaks",
    "gfm_auto_identifiers",
];

pub struct AsciiDocReader;

fn normalize_tabs(
    source: &str,
    tab_stop: usize,
    preserve_tabs: bool,
) -> Result<Cow<'_, str>, FormatError> {
    if tab_stop == 0 {
        return Err(FormatError::new(
            "asciidoc",
            "tab stop must be greater than zero",
        ));
    }
    if !source.contains('\r') && !source.contains('\t') && !source.starts_with('\u{feff}') {
        return Ok(Cow::Borrowed(source));
    }
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let mut normalized = String::with_capacity(source.len());
    let mut column = 0usize;
    for ch in source.chars() {
        if ch == '\r' {
            continue;
        }
        if ch == '\t' && !preserve_tabs {
            let spaces = tab_stop - column % tab_stop;
            if normalized.len().saturating_add(spaces) > MAX_SOURCE_BYTES {
                return Err(FormatError::new(
                    "asciidoc",
                    "expanded source exceeds the 1 MiB reader limit",
                ));
            }
            normalized.extend(std::iter::repeat_n(' ', spaces));
            column = column.saturating_add(spaces);
        } else {
            if normalized.len().saturating_add(ch.len_utf8()) > MAX_SOURCE_BYTES {
                return Err(FormatError::new(
                    "asciidoc",
                    "normalized source exceeds the 1 MiB reader limit",
                ));
            }
            normalized.push(ch);
            if ch == '\n' {
                column = 0;
            } else {
                column = column.saturating_add(1);
            }
        }
    }
    Ok(Cow::Owned(normalized))
}

impl Reader for AsciiDocReader {
    fn supports_extension(&self, name: &str) -> bool {
        EXTENSIONS.contains(&name)
    }

    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        if source.len() > MAX_SOURCE_BYTES {
            return Err(failure("source exceeds the 1 MiB reader limit"));
        }
        let source = std::str::from_utf8(source)
            .map_err(|error| failure(format!("input is not valid UTF-8: {error}")))?;
        let source = normalize_tabs(source, options.tab_stop.unwrap_or(4), options.preserve_tabs)?;
        let east_asian_line_breaks = east_asian_line_breaks(options)?;
        let mut session = Session::new(context, source.len());
        let (header, mut blocks) = blocks::document(&source, &mut session)?;
        session.resolve_counters(&mut blocks);
        session.resolve_references(&mut blocks)?;
        if east_asian_line_breaks {
            crate::vimwiki::east_asian_blocks(&mut blocks);
        }
        let mut metadata = session.metadata();
        metadata.extend(header);
        let document = Document {
            api_version: vec![1, 23, 1, 2],
            metadata,
            blocks,
            media_references: session.media_references,
            media: session.media,
            ..Document::empty()
        };
        match context.validate_document(&document).into_iter().next() {
            Some(diagnostic) => Err(failure(diagnostic.to_string())),
            None => Ok(document),
        }
    }
}

/// Pandoc lists the identifier extensions for AsciiDoc but they change nothing.
fn east_asian_line_breaks(options: &FormatOptions) -> Result<bool, FormatError> {
    let mut enabled = false;
    for extension in &options.extensions {
        if !EXTENSIONS.contains(&extension.name.as_str()) {
            return Err(failure(format!("unknown extension {:?}", extension.name)));
        }
        if extension.name == "east_asian_line_breaks" {
            enabled = extension.enabled;
        }
    }
    Ok(enabled)
}
