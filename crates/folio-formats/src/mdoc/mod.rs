//! Reader for BSD mdoc manual pages, matching Pandoc 3.14's `mdoc` reader.
//!
//! The mdoc semantic macros (`Nm`, `Fl`, `Ar`, `Xr`, `Bl`/`It`, ...) map to
//! typed inlines and blocks rather than to roff font changes, so this
//! module is independent of any `man` macro handling. Input is prepared the
//! way the reference CLI does (UTF-8 with BOM removal, carriage returns
//! dropped, configurable tab expansion or literal-tab preservation).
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
pub const MAX_SOURCE_BYTES: usize = folio_core::resource::MAX_INPUT_BYTES as usize;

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
        if source.len() > MAX_SOURCE_BYTES {
            return Err(FormatError::new("mdoc", "input exceeds the 128 MiB limit"));
        }
        let text = std::str::from_utf8(source)
            .map_err(|error| FormatError::new("mdoc", format!("input is not UTF-8: {error}")))?;
        let tab_stop = options.tab_stop.unwrap_or(4);
        if tab_stop == 0 {
            return Err(FormatError::new(
                "mdoc",
                "tab stop must be greater than zero",
            ));
        }
        let normalized = normalize_source(text, tab_stop, options.preserve_tabs)
            .map_err(|message| FormatError::new("mdoc", message))?;
        read_normalized_text(&normalized)
            .map_err(|error| FormatError::new("mdoc", error.to_string()))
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

fn read_normalized_text(source: &str) -> Result<Document, ParseError> {
    let lines = lex::lex(source)?;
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

/// Reference input preparation: drop a BOM and every carriage return, then
/// expand tabs at the selected column stops unless literal preservation is on.
fn normalize_source(text: &str, tab_stop: usize, preserve_tabs: bool) -> Result<String, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut out = String::with_capacity(text.len());
    let mut column = 0;
    for ch in text.chars() {
        match ch {
            '\r' => {}
            '\t' if preserve_tabs => out.push(ch),
            '\t' => {
                let width = tab_stop - column % tab_stop;
                if width > MAX_SOURCE_BYTES.saturating_sub(out.len()) {
                    return Err("normalized input exceeds the 128 MiB limit".into());
                }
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
        if out.len() > MAX_SOURCE_BYTES {
            return Err("normalized input exceeds the 128 MiB limit".into());
        }
    }
    Ok(out)
}
