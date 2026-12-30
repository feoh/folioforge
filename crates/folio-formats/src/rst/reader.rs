//! Reader for reStructuredText, matching Pandoc 3.14's `rst` reader.
//!
//! The reference parses in a single pass ([`blocks`], [`inlines`],
//! [`directives`], [`tables`]). Hyperlink references, substitution
//! references and footnote references become placeholder links
//! (`##REF##name`, `##SUBST##|name|`, `##NOTE##label`) that are resolved
//! after the whole document, including nested definitions, has been read
//! (see [`resolve`]). Input is prepared as the reference CLI does: UTF-8
//! only, byte-order mark and carriage returns removed, tabs expanded to
//! four-column stops. Behavior and limitations are documented in
//! `docs/rst-reader.md`.
mod blocks;
mod date;
mod directives;
mod expand;
use expand::Finding;
pub use expand::MAX_EXPANDED_BYTES;
mod inlines;
pub(crate) use inlines::{escape_uri, is_uri};
pub(crate) use resolve::{walk_blocks, walk_inlines};
mod resolve;
mod tables;

use crate::extensions::Extensions;
use crate::registry::{FormatError, FormatOptions, Reader};
use crate::source_place::{LineCounter, SourceName};
use crate::tiki::identifiers::{IdentifierOptions, IdentifierRegistry};
use folio_core::model::{Attr, Block, Document, Inline, MetaValue};
use folio_core::resource::ConversionContext;
use std::collections::{BTreeMap, HashMap};

/// Nesting limit for block containers and inline recursion, so hostile
/// input cannot exhaust the native stack.
pub(super) const MAX_DEPTH: usize = 64;

pub struct RstReader;

impl Reader for RstReader {
    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let extensions = Extensions::of_reader("rst", options)?;
        let identifiers = extensions.identifiers();
        let east_asian_line_breaks = extensions.has("east_asian_line_breaks");
        let text = std::str::from_utf8(source).map_err(|error| {
            FormatError::new("rst", format!("input is not valid UTF-8: {error}"))
        })?;
        let tab_stop = options.tab_stop.unwrap_or(4);
        if tab_stop == 0 {
            return Err(FormatError::new(
                "rst",
                "tab stop must be greater than zero",
            ));
        }
        let text = normalize(text, options.preserve_tabs, tab_stop)
            .map_err(|message| FormatError::new("rst", message))?;
        let mut state = State::new(
            identifiers,
            expand::Sources::new(text.len(), tab_stop, context),
        );
        state.columns = options.columns;
        state.smart = extensions.has("smart");
        state.literate = extensions.has("literate_haskell");
        state.steps = source.len().saturating_mul(64).saturating_add(1024 * 1024);
        let mut blocks = {
            let mut parser = Parser::new(&text, &mut state, false);
            let blocks = parser.parse_document();
            parser.st.end = parser.end_place();
            blocks
        };
        if state.steps == 0 {
            return Err(FormatError::new(
                "rst",
                "the markup is too ambiguous to read",
            ));
        }
        if state.too_deep {
            return Err(FormatError::new(
                "rst",
                format!("block or inline structure is nested deeper than {MAX_DEPTH} levels"),
            ));
        }
        if !state.citations.is_empty() {
            let items = std::mem::take(&mut state.citations)
                .into_iter()
                .map(|(label, body)| {
                    (
                        vec![Inline::Span(
                            Attr {
                                identifier: label.clone(),
                                classes: vec!["citation-label".to_owned()],
                                key_values: Vec::new(),
                            },
                            vec![Inline::Str(label)],
                        )],
                        vec![body],
                    )
                })
                .collect();
            blocks.push(Block::Div(
                Attr {
                    identifier: "citations".to_owned(),
                    ..Attr::empty()
                },
                vec![Block::DefinitionList(items)],
            ));
        }
        resolve::references(&mut blocks, &mut state);
        resolve::notes(&mut blocks, &mut state);
        state.sources.into_result()?;
        let mut metadata = BTreeMap::new();
        if options.standalone {
            title_transform(&mut blocks, &mut metadata);
        }
        if east_asian_line_breaks {
            crate::vimwiki::east_asian_blocks(&mut blocks);
            metadata
                .values_mut()
                .for_each(crate::vimwiki::east_asian_meta);
        }
        let mut document = Document {
            api_version: vec![1, 23, 1, 2],
            metadata,
            blocks,
            ..Document::empty()
        };
        crate::md::media::resolve_embedded_images(&mut document, context, "rst")?;
        Ok(document)
    }
}

