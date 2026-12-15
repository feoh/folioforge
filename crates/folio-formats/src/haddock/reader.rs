//! Reader for Haddock markup, matching Pandoc 3.14's `haddock` reader.
//!
//! The reference parses with haddock-library 1.11 ([`block`], [`inline`],
//! [`table`] build the same `DocH` tree, see [`markup`]) and converts that
//! tree with its own rules ([`pandoc`]). Input is prepared as the reference
//! CLI does: UTF-8 with Latin-1 fallback, byte-order mark and carriage
//! returns removed, tabs expanded to four-column stops, a final newline
//! ensured. Behavior and limitations are documented in
//! `docs/haddock-reader.md`.
mod block;
mod inline;
mod markup;
mod pandoc;
mod table;

use crate::registry::{FormatError, FormatOptions, Reader};
use folio_core::model::{Block, Document, Inline};
use folio_core::resource::ConversionContext;
use unicode_width::UnicodeWidthChar;

/// The only extension Pandoc 3.14 lists for `haddock` input (off by default).
const EXTENSIONS: &[&str] = &["east_asian_line_breaks"];
const MAX_NORMALIZED_SOURCE_BYTES: usize = 128 * 1024 * 1024;

pub struct HaddockReader;

impl Reader for HaddockReader {
    fn supports_extension(&self, name: &str) -> bool {
        EXTENSIONS.contains(&name)
    }

    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        _context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let mut east_asian_line_breaks = false;
        for extension in &options.extensions {
            match extension.name.as_str() {
                "east_asian_line_breaks" => east_asian_line_breaks = extension.enabled,
                other => {
                    return Err(FormatError::new(
                        "haddock",
                        format!("unknown extension {other:?}"),
                    ));
                }
            }
        }
        if source.len() > MAX_NORMALIZED_SOURCE_BYTES {
            return Err(FormatError::new(
                "haddock",
                "source exceeds the 128 MiB reader limit",
            ));
        }
        let tab_stop = options.tab_stop.unwrap_or(4);
        if tab_stop == 0 {
            return Err(FormatError::new(
                "haddock",
                "tab stop must be greater than zero",
            ));
        }
        let text = match std::str::from_utf8(source) {
            Ok(text) => normalize(text, tab_stop, options.preserve_tabs),
            Err(_) => normalize(
                &source
                    .iter()
                    .map(|byte| char::from(*byte))
                    .collect::<String>(),
                tab_stop,
                options.preserve_tabs,
            ),
        }
        .map_err(|message| FormatError::new("haddock", message))?;
        let mut blocks =
            read_text(&text).map_err(|failure| FormatError::new("haddock", failure.message()))?;
        if east_asian_line_breaks {
            east_asian_blocks(&mut blocks);
        }
        Ok(Document {
            api_version: vec![1, 23, 1, 2],
            blocks,
            ..Document::empty()
        })
    }
}

/// Conditions under which the reference fails (or this reader refuses).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Failure {
    /// A numeric character reference beyond U+10FFFF reached the output.
    BadCodePoint(i64),
    /// A grid-table row is shorter than a border the cell scan must cross.
    TableIndex,
    /// Indentation-nested paragraphs deeper than [`block::MAX_NESTING`].
    TooDeep,
    /// Input left over after the last paragraph (not expected to occur).
    Unparsed,
}

impl Failure {
    fn message(self) -> String {
        match self {
            Failure::BadCodePoint(value) => format!(
                "numeric character reference &#{value}; is not a Unicode code point \
                 (Prelude.chr: bad argument: {value})"
            ),
            Failure::TableIndex => "a grid table row is shorter than the table border \
                 (Data.Text.index: Index too large)"
                .to_owned(),
            Failure::TooDeep => format!(
                "indented paragraphs are nested deeper than {} levels",
                block::MAX_NESTING
            ),
            Failure::Unparsed => "the Haddock source could not be parsed".to_owned(),
        }
    }
}

fn read_text(text: &str) -> Result<Vec<Block>, Failure> {
    let chars: Vec<char> = text.chars().collect();
    let doc = block::parse_paras(&chars, 0)?;
    pandoc::blocks(&doc)
}

/// The reference CLI's text preparation for this reader.
fn normalize(text: &str, tab_stop: usize, preserve_tabs: bool) -> Result<String, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut out = String::with_capacity(text.len() + 1);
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
                    return Err("normalized source exceeds the 128 MiB reader limit".to_owned());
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
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    Ok(out)
}

/// Haskell's `isSpace`.
fn is_space(ch: char) -> bool {
    matches!(
        ch,
        ' ' | '\t'..='\r' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{202f}'
            | '\u{205f}' | '\u{3000}'
    )
}

fn is_horizontal_space(ch: char) -> bool {
    ch != '\n' && is_space(ch)
}

