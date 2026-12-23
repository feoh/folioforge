//! Reader for WikiCreole 1.0 markup, matching Pandoc 3.14's `creole` reader.
//!
//! The source is first normalised the way the reference command line prepares
//! text input (byte-order mark and carriage returns removed, tabs expanded to
//! four-column stops, a final newline ensured); [`dialect`] then applies the
//! Creole block and inline rules.
mod dialect;
mod inlines;
pub(crate) mod uri;

use crate::registry::{FormatError, FormatOptions, Reader};
use folio_core::model::Document;
use folio_core::resource::ConversionContext;

/// Default tab stop used by the reference when expanding tabs in text input.
const TAB_STOP: usize = 4;
const MAX_NORMALIZED_SOURCE_BYTES: usize = 128 * 1024 * 1024;

pub struct CreoleReader;

impl Reader for CreoleReader {
    /// `east_asian_line_breaks` only removes soft breaks, and this reader
    /// never produces them, so either setting yields the same document.
    fn supports_extension(&self, name: &str) -> bool {
        name == "east_asian_line_breaks"
    }

    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        _context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let source = std::str::from_utf8(source)
            .map_err(|error| FormatError::new("creole", format!("input is not UTF-8: {error}")))?;
        read_with_options(
            source,
            options.tab_stop.unwrap_or(TAB_STOP),
            options.preserve_tabs,
        )
    }
}

/// Parse Creole source into a document.
pub fn read(source: &str) -> Result<Document, FormatError> {
    read_with_options(source, TAB_STOP, false)
}

fn read_with_options(
    source: &str,
    tab_stop: usize,
    preserve_tabs: bool,
) -> Result<Document, FormatError> {
    if tab_stop == 0 {
        return Err(FormatError::new(
            "creole",
            "tab stop must be greater than zero",
        ));
    }
    if source.len() > MAX_NORMALIZED_SOURCE_BYTES {
        return Err(FormatError::new(
            "creole",
            "source exceeds the 128 MiB reader limit",
        ));
    }
    let text: Vec<char> = normalize_source(source, tab_stop, preserve_tabs)?
        .chars()
        .collect();
    let blocks = dialect::Parser::new(&text)
        .document()
        .map_err(|error| match error {
            dialect::Error::Syntax(error) => {
                FormatError::new("creole", syntax_error_message(&text, &error))
            }
            dialect::Error::TooDeep => FormatError::new(
                "creole",
                "inline markup or lists are nested too deeply to read safely",
            ),
        })?;
    Ok(Document {
        api_version: vec![1, 23, 1, 2],
        blocks,
        ..Document::empty()
    })
}

fn normalize_source(
    source: &str,
    tab_stop: usize,
    preserve_tabs: bool,
) -> Result<String, FormatError> {
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let mut normalized = String::with_capacity(source.len() + 1);
    for line in source.split_inclusive('\n') {
        let line = line.strip_suffix('\n').unwrap_or(line);
        let mut column = 0;
        for c in line.chars() {
            match c {
                '\r' => {}
                '\t' => {
                    if preserve_tabs {
                        normalized.push('\t');
                        column += 1;
                        continue;
                    }
                    let width = tab_stop - column % tab_stop;
                    if normalized.len().saturating_add(width) > MAX_NORMALIZED_SOURCE_BYTES {
                        return Err(FormatError::new(
                            "creole",
                            "normalized source exceeds the 128 MiB reader limit",
                        ));
                    }
                    normalized.extend(std::iter::repeat_n(' ', width));
                    column += width;
                }
                other => {
                    normalized.push(other);
                    column += 1;
                }
            }
        }
        normalized.push('\n');
    }
    Ok(normalized)
}

/// Format a syntax error with the reference's line/column convention.
fn syntax_error_message(text: &[char], error: &dialect::ParseError) -> String {
    let position = error.position.min(text.len());
    let line_start = text[..position]
        .iter()
        .rposition(|&c| c == '\n')
        .map_or(0, |newline| newline + 1);
    let line_number = text[..line_start].iter().filter(|&&c| c == '\n').count() + 1;
    let column = position - line_start + 1;
    let line_end = text[line_start..]
        .iter()
        .position(|&c| c == '\n')
        .map_or(text.len(), |offset| line_start + offset);
    let line: String = text[line_start..line_end].iter().collect();
    format!(
        "Error at (line {line_number}, column {column}):\n{}\n{line}\n{:>column$}",
        error.message, "^"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_line_endings_tabs_and_final_newline() {
        assert_eq!(normalize_source("", TAB_STOP, false).unwrap(), "");
        assert_eq!(
            normalize_source("\u{feff}a\r\nb", TAB_STOP, false).unwrap(),
            "a\nb\n"
        );
        assert_eq!(
            normalize_source("a\tbc\td\n\tx", TAB_STOP, false).unwrap(),
            "a   bc  d\n    x\n"
        );
        assert_eq!(
            normalize_source("a\rb\n\n", TAB_STOP, false).unwrap(),
            "ab\n\n"
        );
        assert!(normalize_source("\t", usize::MAX, false).is_err());
    }
}