/// A hyperlink target: URL, title and the attributes the link receives.
#[derive(Clone, Debug)]
pub(super) struct Target {
    pub(super) url: String,
    pub(super) title: String,
    pub(super) attr: Attr,
}

impl Default for Target {
    fn default() -> Self {
        Self {
            url: String::new(),
            title: String::new(),
            attr: Attr::empty(),
        }
    }
}

/// Section adornment styles: the character and whether it has an overline.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct HeaderStyle {
    pub(super) adornment: char,
    pub(super) overline: bool,
}

/// Everything collected while parsing that later references resolve against.
/// A role defined by the document: what it is based on and what it adds.
#[derive(Clone)]
pub(super) struct Role {
    pub(super) base: String,
    pub(super) format: String,
    pub(super) classes: Vec<String>,
}

pub(super) struct Note {
    pub(super) label: String,
    pub(super) body: Vec<Block>,
    /// What its text gives a warning of, wherever the note is used.
    pub(super) findings: Vec<Finding>,
}

pub(super) struct State<'c> {
    pub(super) sources: expand::Sources<'c>,
    /// The place of the end of the text, where references are resolved.
    pub(super) end: String,
    pub(super) keys: HashMap<String, Target>,
    pub(super) anonymous_keys: Vec<Target>,
    /// The blocks that the name of a substitution stands for.
    pub(super) substitutions: HashMap<String, Vec<Block>>,
    /// The line width that the widths of table columns are a share of.
    pub(super) columns: usize,
    /// Roles made with `.. role::`.
    pub(super) roles: HashMap<String, Role>,
    pub(super) default_role: String,
    pub(super) notes: Vec<Note>,
    pub(super) citations: BTreeMap<String, Vec<Block>>,
    pub(super) header_styles: Vec<HeaderStyle>,
    pub(super) identifier_options: IdentifierOptions,
    pub(super) identifiers: IdentifierRegistry,
    pub(super) depth: usize,
    pub(super) too_deep: bool,
    /// How many more characters may be looked at, repeatedly or not.
    pub(super) steps: usize,
    /// The `smart` extension.
    pub(super) smart: bool,
    /// The `literate_haskell` extension.
    pub(super) literate: bool,
    /// Number of quotations around the current text.
    pub(super) quotations: usize,
}

impl<'c> State<'c> {
    fn new(identifier_options: IdentifierOptions, sources: expand::Sources<'c>) -> Self {
        Self {
            sources,
            end: String::new(),
            keys: HashMap::new(),
            anonymous_keys: Vec::new(),
            substitutions: HashMap::new(),
            columns: 72,
            smart: false,
            literate: false,
            quotations: 0,
            roles: HashMap::new(),
            default_role: "title-reference".to_owned(),
            notes: Vec::new(),
            citations: BTreeMap::new(),
            header_styles: Vec::new(),
            identifier_options,
            identifiers: IdentifierRegistry::default(),
            depth: 0,
            too_deep: false,
            steps: usize::MAX,
        }
    }

    /// Pandoc's `registerHeader` for a header without an explicit identifier.
    pub(super) fn header_identifier(&mut self, inlines: &[Inline]) -> String {
        self.identifiers.register(self.identifier_options, inlines)
    }
}

