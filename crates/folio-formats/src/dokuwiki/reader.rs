//! DokuWiki reader entry point: input normalisation, extension resolution,
//! parser state and the heading-identifier pass.
//!
//! The block rules live in `blocks.rs` and the inline rules in `inlines.rs`;
//! both port the backtracking behaviour of Pandoc 3.14's DokuWiki reader.
use super::builder::{Inlines, stringify};
use crate::registry::{FormatError, FormatOptions, Reader};
use folio_core::model::{Block, Document, Inline};
use folio_core::resource::ConversionContext;
use std::collections::{HashMap, HashSet};

/// Extensions that change this reader's output and are implemented here.
/// `raw_html` is accepted because the reference ignores it for DokuWiki.
const SUPPORTED_EXTENSIONS: &[&str] = &[
    "auto_identifiers",
    "east_asian_line_breaks",
    "gfm_auto_identifiers",
    "raw_html",
    "smart",
];
/// Pandoc's default DokuWiki reader extensions that are enabled.
const DEFAULT_ENABLED: &[&str] = &["smart"];
/// Nesting bound for recursive inline/quote/list rules. Pandoc has no such
/// bound; deeper constructs are read as literal text instead of exhausting
/// the stack. Memoised results may reflect the depth at which a position was
/// first parsed, so documents nested beyond this bound can differ from Pandoc.
pub(super) const MAX_NESTING: usize = 128;
/// Pandoc expands tabs to this stop before any reader sees the input.
const DEFAULT_TAB_STOP: usize = 4;
const MAX_NORMALIZED_CHARS: usize = 64 * 1024 * 1024;

pub struct DokuWikiReader;

impl Reader for DokuWikiReader {
    fn supports_extension(&self, name: &str) -> bool {
        SUPPORTED_EXTENSIONS.contains(&name)
    }

    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        _context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let input = std::str::from_utf8(source).map_err(|error| {
            FormatError::new("dokuwiki", format!("input is not UTF-8: {error}"))
        })?;
        let enabled = |name: &str| {
            options
                .extensions
                .iter()
                .rev()
                .find(|extension| extension.name == name)
                .map_or(DEFAULT_ENABLED.contains(&name), |extension| {
                    extension.enabled
                })
        };
        let tab_stop = options.tab_stop.unwrap_or(DEFAULT_TAB_STOP);
        let normalized = normalize_input(input, tab_stop, options.preserve_tabs)?;
        let mut parser = Parser::new(&normalized, enabled("smart"));
        let mut blocks = parser.document().map_err(|failure| {
            let (line, column) = parser.line_column(failure.at);
            FormatError::new(
                "dokuwiki",
                format!("line {line}, column {column}: {}", failure.message),
            )
        })?;
        if enabled("auto_identifiers") {
            assign_identifiers(&mut blocks, enabled("gfm_auto_identifiers"));
        }
        // Pandoc applies this after the reader, so identifiers still see the breaks.
        if enabled("east_asian_line_breaks") {
            for_each_inline_list(&mut blocks, &mut remove_east_asian_soft_breaks);
        }
        Ok(Document {
            api_version: vec![1, 23, 1, 2],
            blocks,
            ..Document::empty()
        })
    }
}

/// Strip a byte-order mark and carriage returns, expand tabs unless
/// preservation was requested, and terminate the source with a newline.
fn normalize_input(
    input: &str,
    tab_stop: usize,
    preserve_tabs: bool,
) -> Result<Vec<char>, FormatError> {
    if tab_stop == 0 {
        return Err(FormatError::new(
            "dokuwiki",
            "tab stop must be greater than 0",
        ));
    }
    let input = input.strip_prefix('\u{feff}').unwrap_or(input);
    if input.len() > MAX_NORMALIZED_CHARS {
        return Err(FormatError::new(
            "dokuwiki",
            "normalized source exceeds the 64 MiB character limit",
        ));
    }
    let mut chars = Vec::with_capacity(input.len().saturating_add(1));
    let mut column = 0;
    for ch in input.chars() {
        match ch {
            '\r' => {}
            '\t' if preserve_tabs => {
                if chars.len() == MAX_NORMALIZED_CHARS {
                    return Err(FormatError::new(
                        "dokuwiki",
                        "normalized source exceeds the 64 MiB character limit",
                    ));
                }
                chars.push('\t');
                column += 1;
            }
            '\t' => {
                let width = tab_stop - column % tab_stop;
                if chars.len().saturating_add(width) > MAX_NORMALIZED_CHARS {
                    return Err(FormatError::new(
                        "dokuwiki",
                        "normalized source exceeds the 64 MiB character limit",
                    ));
                }
                chars.extend(std::iter::repeat_n(' ', width));
                column += width;
            }
            '\n' => {
                if chars.len() == MAX_NORMALIZED_CHARS {
                    return Err(FormatError::new(
                        "dokuwiki",
                        "normalized source exceeds the 64 MiB character limit",
                    ));
                }
                chars.push('\n');
                column = 0;
            }
            _ => {
                if chars.len() == MAX_NORMALIZED_CHARS {
                    return Err(FormatError::new(
                        "dokuwiki",
                        "normalized source exceeds the 64 MiB character limit",
                    ));
                }
                chars.push(ch);
                column += 1;
            }
        }
    }
    if chars.last().is_some_and(|ch| *ch != '\n') {
        if chars.len() == MAX_NORMALIZED_CHARS {
            return Err(FormatError::new(
                "dokuwiki",
                "normalized source exceeds the 64 MiB character limit",
            ));
        }
        chars.push('\n');
    }
    Ok(chars)
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) enum QuoteContext {
    None,
    Single,
    Double,
}

