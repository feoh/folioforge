//! Reader for BSD mdoc manual pages, matching Pandoc 3.14's `mdoc` reader.
//!
//! The mdoc semantic macros (`Nm`, `Fl`, `Ar`, `Xr`, `Bl`/`It`, ...) map to
//! typed inlines and blocks rather than to roff font changes, so this
//! module is independent of any `man` macro handling. Input is prepared the
//! way the reference CLI does (UTF-8 with BOM removal, carriage returns
//! dropped, tabs expanded to four-column stops).
mod blocks;
mod escape;
mod inlines;
mod lex;
mod macros;
mod markers;

use crate::registry::{FormatError, FormatOptions, Reader};
use folio_core::model::Document;
use folio_core::resource::ConversionContext;
use std::fmt;

/// Extensions Pandoc 3.14 lists for `mdoc`. `east_asian_line_breaks` has no
/// observable effect: the reader joins lines with spaces, never soft breaks.
pub const EXTENSIONS: &[&str] = &["east_asian_line_breaks"];

pub struct MdocReader;

impl Reader for MdocReader {
    fn supports_extension(&self, name: &str) -> bool {
        EXTENSIONS.contains(&name)
    }

    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        _context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        for extension in &options.extensions {
            if !EXTENSIONS.contains(&extension.name.as_str()) {
                return Err(FormatError::new(
                    "mdoc",
                    format!("unknown extension {:?}", extension.name),
                ));
            }
        }
        let text = std::str::from_utf8(source)
            .map_err(|error| FormatError::new("mdoc", format!("input is not UTF-8: {error}")))?;
        read_text(text).map_err(|error| FormatError::new("mdoc", error.to_string()))
    }
}

/// A syntax error at a source line; the reference rejects the same inputs.
#[derive(Clone, Debug, PartialEq)]
struct ParseError {
    line: usize,
    message: String,
}

impl ParseError {
    fn new(line: usize, message: impl Into<String>) -> Self {
        Self {
            line,
            message: message.into(),
        }
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

fn read_text(text: &str) -> Result<Document, ParseError> {
    let source = normalize_source(text);
    let lines = lex::lex(&source)?;
    let mut parser = blocks::Parser::new(lines);
    let metadata = parser.prologue()?;
    let mut blocks = parser.document()?;
    markers::resolve_blocks(&mut blocks);
    Ok(Document {
        api_version: vec![1, 23, 1, 2],
        metadata,
        blocks,
        ..Document::empty()
    })
}

/// Reference input preparation: drop a BOM and every carriage return and
/// expand tabs to four-column stops line by line.
fn normalize_source(text: &str) -> String {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut out = String::with_capacity(text.len());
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
                out.push(ch);
                column = 0;
            }
            _ => {
                out.push(ch);
                column += 1;
            }
        }
    }
    out
}
