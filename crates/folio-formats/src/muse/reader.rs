//! Reader for Muse (Emacs Muse and Text::Amuse), matching Pandoc 3.14's
//! `muse` reader.
//!
//! Input is prepared the way the reference CLI prepares text (UTF-8 with
//! the byte-order mark and carriage returns removed, tabs expanded to a tab
//! stop of 4, a final newline ensured and one more appended), parsed by
//! [`super::grammar`], and footnote references are resolved against the
//! final note definitions. Behaviour and limitations are documented in
//! `docs/muse-reader.md`.
use super::grammar::{Abort, MAX_DEPTH, Parser};
use super::notes::Notes;
use crate::registry::{FormatError, FormatOptions, Reader};
use crate::tiki::identifiers::IdentifierOptions;
use folio_core::model::{Document, MetaValue};
use folio_core::resource::ConversionContext;

/// Reader extensions Pandoc 3.14 lists for `muse`.
pub const READER_EXTENSIONS: &[&str] = &[
    "amuse",
    "ascii_identifiers",
    "auto_identifiers",
    "east_asian_line_breaks",
    "gfm_auto_identifiers",
];

/// The grammar recurses once per block; parsing runs on a thread whose
/// stack fits [`MAX_DEPTH`] nested rules. Only touched pages are committed.
const PARSER_STACK_BYTES: usize = 1 << 30;

pub struct MuseReader;

#[derive(Clone, Copy, Debug)]
struct MuseOptions {
    amuse: bool,
    identifiers: IdentifierOptions,
    east_asian_line_breaks: bool,
}

impl Reader for MuseReader {
    fn supports_extension(&self, name: &str) -> bool {
        READER_EXTENSIONS.contains(&name)
    }

    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        _context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let options = muse_options(options)?;
        let text = std::str::from_utf8(source)
            .map_err(|error| FormatError::new("muse", format!("input is not UTF-8: {error}")))?;
        let text = normalize_source(text);
        std::thread::Builder::new()
            .name("muse-reader".into())
            .stack_size(PARSER_STACK_BYTES)
            .spawn(move || read_text(&text, options))
            .map_err(|error| {
                FormatError::new("muse", format!("cannot start the Muse parser: {error}"))
            })?
            .join()
            .unwrap_or_else(|_| {
                Err(FormatError::new(
                    "muse",
                    "internal error in the Muse parser",
                ))
            })
    }
}

/// Apply ordered extension overrides to the `muse` defaults.
fn muse_options(options: &FormatOptions) -> Result<MuseOptions, FormatError> {
    let mut muse = MuseOptions {
        amuse: true,
        identifiers: IdentifierOptions {
            auto: true,
            gfm: false,
            ascii: false,
        },
        east_asian_line_breaks: false,
    };
    for extension in &options.extensions {
        let enabled = extension.enabled;
        match extension.name.as_str() {
            "amuse" => muse.amuse = enabled,
            "auto_identifiers" => muse.identifiers.auto = enabled,
            "gfm_auto_identifiers" => muse.identifiers.gfm = enabled,
            "ascii_identifiers" => muse.identifiers.ascii = enabled,
            "east_asian_line_breaks" => muse.east_asian_line_breaks = enabled,
            other => {
                return Err(FormatError::new(
                    "muse",
                    format!("unknown extension {other:?}"),
                ));
            }
        }
    }
    Ok(muse)
}

fn read_text(text: &str, options: MuseOptions) -> Result<Document, FormatError> {
    let parsed = Parser::new(text, options.amuse, options.identifiers)
        .document()
        .map_err(|failure| {
            let message = match failure.abort {
                None => format!(
                    "Error at (line {}, column {}): unexpected input; the Muse source \
                     cannot be parsed",
                    failure.line, failure.column
                ),
                Some(Abort::TooDeep) => format!(
                    "unexpected nesting: more than {MAX_DEPTH} nested Muse rules (blocks \
                     within one section count as nested)"
                ),
                Some(Abort::TooComplex) => {
                    "unexpected input: the Muse source needs too much backtracking".to_owned()
                }
                Some(Abort::NoProgress) => format!(
                    "unexpected end of input near line {}, column {}: an unterminated element \
                     (such as <verse>) repeats without consuming input; Pandoc 3.14 does not \
                     terminate on this source",
                    failure.line, failure.column
                ),
                Some(Abort::Internal) => "internal error in the Muse parser".to_owned(),
            };
            FormatError::new("muse", message)
        })?;
    let too_large = |_| FormatError::new("muse", "footnotes expand to too large a document");
    let mut notes = Notes::new(parsed.notes);
    let mut document = Document {
        api_version: vec![1, 23, 1, 2],
        ..Document::empty()
    };
    for (key, value) in parsed.meta {
        let value = notes.meta(MetaValue::Inlines(value)).map_err(too_large)?;
        document.metadata.insert(key, value);
    }
    document.blocks = notes.blocks(parsed.blocks).map_err(too_large)?;
    if options.east_asian_line_breaks {
        for value in document.metadata.values_mut() {
            crate::vimwiki::east_asian_meta(value);
        }
        crate::vimwiki::east_asian_blocks(&mut document.blocks);
    }
    Ok(document)
}

/// Reference input preparation: drop a BOM and every carriage return,
/// expand tabs to four-column stops line by line, ensure a final newline
/// and append one more.
fn normalize_source(text: &str) -> String {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut out = String::with_capacity(text.len() + 2);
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
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_normalization_matches_reference_cli() {
        assert_eq!(normalize_source("\u{feff}a\tb\r\n\tc"), "a   b\n    c\n\n");
        assert_eq!(normalize_source(""), "\n\n");
        assert_eq!(normalize_source("x\n\n"), "x\n\n\n");
    }
}