/// Memoised inline constructs: their result at a position depends only on
/// the position and the quote context.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) enum Construct {
    Strong,
    Emph,
    Underline,
    Monospace,
    Subscript,
    Superscript,
    Strikeout,
    Footnote,
    DoubleQuoted,
    SingleQuoted,
}

/// A reference parse error: Pandoc aborts the whole document.
pub(super) struct ParseFailure {
    pub(super) at: usize,
    pub(super) message: &'static str,
}

pub(super) struct Parser {
    pub(super) chars: Vec<char>,
    pub(super) smart: bool,
    pub(super) quote: QuoteContext,
    pub(super) depth: usize,
    memo: HashMap<(Construct, usize, QuoteContext), Option<(Inlines, usize)>>,
}

impl Parser {
    fn new(chars: &[char], smart: bool) -> Self {
        Self {
            chars: chars.to_vec(),
            smart,
            quote: QuoteContext::None,
            depth: 0,
            memo: HashMap::new(),
        }
    }

    pub(super) fn at(&self, index: usize) -> Option<char> {
        self.chars.get(index).copied()
    }

    pub(super) fn starts_with(&self, index: usize, text: &str) -> bool {
        for (position, expected) in (index..).zip(text.chars()) {
            if self.at(position) != Some(expected) {
                return false;
            }
        }
        true
    }

    pub(super) fn slice(&self, start: usize, end: usize) -> String {
        self.chars[start..end].iter().collect()
    }

    /// Position of the first occurrence of `text` at or after `start`.
    pub(super) fn find(&self, start: usize, text: &str) -> Option<usize> {
        (start..self.chars.len()).find(|index| self.starts_with(*index, text))
    }

    fn line_column(&self, index: usize) -> (usize, usize) {
        let before = &self.chars[..index.min(self.chars.len())];
        let line = before.iter().filter(|ch| **ch == '\n').count() + 1;
        let column = before.iter().rev().take_while(|ch| **ch != '\n').count() + 1;
        (line, column)
    }

    /// Run `parse` once per (construct, position, quote context), so failed
    /// openers are not re-scanned to the end of the paragraph.
    pub(super) fn memoized(
        &mut self,
        construct: Construct,
        at: usize,
        parse: impl FnOnce(&mut Self) -> Option<(Inlines, usize)>,
    ) -> Option<(Inlines, usize)> {
        let key = (construct, at, self.quote);
        if let Some(result) = self.memo.get(&key) {
            return result.clone();
        }
        let result = parse(self);
        self.memo.insert(key, result.clone());
        result
    }
}

/// Drop a `SoftBreak` whose neighbours end and start with wide (East Asian)
/// characters, scanning right to left like Pandoc's bottom-up filter.
fn remove_east_asian_soft_breaks(inlines: &mut Vec<Inline>) {
    let wide = |ch: Option<char>| ch.and_then(unicode_width::UnicodeWidthChar::width) == Some(2);
    let mut index = inlines.len().saturating_sub(3) + 1;
    while index > 0 {
        index -= 1;
        if index + 2 >= inlines.len() || inlines[index + 1] != Inline::SoftBreak {
            continue;
        }
        let (mut before, mut after) = (String::new(), String::new());
        stringify(std::slice::from_ref(&inlines[index]), &mut before);
        stringify(std::slice::from_ref(&inlines[index + 2]), &mut after);
        if wide(before.chars().next_back()) && wide(after.chars().next()) {
            inlines.remove(index + 1);
        }
    }
}