/// Character-level parser over one source text; nested bodies get their own
/// parser sharing the [`State`].
pub(super) struct Parser<'s, 'c> {
    pub(super) c: Vec<char>,
    /// Where `c` has spaces for a tab that indents a line, and how many.
    indenting_tabs: HashMap<usize, usize>,
    pub(super) pos: usize,
    pub(super) st: &'s mut State<'c>,
    /// Pandoc's `ListItemState`: a list marker at the start of a line ends
    /// the current paragraph.
    pub(super) list_item: bool,
    /// End position of the last `str`-like token (Pandoc's `stateLastStrPos`);
    /// inline markup cannot start there.
    pub(super) last_str_end: Option<usize>,
    pub(super) address_free: crate::common::closing::AddressFree,
    /// Text that is no reference name, wherever it is entered.
    pub(super) nameless: std::ops::Range<usize>,
    /// Text that names no role with content after it.
    pub(super) roleless: std::ops::Range<usize>,
    /// The mark of the innermost quotation being read.
    pub(super) quotation: Option<char>,
    pub(super) lines: LineCounter,
}

impl<'s, 'c> Parser<'s, 'c> {
    pub(super) fn new(text: &str, st: &'s mut State<'c>, list_item: bool) -> Self {
        let tab_stop = st.sources.tab_stop;
        let mut c = Vec::with_capacity(text.len());
        let mut indenting_tabs = HashMap::new();
        let mut line_start = Some(0);
        for ch in text.chars() {
            match (ch, line_start) {
                ('\t', Some(start)) => {
                    let width = tab_stop - (c.len() - start) % tab_stop;
                    indenting_tabs.insert(c.len(), width);
                    c.extend(std::iter::repeat_n(' ', width));
                    continue;
                }
                ('\n', _) => line_start = Some(c.len() + 1),
                (' ', _) => {}
                _ => line_start = None,
            }
            c.push(ch);
        }
        Self {
            c,
            indenting_tabs,
            pos: 0,
            st,
            list_item,
            last_str_end: None,
            address_free: Default::default(),
            nameless: 0..0,
            roleless: 0..0,
            quotation: None,
            lines: LineCounter::default(),
        }
    }

    pub(super) fn peek(&self) -> Option<char> {
        self.c.get(self.pos).copied()
    }

    pub(super) fn peek_at(&self, offset: usize) -> Option<char> {
        self.c.get(self.pos + offset).copied()
    }

    pub(super) fn at_eof(&self) -> bool {
        self.pos >= self.c.len()
    }

    pub(super) fn starts_with(&self, text: &str) -> bool {
        for (index, ch) in (self.pos..).zip(text.chars()) {
            if self.c.get(index) != Some(&ch) {
                return false;
            }
        }
        true
    }