fn is_alpha(ch: char) -> bool {
    ch.is_alphabetic()
}

fn is_alpha_num(ch: char) -> bool {
    ch.is_alphanumeric()
}

fn is_upper(ch: char) -> bool {
    ch.is_uppercase()
}

/// haddock-library's `isSymbolChar` for operator names. Outside ASCII this
/// covers Latin-1 punctuation/symbols and the mathematical, arrow, technical
/// and currency symbol blocks.
fn is_symbol(ch: char) -> bool {
    if ch.is_ascii() {
        return "!#$%&*+./<=>?@\\^|-~:".contains(ch);
    }
    matches!(ch,
        '\u{a1}'..='\u{a9}' | '\u{ac}' | '\u{ae}'..='\u{b1}' | '\u{b4}' | '\u{b6}'..='\u{b8}'
        | '\u{bf}' | '\u{d7}' | '\u{f7}'
        | '\u{2010}'..='\u{2017}' | '\u{2020}'..='\u{2027}' | '\u{2030}'..='\u{2038}'
        | '\u{203b}'..='\u{2044}' | '\u{2047}'..='\u{205e}'
        | '\u{20a0}'..='\u{20cf}' | '\u{2190}'..='\u{2307}' | '\u{230c}'..='\u{2328}'
        | '\u{232b}'..='\u{2426}' | '\u{2440}'..='\u{244a}' | '\u{249c}'..='\u{24e9}'
        | '\u{2500}'..='\u{2767}' | '\u{2794}'..='\u{27c4}'
        | '\u{27c7}'..='\u{27e5}' | '\u{27f0}'..='\u{2982}' | '\u{2999}'..='\u{29d7}'
        | '\u{29dc}'..='\u{29fb}' | '\u{29fe}'..='\u{2aff}' | '\u{2b00}'..='\u{2bff}')
}

/// Pandoc's `eastAsianLineBreakFilter`: drop a soft break between two wide
/// characters, bottom-up over every inline list.
fn east_asian_blocks(blocks: &mut [Block]) {
    for block in blocks {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                east_asian_inlines(inlines)
            }
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                items.iter_mut().for_each(|item| east_asian_blocks(item))
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    east_asian_inlines(term);
                    definitions
                        .iter_mut()
                        .for_each(|definition| east_asian_blocks(definition));
                }
            }
            Block::Table(table) => {
                let rows = table
                    .head
                    .rows
                    .iter_mut()
                    .chain(table.bodies.iter_mut().flat_map(|body| &mut body.body_rows));
                for row in rows {
                    for cell in &mut row.cells {
                        east_asian_blocks(&mut cell.blocks);
                    }
                }
            }
            _ => {}
        }
    }
}

fn east_asian_inlines(inlines: &mut Vec<Inline>) {
    for inline in inlines.iter_mut() {
        match inline {
            Inline::Emph(children)
            | Inline::Strong(children)
            | Inline::Span(_, children)
            | Inline::Link(_, children, _)
            | Inline::Image(_, children, _) => east_asian_inlines(children),
            _ => {}
        }
    }
    let is_wide = |ch: char| ch.width() == Some(2);
    let mut index = inlines.len().saturating_sub(2);
    while index > 0 {
        index -= 1;
        if matches!(inlines[index + 1], Inline::SoftBreak)
            && stringify(&inlines[index])
                .chars()
                .last()
                .is_some_and(is_wide)
            && stringify(&inlines[index + 2])
                .chars()
                .next()
                .is_some_and(is_wide)
        {
            inlines.remove(index + 1);
        }
    }
}

/// Pandoc's `stringify` for the inlines this reader produces.
fn stringify(inline: &Inline) -> String {
    match inline {
        Inline::Str(text) | Inline::Code(_, text) | Inline::Math(_, text) => text.clone(),
        Inline::Space | Inline::SoftBreak | Inline::LineBreak => " ".to_owned(),
        Inline::Emph(children)
        | Inline::Strong(children)
        | Inline::Span(_, children)
        | Inline::Link(_, children, _)
        | Inline::Image(_, children, _) => children.iter().map(stringify).collect(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalization_matches_reference_cli() {
        assert_eq!(
            normalize("\u{feff}>\ta\tb\r\n", 4, false).unwrap(),
            ">   a   b\n"
        );
        assert_eq!(normalize("foo\n   ", 4, false).unwrap(), "foo\n   \n");
        assert_eq!(normalize("", 4, false).unwrap(), "");
        assert!(normalize("\t", usize::MAX, false).is_err());
    }

    #[test]
    fn haskell_space_classes() {
        assert!(is_space('\u{a0}') && is_horizontal_space('\u{3000}'));
        assert!(!is_space('\u{85}') && !is_horizontal_space('\n'));
    }
}
