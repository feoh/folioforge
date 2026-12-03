//! Reader for Djot, matching Pandoc 3.14's `djot` reader.
//!
//! The reference parses with the djot library ([`blocks`] and [`inlines`]
//! build the same tree, see [`ast`]) and then applies its own conversion
//! ([`convert`]). Input is prepared as the reference command line does:
//! UTF-8 (anything else is rejected), byte-order mark and carriage returns
//! removed, tabs expanded to four-column stops, a final newline ensured.
//! Behavior and limitations are documented in `docs/djot-reader.md`.
mod ast;
mod attr;
mod blocks;
mod convert;
mod inlines;

use crate::registry::{FormatError, FormatOptions, Reader};
use folio_core::model::Document;
use folio_core::resource::ConversionContext;

/// The extension Pandoc 3.14 lists for `djot` input that this reader
/// implements (off by default). `sourcepos` is not implemented.
const EXTENSIONS: &[&str] = &["east_asian_line_breaks"];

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
        let text = std::str::from_utf8(source)
            .map_err(|error| FormatError::new("djot", format!("input is not UTF-8: {error}")))?;
        let mut blocks = read_text(&normalize(text));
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

fn read_text(text: &str) -> Vec<folio_core::model::Block> {
    let parsed = blocks::parse(text);
    let mut converter = convert::Converter::new(&parsed);
    converter.blocks(&parsed.blocks)
}

/// The reference CLI's text preparation for this reader.
fn normalize(text: &str) -> String {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut out = String::with_capacity(text.len() + 1);
    let mut column = 0;
    for ch in text.chars() {
        match ch {
            '\r' => {}
            '\t' => {
                let width = 4 - column % 4;
                out.extend(std::iter::repeat_n(' ', width));
                column += width;
            }
            '\n' => {
                out.push('\n');
                column = 0;
            }
            _ => {
                out.push(ch);
                column += 1;
            }
        }
    }
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::normalize;

    #[test]
    fn preparation_expands_tabs_and_ensures_a_final_newline() {
        assert_eq!(normalize("\u{feff}a\tb\r\nc"), "a   b\nc\n");
        assert_eq!(normalize(""), "");
    }
}