    pub(super) fn eat(&mut self, ch: char) -> bool {
        if self.peek() == Some(ch) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    pub(super) fn eat_str(&mut self, text: &str) -> bool {
        if self.starts_with(text) {
            self.pos += text.chars().count();
            true
        } else {
            false
        }
    }

    pub(super) fn skip_spaces(&mut self) -> usize {
        let start = self.pos;
        while matches!(self.peek(), Some(' ' | '\t')) {
            self.pos += 1;
        }
        self.pos - start
    }

    /// Index of the newline ending the line that contains `index`.
    pub(super) fn line_end(&self, index: usize) -> usize {
        let mut end = index;
        while end < self.c.len() && self.c[end] != '\n' {
            end += 1;
        }
        end
    }

    /// Pandoc's `anyLine`: the rest of the line, consuming its newline.
    pub(super) fn any_line(&mut self) -> Option<String> {
        if self.at_eof() {
            return None;
        }
        let end = self.line_end(self.pos);
        let line: String = self.c[self.pos..end].iter().collect();
        self.pos = (end + 1).min(self.c.len());
        Some(line)
    }

    /// Whether the line goes on with a space that no tab stands for.
    pub(super) fn at_indenting_space(&self) -> bool {
        self.peek() == Some(' ') && !self.indenting_tabs.contains_key(&self.pos)
    }

    /// Pandoc's `indentWith`: a tab counts only as a whole, and only for an
    /// indentation of a tab stop or more.
    pub(super) fn indent_with(&mut self, mut width: usize) -> bool {
        let start = self.pos;
        let tab_stop = self.st.sources.tab_stop;
        while width >= tab_stop && self.indenting_tabs.get(&self.pos) == Some(&tab_stop) {
            self.pos += tab_stop;
            width -= tab_stop;
        }
        for _ in 0..width {
            if !self.at_indenting_space() {
                self.pos = start;
                return false;
            }
            self.pos += 1;
        }
        true
    }

    /// The text from `start` to `end` as written, with the tabs that indent
    /// its lines.
    pub(super) fn source_text(&self, start: usize, end: usize) -> String {
        let mut text = String::new();
        let mut at = start;
        while at < end {
            if let Some(width) = self.indenting_tabs.get(&at) {
                text.push('\t');
                at += width;
            } else {
                text.push(self.c[at]);
                at += 1;
            }
        }
        text
    }

    /// The width of the tab that indents a line at the current position.
    pub(super) fn indenting_tab(&self) -> Option<usize> {
        self.indenting_tabs.get(&self.pos).copied()
    }

    /// Like [`Self::any_line`], with the tabs that indent what is left.
    pub(super) fn any_line_with_tabs(&mut self) -> Option<String> {
        let mut line = String::new();
        while self.peek() == Some(' ') {
            match self.indenting_tabs.get(&self.pos) {
                Some(width) => {
                    line.push('\t');
                    self.pos += width;
                }
                None => {
                    line.push(' ');
                    self.pos += 1;
                }
            }
        }
        Some(line + &self.any_line()?)
    }

    /// Whether a blank line (spaces then a newline) starts at `index`.
    pub(super) fn blank_line_at(&self, index: usize) -> bool {
        let mut index = index;
        while matches!(self.c.get(index), Some(' ' | '\t')) {
            index += 1;
        }
        self.c.get(index) == Some(&'\n')
    }

    /// Pandoc's `blanklines`: one or more blank lines, as newlines.
    pub(super) fn blank_lines(&mut self) -> Option<String> {
        let mut out = String::new();
        while self.blank_line_at(self.pos) {
            self.pos = self.line_end(self.pos) + 1;
            out.push('\n');
        }
        (!out.is_empty()).then_some(out)
    }

    /// Run a nested parse when the nesting budget allows it.
    pub(super) fn nested<T: Default>(&mut self, body: impl FnOnce(&mut Self) -> T) -> T {
        if self.st.depth >= MAX_DEPTH {
            self.st.too_deep = true;
            return T::default();
        }
        self.st.depth += 1;
        let result = body(self);
        self.st.depth -= 1;
        result
    }

    /// Pandoc's `parseFromString' parseBlocks`.
    pub(super) fn parse_blocks_text(&mut self, text: &str, list_item: bool) -> Vec<Block> {
        let name = &self.st.sources.name;
        let name = name.of_chunk(self.lines.lines_before(&self.c, self.pos));
        self.parse_named_text(name, text, list_item)
    }

    /// The blocks of a text that warnings call by this name.
    pub(super) fn parse_named_text(
        &mut self,
        name: SourceName,
        text: &str,
        list_item: bool,
    ) -> Vec<Block> {
        self.nested(|parser| {
            let outer = std::mem::replace(&mut parser.st.sources.name, name);
            let mut inner = Parser::new(text, parser.st, list_item);
            let blocks = inner.parse_blocks();
            parser.st.sources.name = outer;
            blocks
        })
    }

    /// Pandoc's `parseInlineFromText`: trimmed inlines of a whole text.
    pub(super) fn parse_inline_text(&mut self, text: &str) -> Vec<Inline> {
        self.nested(|parser| {
            let mut inner = Parser::new(text, parser.st, false);
            let mut out = inlines::Builder::default();
            while let Some(piece) = inner.inline() {
                out.extend(piece);
            }
            out.trimmed()
        })
    }
}

/// Pandoc's `toKey`: brackets stripped, lowercased, whitespace normalized.
pub(super) fn to_key(text: &str) -> String {
    let text = text
        .strip_prefix('[')
        .and_then(|inner| inner.strip_suffix(']'))
        .unwrap_or(text);
    text.to_lowercase()
        .split(is_space)
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Haskell's `isSpace`.
pub(super) fn is_space(ch: char) -> bool {
    crate::tiki::identifiers::haskell_is_space(ch)
}

/// Pandoc's `stringify`.
pub(super) fn stringify(inlines: &[Inline]) -> String {
    let mut out = String::new();
    stringify_into(inlines, &mut out);
    out
}

fn stringify_into(inlines: &[Inline], out: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Str(text) | Inline::Code(_, text) | Inline::Math(_, text) => out.push_str(text),
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => out.push(' '),
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Cite(_, children)
            | Inline::Link(_, children, _)
            | Inline::Image(_, children, _)
            | Inline::Span(_, children) => stringify_into(children, out),
            Inline::Quoted(kind, children) => {
                let (open, close) = match kind {
                    folio_core::model::QuoteType::SingleQuote => ('\u{2018}', '\u{2019}'),
                    folio_core::model::QuoteType::DoubleQuote => ('\u{201c}', '\u{201d}'),
                };
                out.push(open);
                stringify_into(children, out);
                out.push(close);
            }
            Inline::RawInline(_, _) | Inline::Note(_) => {}
        }
    }
}

