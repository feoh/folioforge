//! Reader for TWiki markup, matching Pandoc 3.14's `twiki` reader.
//!
//! The grammar lives in [`dialect`]; this module adapts input bytes the way
//! the reference CLI does (UTF-8 with BOM removal, carriage returns dropped,
//! tabs expanded to four-column stops, final newlines ensured) and applies
//! the format's extensions.
mod autolink;
mod builder;
mod dialect;
pub(crate) mod entities;
mod identifiers;

use crate::registry::{FormatError, FormatOptions, Reader};
use folio_core::model::Document;
use folio_core::resource::ConversionContext;
use identifiers::{IdentifierStyle, Identifiers};

/// Extensions Pandoc 3.14 lists for `twiki`. `smart` and
/// `ascii_identifiers` may only be disabled; enabling them is rejected
/// rather than silently ignored.
const EXTENSIONS: &[&str] = &[
    "ascii_identifiers",
    "auto_identifiers",
    "east_asian_line_breaks",
    "gfm_auto_identifiers",
    "smart",
];

pub struct TwikiReader;

impl Reader for TwikiReader {
    fn supports_extension(&self, name: &str) -> bool {
        EXTENSIONS.contains(&name)
    }

    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        _context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let style = identifier_style(options)?;
        let text = std::str::from_utf8(source)
            .map_err(|error| FormatError::new("twiki", format!("input is not UTF-8: {error}")))?;
        read_text(text, style)
    }
}

fn identifier_style(options: &FormatOptions) -> Result<IdentifierStyle, FormatError> {
    let mut auto = true;
    let mut gfm = false;
    for extension in &options.extensions {
        match extension.name.as_str() {
            "auto_identifiers" => auto = extension.enabled,
            "gfm_auto_identifiers" => gfm = extension.enabled,
            "east_asian_line_breaks" => {}
            "smart" | "ascii_identifiers" if !extension.enabled => {}
            "smart" | "ascii_identifiers" => {
                return Err(FormatError::new(
                    "twiki",
                    format!("extension {:?} is not implemented", extension.name),
                ));
            }
            other => {
                return Err(FormatError::new(
                    "twiki",
                    format!("unknown extension {other:?}"),
                ));
            }
        }
    }
    Ok(match (auto, gfm) {
        (false, _) => IdentifierStyle::Disabled,
        (true, false) => IdentifierStyle::Pandoc,
        (true, true) => IdentifierStyle::Gfm,
    })
}

fn read_text(text: &str, style: IdentifierStyle) -> Result<Document, FormatError> {
    let text = normalize_source(text);
    let mut parser = dialect::Parser::new(&text, Identifiers::new(style));
    let blocks = parser.document().map_err(|failure| match failure {
        dialect::Fail::Backtrack => FormatError::new(
            "twiki",
            "unexpected input: the TWiki source cannot be parsed (an HTML-style \
             element such as <b> or <code> may span a blank line)",
        ),
        dialect::Fail::TooDeep => FormatError::new(
            "twiki",
            format!(
                "unexpected nesting deeper than {} levels",
                dialect::MAX_NESTING
            ),
        ),
    })?;
    Ok(Document {
        api_version: vec![1, 23, 1, 2],
        blocks,
        ..Document::empty()
    })
}

/// Reference input preparation: drop a BOM and every carriage return,
/// expand tabs to four-column stops line by line, and end with two newlines.
fn normalize_source(text: &str) -> String {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut out = String::with_capacity(text.len() + 2);
    for line in text.split_inclusive('\n') {
        let mut column = 0;
        for ch in line.chars().filter(|ch| *ch != '\r') {
            if ch == '\t' {
                let width = 4 - column % 4;
                out.extend(std::iter::repeat_n(' ', width));
                column += width;
            } else if ch == '\n' {
                out.push(ch);
            } else {
                out.push(ch);
                column += 1;
            }
        }
    }
    let trailing = out.chars().rev().take_while(|ch| *ch == '\n').count();
    for _ in trailing..2 {
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_normalization_matches_reference_cli() {
        assert_eq!(normalize_source("\u{feff}a\tb\r\n\tc"), "a   b\n    c\n\n");
        assert_eq!(normalize_source(""), "\n\n");
        assert_eq!(normalize_source("x\n\n\n"), "x\n\n\n");
    }
}
