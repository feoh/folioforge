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
use crate::extensions::Extensions;
use crate::registry::{FormatError, FormatOptions, Reader};
use crate::tiki::identifiers::IdentifierOptions;
use folio_core::model::{Block, Document, MetaValue};
use folio_core::resource::ConversionContext;

/// The grammar recurses once per block; parsing runs on a thread whose
/// stack fits [`MAX_DEPTH`] nested rules. Only touched pages are committed.
const PARSER_STACK_BYTES: usize = 1 << 30;
const MAX_NORMALIZED_SOURCE_BYTES: usize = 128 * 1024 * 1024;

pub struct MuseReader;

#[derive(Clone, Copy, Debug)]
struct MuseOptions {
    tab_stop: usize,
    preserve_tabs: bool,
    amuse: bool,
    identifiers: IdentifierOptions,
    east_asian_line_breaks: bool,
}

impl Reader for MuseReader {
    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let options = muse_options(options)?;
        if source.len() > MAX_NORMALIZED_SOURCE_BYTES {
            return Err(FormatError::new(
                "muse",
                "source exceeds the 128 MiB reader limit",
            ));
        }
        let text = std::str::from_utf8(source)
            .map_err(|error| FormatError::new("muse", format!("input is not UTF-8: {error}")))?;
        let text = normalize_source(text, options.tab_stop, options.preserve_tabs)?;
        let budgets = crate::repetition::Budgets::current();
        let max_nesting = context.validation_limits().max_depth;
        std::thread::Builder::new()
            .name("muse-reader".into())
            .stack_size(PARSER_STACK_BYTES)
            .spawn(move || {
                let document = budgets.within(|| read_text(&text, options))?;
                // Only this thread has the stack to drop what is nested deeper.
                if is_nested_deeper(&document.blocks, max_nesting) {
                    return Err(FormatError::new(
                        "muse",
                        format!("markup is nested more than {max_nesting} levels deep"),
                    ));
                }
                Ok(document)
            })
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

/// Whether lists, quotations or divisions are inside each other in more than
/// this many levels.
fn is_nested_deeper(blocks: &[Block], levels: usize) -> bool {
    let deeper = |blocks: &[Block]| levels == 0 || is_nested_deeper(blocks, levels - 1);
    blocks.iter().any(|block| match block {
        Block::BlockQuote(blocks) | Block::Div(_, blocks) => deeper(blocks),
        Block::OrderedList(_, items) | Block::BulletList(items) => {
            items.iter().any(|item| deeper(item))
        }
        Block::DefinitionList(items) => items
            .iter()
            .flat_map(|(_, definitions)| definitions)
            .any(|definition| deeper(definition)),
        _ => false,
    })
}

/// Apply ordered extension overrides to the `muse` defaults.
fn muse_options(options: &FormatOptions) -> Result<MuseOptions, FormatError> {
    let extensions = Extensions::of_reader("muse", options)?;
    let muse = MuseOptions {
        tab_stop: options.tab_stop.unwrap_or(4),
        preserve_tabs: options.preserve_tabs,
        amuse: extensions.has("amuse"),
        identifiers: extensions.identifiers(),
        east_asian_line_breaks: extensions.has("east_asian_line_breaks"),
    };
    if muse.tab_stop == 0 {
        return Err(FormatError::new(
            "muse",
            "tab stop must be greater than zero",
        ));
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
fn normalize_source(
    text: &str,
    tab_stop: usize,
    preserve_tabs: bool,
) -> Result<String, FormatError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut out = String::with_capacity(text.len() + 2);
    let mut column = 0;
    for ch in text.chars() {
        match ch {
            '\r' => {}
            '\t' if preserve_tabs => {
                out.push('\t');
                column += 1;
            }
            '\t' => {
                let width = tab_stop - column % tab_stop;
                if out.len().saturating_add(width) > MAX_NORMALIZED_SOURCE_BYTES {
                    return Err(FormatError::new(
                        "muse",
                        "normalized source exceeds the 128 MiB reader limit",
                    ));
                }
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
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_stop_and_preserve_tabs_match_pandoc_3_14() {
        for (tab_stop, preserve_tabs, expected) in [
            (Some(2), false, "a b"),
            (Some(8), false, "a       b"),
            (None, true, "a\tb"),
        ] {
            let format = FormatOptions {
                tab_stop,
                preserve_tabs,
                ..FormatOptions::default()
            };
            let options = muse_options(&format).unwrap();
            let text =
                normalize_source("{{{\na\tb\n}}}\n", options.tab_stop, options.preserve_tabs)
                    .unwrap();
            let document = read_text(&text, options).unwrap();
            assert!(
                matches!(document.blocks.as_slice(), [folio_core::model::Block::CodeBlock(_, code)] if code == expected)
            );
        }
        assert!(
            muse_options(&FormatOptions {
                tab_stop: Some(0),
                ..FormatOptions::default()
            })
            .is_err()
        );
    }

    #[test]
    fn source_normalization_matches_reference_cli() {
        assert_eq!(
            normalize_source("\u{feff}a\tb\r\n\tc", 4, false).unwrap(),
            "a   b\n    c\n\n"
        );
        assert_eq!(normalize_source("", 4, false).unwrap(), "\n\n");
        assert_eq!(normalize_source("x\n\n", 4, false).unwrap(), "x\n\n\n");
        assert!(normalize_source("\t", usize::MAX, false).is_err());
    }
}