/// The reference CLI's text preparation plus a blank line at the end, whose
/// line shows in the warning of a missing include.
fn normalize(text: &str, preserve_tabs: bool, tab_stop: usize) -> Result<String, String> {
    let mut out = normalize_fragment(text, preserve_tabs, tab_stop)?;
    if out.len().saturating_add(2) > MAX_EXPANDED_BYTES {
        return Err("normalized source exceeds the 64 MiB limit".into());
    }
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push('\n');
    Ok(out)
}

pub(super) fn normalize_fragment(
    text: &str,
    preserve_tabs: bool,
    tab_stop: usize,
) -> Result<String, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if text.len() > MAX_EXPANDED_BYTES {
        return Err("normalized source exceeds the 64 MiB limit".into());
    }
    let mut out = String::with_capacity(text.len().min(MAX_EXPANDED_BYTES));
    let mut column = 0;
    let mut line_has_content = false;
    // How much longer the text gets when a parser expands its indentation.
    let mut indentation = 0_usize;
    for ch in text.chars() {
        match ch {
            '\r' => {}
            '\t' if preserve_tabs => {
                out.push('\t');
                if !line_has_content {
                    indentation = indentation.saturating_add(tab_stop - 1);
                }
                if out.len().saturating_add(indentation) > MAX_EXPANDED_BYTES {
                    return Err("normalized source exceeds the 64 MiB limit".into());
                }
                column += 1;
            }
            '\t' => {
                let width = tab_stop - column % tab_stop;
                if out.len().saturating_add(width).saturating_add(2) > MAX_EXPANDED_BYTES {
                    return Err("normalized source exceeds the 64 MiB limit".into());
                }
                out.extend(std::iter::repeat_n(' ', width));
                column += width;
            }
            '\n' => {
                out.push('\n');
                column = 0;
                line_has_content = false;
            }
            _ => {
                if out.len().saturating_add(ch.len_utf8()).saturating_add(2) > MAX_EXPANDED_BYTES {
                    return Err("normalized source exceeds the 64 MiB limit".into());
                }
                out.push(ch);
                column += 1;
                line_has_content |= ch != ' ';
            }
        }
    }
    Ok(out)
}