/// Apply `visit` to every inline sequence, innermost first.
fn for_each_inline_list(blocks: &mut [Block], visit: &mut impl FnMut(&mut Vec<Inline>)) {
    for block in blocks {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                inline_children(inlines, visit);
                visit(inlines);
            }
            Block::LineBlock(lines) => {
                for line in lines {
                    inline_children(line, visit);
                    visit(line);
                }
            }
            Block::BlockQuote(inner) | Block::Div(_, inner) => for_each_inline_list(inner, visit),
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                for item in items {
                    for_each_inline_list(item, visit);
                }
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    inline_children(term, visit);
                    visit(term);
                    for definition in definitions {
                        for_each_inline_list(definition, visit);
                    }
                }
            }
            Block::Table(table) => {
                let rows = table.head.rows.iter_mut().chain(
                    table
                        .bodies
                        .iter_mut()
                        .flat_map(|body| body.body_rows.iter_mut()),
                );
                for row in rows {
                    for cell in &mut row.cells {
                        for_each_inline_list(&mut cell.blocks, visit);
                    }
                }
            }
            Block::Figure(_, _, inner) => for_each_inline_list(inner, visit),
            Block::CodeBlock(..) | Block::RawBlock(..) | Block::HorizontalRule => {}
        }
    }
}

fn inline_children(inlines: &mut [Inline], visit: &mut impl FnMut(&mut Vec<Inline>)) {
    for inline in inlines {
        match inline {
            Inline::Emph(inner)
            | Inline::Underline(inner)
            | Inline::Strong(inner)
            | Inline::Strikeout(inner)
            | Inline::Superscript(inner)
            | Inline::Subscript(inner)
            | Inline::SmallCaps(inner)
            | Inline::Quoted(_, inner)
            | Inline::Cite(_, inner)
            | Inline::Link(_, inner, _)
            | Inline::Image(_, inner, _)
            | Inline::Span(_, inner) => {
                inline_children(inner, visit);
                visit(inner);
            }
            Inline::Note(blocks) => for_each_inline_list(blocks, visit),
            _ => {}
        }
    }
}

/// Pandoc's `auto_identifiers` (optionally `gfm_auto_identifiers`) naming of
/// headings, deduplicated with numeric suffixes in document order.
fn assign_identifiers(blocks: &mut [Block], gfm: bool) {
    let mut used = HashSet::new();
    for block in blocks {
        let Block::Header(_, attr, inlines) = block else {
            continue;
        };
        let mut text = String::new();
        stringify(inlines, &mut text);
        let mut base = identifier_from_text(&text, gfm);
        if base.is_empty() {
            base = "section".to_owned();
        }
        let identifier = if used.contains(&base) {
            (1..)
                .map(|number| format!("{base}-{number}"))
                .find(|candidate| !used.contains(candidate))
                .unwrap_or_else(|| base.clone())
        } else {
            base
        };
        used.insert(identifier.clone());
        attr.identifier = identifier;
    }
}

fn identifier_from_text(text: &str, gfm: bool) -> String {
    let lower = text.to_lowercase();
    if gfm {
        lower
            .chars()
            .filter(|ch| {
                ch.is_whitespace()
                    || ch.is_alphanumeric()
                    || matches!(ch, '_' | '-')
                    || is_gfm_identifier_mark(*ch)
            })
            .map(|ch| if ch.is_whitespace() { '-' } else { ch })
            .collect()
    } else {
        let filtered: String = lower
            .chars()
            .filter(|ch| {
                ch.is_whitespace() || ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.')
            })
            .collect();
        filtered
            .split_whitespace()
            .collect::<Vec<_>>()
            .join("-")
            .trim_start_matches(|ch: char| !ch.is_alphabetic())
            .to_owned()
    }
}

/// Combining marks and connector punctuation, which GFM identifiers keep.
fn is_gfm_identifier_mark(ch: char) -> bool {
    matches!(ch,
        '\u{300}'..='\u{36f}'
        | '\u{1ab0}'..='\u{1aff}'
        | '\u{1dc0}'..='\u{1dff}'
        | '\u{20d0}'..='\u{20ff}'
        | '\u{fe20}'..='\u{fe2f}'
        | '\u{203f}' | '\u{2040}' | '\u{2054}' | '\u{fe33}' | '\u{fe34}'
        | '\u{fe4d}'..='\u{fe4f}' | '\u{ff3f}')
}

#[cfg(test)]
mod tab_tests {
    use super::normalize_input;

    #[test]
    fn normalization_honors_width_preservation_and_bounds() {
        let width_two: String = normalize_input("a\tb", 2, false)
            .unwrap()
            .into_iter()
            .collect();
        assert_eq!(width_two, "a b\n");
        let preserved: String = normalize_input("\ta\tb", 8, true)
            .unwrap()
            .into_iter()
            .collect();
        assert_eq!(preserved, "\ta\tb\n");
        assert!(normalize_input("a\tb", 0, false).is_err());
    }
}
