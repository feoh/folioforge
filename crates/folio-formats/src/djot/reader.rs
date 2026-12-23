//! Reader for Djot, matching Pandoc 3.14's `djot` reader.
//!
//! The reference parses with the djot library ([`blocks`] and [`inlines`]
//! build the same tree, see [`ast`]) and then applies its own conversion
//! ([`convert`]). Input is prepared as the reference command line does:
//! UTF-8 (anything else is rejected), byte-order mark and carriage returns
//! removed, tabs expanded at the configured column width (four by default) or
//! preserved literally, and a final newline ensured.
//! Behavior and limitations are documented in `docs/djot-reader.md`.
mod ast;
mod attr;
mod blocks;
pub(super) use blocks::identifier;
mod convert;
mod inlines;

use crate::md::reader::normalize_source;
use crate::registry::{FormatError, FormatOptions, Reader};
use folio_core::model::Document;
use folio_core::resource::ConversionContext;

/// The extension Pandoc 3.14 lists for `djot` input that this reader
/// implements (off by default). `sourcepos` is not implemented.
const EXTENSIONS: &[&str] = &["east_asian_line_breaks"];
const MAX_SOURCE_BYTES: usize = folio_core::resource::MAX_INPUT_BYTES as usize;

pub struct DjotReader;

impl Reader for DjotReader {
    fn supports_extension(&self, name: &str) -> bool {
        EXTENSIONS.contains(&name)
    }

    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let mut east_asian_line_breaks = false;
        for extension in &options.extensions {
            match extension.name.as_str() {
                "east_asian_line_breaks" => east_asian_line_breaks = extension.enabled,
                other => {
                    return Err(FormatError::new(
                        "djot",
                        format!("unknown extension {other:?}"),
                    ));
                }
            }
        }
        if source.len() > MAX_SOURCE_BYTES {
            return Err(FormatError::new("djot", "input exceeds the 128 MiB limit"));
        }
        let text = std::str::from_utf8(source)
            .map_err(|error| FormatError::new("djot", format!("input is not UTF-8: {error}")))?;
        let tab_stop = options.tab_stop.unwrap_or(4);
        if tab_stop == 0 {
            return Err(FormatError::new(
                "djot",
                "tab stop must be greater than zero",
            ));
        }
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let normalized = normalize_source(text, tab_stop, options.preserve_tabs)
            .map_err(|message| FormatError::new("djot", message))?;
        if normalized.len() > MAX_SOURCE_BYTES {
            return Err(FormatError::new(
                "djot",
                "normalized input exceeds the 128 MiB limit",
            ));
        }
        let mut normalized = normalized.into_owned();
        if !normalized.is_empty() && !normalized.ends_with('\n') {
            normalized.push('\n');
        }
        let mut blocks =
            read_text(&normalized).map_err(|message| FormatError::new("djot", message))?;
        if east_asian_line_breaks {
            crate::vimwiki::east_asian_blocks(&mut blocks);
        }
        let mut document = Document {
            api_version: vec![1, 23, 1, 2],
            blocks,
            ..Document::empty()
        };
        crate::md::media::resolve_embedded_images(&mut document, context, "djot")?;
        Ok(document)
    }
}

fn read_text(text: &str) -> Result<Vec<folio_core::model::Block>, String> {
    let parsed = blocks::parse(text)?;
    let mut converter = convert::Converter::new(&parsed);
    Ok(converter.blocks(&parsed.blocks))
}

#[cfg(test)]
mod tests {
    use super::{normalize_source, read_text};

    #[test]
    fn deep_nesting_is_an_error_instead_of_a_stack_overflow() {
        assert!(read_text(&format!("{}x\n", "> ".repeat(400))).is_ok());
        for marker in ["> ", "- "] {
            let error = read_text(&format!("{}x\n", marker.repeat(5000))).unwrap_err();
            assert!(error.contains("nesting exceeds 512"), "{error}");
        }
    }

    #[test]
    fn preparation_expands_tabs_and_bounds_the_result() {
        let source = "\u{feff}a\tb\r\nc";
        let source = source.strip_prefix('\u{feff}').unwrap_or(source);
        assert_eq!(normalize_source(source, 4, false).unwrap(), "a   b\nc");
        assert!(normalize_source("\ta", usize::MAX, false).is_err());
    }
}