/// Pandoc's `titleTransform` plus bibliographic fields (standalone only).
fn title_transform(blocks: &mut Vec<Block>, metadata: &mut BTreeMap<String, MetaValue>) {
    let is_header =
        |block: &Block, level: i64| matches!(block, Block::Header(l, _, _) if *l == level);
    match blocks.as_slice() {
        [Block::Header(1, _, _), Block::Header(2, _, _), rest @ ..]
            if !rest.iter().any(|b| is_header(b, 1) || is_header(b, 2)) =>
        {
            let mut drained: Vec<Block> = blocks.drain(..2).collect();
            if let (Block::Header(_, _, subtitle), Block::Header(_, _, title)) =
                (drained.pop().unwrap(), drained.pop().unwrap())
            {
                metadata.insert("title".to_owned(), MetaValue::Inlines(title));
                metadata.insert("subtitle".to_owned(), MetaValue::Inlines(subtitle));
            }
            promote_headers(blocks, 2);
        }
        [Block::Header(1, _, _), rest @ ..] if !rest.iter().any(|b| is_header(b, 1)) => {
            if let Block::Header(_, _, title) = blocks.remove(0) {
                metadata.insert("title".to_owned(), MetaValue::Inlines(title));
            }
            promote_headers(blocks, 1);
        }
        _ => {}
    }
    if let Some(Block::DefinitionList(_)) = blocks.first()
        && let Block::DefinitionList(items) = blocks.remove(0)
    {
        let mut fields = BTreeMap::new();
        for (term, definitions) in items {
            let key = stringify(&term).to_lowercase();
            let key = if key == "authors" {
                "author".to_owned()
            } else {
                key
            };
            let blocks: Vec<Block> = definitions.into_iter().flatten().collect();
            let value = match blocks.as_slice() {
                [Block::Plain(inlines)] | [Block::Para(inlines)] => {
                    if key == "author" {
                        split_authors(inlines)
                    } else {
                        MetaValue::Inlines(inlines.clone())
                    }
                }
                _ => MetaValue::Blocks(blocks),
            };
            fields.entry(key).or_insert(value);
        }
        metadata.extend(fields);
    }
}

fn promote_headers(blocks: &mut [Block], by: i64) {
    for block in blocks {
        if let Block::Header(level, _, _) = block {
            *level -= by;
        }
    }
}

/// Authors separated by `;` become a list.
fn split_authors(inlines: &[Inline]) -> MetaValue {
    let mut pieces: Vec<Inline> = Vec::new();
    for inline in inlines {
        match inline {
            Inline::Str(text) if text.contains(';') => {
                for (index, part) in text.split(';').enumerate() {
                    if index > 0 {
                        pieces.push(Inline::Str(";".to_owned()));
                    }
                    if !part.is_empty() {
                        pieces.push(Inline::Str(part.to_owned()));
                    }
                }
            }
            Inline::Str(text) if text.is_empty() => {}
            other => pieces.push(other.clone()),
        }
    }
    let is_sp = |inline: &Inline| {
        matches!(
            inline,
            Inline::Space | Inline::SoftBreak | Inline::LineBreak
        )
    };
    MetaValue::List(
        pieces
            .split(|inline| matches!(inline, Inline::Str(text) if text == ";"))
            .map(|author| {
                let start = author
                    .iter()
                    .position(|i| !is_sp(i))
                    .unwrap_or(author.len());
                let end = author
                    .iter()
                    .rposition(|i| !is_sp(i))
                    .map_or(start, |e| e + 1);
                MetaValue::Inlines(author[start..end.max(start)].to_vec())
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalization_matches_reference_cli() {
        assert_eq!(
            normalize("\u{feff}a\tb\r\n", false, 4).unwrap(),
            "a   b\n\n"
        );
        assert_eq!(normalize("a\tb", true, 4).unwrap(), "a\tb\n\n");
        assert_eq!(normalize("", false, 4).unwrap(), "\n\n");
    }

    #[test]
    fn keys_ignore_case_whitespace_and_brackets() {
        assert_eq!(to_key("  Python \n Home "), "python home");
        assert_eq!(to_key("[CIT2002]"), "cit2002");
    }
}
